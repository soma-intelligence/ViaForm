//! Driver-side RS-485 slot timing (HK-MD, interrupt version). Replaces the polled loop whose
//! reply start could move by up to about 70 us (docs/handkit/pcb/rs485-jitter.md).
//!
//! The firmware (`fw-pico/src/bin/hk_md.rs`) splits the work over three levels:
//!
//! | Level | Source | Work |
//! |---|---|---|
//! | P0 (most urgent) | TIMER1 ALARM0, ALARM1 | reply start: DE high, 22 bytes into the 32-byte TX FIFO; DE release |
//! | P1 | UART0 | FIFO level (16 bytes: read 15, one always stays) and RX timeout: `bus::Rx`, decode, encode the reply, arm ALARM0 |
//! | thread | PWM slice 5 wrap flag (latched) | control tick: ADC, encoder, `Driver::tick`, PWM compares |
//!
//! The reply time comes from one event every driver sees at the same instant, the end of the
//! broadcast. The UART raises its RX timeout `RX_TIMEOUT_BITS` after the last stop bit
//! because the level handler always leaves one byte in the FIFO. The P1 handler reads TIMER1
//! (12 MHz) as its first instruction, so the frame end is known to one tick plus the entry
//! latency, and ALARM0 is set to `frame end + bus::slot_start_us(addr)`. Nothing the thread
//! does can delay P0, and P1 is only masked by the thread's short BASEPRI sections (the
//! setpoint and status mailboxes). The reply is written into the FIFO without waiting, so the
//! control tick never loses a period to a transmission.
//!
//! The cycle costs below are estimates from instruction counts on a Cortex-M33 at 150 MHz,
//! with the vector table and the handlers in SRAM. They are not measured: a logic analyser
//! on DE and the bus confirms them at bring-up. `tests/bus_timing.rs` runs all twelve
//! drivers on one bus with these costs and checks the bound.

use super::bus::{self, STATUS_LEN};

/// TIMER1 tick rate: the tick generator runs at clk_ref (12 MHz crystal), not 1 MHz.
pub const TICK_HZ: u32 = 12_000_000;
pub const TICKS_PER_US: u32 = TICK_HZ / 1_000_000;
/// CPU clock, Hz.
pub const CPU_HZ: u32 = 150_000_000;

/// PL011 receive timeout: FIFO not empty and no start bit for 32 bit periods.
pub const RX_TIMEOUT_BITS: u32 = 32;
/// The same in TIMER1 ticks (32 bits at 6 Mbit/s = 5.33 us = 64 ticks).
pub const RX_TIMEOUT_TICKS: u32 = RX_TIMEOUT_BITS * TICK_HZ / bus::BAUD;
/// RX FIFO level that raises the level interrupt (UARTIFLS RXIFLSEL = 0b010, half full).
pub const RX_FIFO_TRIGGER: usize = 16;
/// Bytes the level handler reads: one less than the trigger, so one byte always stays and
/// the RX timeout always fires after the last byte of a frame.
pub const RX_LEVEL_READ: usize = RX_FIFO_TRIGGER - 1;
/// STATUS reply on the wire, ticks (22 bytes, 220 bits, 36.7 us).
pub const TX_TICKS: u32 = (STATUS_LEN as u32 * 10) * TICK_HZ / bus::BAUD;
/// DE stays high this long after the reply start: the last stop bit plus 0.5 us.
pub const DE_HOLD_TICKS: u32 = TX_TICKS + TICKS_PER_US / 2;
/// ALARM0 must be at least this far ahead when it is armed, or the reply is dropped (a late
/// reply would run into the next unit's slot).
pub const MIN_LEAD_TICKS: u32 = TICKS_PER_US / 2;

/// Cycle costs at `CPU_HZ` (estimates, see the module note).
pub mod cost {
    /// Exception entry with the vector table and the handler in SRAM.
    pub const ENTRY: u32 = 12;
    /// Extra entry delay, upper bound: a multi-cycle instruction or a load in progress, SRAM
    /// bank contention with the ADC and USB-free bus fabric, late arrival.
    pub const ENTRY_JITTER: u32 = 26;
    /// `bus::Rx::push` per byte with the FIFO read (match, store, one table CRC step).
    pub const PUSH: u32 = 24;
    /// `bus::decode_unit` for this address and the setpoint mailbox write.
    pub const DECODE: u32 = 250;
    /// Status mailbox read and `bus::encode_status` (CRC over 18 bytes by table).
    pub const ENCODE: u32 = 450;
    /// ALARM0 handler: DE high, 22 FIFO writes, ALARM1 armed.
    pub const ALARM: u32 = 22 * 8 + 40;
    /// ALARM1 handler: DE low.
    pub const DE: u32 = 30;
    /// Longest BASEPRI section in the control thread (mailbox copies). P1 waits at most this.
    pub const MASKED: u32 = 90;
}

