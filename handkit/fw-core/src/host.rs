//! Framed binary host link over USB CDC. Specification: `docs/handkit/firmware/protocol.md`.
//!
//! Frame, aligned with `docs/specs/robot-protocol.md` section 4 minus the HMAC:
//! `MAGIC(0x56 0x46) VER(u8) TYPE(u8) SEQ(u16) LEN(u16) PAYLOAD(LEN) CRC16(u16)`.
//! All multi-byte fields little-endian. CRC-16/CCITT-FALSE (poly 0x1021, init 0xFFFF, no
//! reflection, no final xor) over every byte from MAGIC to the end of PAYLOAD.

use crate::{GraspMode, N_FSR, N_JOINTS, N_SERVOS};

pub const MAGIC: [u8; 2] = [0x56, 0x46];
pub const VERSION: u8 = 1;
/// MAGIC + VER + TYPE + SEQ + LEN.
pub const HEADER_LEN: usize = 8;
pub const CRC_LEN: usize = 2;
/// Largest accepted payload; longer LEN fields are treated as noise.
pub const MAX_PAYLOAD: usize = 128;
pub const MAX_FRAME: usize = HEADER_LEN + MAX_PAYLOAD + CRC_LEN;

/// Frame type codes.
pub mod ty {
    pub const HELLO: u8 = 0x01;
    pub const ARM: u8 = 0x02;
    /// `GOALS` in robot-protocol.md; here: joint targets.
    pub const JOINTS: u8 = 0x03;
    pub const STATE: u8 = 0x10;
    /// Servo temperatures, fans, derating (R3), 10 Hz.
    pub const THERMAL: u8 = 0x11;
    pub const ESTOP: u8 = 0x20;
    pub const CLEAR: u8 = 0x21;
    pub const FAULT: u8 = 0x30;
    pub const PING: u8 = 0x40;
    pub const GRASP: u8 = 0x50;
    pub const CATCH: u8 = 0x51;
    pub const POSES: u8 = 0x52;
}

/// Payload sizes per type.
pub mod size {
    use super::*;
    pub const HELLO: usize = 3;
    pub const ARM: usize = 1;
    pub const JOINTS: usize = 8 + 2 * N_JOINTS;
    pub const GRASP: usize = 7;
    pub const CATCH: usize = 12;
    pub const POSES: usize = 4 * N_JOINTS;
    pub const PING: usize = 4;
    pub const STATE: usize = 4 + 1 + 2 + 2 * N_JOINTS + 2 * N_SERVOS + 2 * N_FSR;
    pub const THERMAL: usize = 4 + N_SERVOS + 2 * 2 + 1 + N_SERVOS + 4 + 2;
    pub const FAULT: usize = 2;
}

/// State flags (STATE.flags bits).
pub mod flag {
    pub const ARMED: u16 = 1 << 0;
    /// Watchdog fired, holding the last targets (0.5 s grace before Relaxed).
    pub const WATCHDOG_HOLD: u16 = 1 << 1;
    /// Watchdog relaxed the hand (torque off); needs `Arm{enable: true}`.
    pub const WATCHDOG_RELAXED: u16 = 1 << 2;
    pub const ESTOP_LATCHED: u16 = 1 << 3;
    /// The physical e-stop input is pressed now.
    pub const ESTOP_INPUT: u16 = 1 << 4;
    /// A servo |load| exceeded `Config::load_spike`.
    pub const LOAD_SPIKE: u16 = 1 << 5;
    /// At least one servo missed `Config::miss_limit` consecutive feedback reads.
    pub const NO_REPLY: u16 = 1 << 6;
    /// The last joint command was clamped by the soft limits.
    pub const CLAMPED: u16 = 1 << 7;
    /// A host clock offset estimate exists.
    pub const CLOCK_SYNCED: u16 = 1 << 8;
    /// A Catch closure is scheduled and has not fired yet.
    pub const CATCH_PENDING: u16 = 1 << 9;
    /// Supply voltage below `Config::supply_min_mv`.
    pub const SUPPLY_LOW: u16 = 1 << 10;
    /// Any FSR contact.
    pub const CONTACT: u16 = 1 << 11;
    /// The supply current limiter is scaling the torque limits down.
    pub const CURRENT_LIMIT: u16 = 1 << 12;
    /// The last catch closure fired on a sensed contact (FSR or load) before its planned time.
    pub const FIRED_BY_CONTACT: u16 = 1 << 13;
    /// A fan reads under its stall floor while driven (THERMAL frame has which one).
    pub const FAN_STALL: u16 = 1 << 14;
    /// Some servo runs under its full cap for heat or tendon load: thermal derating, the 2 s
    /// peak budget spent (clamped to the hold cap), or a servo cut at 70 C.
    pub const THERMAL: u16 = 1 << 15;
}

