//! HandKit firmware for the Raspberry Pi Pico 2 (RP2350A).
//!
//! Core 0: USB CDC ACM host link (embassy-usb). Core 1: the 500 Hz control loop
//! (`handkit_fw_core::Firmware::tick` every 2 ms) on the three half-duplex servo buses
//! (fingers UART0, thumb UART1, wrist PIO0 UART, each with its own direction pin, polled side
//! by side), FSRs through the 4051 mux and ADC0, supply voltage on ADC1, supply current on
//! ADC2, e-stop input, the fan PWM on GP13 (25 kHz, duty from fw-core). Core 0 also counts the
//! two fan tach lines (GP14, GP16) on GPIO interrupts; core 1 turns the counts into rpm every
//! 500 ms. Bytes cross cores through two embassy-sync queues.
//! Pins: `board.rs`. Protocol: `docs/handkit/firmware/protocol.md`.
#![no_std]
#![no_main]

mod board;

use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m_rt::entry;
use embassy_executor::Spawner;
use embassy_futures::join::join3;
use embassy_rp::adc::{self, Adc};
use embassy_rp::executor::Executor;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::multicore::{Stack, spawn_core1};
use embassy_rp::peripherals::{PIO0, USB};
use embassy_rp::pio::{self, Pio};
use embassy_rp::pio_programs::uart::{PioUartRx, PioUartRxProgram, PioUartTx, PioUartTxProgram};
use embassy_rp::pwm::{self, Pwm};
use embassy_rp::uart::{self, Blocking, Uart};
use embassy_rp::{bind_interrupts, pac, usb};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::pipe::Pipe;
use embassy_time::{Duration, Instant, Ticker};
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::{Builder, Config as UsbConfig};
use handkit_fw_core::{Config, Firmware, GraspMode, Inputs, N_FSR, Port, isense_ma};
use panic_halt as _;
use static_cell::StaticCell;

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => usb::InterruptHandler<USB>;
    PIO0_IRQ_0 => pio::InterruptHandler<PIO0>;
});

/// A USB packet from the host with its arrival time (firmware microseconds).
struct RxChunk {
    t_us: u64,
    len: u8,
    data: [u8; 64],
}

static HOST_RX: Channel<CriticalSectionRawMutex, RxChunk, 16> = Channel::new();
static HOST_TX: Pipe<CriticalSectionRawMutex, 2048> = Pipe::new();

/// Fan tach falling edges counted on core 0 (fan 1 GP14, fan 2 GP16).
static TACH: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

static mut CORE1_STACK: Stack<16384> = Stack::new();
static EXECUTOR0: StaticCell<Executor> = StaticCell::new();
static EXECUTOR1: StaticCell<Executor> = StaticCell::new();

/// Inter-byte gap that ends a reply early once bytes started, microseconds.
const INTER_BYTE_US: u64 = 200;
/// Largest instruction packet (an 8-servo SYNC_WRITE is 32 bytes).
const PORT_TX: usize = 64;
/// Largest reply kept (8 feedback replies of 14 bytes = 112).
const PORT_RX: usize = 160;

/// Byte-level access to one half-duplex bus: a UART or the PIO UART, plus its direction pin.
trait Wire {
    /// Direction pin: true = transmit (buffer output on).
    fn set_dir(&mut self, tx: bool);
    /// Queues one byte if the transmit FIFO has room.
    fn try_put(&mut self, b: u8) -> bool;
    /// True once the last stop bit of the queued bytes left the pin.
    fn tx_done(&mut self) -> bool;
    fn try_get(&mut self) -> Option<u8>;
    /// Drops received bytes (our own echo, noise) and error flags.
    fn flush_rx(&mut self) {
        while self.try_get().is_some() {}
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Tx,
    Drain,
    Rx,
}

/// A [`Port`] over a [`Wire`]: never blocks, so the control loop can poll the three buses in
/// turn and keep them all busy at once.
struct HalfDuplex<W: Wire> {
    w: W,
    phase: Phase,
    tx: [u8; PORT_TX],
    len: usize,
    pos: usize,
    expect: usize,
    timeout_us: u32,
    rx: [u8; PORT_RX],
    n: usize,
    t0: Instant,
    last: Instant,
}

impl<W: Wire> HalfDuplex<W> {
    fn new(w: W) -> Self {
        let t = Instant::now();
        Self { w, phase: Phase::Idle, tx: [0; PORT_TX], len: 0, pos: 0, expect: 0, timeout_us: 0, rx: [0; PORT_RX], n: 0, t0: t, last: t }
    }

