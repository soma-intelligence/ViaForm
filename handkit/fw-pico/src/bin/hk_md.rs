//! HK-MD muscle driver firmware (RP2354A on HK-MD-L, SPEC R5). All control logic is
//! `handkit_fw_core::r5::driver::Driver`; the bus timing is `handkit_fw_core::r5::slot`. This
//! file only moves bytes and counts.
//!
//! Three levels (`r5::slot` has the timing argument and the cycle costs):
//!
//! - P0, TIMER1 ALARM0 / ALARM1 (TIMER1 ticks at 12 MHz): reply start (DE high, the 22-byte
//!   STATUS into the 32-byte TX FIFO, no waiting) and DE release 0.5 us after the last stop bit.
//! - P1, UART0 (RS-485, GPIO0/1, DE GPIO12, 6 Mbit/s): the FIFO level interrupt (16 bytes)
//!   reads 15 through `bus::Rx`, so one byte always stays and the RX timeout fires 32 bit times
//!   after the last byte of every frame. The timeout handler reads TIMER1 first, drains the
//!   FIFO, and when a SETPOINTS frame has just ended it hands the unit record to the thread,
//!   encodes the STATUS reply and sets ALARM0 to frame end + `bus::slot_start_us(ADDR)`.
//! - Thread: the control tick, started by the latched wrap flag of PWM slice 5, which runs in
//!   step with the motor slices and wraps at their top (period centre, low sides on): read
//!   IA, IB, VSENSE, TEMP (ADC0..3, GPIO26..29), clock the MT6701 frame (bit-banged SSI: GPIO6
//!   DO, GPIO5 CLK, GPIO4 CSn, 24 bits), read RUN (GPIO10), `Driver::tick`, write the three
//!   compares. The setpoint and status mailboxes are swapped under BASEPRI = P1, which never
//!   masks P0.
//!
//! The vector table and the P0 / P1 handlers run from SRAM, so a flash cache miss never
//! delays an interrupt entry.
//!
//! PWM: slices 2, 3, 4 (GPIO20/21, 22/23, 24/25), phase-correct, 20 kHz (top 3749 at 150 MHz),
//! channel A = high side (INHx), channel B = low side (INLx) inverted with 30 cycles (200 ns)
//! of extra dead time on top of the DRV8300's own. The four slices start in one write to EN.
//!
//! Unit address: `ADDR` below, set per build (`HK_MD_ADDR=n`), one image per unit.
#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::sync::atomic::{Ordering, compiler_fence};

use cortex_m::register::basepri;
use cortex_m_rt::entry;
use embassy_rp::adc::{self, Adc};
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::interrupt::{InterruptExt, Priority};
use embassy_rp::pac::interrupt;
use embassy_rp::pac;
use embassy_rp::pwm::{self, Pwm};
use embassy_rp::uart::{self, Uart};
use handkit_fw_core::r5::bus::{self, STATUS_LEN, UnitCmd};
use handkit_fw_core::r5::driver::{Driver, Samples, Status};
use handkit_fw_core::r5::params;
use handkit_fw_core::r5::slot::{self, SlotTimer};
use panic_halt as _;

const fn parse_addr(s: Option<&str>) -> u8 {
    match s {
        None => 1,
        Some(s) => {
            let b = s.as_bytes();
            let mut v = 0u8;
            let mut i = 0;
            while i < b.len() {
                v = v * 10 + (b[i] - b'0');
                i += 1;
            }
            v
        }
    }
}
/// Bus address 1..=12 (UNIT_NAMES order; 12 is TAB, the thumb's second axis), set at build
/// time: `HK_MD_ADDR=3 cargo build ...`.
const ADDR: u8 = parse_addr(option_env!("HK_MD_ADDR"));
const _: () = assert!(ADDR >= 1 && ADDR as usize <= handkit_fw_core::r5::N_UNITS, "HK_MD_ADDR must be 1..=N_UNITS");
const TOP: u16 = 3749;
const DEAD: u16 = 30;
/// Motor slices and the timing slice (no pins: GPIO10/11 stay SIO).
const MOTOR: [usize; 3] = [2, 3, 4];
const TIMING: usize = 5;
/// DE on GPIO12, driven through SIO set / clear (one store each, safe from any level).
const DE_MASK: u32 = 1 << 12;