/// THERMAL.flags bits.
pub mod tflag {
    pub const FAN1_STALL: u16 = 1 << 0;
    pub const FAN2_STALL: u16 = 1 << 1;
    /// The board reported fan tach readings (fan_rpm is meaningful).
    pub const FAN_RPM_VALID: u16 = 1 << 2;
    /// At least one servo derated by temperature (derate below 255).
    pub const DERATING: u16 = 1 << 3;
    /// At least one servo cut at the temperature cutoff (torque off until re-armed cool).
    pub const THERMAL_OFF: u16 = 1 << 4;
    /// At least one flexor clamped to the hold cap (hold_mask not zero).
    pub const HOLD_LIMIT: u16 = 1 << 5;
}

/// FAULT codes.
pub mod fault {
    pub const OVERHEAT: u8 = 1;
    pub const OVERLOAD: u8 = 2;
    pub const VOLTAGE: u8 = 3;
    pub const NO_REPLY: u8 = 4;
    pub const WATCHDOG: u8 = 5;
    pub const ESTOP: u8 = 6;
    pub const BAD_FRAME: u8 = 7;
    /// Total supply current went above the continuous cap after the peak allowance ran out
    /// (or above the peak at once); the torque limits are being scaled down.
    pub const OVERCURRENT: u8 = 8;
    /// A fan stalled (tach under the floor at a high duty for 2 s); `servo` = fan 1 or 2.
    pub const FAN: u8 = 9;
    /// `servo` field value when the fault is not tied to one servo.
    pub const ANY_SERVO: u8 = 0;
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Msg {
    Hello { fw_version: u16, n_servos: u8 },
    Arm { enable: bool },
    Joints { host_us: u32, mask: u32, q_mrad: [i16; N_JOINTS] },
    Grasp { host_us: u32, mode: GraspMode, speed_q8: u8, strength_q8: u8 },
    /// `wrist_q8`: wrist torque limit during the soft window, fraction of its cap (255 = no
    /// change); `soft_10ms`: soft window length from the fire, 10 ms units (0 = none).
    Catch { host_us: u32, fire_at_host_us: u32, speed_q8: u8, strength_q8: u8, wrist_q8: u8, soft_10ms: u8 },
    Poses { preshape_mrad: [i16; N_JOINTS], close_mrad: [i16; N_JOINTS] },
    Estop,
    Clear,
    Ping { host_us: u32 },
    State { fw_us: u32, state: GraspMode, flags: u16, q_mrad: [i16; N_JOINTS], load: [i16; N_SERVOS], fsr: [u16; N_FSR] },
    /// `temp_c`: servo present temperature, C, 0 = not read; `fan_rpm`: last tach reading per
    /// fan; `fan_duty`: PWM duty, percent; `derate_q8`: thermal cap multiplier per servo times
    /// 255 (255 = full, 0 = cut); `hold_mask`: bit i = servo index i clamped to its hold cap;
    /// `flags`: [`tflag`] bits.
    Thermal { fw_us: u32, temp_c: [u8; N_SERVOS], fan_rpm: [u16; 2], fan_duty: u8, derate_q8: [u8; N_SERVOS], hold_mask: u32, flags: u16 },
    Fault { code: u8, servo: u8 },
}

impl Msg {
    pub fn type_code(&self) -> u8 {
        match self {
            Msg::Hello { .. } => ty::HELLO,
            Msg::Arm { .. } => ty::ARM,
            Msg::Joints { .. } => ty::JOINTS,
            Msg::Grasp { .. } => ty::GRASP,
            Msg::Catch { .. } => ty::CATCH,
            Msg::Poses { .. } => ty::POSES,
            Msg::Estop => ty::ESTOP,
            Msg::Clear => ty::CLEAR,
            Msg::Ping { .. } => ty::PING,
            Msg::State { .. } => ty::STATE,
            Msg::Thermal { .. } => ty::THERMAL,
            Msg::Fault { .. } => ty::FAULT,
        }
    }
}

/// CRC-16/CCITT-FALSE. Check value of "123456789" is 0x29B1.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc = crc16_update(crc, b);
    }
    crc
}