    fn finish(&mut self, out: &mut [u8]) -> Option<usize> {
        let n = self.n.min(out.len());
        out[..n].copy_from_slice(&self.rx[..n]);
        self.phase = Phase::Idle;
        Some(n)
    }
}

impl<W: Wire> Port for HalfDuplex<W> {
    fn start(&mut self, tx: &[u8], expect: usize, timeout_us: u32) {
        let len = tx.len().min(PORT_TX);
        self.tx[..len].copy_from_slice(&tx[..len]);
        self.len = len;
        self.pos = 0;
        self.expect = expect.min(PORT_RX);
        self.timeout_us = timeout_us;
        self.n = 0;
        self.w.flush_rx();
        self.w.set_dir(true);
        self.phase = Phase::Tx;
        while self.pos < self.len && self.w.try_put(self.tx[self.pos]) {
            self.pos += 1;
        }
    }

    fn poll(&mut self, out: &mut [u8]) -> Option<usize> {
        let now = Instant::now();
        if self.phase == Phase::Tx {
            while self.pos < self.len && self.w.try_put(self.tx[self.pos]) {
                self.pos += 1;
            }
            if self.pos < self.len {
                return None;
            }
            self.phase = Phase::Drain;
        }
        if self.phase == Phase::Drain {
            if !self.w.tx_done() {
                // Our own echo: drop it as it comes so no FIFO overflows.
                self.w.flush_rx();
                return None;
            }
            self.w.set_dir(false);
            self.w.flush_rx();
            if self.expect == 0 {
                return self.finish(out);
            }
            self.phase = Phase::Rx;
            self.t0 = now;
            self.last = now;
        }
        if self.phase == Phase::Rx {
            while let Some(b) = self.w.try_get() {
                if self.n < self.expect {
                    self.rx[self.n] = b;
                    self.n += 1;
                }
                self.last = Instant::now();
            }
            let now = Instant::now();
            let timed_out = now.duration_since(self.t0).as_micros() > self.timeout_us as u64;
            let gap = self.n > 0 && now.duration_since(self.last).as_micros() > INTER_BYTE_US;
            if self.n >= self.expect || timed_out || gap {
                return self.finish(out);
            }
            return None;
        }
        // Idle: nothing started.
        Some(0)
    }
}

/// PL011 UART (UART0 fingers, UART1 thumb) driven through its registers.
struct UartWire {
    _uart: Uart<'static, Blocking>,
    r: pac::uart::Uart,
    dir: Output<'static>,
}

impl Wire for UartWire {
    fn set_dir(&mut self, tx: bool) {
        let high = tx == board::DIR_TX_HIGH;
        self.dir.set_level(if high { Level::High } else { Level::Low });
    }
    fn try_put(&mut self, b: u8) -> bool {
        if self.r.uartfr().read().txff() {
            return false;
        }
        self.r.uartdr().write(|w| w.set_data(b));
        true
    }
    fn tx_done(&mut self) -> bool {
        // FIFO empty is not enough: wait until the shift register sent the last stop bit.
        let fr = self.r.uartfr().read();
        fr.txfe() && !fr.busy()
    }
    fn try_get(&mut self) -> Option<u8> {
        if self.r.uartfr().read().rxfe() {
            return None;
        }
        let d = self.r.uartdr().read();
        if d.oe() || d.fe() || d.pe() || d.be() {
            self.r.uartrsr().write(|w| w.0 = 0);
            return None;
        }
        Some(d.data())
    }
}

/// PIO0 UART (wrist): state machine 0 transmits on GP10, state machine 1 receives on GP11
/// (embassy-rp's 8n1 programs); the FIFOs are used through the PIO registers.
struct PioWire {
    _tx: PioUartTx<'static, PIO0, 0>,
    _rx: PioUartRx<'static, PIO0, 1>,
    dir: Output<'static>,
    /// The TX FIFO ran empty and the stall flag was cleared; the next stall is the end of the
    /// last byte.
    armed: bool,
}

const PIO_TX_SM: usize = 0;
const PIO_RX_SM: usize = 1;

impl Wire for PioWire {
    fn set_dir(&mut self, tx: bool) {
        let high = tx == board::DIR_TX_HIGH;
        self.dir.set_level(if high { Level::High } else { Level::Low });
        self.armed = false;
    }
    fn try_put(&mut self, b: u8) -> bool {
        let p = pac::PIO0;
        if p.fstat().read().txfull() & (1 << PIO_TX_SM) != 0 {
            return false;
        }
        p.txf(PIO_TX_SM).write_value(b as u32);
        true
    }
    fn tx_done(&mut self) -> bool {
        let p = pac::PIO0;
        if !self.armed {
            if p.fstat().read().txempty() & (1 << PIO_TX_SM) == 0 {
                return false;
            }
            p.fdebug().write(|w| w.set_txstall(1 << PIO_TX_SM));
            self.armed = true;
            return false;
        }
        // The program stalls on PULL right after the last data bit, with the line held high
        // (the stop bit), so the stall marks the end of the byte.
        p.fdebug().read().txstall() & (1 << PIO_TX_SM) != 0
    }
    fn try_get(&mut self) -> Option<u8> {
        let p = pac::PIO0;
        if p.fstat().read().rxempty() & (1 << PIO_RX_SM) != 0 {
            return None;
        }
        Some(p.rxf(PIO_RX_SM).read() as u8)
    }
}

struct Sensors {
    adc: Adc<'static, adc::Blocking>,
    fsr: adc::Channel<'static>,
    supply: adc::Channel<'static>,
    current: adc::Channel<'static>,
    /// ADC2 reading at zero current (amplifier offset), taken at start-up with torque off.
    current_offset: u16,
    /// Amplifier scale, mV/A (`Config::isense_mv_per_a`).
    isense_mv_per_a: u16,
    mux: [Output<'static>; 3],
    estop: Input<'static>,
}

impl Sensors {
    /// Averages ADC2 with every servo still unpowered by the firmware (torque off).
    fn calibrate_current(&mut self) {
        let mut sum = 0u32;
        for _ in 0..board::ISENSE_CAL_SAMPLES {
            sum += self.adc.blocking_read(&mut self.current).unwrap_or(0) as u32;
        }
        self.current_offset = (sum / board::ISENSE_CAL_SAMPLES) as u16;
    }