/// Data shared between levels. Each field documents its owner and the rule that makes the
/// unsynchronised access sound.
struct Shared<T>(UnsafeCell<T>);
unsafe impl<T> Sync for Shared<T> {}
impl<T> Shared<T> {
    const fn new(v: T) -> Self {
        Self(UnsafeCell::new(v))
    }
    #[allow(clippy::mut_from_ref)]
    unsafe fn get(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }
}

/// P1 only.
struct RxState {
    rx: bus::Rx,
    slot: SlotTimer,
}
static RX: Shared<RxState> = Shared::new(RxState { rx: bus::Rx::new(), slot: SlotTimer::new(ADDR) });

/// Thread <-> P1, under BASEPRI = P1 on the thread side (P1 cannot preempt it there).
struct Mailbox {
    cmd: Option<UnitCmd>,
    status: Status,
}
static MAIL: Shared<Mailbox> = Shared::new(Mailbox { cmd: None, status: unsafe { core::mem::zeroed() } });

/// P1 writes it before it sets ALARM0, P0 reads it when ALARM0 fires (never at once: the
/// alarm is at least `slot::MIN_LEAD_TICKS` after the write).
struct Tx {
    frame: [u8; STATUS_LEN],
    at: u32,
}
static TX: Shared<Tx> = Shared::new(Tx { frame: [0; STATUS_LEN], at: 0 });

/// Runs `f` with P1 masked (BASEPRI), P0 still live.
#[inline(always)]
fn masked<R>(f: impl FnOnce() -> R) -> R {
    let old = basepri::read();
    unsafe { basepri::write(Priority::P1 as u8) };
    compiler_fence(Ordering::SeqCst);
    let r = f();
    compiler_fence(Ordering::SeqCst);
    unsafe { basepri::write(old) };
    r
}

#[inline(always)]
fn now() -> u32 {
    pac::TIMER1.timerawl().read()
}

// P1: UART0 level and RX timeout.
#[unsafe(link_section = ".data.ram_func")]
#[interrupt]
fn UART0_IRQ() {
    let t = now();
    let u = pac::UART0;
    let s = unsafe { RX.get() };
    let mis = u.uartmis().read();
    if mis.rtmis() {
        // Frame end: the FIFO holds its last bytes.
        let mut done = false;
        while !u.uartfr().read().rxfe() {
            if s.rx.push(u.uartdr().read().data()) == Some(bus::T_SETPOINTS) {
                done = true;
            }
        }
        u.uarticr().write(|w| {
            w.set_rtic(true);
            w.set_rxic(true);
        });
        if done && let Some((seq, cmd)) = bus::decode_unit(s.rx.frame(), ADDR) {
            // The thread never runs during this handler, so no mask is needed here.
            let mail = unsafe { MAIL.get() };
            mail.cmd = Some(cmd);
            let st = mail.status;
            let tx = unsafe { TX.get() };
            bus::encode_status(ADDR, seq, &st, &mut tx.frame);
            let at = s.slot.reply_at(t);
            tx.at = at;
            compiler_fence(Ordering::SeqCst);
            if s.slot.arm(at, now()) {
                pac::TIMER1.alarm(0).write_value(at);
            }
        }
    } else if mis.rxmis() {
        // Level: read one less than the trigger so the timeout still fires after the frame.
        for _ in 0..slot::RX_LEVEL_READ {
            if u.uartfr().read().rxfe() {
                break;
            }
            s.rx.push(u.uartdr().read().data());
        }
    }
}

// P0: reply start.
#[unsafe(link_section = ".data.ram_func")]
#[interrupt]
fn TIMER1_IRQ_0() {
    pac::TIMER1.intr().write(|w| w.set_alarm(0, true));
    pac::SIO.gpio_out(0).value_set().write_value(DE_MASK);
    let u = pac::UART0;
    let tx = unsafe { TX.get() };
    for &b in tx.frame.iter() {
        u.uartdr().write(|w| w.set_data(b));
    }
    pac::TIMER1.alarm(1).write_value(tx.at.wrapping_add(slot::DE_HOLD_TICKS));
}

// P0: DE release.
#[unsafe(link_section = ".data.ram_func")]
#[interrupt]
fn TIMER1_IRQ_1() {
    pac::TIMER1.intr().write(|w| w.set_alarm(1, true));
    pac::SIO.gpio_out(0).value_clr().write_value(DE_MASK);
}