/// CRC-16/CCITT-FALSE byte table (poly 0x1021), so one byte costs a lookup instead of eight
/// shifts: the RS-485 receiver updates its CRC byte by byte inside the UART interrupt.
const CRC16_TABLE: [u16; 256] = {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x1021 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// Feeds one byte into a running CRC-16/CCITT-FALSE (start value 0xFFFF).
#[inline(always)]
pub const fn crc16_update(crc: u16, b: u8) -> u16 {
    (crc << 8) ^ CRC16_TABLE[((crc >> 8) as u8 ^ b) as usize]
}

struct W<'a> {
    b: &'a mut [u8],
    k: usize,
}
impl W<'_> {
    fn u8(&mut self, v: u8) {
        self.b[self.k] = v;
        self.k += 1;
    }
    fn u16(&mut self, v: u16) {
        self.b[self.k..self.k + 2].copy_from_slice(&v.to_le_bytes());
        self.k += 2;
    }
    fn i16(&mut self, v: i16) {
        self.u16(v as u16)
    }
    fn u32(&mut self, v: u32) {
        self.b[self.k..self.k + 4].copy_from_slice(&v.to_le_bytes());
        self.k += 4;
    }
}

struct R<'a> {
    b: &'a [u8],
    k: usize,
}
impl R<'_> {
    fn u8(&mut self) -> u8 {
        let v = self.b[self.k];
        self.k += 1;
        v
    }
    fn u16(&mut self) -> u16 {
        let v = u16::from_le_bytes([self.b[self.k], self.b[self.k + 1]]);
        self.k += 2;
        v
    }
    fn i16(&mut self) -> i16 {
        self.u16() as i16
    }
    fn u32(&mut self) -> u32 {
        let v = u32::from_le_bytes([self.b[self.k], self.b[self.k + 1], self.b[self.k + 2], self.b[self.k + 3]]);
        self.k += 4;
        v
    }
}

fn payload_len(msg: &Msg) -> usize {
    match msg {
        Msg::Hello { .. } => size::HELLO,
        Msg::Arm { .. } => size::ARM,
        Msg::Joints { .. } => size::JOINTS,
        Msg::Grasp { .. } => size::GRASP,
        Msg::Catch { .. } => size::CATCH,
        Msg::Poses { .. } => size::POSES,
        Msg::Estop | Msg::Clear => 0,
        Msg::Ping { .. } => size::PING,
        Msg::State { .. } => size::STATE,
        Msg::Thermal { .. } => size::THERMAL,
        Msg::Fault { .. } => size::FAULT,
    }
}

/// Encoded length of a message frame.
pub fn frame_len(msg: &Msg) -> usize {
    HEADER_LEN + payload_len(msg) + CRC_LEN
}

/// Encodes one frame into `out`. Returns its length, or 0 when `out` is too small.
pub fn encode(msg: &Msg, seq: u16, out: &mut [u8]) -> usize {
    let plen = payload_len(msg);
    let total = HEADER_LEN + plen + CRC_LEN;
    if out.len() < total {
        return 0;
    }
    let mut w = W { b: out, k: 0 };
    w.u8(MAGIC[0]);
    w.u8(MAGIC[1]);
    w.u8(VERSION);
    w.u8(msg.type_code());
    w.u16(seq);
    w.u16(plen as u16);
    match msg {
        Msg::Hello { fw_version, n_servos } => {
            w.u16(*fw_version);
            w.u8(*n_servos);
        }
        Msg::Arm { enable } => w.u8(*enable as u8),
        Msg::Joints { host_us, mask, q_mrad } => {
            w.u32(*host_us);
            w.u32(*mask);
            for v in q_mrad {
                w.i16(*v);
            }
        }
        Msg::Grasp { host_us, mode, speed_q8, strength_q8 } => {
            w.u32(*host_us);
            w.u8(mode.code());
            w.u8(*speed_q8);
            w.u8(*strength_q8);
        }
        Msg::Catch { host_us, fire_at_host_us, speed_q8, strength_q8, wrist_q8, soft_10ms } => {
            w.u32(*host_us);
            w.u32(*fire_at_host_us);
            w.u8(*speed_q8);
            w.u8(*strength_q8);
            w.u8(*wrist_q8);
            w.u8(*soft_10ms);
        }
        Msg::Poses { preshape_mrad, close_mrad } => {
            for v in preshape_mrad.iter().chain(close_mrad.iter()) {
                w.i16(*v);
            }
        }
        Msg::Estop | Msg::Clear => {}
        Msg::Ping { host_us } => w.u32(*host_us),
        Msg::State { fw_us, state, flags, q_mrad, load, fsr } => {
            w.u32(*fw_us);
            w.u8(state.code());
            w.u16(*flags);
            for v in q_mrad {
                w.i16(*v);
            }
            for v in load {
                w.i16(*v);
            }
            for v in fsr {
                w.u16(*v);
            }
        }
        Msg::Thermal { fw_us, temp_c, fan_rpm, fan_duty, derate_q8, hold_mask, flags } => {
            w.u32(*fw_us);
            for v in temp_c {
                w.u8(*v);
            }
            for v in fan_rpm {
                w.u16(*v);
            }
            w.u8(*fan_duty);
            for v in derate_q8 {
                w.u8(*v);
            }
            w.u32(*hold_mask);
            w.u16(*flags);
        }
        Msg::Fault { code, servo } => {
            w.u8(*code);
            w.u8(*servo);
        }
    }
    let crc = crc16(&w.b[..w.k]);
    w.u16(crc);
    w.k
}

