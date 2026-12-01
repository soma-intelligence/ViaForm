//! MT6701 14-bit magnetic encoder on the motor shaft, read over SSI (SPI0, 3 bytes per read).
//!
//! Frame (24 bits, MSB first): angle[13:0], status[3:0], crc[5:0]. CRC-6 polynomial x^6 + x + 1,
//! init 0, over the 18 data bits. Status bits 1:0: 00 field normal, 01 too strong, 10 too weak.
//! Frame layout and CRC are from the MT6701 datasheet as summarised by third-party drivers; the
//! datasheet PDF was not read here (check on the first board: a wrong CRC shows as 100 % CRC
//! faults, `Fault::EncoderCrc`).

use super::math::wrap_pi;
use core::f32::consts::TAU;

pub const COUNTS: u32 = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncError {
    Crc,
    FieldTooStrong,
    FieldTooWeak,
    /// The frame passed its CRC but the angle is not where the rotor can be: a jump larger
    /// than `SLEW_MAX` from the tracker's prediction (a corruption the CRC-6 missed, one in
    /// 64), or the same count again while the rotor turns (a stale frame).
    Implausible,
}

/// Largest accepted difference between a frame and the tracker's prediction, rad mechanical.
/// The tracking error stays under 0.008 rad at the 68,000 rad/s2 of an impact (type-2 loop,
/// a / bw^2 at 3000 rad/s); 0.05 rad (0.35 rad electrical) leaves 6 x margin.
pub const SLEW_MAX: f32 = 0.05;
/// Estimated speed above which a repeated count is stale, rad/s. Stopping from 150 rad/s
/// within one 50 us period takes 3e6 rad/s2, 40 x the hardest impact; below it the slew
/// check catches a frozen frame once the coasted angle has moved `SLEW_MAX`. (A rotor that
/// stops hard leaves the speed estimate tens of rad/s high for a few periods.)
pub const STALE_W: f32 = 150.0;

/// CRC-6 (x^6 + x + 1, init 0) over the low `bits` bits of `data`, MSB first.
pub fn crc6(data: u32, bits: u32) -> u8 {
    let mut crc: u8 = 0;
    for i in (0..bits).rev() {
        let bit = ((data >> i) & 1) as u8;
        let fb = ((crc >> 5) & 1) ^ bit;
        crc = (crc << 1) & 0x3f;
        if fb != 0 {
            crc ^= 0x03;
        }
    }
    crc
}

/// Builds a frame (tests, the plant emulator).
pub fn encode(count: u16, status: u8) -> [u8; 3] {
    let data = ((count as u32 & 0x3fff) << 4) | (status as u32 & 0xf);
    let w = (data << 6) | crc6(data, 18) as u32;
    [(w >> 16) as u8, (w >> 8) as u8, w as u8]
}

/// Decodes a frame to a count 0..16383.
pub fn decode(b: [u8; 3]) -> Result<u16, EncError> {
    let w = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
    let data = w >> 6;
    if crc6(data, 18) != (w & 0x3f) as u8 {
        return Err(EncError::Crc);
    }
    match data & 0x3 {
        1 => return Err(EncError::FieldTooStrong),
        2 => return Err(EncError::FieldTooWeak),
        _ => {}
    }
    Ok((data >> 4) as u16)
}

/// Multi-turn position and speed of the motor shaft. Speed: second-order tracking loop (PLL)
/// on the wrapped angle, bandwidth `bw` rad/s, so it is smooth at low speed and lag-free at
/// 20 krpm.
#[derive(Clone, Copy, Debug)]
pub struct Tracker {
    last: u16,
    started: bool,
    /// Whole turns since start.
    pub turns: i32,
    /// Estimated angle (multi-turn, rad) and speed (rad/s) of the motor shaft.
    pub pos: f32,
    pub vel: f32,
    kp: f32,
    ki: f32,
    pub errors: u32,
    /// Consecutive close samples; the plausibility checks start at `LOCK_N` (until then the
    /// loop is acquiring and every CRC-good frame is taken).
    pub lock: u32,
}

/// Close samples (miss under half of `SLEW_MAX`) before the tracker is locked.
pub const LOCK_N: u32 = 64;

impl Tracker {
    pub fn new(bw: f32) -> Self {
        Self { last: 0, started: false, turns: 0, pos: 0.0, vel: 0.0, kp: 2.0 * bw, ki: bw * bw, errors: 0, lock: 0 }
    }

    /// Multi-turn angle of the raw counts, rad.
    pub fn raw_angle(&self) -> f32 {
        (self.turns as f32 + self.last as f32 / COUNTS as f32) * TAU
    }