fn pwm_cfg(duty: f32) -> pwm::Config {
    let mut c = pwm::Config::default();
    c.phase_correct = true;
    c.top = TOP;
    c.enable = false;
    let a = (duty * TOP as f32) as u16;
    c.compare_a = a;
    // Low side on while the counter is above compare_b (inverted output).
    c.compare_b = (a + DEAD).min(TOP + 1);
    c.invert_b = true;
    c
}

fn off_cfg() -> pwm::Config {
    // Both gate inputs low: high side compare 0, low side not inverted with compare 0.
    let mut c = pwm_cfg(0.0);
    c.compare_a = 0;
    c.compare_b = 0;
    c.invert_b = false;
    c
}

/// One phase: compares and the low-side inversion, written straight to the slice (the
/// compares latch at the next wrap).
#[inline(always)]
fn set_phase(slice: usize, duty: Option<f32>) {
    let ch = pac::PWM.ch(slice);
    match duty {
        Some(d) => {
            let a = (d * TOP as f32) as u16;
            ch.cc().write(|w| {
                w.set_a(a);
                w.set_b((a + DEAD).min(TOP + 1));
            });
            ch.csr().modify(|w| w.set_b_inv(true));
        }
        None => {
            ch.cc().write(|w| {
                w.set_a(0);
                w.set_b(0);
            });
            ch.csr().modify(|w| w.set_b_inv(false));
        }
    }
}

/// MT6701 SSI read, MSB first, data valid on the falling edge. The encoder sits on HK-ENC at
/// the end of at most 0.3 m of 1.27 mm ribbon (driver in the elbow cap): clock about 1.5 MHz
/// (100 cycles per bit at 150 MHz, 16 us per frame). P0 / P1 may stretch a clock phase by a
/// few us; the MT6701 holds its frame while CSn is low. The driver rejects a frame that fails
/// the CRC-6, jumps or repeats at speed, with the bridge off for that period.
fn read_encoder(cs: &mut Output<'static>, clk: &mut Output<'static>, d: &Input<'static>) -> [u8; 3] {
    let mut w: u32 = 0;
    cs.set_low();
    cortex_m::asm::delay(100);
    for _ in 0..24 {
        clk.set_high();
        cortex_m::asm::delay(50);
        clk.set_low();
        cortex_m::asm::delay(50);
        w = (w << 1) | d.is_high() as u32;
    }
    cs.set_high();
    [(w >> 16) as u8, (w >> 8) as u8, w as u8]
}

/// Copies the vector table to SRAM and points VTOR at it.
fn vectors_to_ram() {
    const N: usize = 16 + 52;
    #[repr(C, align(512))]
    struct Vt([u32; N]);
    static VT: Shared<Vt> = Shared::new(Vt([0; N]));
    unsafe {
        let scb = &*cortex_m::peripheral::SCB::PTR;
        let src = scb.vtor.read() as *const u32;
        let vt = VT.get();
        for i in 0..N {
            vt.0[i] = core::ptr::read_volatile(src.add(i));
        }
        cortex_m::asm::dsb();
        scb.vtor.write(vt as *mut Vt as u32);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
    }
}