/// Parses a payload of a known type. `None` on a size mismatch or an unknown type/value.
pub fn parse_payload(type_code: u8, p: &[u8]) -> Option<Msg> {
    let mut r = R { b: p, k: 0 };
    let need = match type_code {
        ty::HELLO => size::HELLO,
        ty::ARM => size::ARM,
        ty::JOINTS => size::JOINTS,
        ty::GRASP => size::GRASP,
        ty::CATCH => size::CATCH,
        ty::POSES => size::POSES,
        ty::ESTOP | ty::CLEAR => 0,
        ty::PING => size::PING,
        ty::STATE => size::STATE,
        ty::THERMAL => size::THERMAL,
        ty::FAULT => size::FAULT,
        _ => return None,
    };
    if p.len() != need {
        return None;
    }
    Some(match type_code {
        ty::HELLO => Msg::Hello { fw_version: r.u16(), n_servos: r.u8() },
        ty::ARM => Msg::Arm { enable: r.u8() != 0 },
        ty::JOINTS => {
            let host_us = r.u32();
            let mask = r.u32();
            let mut q = [0i16; N_JOINTS];
            for v in q.iter_mut() {
                *v = r.i16();
            }
            Msg::Joints { host_us, mask, q_mrad: q }
        }
        ty::GRASP => {
            let host_us = r.u32();
            let mode = GraspMode::from_code(r.u8())?;
            Msg::Grasp { host_us, mode, speed_q8: r.u8(), strength_q8: r.u8() }
        }
        ty::CATCH => Msg::Catch { host_us: r.u32(), fire_at_host_us: r.u32(), speed_q8: r.u8(), strength_q8: r.u8(), wrist_q8: r.u8(), soft_10ms: r.u8() },
        ty::POSES => {
            let mut a = [0i16; N_JOINTS];
            let mut b = [0i16; N_JOINTS];
            for v in a.iter_mut() {
                *v = r.i16();
            }
            for v in b.iter_mut() {
                *v = r.i16();
            }
            Msg::Poses { preshape_mrad: a, close_mrad: b }
        }
        ty::ESTOP => Msg::Estop,
        ty::CLEAR => Msg::Clear,
        ty::PING => Msg::Ping { host_us: r.u32() },
        ty::STATE => {
            let fw_us = r.u32();
            let state = GraspMode::from_code(r.u8())?;
            let flags = r.u16();
            let mut q = [0i16; N_JOINTS];
            for v in q.iter_mut() {
                *v = r.i16();
            }
            let mut load = [0i16; N_SERVOS];
            for v in load.iter_mut() {
                *v = r.i16();
            }
            let mut fsr = [0u16; N_FSR];
            for v in fsr.iter_mut() {
                *v = r.u16();
            }
            Msg::State { fw_us, state, flags, q_mrad: q, load, fsr }
        }
        ty::THERMAL => {
            let fw_us = r.u32();
            let mut temp_c = [0u8; N_SERVOS];
            for v in temp_c.iter_mut() {
                *v = r.u8();
            }
            let fan_rpm = [r.u16(), r.u16()];
            let fan_duty = r.u8();
            let mut derate_q8 = [0u8; N_SERVOS];
            for v in derate_q8.iter_mut() {
                *v = r.u8();
            }
            Msg::Thermal { fw_us, temp_c, fan_rpm, fan_duty, derate_q8, hold_mask: r.u32(), flags: r.u16() }
        }
        ty::FAULT => Msg::Fault { code: r.u8(), servo: r.u8() },
        _ => return None,
    })
}

