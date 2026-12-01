//! Thermal protection, pure functions (SPEC section 4S, design rule D3; R3 board fans,
//! docs/handkit/pcb/electrical.md section 2).
//!
//! - [`derate_pm`]: the torque cap multiplier of one servo from its present temperature
//!   (register 63, degrees C, read with the feedback block on both servo types).
//! - [`fan_duty_pct`]: the duty of the two fans (one PWM on GP13) from the hottest servo.
//! - [`FanMonitor`]: fan stall detection from the two tach readings (GP14, GP16).
//!
//! A temperature of 0 means "not read yet" everywhere here (no servo runs at 0 C).

use crate::Config;

/// Cap multiplier, per mille (1000 = full cap, 0 = torque off), for a servo at `temp_c`:
///
/// | Temperature | Multiplier |
/// |---|---|
/// | 0 (not read) or up to `derate_start_c` (55 C) | 1000 |
/// | `derate_start_c` to `derate_half_c` (55 to 60 C) | linear 1000 to 500 |
/// | `derate_half_c` to `derate_low_c` (60 to 65 C) | linear 500 to 250 |
/// | `derate_low_c` up to below `temp_cutoff_c` (65 to 69 C) | 250 |
/// | `temp_cutoff_c` (70 C) and above | 0 (torque off, FAULT overheat) |
///
/// On a flexor (cap 509 = 110 N) that is 55 N (the hold cap) at 60 C and 27.5 N (half the hold
/// cap) at 65 C. Integer degrees, so the multiplier moves in 100 / 50 per mille steps.
pub fn derate_pm(cfg: &Config, temp_c: u8) -> u16 {
    let (t0, t1, t2, tc) = (cfg.derate_start_c as i32, cfg.derate_half_c as i32, cfg.derate_low_c as i32, cfg.temp_cutoff_c as i32);
    let t = temp_c as i32;
    if t == 0 || t <= t0 {
        1000
    } else if t >= tc {
        0
    } else if t <= t1 {
        (1000 - 500 * (t - t0) / (t1 - t0).max(1)) as u16
    } else if t <= t2 {
        (500 - 250 * (t - t1) / (t2 - t1).max(1)) as u16
    } else {
        250
    }
}

/// Fan duty, percent, from the hottest servo temperature (0 = none read yet: 100 %):
/// `fan_min_pct` (30 %) up to `fan_low_c` (40 C), linear to 100 % at `fan_full_c` (55 C).
pub fn fan_duty_pct(cfg: &Config, hottest_c: u8) -> u8 {
    let (lo, hi, min) = (cfg.fan_low_c as i32, cfg.fan_full_c as i32, cfg.fan_min_pct.min(100) as i32);
    let t = hottest_c as i32;
    if t == 0 || t >= hi {
        100
    } else if t <= lo {
        min as u8
    } else {
        (min + (100 - min) * (t - lo) / (hi - lo).max(1)) as u8
    }
}

/// Fan stall monitor for the two fans.
#[derive(Clone, Copy, Debug, Default)]
pub struct FanMonitor {
    /// Firmware time each fan was first seen slow at a duty above the stall duty.
    low_since: [Option<u64>; 2],
    /// Fan stalled now.
    pub stalled: [bool; 2],
}

impl FanMonitor {
    pub const fn new() -> Self {
        Self { low_since: [None; 2], stalled: [false; 2] }
    }

    /// One update at firmware time `now_us` with the commanded duty and the last tach reading
    /// (`None` = no tach reading yet, nothing is judged). Returns the fans that just stalled
    /// (rising edge). A fan recovers as soon as it reads at or above the floor, or the duty
    /// drops to the stall duty or below.
    pub fn update(&mut self, cfg: &Config, now_us: u64, duty_pct: u8, rpm: Option<[u16; 2]>) -> [bool; 2] {
        let mut rising = [false; 2];
        let Some(rpm) = rpm else {
            return rising;
        };
        for k in 0..2 {
            let slow = duty_pct > cfg.fan_stall_duty_pct && rpm[k] < cfg.fan_stall_rpm;
            if !slow {
                self.low_since[k] = None;
                self.stalled[k] = false;
                continue;
            }
            let t0 = *self.low_since[k].get_or_insert(now_us);
            if !self.stalled[k] && now_us.saturating_sub(t0) >= cfg.fan_stall_us as u64 {
                self.stalled[k] = true;
                rising[k] = true;
            }
        }
        rising
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derate_curve() {
        let c = Config::default();
        assert_eq!(derate_pm(&c, 0), 1000);
        assert_eq!(derate_pm(&c, 25), 1000);
        assert_eq!(derate_pm(&c, 55), 1000);
        assert_eq!(derate_pm(&c, 56), 900);
        assert_eq!(derate_pm(&c, 58), 700);
        assert_eq!(derate_pm(&c, 60), 500);
        assert_eq!(derate_pm(&c, 62), 400);
        assert_eq!(derate_pm(&c, 65), 250);
        assert_eq!(derate_pm(&c, 69), 250);
        assert_eq!(derate_pm(&c, 70), 0);
        assert_eq!(derate_pm(&c, 90), 0);
        // On a flexor: 60 C = the 55 N hold cap, 65 C = half of it.
        let cap = crate::FLEXOR_TORQUE_CAP as u32;
        assert_eq!((cap * derate_pm(&c, 60) as u32 + 500) / 1000, crate::FLEXOR_HOLD_CAP as u32);
        assert_eq!(cap * derate_pm(&c, 65) as u32 / 1000, crate::FLEXOR_HOLD_CAP as u32 / 2);
    }

    #[test]
    fn fan_curve() {
        let c = Config::default();
        assert_eq!(fan_duty_pct(&c, 0), 100);
        assert_eq!(fan_duty_pct(&c, 25), 30);
        assert_eq!(fan_duty_pct(&c, 40), 30);
        assert_eq!(fan_duty_pct(&c, 46), 58);
        assert_eq!(fan_duty_pct(&c, 55), 100);
        assert_eq!(fan_duty_pct(&c, 80), 100);
    }

    #[test]
    fn fan_stall_after_2_s() {
        let c = Config::default();
        let mut m = FanMonitor::new();
        // No tach yet: nothing judged.
        assert_eq!(m.update(&c, 0, 100, None), [false; 2]);
        // Fan 2 at 0 rpm, duty 100 %: stalls 2 s later, once.
        let mut edges = 0;
        let mut at = None;
        for k in 0..=10u64 {
            let t = k * 500_000;
            let r = m.update(&c, t, 100, Some([3000, 0]));
            assert!(!r[0]);
            if r[1] {
                edges += 1;
                at = Some(t);
            }
        }
        assert_eq!((edges, at), (1, Some(2_000_000)));
        assert_eq!(m.stalled, [false, true]);
        // Low duty: a slow fan is not a stall.
        m.update(&c, 6_000_000, 50, Some([3000, 0]));
        assert_eq!(m.stalled, [false, false]);
        for k in 0..10u64 {
            m.update(&c, 7_000_000 + k * 500_000, 30, Some([0, 0]));
        }
        assert_eq!(m.stalled, [false, false]);
    }
}
