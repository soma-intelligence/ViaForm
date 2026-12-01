//! HK-HUB firmware (Raspberry Pi Pico 2 in the elbow cap, SPEC R5). Logic:
//! `handkit_fw_core::r5::hub::Hub`; this file moves bytes.
//!
//! - USB CDC ACM to the host, protocol v5 (`r5::link`).
//! - RS-485 master on UART0 (GP0 TX, GP1 RX, GP2 DE), 6 Mbit/s: every 1 ms one SETPOINTS
//!   broadcast, then the eleven STATUS replies in their slots.
//! - E-stop loop sense GP6 (NC button chain to GND, pull-up: high = pressed or cut), RUN line
//!   driver GP3 (high = drivers may switch), 12 V switch enable GP7 (high-side switch on the
//!   hub's 12 V input), LED GP25.
//! The STATE frame goes to the host every cycle (1 kHz).
#![no_std]
#![no_main]

use cortex_m_rt::entry;
use embassy_executor::Spawner;
use embassy_futures::join::join3;
use embassy_rp::executor::Executor;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::USB;
use embassy_rp::uart::{self, Uart};
use embassy_rp::{bind_interrupts, pac, usb};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::pipe::Pipe;
use embassy_time::{Duration, Instant, Ticker};
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::{Builder, Config as UsbConfig};
use handkit_fw_core::r5::bus::{self, SETPOINTS_LEN};
use handkit_fw_core::r5::driver::Status;
use handkit_fw_core::r5::hub::Hub;
use handkit_fw_core::r5::link::{self, Deframer, STATE_LEN};
use handkit_fw_core::r5::{FW_VERSION, N_UNITS};
use panic_halt as _;
use static_cell::StaticCell;

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => usb::InterruptHandler<USB>;
});

static HOST_RX: Pipe<CriticalSectionRawMutex, 1024> = Pipe::new();
static HOST_TX: Pipe<CriticalSectionRawMutex, 4096> = Pipe::new();
static EXECUTOR: StaticCell<Executor> = StaticCell::new();

#[embassy_executor::task]
async fn usb_task(usb_periph: embassy_rp::Peri<'static, USB>) {
    let driver = usb::Driver::new(usb_periph, Irqs);
    let mut config = UsbConfig::new(0x1209, 0x0005);
    config.manufacturer = Some("ViaForm");
    config.product = Some("HandKit R5 hub");
    config.serial_number = Some("HK5-0001");
    config.max_power = 100;
    config.max_packet_size_0 = 64;
    static CONFIG_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static BOS_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static MSOS_DESC: StaticCell<[u8; 64]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static CDC_STATE: StaticCell<State> = StaticCell::new();
    let mut builder = Builder::new(driver, config, CONFIG_DESC.init([0; 256]), BOS_DESC.init([0; 256]), MSOS_DESC.init([0; 64]), CONTROL_BUF.init([0; 64]));
    let class = CdcAcmClass::new(&mut builder, CDC_STATE.init(State::new()), 64);
    let mut device = builder.build();
    let (mut sender, mut receiver) = class.split();
    let rx_fut = async {
        loop {
            receiver.wait_connection().await;
            let mut buf = [0u8; 64];
            while let Ok(n) = receiver.read_packet(&mut buf).await {
                let _ = HOST_RX.try_write(&buf[..n]);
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
                    let _ = sender.write_packet(&[]).await;
                }
            }
        }
    };
    join3(device.run(), rx_fut, tx_fut).await;
}

struct Io {
    de: Output<'static>,
    run: Output<'static>,
    vm: Output<'static>,
    estop: Input<'static>,
    led: Output<'static>,
}