/// Byte-at-a-time frame parser. Bad CRC, bad version, oversize LEN or a payload that does not
/// parse drops the first buffered byte and rescans, so it resynchronises on the next MAGIC.
pub struct Deframer {
    buf: [u8; MAX_FRAME],
    len: usize,
    /// Last SEQ of a valid frame.
    pub last_seq: u16,
    /// Frames accepted.
    pub ok: u32,
    /// Resync events (bytes dropped while hunting for a frame).
    pub dropped: u32,
    /// Valid CRC but unknown type or bad payload size.
    pub rejected: u32,
}

impl Default for Deframer {
    fn default() -> Self {
        Self::new()
    }
}

enum Scan {
    Need,
    Drop,
    Frame(usize),
}

impl Deframer {
    pub const fn new() -> Self {
        Self { buf: [0; MAX_FRAME], len: 0, last_seq: 0, ok: 0, dropped: 0, rejected: 0 }
    }

    /// Discards any partial frame.
    pub fn reset(&mut self) {
        self.len = 0;
    }

    fn scan(&self) -> Scan {
        let b = &self.buf[..self.len];
        if b.is_empty() {
            return Scan::Need;
        }
        if b[0] != MAGIC[0] {
            return Scan::Drop;
        }
        if b.len() < 2 {
            return Scan::Need;
        }
        if b[1] != MAGIC[1] {
            return Scan::Drop;
        }
        if b.len() < 3 {
            return Scan::Need;
        }
        if b[2] != VERSION {
            return Scan::Drop;
        }
        if b.len() < HEADER_LEN {
            return Scan::Need;
        }
        let plen = u16::from_le_bytes([b[6], b[7]]) as usize;
        if plen > MAX_PAYLOAD {
            return Scan::Drop;
        }
        let total = HEADER_LEN + plen + CRC_LEN;
        if b.len() < total {
            return Scan::Need;
        }
        let crc = u16::from_le_bytes([b[total - 2], b[total - 1]]);
        if crc16(&b[..total - 2]) != crc {
            return Scan::Drop;
        }
        Scan::Frame(total)
    }

    fn shift(&mut self, n: usize) {
        self.buf.copy_within(n..self.len, 0);
        self.len -= n;
    }

    /// Feeds one byte; returns a message when this byte completes a valid frame.
    pub fn push(&mut self, byte: u8) -> Option<Msg> {
        if self.len == MAX_FRAME {
            self.shift(1);
            self.dropped += 1;
        }
        self.buf[self.len] = byte;
        self.len += 1;
        self.poll()
    }

    /// Tries to extract a frame from the bytes already buffered (useful after a resync).
    pub fn poll(&mut self) -> Option<Msg> {
        loop {
            match self.scan() {
                Scan::Need => return None,
                Scan::Drop => {
                    self.shift(1);
                    self.dropped += 1;
                }
                Scan::Frame(total) => {
                    let t = self.buf[3];
                    let seq = u16::from_le_bytes([self.buf[4], self.buf[5]]);
                    let msg = parse_payload(t, &self.buf[HEADER_LEN..total - CRC_LEN]);
                    match msg {
                        Some(m) => {
                            self.shift(total);
                            self.last_seq = seq;
                            self.ok += 1;
                            return Some(m);
                        }
                        None => {
                            self.shift(1);
                            self.rejected += 1;
                        }
                    }
                }
            }
        }
    }
}

/// Radians to milliradians, saturated.
pub fn to_mrad(rad: f32) -> i16 {
    let m = rad * 1000.0;
    let m = if m.is_nan() { 0.0 } else { m };
    let r = if m >= 0.0 { m + 0.5 } else { m - 0.5 };
    r.clamp(i16::MIN as f32, i16::MAX as f32) as i16
}