#[entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());
    vectors_to_ram();
    let _pa = Pwm::new_output_ab(p.PWM_SLICE2, p.PIN_20, p.PIN_21, off_cfg());
    let _pb = Pwm::new_output_ab(p.PWM_SLICE3, p.PIN_22, p.PIN_23, off_cfg());
    let _pc = Pwm::new_output_ab(p.PWM_SLICE4, p.PIN_24, p.PIN_25, off_cfg());
    // Timing slice: plain up-counter over the same 7500-cycle period, started TOP + 2 counts
    // before its wrap so it wraps when the motor slices turn at their top.
    let mut tc = pwm::Config::default();
    tc.top = 2 * TOP + 1;
    tc.enable = false;
    let _pt = Pwm::new_free(p.PWM_SLICE5, tc);
    for s in MOTOR {
        pac::PWM.ch(s).ctr().write(|w| w.set_ctr(0));
    }
    pac::PWM.ch(TIMING).ctr().write(|w| w.set_ctr(2 * TOP + 1 - TOP + 1));
    pac::PWM.intr().write(|w| w.set_ch5(true));

    let mut adc = Adc::new_blocking(p.ADC, adc::Config::default());
    let mut ch_a = adc::Channel::new_pin(p.PIN_26, Pull::None);
    let mut ch_b = adc::Channel::new_pin(p.PIN_27, Pull::None);
    let mut ch_v = adc::Channel::new_pin(p.PIN_28, Pull::None);
    let mut ch_t = adc::Channel::new_pin(p.PIN_29, Pull::None);
    let enc_do = Input::new(p.PIN_6, Pull::None);
    let mut enc_cs = Output::new(p.PIN_4, Level::High);
    let mut enc_clk = Output::new(p.PIN_5, Level::Low);
    let run = Input::new(p.PIN_10, Pull::Down);
    let de = Output::new(p.PIN_12, Level::Low);
    core::mem::forget(de); // DE is driven from P0 through SIO set / clear.
    let mut ucfg = uart::Config::default();
    ucfg.baudrate = bus::BAUD;
    let uart0 = Uart::new_blocking(p.UART0, p.PIN_0, p.PIN_1, ucfg);
    core::mem::forget(uart0);

    // TIMER1 at clk_ref (12 MHz crystal): one tick = 83 ns.
    let cycles = (embassy_rp::clocks::clk_ref_freq() / slot::TICK_HZ).max(1) as u16;
    pac::TICKS.timer1_cycles().write(|w| w.set_timer1_cycles(cycles));
    pac::TICKS.timer1_ctrl().write(|w| w.set_enable(true));
    pac::TIMER1.inte().write(|w| {
        w.set_alarm(0, true);
        w.set_alarm(1, true);
    });
    // UART0: level at half full (16 bytes), RX timeout.
    let u = pac::UART0;
    u.uartifls().modify(|w| w.set_rxiflsel(0b010));
    u.uarticr().write(|w| {
        w.set_rtic(true);
        w.set_rxic(true);
    });
    u.uartimsc().write(|w| {
        w.set_rxim(true);
        w.set_rtim(true);
    });

    let mut drv = Driver::new(params(ADDR as usize - 1));
    // Duties computed in this period load at the next period start: 1.5 periods of advance.
    drv.cl.advance = 1.5;
    masked(|| unsafe { MAIL.get() }.status = drv.status());

    interrupt::TIMER1_IRQ_0.set_priority(Priority::P0);
    interrupt::TIMER1_IRQ_1.set_priority(Priority::P0);
    interrupt::UART0_IRQ.set_priority(Priority::P1);
    // The embassy time driver (TIMER0) is unused here; keep it below the bus.
    interrupt::TIMER0_IRQ_0.set_priority(Priority::P2);
    unsafe {
        interrupt::TIMER1_IRQ_0.enable();
        interrupt::TIMER1_IRQ_1.enable();
        interrupt::UART0_IRQ.enable();
    }

    // Start the four slices in one write so they count in step.
    pac::PWM.en().modify(|w| {
        w.set_ch2(true);
        w.set_ch3(true);
        w.set_ch4(true);
        w.set_ch5(true);
    });

    let mut overruns: u32 = 0;
    loop {
        // Wait for the latched wrap of the timing slice (never missed, whatever P0 / P1 do).
        while !pac::PWM.intr().read().ch5() {}
        pac::PWM.intr().write(|w| w.set_ch5(true));
        let s = Samples {
            ia_raw: adc.blocking_read(&mut ch_a).unwrap_or(2048),
            ib_raw: adc.blocking_read(&mut ch_b).unwrap_or(2048),
            vbus_raw: adc.blocking_read(&mut ch_v).unwrap_or(0),
            temp_raw: adc.blocking_read(&mut ch_t).unwrap_or(0),
            enc: read_encoder(&mut enc_cs, &mut enc_clk, &enc_do),
            run: run.is_high(),
        };
        if let Some(cmd) = masked(|| unsafe { MAIL.get() }.cmd.take()) {
            drv.on_setpoint(cmd.sp, cmd.clear);
            drv.lim.supply_share = cmd.share;
        }
        let o = drv.tick(&s);
        for (i, sl) in MOTOR.iter().enumerate() {
            set_phase(*sl, o.enable.then_some(o.duty[i]));
        }
        let st = drv.status();
        masked(|| unsafe { MAIL.get() }.status = st);
        // The next wrap already came: this tick ran past its period.
        if pac::PWM.intr().read().ch5() {
            overruns = overruns.wrapping_add(1);
        }
        let _ = overruns;
    }
}
