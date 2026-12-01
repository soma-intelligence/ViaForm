//! Hub <-> driver RS-485 link: 6 Mbit/s, 8N1, half duplex, one daisy-chained pair through all
//! twelve HK-MD drivers. Every 1 ms the hub broadcasts one SETPOINTS frame (all units); each
//! driver answers with a STATUS frame in its own slot, `FIRST_SLOT_US` + `SLOT_US` x
//! (address - 1) after the end of the broadcast (its last stop bit), so there are no
//! collisions and no arbitration. Driver-side timing (interrupts, alarms): [`super::slot`].
//!
//! Frames: `SYNC(0xA5 0x5A) TYPE(u8) ... CRC16` (CRC-16/CCITT-FALSE, as the host link, over
//! every byte after SYNC). Little-endian fields, fixed sizes:
//! - SETPOINTS (0x01): seq u8, then 12 x 14-byte unit records, CRC. 174 bytes, 290 us.
//! - STATUS (0x81): addr u8, seq u8, state u8, flags u8, fault u8, x u16, v i16, f i16, iq i16,
//!   t_winding u8, t_board u8, vbus u8, CRC. 22 bytes, 37 us, slot 45 us.
//!
//! Unit record: mode u8, cmd u8 (bit 0 clear fault), x u16 (um), v i16 (mm/s), k u16 (10 N/m),
//! b u16 (0.1 N s/m), f i16 (0.01 N), f_max u8 (N), supply share u8 (0.25 A of phase current,
//! 0 = none).
//! Cycle: 290 + 20 + 11 x 45 + 37 = 842 us, plus a 10 us turnaround: 852 us of the 1000 us
//! period.

use super::N_UNITS;
use super::math::clamp;
use super::muscle::{Mode, Setpoint};
use crate::host::{crc16, crc16_update};

pub const SYNC: [u8; 2] = [0xA5, 0x5A];
pub const T_SETPOINTS: u8 = 0x01;
pub const T_STATUS: u8 = 0x81;
pub const UNIT_LEN: usize = 14;
pub const SETPOINTS_LEN: usize = 2 + 1 + 1 + N_UNITS * UNIT_LEN + 2;
pub const STATUS_LEN: usize = 22;
pub const BAUD: u32 = 6_000_000;
pub const SLOT_US: u32 = 45;
/// Unit 1 starts this long after the last stop bit of the broadcast. It covers the UART
/// receive timeout (32 bit times, 5.3 us) that marks the frame end on every driver, plus the
/// interrupt that decodes the frame and encodes the reply (`slot::rx_done_max_ns`), with margin.
pub const FIRST_SLOT_US: u32 = 20;

/// Microseconds from the end of the broadcast to the start of unit `addr`'s reply (1..=12).
pub const fn slot_start_us(addr: u8) -> u32 {
    FIRST_SLOT_US + SLOT_US * (addr as u32 - 1)
}