#[embassy_executor::task]
async fn hub_task(mut io: Io) {
    let u = pac::UART0;
    let mut hub = Hub::new();
    let mut deframer = Deframer::new();
    let mut status = [Status::default(); N_UNITS];
    let mut seq: u8 = 0;
    let mut tx_seq: u16 = 0;
    let mut ticker = Ticker::every(Duration::from_micros(1000));
    loop {
        ticker.next().await;
        // Host bytes.
        let mut buf = [0u8; 128];
        while let Ok(n) = HOST_RX.try_read(&mut buf) {
            for &b in &buf[..n] {
                deframer.push(b, &mut |t, _s, p| {
                    if t == link::ty::HELLO {
                        let mut pl = [0u8; 7];
                        pl[0..2].copy_from_slice(&FW_VERSION.to_le_bytes());
                        pl[2] = N_UNITS as u8;
                        pl[3..7].copy_from_slice(&bus::BAUD.to_le_bytes());
                        let mut f = [0u8; 32];
                        let n = link::frame(link::ty::HELLO_REPLY, 0, &pl, &mut f);
                        let _ = HOST_TX.try_write(&f[..n]);
                    }
                    hub.on_host(t, p);
                });
            }
            if n == 0 {
                break;
            }
        }
        let out = hub.cycle(io.estop.is_low(), &status);
        io.run.set_level(if out.run { Level::High } else { Level::Low });
        io.vm.set_level(if out.vm_on { Level::High } else { Level::Low });
        io.led.set_level(if hub.armed { Level::High } else { Level::Low });
        // Broadcast.
        let mut f = [0u8; SETPOINTS_LEN];
        bus::encode_setpoints(seq, &out.cmds, &mut f);
        io.de.set_high();
        for b in f {
            while u.uartfr().read().txff() {}
            u.uartdr().write(|w| w.set_data(b));
        }
        while !u.uartfr().read().txfe() || u.uartfr().read().busy() {}
        io.de.set_low();
        // Replies, until the last slot has passed.
        let end = Instant::now() + Duration::from_micros(bus::reply_window_us() as u64);
        let mut rx = bus::Rx::new();
        while Instant::now() < end {
            while !u.uartfr().read().rxfe() {
                let b = u.uartdr().read().data();
                if rx.push(b) == Some(bus::T_STATUS)
                    && let Some(s) = bus::decode_status(rx.frame())
                    && s.seq == seq
                    && (1..=N_UNITS as u8).contains(&s.addr)
                {
                    status[s.addr as usize - 1] = s.st;
                }
            }
        }
        seq = seq.wrapping_add(1);
        // State to the host.
        let mut st = [0u8; STATE_LEN];
        link::encode_state(hub.t_ms, hub.catch.phase as u8, hub.flags(), hub.supply_a, &status, &mut st);
        let mut fr = [0u8; STATE_LEN + 16];
        let n = link::frame(link::ty::STATE, tx_seq, &st, &mut fr);
        tx_seq = tx_seq.wrapping_add(1);
        let _ = HOST_TX.try_write(&fr[..n]);
        if let Some((code, unit)) = hub.fault.take() {
            let n = link::frame(link::ty::FAULT, tx_seq, &[code, unit], &mut fr);
            let _ = HOST_TX.try_write(&fr[..n]);
        }
    }
}

#[entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());
    let mut ucfg = uart::Config::default();
    ucfg.baudrate = bus::BAUD;
    let uart0 = Uart::new_blocking(p.UART0, p.PIN_0, p.PIN_1, ucfg);
    core::mem::forget(uart0);
    let io = Io {
        de: Output::new(p.PIN_2, Level::Low),
        run: Output::new(p.PIN_3, Level::Low),
        vm: Output::new(p.PIN_7, Level::Low),
        estop: Input::new(p.PIN_6, Pull::Up),
        led: Output::new(p.PIN_25, Level::Low),
    };
    let executor = EXECUTOR.init(Executor::new());
    executor.run(|spawner: Spawner| {
        spawner.spawn(usb_task(p.USB).unwrap());
        spawner.spawn(hub_task(io).unwrap());
    })
}