pub fn from_mrad(m: i16) -> f32 {
    m as f32 * 1e-3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_msgs() -> [Msg; 12] {
        let mut q = [0i16; N_JOINTS];
        for (i, v) in q.iter_mut().enumerate() {
            *v = (i as i16 - 11) * 97;
        }
        let mut load = [0i16; N_SERVOS];
        for (i, v) in load.iter_mut().enumerate() {
            *v = -(i as i16) * 13;
        }
        [
            Msg::Hello { fw_version: 0x0102, n_servos: 18 },
            Msg::Arm { enable: true },
            Msg::Joints { host_us: 123_456, mask: 0x3F_FFFF, q_mrad: q },
            Msg::Grasp { host_us: 7, mode: GraspMode::Close, speed_q8: 255, strength_q8: 128 },
            Msg::Catch { host_us: 1, fire_at_host_us: 0xFFFF_FFF0, speed_q8: 200, strength_q8: 100, wrist_q8: 77, soft_10ms: 15 },
            Msg::Poses { preshape_mrad: q, close_mrad: [500; N_JOINTS] },
            Msg::Estop,
            Msg::Clear,
            Msg::Ping { host_us: 42 },
            Msg::State { fw_us: 99, state: GraspMode::Hold, flags: 0x0101, q_mrad: q, load, fsr: [1, 2, 3, 4, 4095] },
            Msg::Fault { code: fault::NO_REPLY, servo: 7 },
            Msg::Thermal {
                fw_us: 0xDEAD_BEEF,
                temp_c: core::array::from_fn(|i| 30 + i as u8),
                fan_rpm: [4400, 0],
                fan_duty: 73,
                derate_q8: core::array::from_fn(|i| 255 - 10 * i as u8),
                hold_mask: 0b10_0100,
                flags: tflag::FAN2_STALL | tflag::FAN_RPM_VALID,
            },
        ]
    }

    #[test]
    fn crc_check_value() {
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn round_trip_all_types() {
        let mut d = Deframer::new();
        for (i, m) in all_msgs().iter().enumerate() {
            let mut b = [0u8; MAX_FRAME];
            let n = encode(m, i as u16, &mut b);
            assert_eq!(n, frame_len(m));
            assert!(n <= MAX_FRAME);
            let mut got = None;
            for (k, &x) in b[..n].iter().enumerate() {
                let r = d.push(x);
                if k + 1 < n {
                    assert!(r.is_none());
                } else {
                    got = r;
                }
            }
            assert_eq!(got.as_ref(), Some(m));
            assert_eq!(d.last_seq, i as u16);
        }
        assert_eq!(d.ok, 12);
        assert_eq!(d.dropped, 0);
    }

    #[test]
    fn state_frame_size() {
        assert_eq!(size::STATE, 97);
        assert_eq!(frame_len(&all_msgs()[9]), 107);
        assert_eq!(size::THERMAL, 51);
        assert_eq!(frame_len(&all_msgs()[11]), 61);
    }

    #[test]
    fn resync_after_corrupted_byte() {
        let msgs = all_msgs();
        let mut stream = [0u8; 600];
        let mut n = 0;
        // Noise, a corrupted Joints frame, then a good Ping and a good Arm.
        stream[n..n + 3].copy_from_slice(&[0x56, 0x00, 0x13]);
        n += 3;
        let k = encode(&msgs[2], 1, &mut stream[n..]);
        stream[n + 20] ^= 0x01;
        n += k;
        n += encode(&msgs[8], 2, &mut stream[n..]);
        n += encode(&msgs[1], 3, &mut stream[n..]);
        let mut d = Deframer::new();
        let mut out = [None; 4];
        let mut c = 0;
        for &x in &stream[..n] {
            if let Some(m) = d.push(x) {
                out[c] = Some(m);
                c += 1;
            }
        }
        assert_eq!(c, 2);
        assert_eq!(out[0], Some(msgs[8]));
        assert_eq!(out[1], Some(msgs[1]));
        assert!(d.dropped > 0);
    }

    #[test]
    fn oversize_len_is_noise() {
        let mut d = Deframer::new();
        for x in [0x56, 0x46, 0x01, 0x03, 0, 0, 0xFF, 0x7F] {
            assert!(d.push(x).is_none());
        }
        let mut b = [0u8; 32];
        let n = encode(&Msg::Estop, 9, &mut b);
        let mut got = None;
        for &x in &b[..n] {
            got = got.or(d.push(x));
        }
        assert_eq!(got, Some(Msg::Estop));
    }

    #[test]
    fn mrad() {
        assert_eq!(to_mrad(1.5), 1500);
        assert_eq!(to_mrad(-0.0004), 0);
        assert_eq!(to_mrad(100.0), i16::MAX);
        assert!((from_mrad(-250) + 0.25).abs() < 1e-6);
    }
}