/// How long the hub listens after the end of its broadcast: the last reply plus 10 us.
pub const fn reply_window_us() -> u32 {
    slot_start_us(N_UNITS as u8) + wire_us(STATUS_LEN) + 10
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UnitCmd {
    pub sp: Setpoint,
    pub clear: bool,
    /// Phase-current ceiling from the hub's supply budget, A (0 = none).
    pub share: f32,
}

fn q(v: f32, scale: f32, lo: f32, hi: f32) -> f32 {
    clamp(v * scale + if v >= 0.0 { 0.5 } else { -0.5 }, lo, hi)
}

pub fn encode_setpoints(seq: u8, cmds: &[UnitCmd; N_UNITS], out: &mut [u8; SETPOINTS_LEN]) {
    out[0] = SYNC[0];
    out[1] = SYNC[1];
    out[2] = T_SETPOINTS;
    out[3] = seq;
    for (i, c) in cmds.iter().enumerate() {
        let b = &mut out[4 + i * UNIT_LEN..4 + (i + 1) * UNIT_LEN];
        let s = c.sp;
        b[0] = s.mode as u8;
        b[1] = c.clear as u8;
        b[2..4].copy_from_slice(&(q(s.x, 1e6, 0.0, 65535.0) as u16).to_le_bytes());
        b[4..6].copy_from_slice(&(q(s.v, 1e3, -32768.0, 32767.0) as i16).to_le_bytes());
        b[6..8].copy_from_slice(&(q(s.k, 0.1, 0.0, 65535.0) as u16).to_le_bytes());
        b[8..10].copy_from_slice(&(q(s.b, 10.0, 0.0, 65535.0) as u16).to_le_bytes());
        b[10..12].copy_from_slice(&(q(s.f, 100.0, -32768.0, 32767.0) as i16).to_le_bytes());
        b[12] = q(s.f_max, 1.0, 0.0, 255.0) as u8;
        b[13] = q(c.share, 4.0, 0.0, 255.0) as u8;
    }
    let crc = crc16(&out[2..SETPOINTS_LEN - 2]);
    out[SETPOINTS_LEN - 2..].copy_from_slice(&crc.to_le_bytes());
}

/// Decodes the record for `addr` (1..=12) from a SETPOINTS frame; None on a bad frame.
pub fn decode_setpoint(frame: &[u8], addr: u8) -> Option<(u8, UnitCmd)> {
    if frame.len() != SETPOINTS_LEN || frame[0..2] != SYNC || frame[2] != T_SETPOINTS || addr == 0 || addr as usize > N_UNITS {
        return None;
    }
    let crc = u16::from_le_bytes([frame[SETPOINTS_LEN - 2], frame[SETPOINTS_LEN - 1]]);
    if crc16(&frame[2..SETPOINTS_LEN - 2]) != crc {
        return None;
    }
    decode_unit(frame, addr)
}

/// As `decode_setpoint` without the CRC pass: for a frame `Rx` has already checked (the
/// driver's receive interrupt must not spend 156 more byte steps on it).
pub fn decode_unit(frame: &[u8], addr: u8) -> Option<(u8, UnitCmd)> {
    if frame.len() != SETPOINTS_LEN || frame[2] != T_SETPOINTS || addr == 0 || addr as usize > N_UNITS {
        return None;
    }
    let i = addr as usize - 1;
    let b = &frame[4 + i * UNIT_LEN..4 + (i + 1) * UNIT_LEN];
    let u16_at = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
    let i16_at = |k: usize| i16::from_le_bytes([b[k], b[k + 1]]);
    let sp = Setpoint {
        mode: Mode::from_u8(b[0]),
        x: u16_at(2) as f32 * 1e-6,
        v: i16_at(4) as f32 * 1e-3,
        k: u16_at(6) as f32 * 10.0,
        b: u16_at(8) as f32 * 0.1,
        f: i16_at(10) as f32 * 0.01,
        f_max: b[12] as f32,
    };
    Some((frame[3], UnitCmd { sp, clear: b[1] & 1 != 0, share: b[13] as f32 * 0.25 }))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UnitStatus {
    pub addr: u8,
    pub seq: u8,
    pub st: super::driver::Status,
}

pub fn encode_status(addr: u8, seq: u8, s: &super::driver::Status, out: &mut [u8; STATUS_LEN]) {
    out[0] = SYNC[0];
    out[1] = SYNC[1];
    out[2] = T_STATUS;
    out[3] = addr;
    out[4] = seq;
    out[5] = s.state;
    out[6] = s.flags;
    out[7] = s.fault;
    out[8..10].copy_from_slice(&(q(s.x, 1e6, 0.0, 65535.0) as u16).to_le_bytes());
    out[10..12].copy_from_slice(&(q(s.v, 1e3, -32768.0, 32767.0) as i16).to_le_bytes());
    out[12..14].copy_from_slice(&(q(s.f, 100.0, -32768.0, 32767.0) as i16).to_le_bytes());
    out[14..16].copy_from_slice(&(q(s.iq, 100.0, -32768.0, 32767.0) as i16).to_le_bytes());
    out[16] = q(s.t_winding, 1.0, 0.0, 255.0) as u8;
    out[17] = q(s.t_board, 1.0, 0.0, 255.0) as u8;
    out[18] = q(s.vbus, 10.0, 0.0, 255.0) as u8;
    out[19] = 0;
    let crc = crc16(&out[2..STATUS_LEN - 2]);
    out[STATUS_LEN - 2..].copy_from_slice(&crc.to_le_bytes());
}

pub fn decode_status(b: &[u8]) -> Option<UnitStatus> {
    if b.len() != STATUS_LEN || b[0..2] != SYNC || b[2] != T_STATUS {
        return None;
    }
    if crc16(&b[2..STATUS_LEN - 2]) != u16::from_le_bytes([b[STATUS_LEN - 2], b[STATUS_LEN - 1]]) {
        return None;
    }
    let u16_at = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
    let i16_at = |k: usize| i16::from_le_bytes([b[k], b[k + 1]]);
    Some(UnitStatus {
        addr: b[3],
        seq: b[4],
        st: super::driver::Status {
            state: b[5],
            flags: b[6],
            fault: b[7],
            x: u16_at(8) as f32 * 1e-6,
            v: i16_at(10) as f32 * 1e-3,
            f: i16_at(12) as f32 * 0.01,
            iq: i16_at(14) as f32 * 0.01,
            t_winding: b[16] as f32,
            t_board: b[17] as f32,
            vbus: b[18] as f32 * 0.1,
        },
    })
}

/// Streaming receiver for both frame types. Every driver hears the whole bus (the hub's
/// SETPOINTS and the other eleven units' STATUS replies, which also start with SYNC), so the frame
/// length comes from the TYPE byte, and a frame whose CRC fails is rescanned from its second
/// byte (a false SYNC inside a payload never swallows the next real frame). The firmware also
/// calls `reset` after an idle gap on the line.
#[derive(Clone, Copy, Debug)]
pub struct Rx {
    buf: [u8; SETPOINTS_LEN],
    n: usize,
    want: usize,
    /// Running CRC over the bytes after SYNC, updated as they arrive (O(1) per byte, so the
    /// receive interrupt has a fixed cost per byte).
    crc: u16,
    /// Last complete frame with a good CRC (its length in `frame_len`).
    pub frame: [u8; SETPOINTS_LEN],
    pub frame_len: usize,
    /// Frames rejected by the CRC (counted, not returned).
    pub crc_errors: u32,
}

impl Default for Rx {
    fn default() -> Self {
        Self::new()
    }
}

impl Rx {
    /// Const so the firmware can hold one in a static.
    pub const fn new() -> Self {
        Self { buf: [0; SETPOINTS_LEN], n: 0, want: 0, crc: 0xFFFF, frame: [0; SETPOINTS_LEN], frame_len: 0, crc_errors: 0 }
    }

    pub fn reset(&mut self) {
        self.n = 0;
        self.want = 0;
    }

    /// The last complete frame (valid until the next `push` that returns a type).
    pub fn frame(&self) -> &[u8] {
        &self.frame[..self.frame_len]
    }

    /// Feeds one byte. Returns the frame type when a complete frame with a good CRC ends here.
    pub fn push(&mut self, b: u8) -> Option<u8> {
        let r = self.step(b);
        if r.is_none() && self.n == usize::MAX {
            // CRC failure: rescan the stored bytes after the first one.
            let mut tmp = [0u8; SETPOINTS_LEN];
            let len = self.want;
            tmp[..len].copy_from_slice(&self.buf[..len]);
            self.reset();
            let mut found = None;
            for &c in &tmp[1..len] {
                if let Some(t) = self.step(c) {
                    found = Some(t);
                }
                if self.n == usize::MAX {
                    // A second bad frame inside the first: drop the rest of it.
                    self.reset();
                }
            }
            return found;
        }
        r
    }

    fn step(&mut self, b: u8) -> Option<u8> {
        match self.n {
            0 => {
                if b == SYNC[0] {
                    self.buf[0] = b;
                    self.n = 1;
                }
                return None;
            }
            1 => {
                if b == SYNC[1] {
                    self.buf[1] = b;
                    self.n = 2;
                } else if b != SYNC[0] {
                    self.n = 0;
                }
                return None;
            }
            2 => {
                self.want = match b {
                    T_SETPOINTS => SETPOINTS_LEN,
                    T_STATUS => STATUS_LEN,
                    _ => {
                        self.n = if b == SYNC[0] { 1 } else { 0 };
                        return None;
                    }
                };
                self.buf[2] = b;
                self.crc = crc16_update(0xFFFF, b);
                self.n = 3;
                return None;
            }
            _ => {}
        }
        self.buf[self.n] = b;
        if self.n < self.want - 2 {
            self.crc = crc16_update(self.crc, b);
        }
        self.n += 1;
        if self.n < self.want {
            return None;
        }
        let len = self.want;
        let crc = u16::from_le_bytes([self.buf[len - 2], self.buf[len - 1]]);
        if self.crc != crc {
            self.crc_errors += 1;
            self.n = usize::MAX;
            return None;
        }
        self.frame[..len].copy_from_slice(&self.buf[..len]);
        self.frame_len = len;
        self.n = 0;
        Some(self.buf[2])
    }
}

/// Bytes on the wire to microseconds (8N1 = 10 bits per byte).
pub const fn wire_us(bytes: usize) -> u32 {
    (bytes as u64 * 10 * 1_000_000 / BAUD as u64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setpoints_roundtrip_every_unit() {
        let mut cmds = [UnitCmd::default(); N_UNITS];
        for (i, c) in cmds.iter_mut().enumerate() {
            c.sp = Setpoint { mode: Mode::Move, x: 0.001 * i as f32, v: -0.5, k: 4000.0, b: 40.0, f: 12.34, f_max: 60.0 };
            c.share = 7.5;
            c.clear = i == 3;
        }
        let mut f = [0u8; SETPOINTS_LEN];
        encode_setpoints(9, &cmds, &mut f);
        for a in 1..=N_UNITS as u8 {
            let (seq, c) = decode_setpoint(&f, a).unwrap();
            assert_eq!(seq, 9);
            let w = cmds[a as usize - 1];
            assert_eq!(c.sp.mode, Mode::Move);
            assert!((c.sp.x - w.sp.x).abs() < 1e-6 && (c.sp.f - 12.34).abs() < 0.006 && c.sp.v == -0.5);
            assert_eq!(c.clear, a == 4);
            assert_eq!(c.share, 7.5);
        }
        f[40] ^= 1;
        assert!(decode_setpoint(&f, 1).is_none());
    }

    /// One bus cycle as every driver hears it: the broadcast, then twelve replies whose
    /// payloads may contain the SYNC pair.
    fn cycle_bytes(seq: u8, rng: &mut u32, out: &mut Vec<u8>) {
        let mut r = || {
            *rng ^= *rng << 13;
            *rng ^= *rng >> 17;
            *rng ^= *rng << 5;
            *rng
        };
        let mut cmds = [UnitCmd::default(); N_UNITS];
        for c in cmds.iter_mut() {
            c.sp = Setpoint { mode: Mode::Move, x: (r() % 22_000) as f32 * 1e-6, f: 0.0, ..Default::default() };
        }
        let mut f = [0u8; SETPOINTS_LEN];
        encode_setpoints(seq, &cmds, &mut f);
        out.extend_from_slice(&f);
        for a in 1..=N_UNITS as u8 {
            let mut st = super::super::driver::Status { state: 3, ..Default::default() };
            // Values whose bytes are the SYNC pair: x = 0x5AA5 um, v = 0x5AA5 mm/s.
            st.x = (0x5AA5 as f32) * 1e-6;
            st.v = (r() % 3000) as f32 * 1e-3;
            st.f = if a % 2 == 0 { 0xA5 as f32 * 0.01 } else { 0.0 };
            let mut b = [0u8; STATUS_LEN];
            encode_status(a, seq, &st, &mut b);
            b[19] = 0xA5; // spare byte
            let crc = crc16(&b[2..STATUS_LEN - 2]);
            b[STATUS_LEN - 2..].copy_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&b);
        }
    }

    #[test]
    fn rx_decodes_every_setpoints_frame_among_the_replies() {
        // Review 2 finding 3: the old parser took 160 bytes after any SYNC and decoded at most
        // every other broadcast. Every cycle's SETPOINTS must decode, at every start offset.
        let mut rng = 0x1234_5678u32;
        let mut bytes = vec![];
        for seq in 0..200u8 {
            cycle_bytes(seq, &mut rng, &mut bytes);
        }
        let cycle = bytes.len() / 200;
        for start in [0usize, 1, 2, 3, 37, 160, 161, 170, 300, cycle - 1] {
            let mut rx = Rx::new();
            let (mut sp, mut st, mut seqs) = (0, 0, vec![]);
            for &b in &bytes[start..] {
                match rx.push(b) {
                    Some(T_SETPOINTS) => {
                        sp += 1;
                        let (seq, c) = decode_setpoint(rx.frame(), 5).unwrap();
                        assert_eq!(c.sp.mode, Mode::Move);
                        seqs.push(seq);
                    }
                    Some(T_STATUS) => {
                        st += 1;
                        assert!(decode_status(rx.frame()).is_some());
                    }
                    _ => {}
                }
            }
            let expect_sp = if start == 0 { 200 } else { 199 };
            assert_eq!(sp, expect_sp, "start {start}: {sp} SETPOINTS of {expect_sp}");
            assert!(seqs.windows(2).all(|w| w[1] == w[0].wrapping_add(1)), "start {start}: gap in {seqs:?}");
            assert!(st >= 199 * N_UNITS, "start {start}: {st} STATUS");
        }
        // A corrupted broadcast is lost alone: the next cycle decodes.
        let mut rx = Rx::new();
        let mut bad = bytes.clone();
        bad[cycle * 10 + 50] ^= 0x10;
        let n = bad.iter().filter(|&&b| rx.push(b) == Some(T_SETPOINTS)).count();
        assert_eq!(n, 199);
        assert_eq!(rx.crc_errors, 1);
    }

    #[test]
    fn status_roundtrip_and_cycle_fits_1ms() {
        let s = super::super::driver::Status { state: 3, flags: 5, fault: 0, x: 0.0123, v: 0.71, f: 63.2, iq: -12.5, t_winding: 64.0, t_board: 41.0, vbus: 12.1 };
        let mut b = [0u8; STATUS_LEN];
        encode_status(7, 200, &s, &mut b);
        let d = decode_status(&b).unwrap();
        assert_eq!((d.addr, d.seq, d.st.flags), (7, 200, 5));
        assert!((d.st.f - 63.2).abs() < 0.006 && (d.st.iq + 12.5).abs() < 0.006 && (d.st.vbus - 12.1).abs() < 0.06);
        assert!(wire_us(STATUS_LEN) + 8 <= SLOT_US);
        // Twelve units (2026-11-27): broadcast and replies take 852 us, which leaves the hub
        // 148 us of each 1 ms for the host bytes, `Hub::cycle` and the STATE frame.
        assert!(wire_us(SETPOINTS_LEN) + reply_window_us() <= 860, "{}", wire_us(SETPOINTS_LEN) + reply_window_us());
        assert_eq!(slot_start_us(1), FIRST_SLOT_US);
        let (_, c) = decode_setpoint(&{
            let mut f = [0u8; SETPOINTS_LEN];
            encode_setpoints(3, &[UnitCmd::default(); N_UNITS], &mut f);
            f
        }, 2).unwrap();
        assert_eq!(c, UnitCmd::default());
    }
}