/// Worst time from the end of the broadcast to the end of the P1 handler that arms ALARM0,
/// us: RX timeout, its detection jitter (one bit), the masked section, entry, at most
/// `RX_FIFO_TRIGGER` bytes still in the FIFO, decode and encode.
pub const fn rx_done_max_ns() -> u32 {
    let cyc = cost::MASKED + cost::ENTRY + cost::ENTRY_JITTER + RX_FIFO_TRIGGER as u32 * cost::PUSH + cost::DECODE + cost::ENCODE;
    let bit_ns = 1_000_000_000 / bus::BAUD;
    (RX_TIMEOUT_BITS + 1) * bit_ns + cyc * 1000 / (CPU_HZ / 1_000_000)
}

/// `a` is at or after `b` on the wrapping 32-bit TIMER1 count.
#[inline(always)]
pub const fn at_or_after(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) >= 0
}

/// Reply scheduling for one driver: turns the timestamp of the RX timeout into the ALARM0
/// value, and refuses an alarm that is already too close.
#[derive(Clone, Copy, Debug)]
pub struct SlotTimer {
    pub addr: u8,
    /// Alarm armed for the next reply (start tick), if any.
    pub armed: Option<u32>,
    /// Replies sent and replies dropped because the alarm would have been late.
    pub sent: u32,
    pub late: u32,
}

impl SlotTimer {
    pub const fn new(addr: u8) -> Self {
        Self { addr, armed: None, sent: 0, late: 0 }
    }

    /// Ticks from the RX timeout to this unit's reply start.
    pub const fn offset_ticks(&self) -> u32 {
        bus::slot_start_us(self.addr) * TICKS_PER_US - RX_TIMEOUT_TICKS
    }

    /// Reply start tick for a broadcast whose RX timeout handler read `t_isr` on entry.
    pub const fn reply_at(&self, t_isr: u32) -> u32 {
        t_isr.wrapping_add(self.offset_ticks())
    }

    /// Arms the reply for `at` if it is still at least `MIN_LEAD_TICKS` after `now`. Returns
    /// false (and counts it) when it is not: that cycle has no reply from this unit.
    pub fn arm(&mut self, at: u32, now: u32) -> bool {
        if at_or_after(at, now.wrapping_add(MIN_LEAD_TICKS)) {
            self.armed = Some(at);
            true
        } else {
            self.armed = None;
            self.late += 1;
            false
        }
    }

    /// ALARM0 fired: returns the DE release tick (ALARM1) for the reply that starts now.
    pub fn fire(&mut self, at: u32) -> u32 {
        self.armed = None;
        self.sent += 1;
        at.wrapping_add(DE_HOLD_TICKS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_fit_the_schedule() {
        assert_eq!(RX_TIMEOUT_TICKS, 64);
        assert_eq!(TX_TICKS, 440);
        // The handler that arms the alarm ends well before unit 1 starts.
        let done = rx_done_max_ns();
        assert!(done + 3_000 < bus::FIRST_SLOT_US * 1000, "{done} ns");
        // DE drops before the next unit raises its own, with the slot gap to spare.
        assert!(DE_HOLD_TICKS + 4 * TICKS_PER_US < bus::SLOT_US * TICKS_PER_US);
        let s = SlotTimer::new(3);
        assert_eq!(s.offset_ticks(), (bus::FIRST_SLOT_US + 90) * 12 - 64);
    }

    #[test]
    fn late_alarm_is_dropped_and_wraparound_is_handled() {
        let mut s = SlotTimer::new(1);
        let t = u32::MAX - 10;
        let at = s.reply_at(t);
        assert!(at < 1000, "wrapped");
        assert!(s.arm(at, t.wrapping_add(50)));
        assert_eq!(s.fire(at), at.wrapping_add(DE_HOLD_TICKS));
        assert!(!s.arm(at, at.wrapping_sub(2)));
        assert_eq!((s.sent, s.late), (1, 1));
    }
}