    /// One sample (every PWM period). Returns false when the sample is not used: a decode
    /// error, or an implausible or stale angle (see `EncError::Implausible`). The estimate then
    /// coasts on its speed and `mech_angle` is not updated: the caller must not commutate on it.
    pub fn update(&mut self, sample: Result<u16, EncError>, dt: f32) -> bool {
        self.pos += self.vel * dt;
        let c = match sample {
            Ok(c) => c,
            Err(_) => {
                self.errors += 1;
                return false;
            }
        };
        if !self.started {
            self.started = true;
            self.last = c;
            self.pos = self.raw_angle();
            return true;
        }
        // Plausibility: where this count puts the shaft against the prediction.
        let turn = TAU;
        let frac = |n: u16| n as f32 / COUNTS as f32 * turn;
        let pred = super::math::wrap_2pi(self.pos);
        let miss = wrap_pi(frac(c) - pred);
        let locked = self.lock >= LOCK_N;
        let stale = c == self.last && self.vel.abs() > STALE_W;
        if locked && (miss.abs() > SLEW_MAX || stale) {
            self.errors += 1;
            return false;
        }
        if miss.abs() < 0.5 * SLEW_MAX {
            self.lock = self.lock.saturating_add(1);
        } else if !locked {
            self.lock = 0;
        }
        let d = c as i32 - self.last as i32;
        if d > (COUNTS / 2) as i32 {
            self.turns -= 1;
        } else if d < -((COUNTS / 2) as i32) {
            self.turns += 1;
        }
        self.last = c;
        let err = wrap_pi(self.raw_angle() - self.pos);
        self.pos += self.kp * err * dt;
        self.vel += self.ki * err * dt;
        true
    }

    /// Restarts from the next good frame (after a fault is cleared).
    pub fn restart(&mut self) {
        self.started = false;
        self.vel = 0.0;
        self.lock = 0;
    }

    /// Mechanical angle 0..TAU for commutation (raw, not filtered: no lag).
    pub fn mech_angle(&self) -> f32 {
        self.last as f32 * (TAU / COUNTS as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_and_crc_catches_flips() {
        for c in [0u16, 1, 8191, 16383, 12345] {
            let f = encode(c, 0);
            assert_eq!(decode(f), Ok(c));
            for bit in 0..24 {
                let mut g = f;
                g[bit / 8] ^= 0x80 >> (bit % 8);
                assert_ne!(decode(g), Ok(c), "flip {bit} not caught");
            }
        }
        assert_eq!(decode(encode(5, 2)), Err(EncError::FieldTooWeak));
    }

    #[test]
    fn tracker_unwraps_and_estimates_speed() {
        let dt = 1.0 / 20_000.0;
        let mut t = Tracker::new(2000.0);
        let w = 1500.0f32; // rad/s, about 14 krpm
        let mut th = 0.3f32;
        for _ in 0..4000 {
            let c = ((th.rem_euclid(TAU) / TAU) * COUNTS as f32) as u16 % COUNTS as u16;
            t.update(Ok(c), dt);
            th += w * dt;
        }
        assert!((t.vel - w).abs() < 2.0, "{}", t.vel);
        assert!((t.raw_angle() - (th - w * dt)).abs() < 0.01, "{} {}", t.raw_angle(), th);
        assert!(!t.update(Err(EncError::Crc), dt));
        assert_eq!(t.errors, 1);
    }

    #[test]
    fn tracker_rejects_jumps_and_stale_frames_at_speed() {
        let dt = 1.0 / 20_000.0;
        let mut t = Tracker::new(3000.0);
        let w = 800.0f32;
        let mut th = 0.1f32;
        let count = |th: f32| ((th.rem_euclid(TAU) / TAU) * COUNTS as f32) as u16 % COUNTS as u16;
        for _ in 0..2000 {
            assert!(t.update(Ok(count(th)), dt));
            th += w * dt;
        }
        // A frame the CRC passed but 0.3 rad off: rejected, angle kept.
        let before = t.mech_angle();
        assert!(!t.update(Ok(count(th + 0.3)), dt));
        assert_eq!(t.mech_angle(), before);
        th += w * dt;
        // The same count twice at 800 rad/s: stale.
        let c = count(th);
        assert!(t.update(Ok(c), dt));
        th += w * dt;
        assert!(!t.update(Ok(c), dt));
        th += w * dt;
        // Good frames again: accepted at once (the coasted estimate is still close).
        assert!(t.update(Ok(count(th)), dt));
        // At rest a repeated count is normal.
        let mut s = Tracker::new(3000.0);
        for _ in 0..100 {
            assert!(s.update(Ok(1000), dt));
        }
    }
}