    fn read(&mut self) -> ([u16; N_FSR], bool, u16, u16) {
        let mut fsr = [0u16; N_FSR];
        for (i, v) in fsr.iter_mut().enumerate() {
            let ch = board::FSR_MUX_CH[i];
            for (k, pin) in self.mux.iter_mut().enumerate() {
                pin.set_level(if ch & (1 << k) != 0 { Level::High } else { Level::Low });
            }
            let t = Instant::now();
            while t.elapsed().as_micros() < board::MUX_SETTLE_US as u64 {}
            *v = self.adc.blocking_read(&mut self.fsr).unwrap_or(0);
        }
        let estop = self.estop.is_high() == board::ESTOP_PRESSED_HIGH;
        let raw = self.adc.blocking_read(&mut self.supply).unwrap_or(0) as f32;
        let mv = raw / board::ADC_FULL * board::ADC_VREF_MV * board::SUPPLY_DIVIDER;
        let i_raw = self.adc.blocking_read(&mut self.current).unwrap_or(0);
        // At least 1 mA so a measured zero is not taken for "not measured".
        let ma = isense_ma(i_raw, self.current_offset, self.isense_mv_per_a).max(1);
        (fsr, estop, mv as u16, ma)
    }
}

/// Both fans on one PWM output (GP13, PWM slice 6 channel B), 25 kHz.
struct Fans {
    pwm: Pwm<'static>,
    cfg: pwm::Config,
    duty: u8,
    /// Ticks since the last tach reading.
    ticks: u32,
}

impl Fans {
    fn new(pwm: Pwm<'static>, cfg: pwm::Config) -> Self {
        Self { pwm, cfg, duty: 255, ticks: 0 }
    }

    /// Sets the duty (percent) when it changed.
    fn set_duty(&mut self, pct: u8) {
        if pct == self.duty {
            return;
        }
        self.duty = pct;
        // Output high while counter < compare_b: compare = (top + 1) * pct / 100.
        self.cfg.compare_b = ((self.cfg.top as u32 + 1) * pct.min(100) as u32 / 100) as u16;
        self.pwm.set_config(&self.cfg);
    }

    /// Every 500 ms: the rpm of each fan from the tach edges counted since the last call.
    fn rpm(&mut self) -> Option<[u16; 2]> {
        self.ticks += 1;
        let period_ticks = board::FAN_RPM_PERIOD_MS * 1000 / handkit_fw_core::TICK_US;
        if self.ticks < period_ticks {
            return None;
        }
        self.ticks = 0;
        let mut r = [0u16; 2];
        for (k, v) in r.iter_mut().enumerate() {
            let edges = TACH[k].swap(0, Ordering::Relaxed);
            // edges / pulses per turn over the window, per minute.
            let rpm = edges * 60_000 / (board::FAN_PULSES_PER_REV * board::FAN_RPM_PERIOD_MS);
            *v = rpm.min(u16::MAX as u32) as u16;
        }
        Some(r)
    }
}

/// The carrier board's three servo buses.
struct Buses {
    fingers: HalfDuplex<UartWire>,
    thumb: HalfDuplex<UartWire>,
    wrist: HalfDuplex<PioWire>,
}

#[embassy_executor::task]
async fn control_task(buses: Buses, mut sensors: Sensors, mut led: Output<'static>, mut fans: Fans) {
    let Buses { mut fingers, mut thumb, mut wrist } = buses;
    sensors.calibrate_current();
    let mut fw = Firmware::new(Config::default());
    fw.init(&mut [&mut fingers, &mut thumb, &mut wrist]);
    let mut ticker = Ticker::every(Duration::from_micros(handkit_fw_core::TICK_US as u64));
    let mut out = [0u8; 512];
    let mut n_tick: u32 = 0;
    loop {
        ticker.next().await;
        while let Ok(c) = HOST_RX.try_receive() {
            fw.on_host_bytes(&c.data[..c.len as usize], c.t_us);
        }
        if let Some(rpm) = fans.rpm() {
            fw.set_fan_rpm(rpm);
        }
        let (fsr_raw, estop, supply_mv, current_ma) = sensors.read();
        let inp = Inputs { now_us: Instant::now().as_micros(), fsr_raw, estop, supply_mv, current_ma };
        fw.tick(&mut [&mut fingers, &mut thumb, &mut wrist], &inp);
        fans.set_duty(fw.fan_duty_pct());
        // Only take what the USB pipe can hold, so frames are never cut.
        let room = HOST_TX.free_capacity().min(out.len());
        let n = fw.host_tx(&mut out[..room]);
        if n > 0 {
            let _ = HOST_TX.try_write(&out[..n]);
        }
        // LED: solid when armed, slow blink relaxed, fast blink e-stop.
        n_tick = n_tick.wrapping_add(1);
        let on = match fw.mode() {
            GraspMode::Estop => (n_tick / 50) % 2 == 0,
            GraspMode::Relaxed => (n_tick / 250) % 2 == 0,
            _ => true,
        };
        led.set_level(if on { Level::High } else { Level::Low });
    }
}

#[embassy_executor::task]
async fn usb_task(usb_periph: embassy_rp::Peri<'static, USB>) {
    let driver = usb::Driver::new(usb_periph, Irqs);
    let mut config = UsbConfig::new(board::USB_VID, board::USB_PID);
    config.manufacturer = Some(board::USB_MANUFACTURER);
    config.product = Some(board::USB_PRODUCT);
    config.serial_number = Some("HK-0001");
    config.max_power = 100;
    config.max_packet_size_0 = 64;

    static CONFIG_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static BOS_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static MSOS_DESC: StaticCell<[u8; 64]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static CDC_STATE: StaticCell<State> = StaticCell::new();
    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESC.init([0; 256]),
        BOS_DESC.init([0; 256]),
        MSOS_DESC.init([0; 64]),
        CONTROL_BUF.init([0; 64]),
    );
    let class = CdcAcmClass::new(&mut builder, CDC_STATE.init(State::new()), 64);
    let mut device = builder.build();
    let (mut sender, mut receiver) = class.split();

    let rx_fut = async {
        loop {
            receiver.wait_connection().await;
            let mut buf = [0u8; 64];
            while let Ok(n) = receiver.read_packet(&mut buf).await {
                let t_us = Instant::now().as_micros();
                let _ = HOST_RX.try_send(RxChunk { t_us, len: n as u8, data: buf });
            }
        }
    };
    let tx_fut = async {
        let mut buf = [0u8; 64];
        loop {
            sender.wait_connection().await;
            loop {
                let n = HOST_TX.read(&mut buf).await;
                if sender.write_packet(&buf[..n]).await.is_err() {
                    break;
                }
                if n == 64 {
                    // A full packet ends a transfer only after a short one.
                    let _ = sender.write_packet(&[]).await;
                }
            }
        }
    };
    join3(device.run(), rx_fut, tx_fut).await;
}

/// Counts falling edges of one fan tach line (open collector, Pico pull-up). Runs on core 0,
/// which owns the GPIO interrupt (IO_IRQ_BANK0 is enabled on core 0 by embassy-rp's init).
#[embassy_executor::task(pool_size = 2)]
async fn tach_task(mut pin: Input<'static>, k: usize) {
    loop {
        pin.wait_for_falling_edge().await;
        TACH[k].fetch_add(1, Ordering::Relaxed);
    }
}

#[entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());

    // Servo buses (board.rs): fingers UART0 GP0/GP1 dir GP2, thumb UART1 GP8/GP9 dir GP7,
    // wrist PIO0 UART GP10/GP11 dir GP12. Direction low (receive) until a transaction.
    let idle = if board::DIR_TX_HIGH { Level::Low } else { Level::High };
    let mut ucfg = uart::Config::default();
    ucfg.baudrate = board::BUS_BAUD;
    let u0 = Uart::new_blocking(p.UART0, p.PIN_0, p.PIN_1, ucfg.clone());
    let u1 = Uart::new_blocking(p.UART1, p.PIN_8, p.PIN_9, ucfg);
    let Pio { mut common, sm0, sm1, .. } = Pio::new(p.PIO0, Irqs);
    let tx_prog = PioUartTxProgram::new(&mut common);
    let rx_prog = PioUartRxProgram::new(&mut common);
    let ptx = PioUartTx::new(board::BUS_BAUD, &mut common, sm0, p.PIN_10, &tx_prog);
    let prx = PioUartRx::new(board::BUS_BAUD, &mut common, sm1, p.PIN_11, &rx_prog);
    let buses = Buses {
        fingers: HalfDuplex::new(UartWire { _uart: u0, r: pac::UART0, dir: Output::new(p.PIN_2, idle) }),
        thumb: HalfDuplex::new(UartWire { _uart: u1, r: pac::UART1, dir: Output::new(p.PIN_7, idle) }),
        wrist: HalfDuplex::new(PioWire { _tx: ptx, _rx: prx, dir: Output::new(p.PIN_12, idle), armed: false }),
    };
    // The PIO programs and Common stay loaded for the life of the firmware.
    core::mem::forget(common);
    core::mem::forget(tx_prog);
    core::mem::forget(rx_prog);

    // Sensors: mux select GP3..GP5, ADC0 GP26 (FSR), ADC1 GP27 (supply), e-stop GP6.
    let adc = Adc::new_blocking(p.ADC, adc::Config::default());
    let sensors = Sensors {
        adc,
        fsr: adc::Channel::new_pin(p.PIN_26, Pull::None),
        supply: adc::Channel::new_pin(p.PIN_27, Pull::None),
        current: adc::Channel::new_pin(p.PIN_28, Pull::None),
        current_offset: 0,
        isense_mv_per_a: Config::default().isense_mv_per_a,
        mux: [Output::new(p.PIN_3, Level::Low), Output::new(p.PIN_4, Level::Low), Output::new(p.PIN_5, Level::Low)],
        estop: Input::new(p.PIN_6, Pull::Up),
    };
    let led = Output::new(p.PIN_25, Level::Low);

    // Fans (R3 board): PWM on GP13 at 25 kHz (top from the system clock, 150 MHz -> 5,999),
    // 100 % until fw-core has a temperature; tach on GP14 and GP16 with the pull-ups on.
    let mut fan_cfg = pwm::Config::default();
    fan_cfg.top = (embassy_rp::clocks::clk_sys_freq() / board::FAN_PWM_HZ - 1).min(u16::MAX as u32 - 1) as u16;
    fan_cfg.compare_b = fan_cfg.top + 1;
    let fans = Fans::new(Pwm::new_output_b(p.PWM_SLICE6, p.PIN_13, fan_cfg.clone()), fan_cfg);
    let tach1 = Input::new(p.PIN_14, Pull::Up);
    let tach2 = Input::new(p.PIN_16, Pull::Up);

    spawn_core1(p.CORE1, unsafe { &mut *addr_of_mut!(CORE1_STACK) }, move || {
        let executor1 = EXECUTOR1.init(Executor::new());
        executor1.run(|spawner: Spawner| spawner.spawn(control_task(buses, sensors, led, fans).unwrap()))
    });

    let executor0 = EXECUTOR0.init(Executor::new());
    executor0.run(|spawner: Spawner| {
        spawner.spawn(usb_task(p.USB).unwrap());
        spawner.spawn(tach_task(tach1, 0).unwrap());
        spawner.spawn(tach_task(tach2, 1).unwrap());
    })
}
