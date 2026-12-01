//! Current and force limits of one muscle unit, in the order they apply to iq:
//! 1. tendon force cap (peak while moving, hold cap after `HOLD_AFTER_S` at force),
//! 2. I2t: the peak current (34 A) allowed until the I2t budget (equivalent to `I2T_PEAK_S` at
//!    the peak over the continuous 12 A) is spent, then the continuous limit,
//! 3. thermal derating from the winding model and the board NTC (linear from `t_warn` to zero
//!    at `t_max`),
//! 4. the hub's supply share (summed DC current budget).

use super::UnitParams;
use super::math::clamp;

/// Seconds at or above the hold cap before the peak cap drops to the hold cap. A catch must
/// hold for at least 1 s at the peak cap (8 to 12 N at the fingertip, SPEC 4T).
pub const HOLD_AFTER_S: f32 = 1.5;
/// Seconds at the peak current the I2t budget allows (from cold, over the continuous current).
pub const I2T_PEAK_S: f32 = 1.6;

/// First-order winding temperature: C dT/dt = I^2 R_hot - (T - T_amb) / R_th.
#[derive(Clone, Copy, Debug)]
pub struct Thermal {
    pub t_winding: f32,
    pub t_ambient: f32,
}

impl Thermal {
    pub fn new(t_ambient: f32) -> Self {
        Self { t_winding: t_ambient, t_ambient }
    }

    /// `i_rms_sq`: sum of squared phase currents / 2 (= (id^2 + iq^2) / 2 x 3 phases in the
    /// amplitude-invariant frame, written out as 1.5 (id^2 + iq^2)).
    pub fn step(&mut self, p: &UnitParams, id: f32, iq: f32, dt: f32) {
        let r_hot = p.r_phase * (1.0 + 0.0039 * (self.t_winding - 25.0));
        let loss = 1.5 * (id * id + iq * iq) * r_hot;
        let flow = (self.t_winding - self.t_ambient) / p.r_th;
        self.t_winding += (loss - flow) * dt / p.c_th;
    }
}

/// Linear derating factor 1..0 between `t_warn` and `t_max`.
pub fn derate(t: f32, t_warn: f32, t_max: f32) -> f32 {
    clamp((t_max - t) / (t_max - t_warn), 0.0, 1.0)
}

/// I2t budget over the continuous current.
#[derive(Clone, Copy, Debug)]
pub struct I2t {
    /// Spent budget, A^2 s.
    pub used: f32,
    pub budget: f32,
}

impl I2t {
    pub fn new(p: &UnitParams) -> Self {
        Self { used: 0.0, budget: (p.i_peak * p.i_peak - p.i_cont * p.i_cont) * I2T_PEAK_S }
    }

    pub fn step(&mut self, p: &UnitParams, i: f32, dt: f32) {
        self.used = clamp(self.used + (i * i - p.i_cont * p.i_cont) * dt, 0.0, self.budget);
    }

    /// Current allowed now.
    pub fn limit(&self, p: &UnitParams) -> f32 {
        if self.used >= self.budget { p.i_cont } else { p.i_peak }
    }
}

/// Force cap with the hold rule: a tendon held at or above the hold cap for `HOLD_AFTER_S`
/// falls back to the hold cap until the force command drops under it.
#[derive(Clone, Copy, Debug, Default)]
pub struct ForceCap {
    pub held_s: f32,
}

impl ForceCap {
    pub fn step(&mut self, p: &UnitParams, force: f32, dt: f32) -> f32 {
        if force >= p.f_cap_hold * 0.95 {
            self.held_s += dt;
        } else {
            self.held_s = 0.0;
        }
        if self.held_s >= HOLD_AFTER_S { p.f_cap_hold } else { p.f_cap_peak }
    }
}

/// All limits together; `limit_iq` gives the |iq| ceiling for this period.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub thermal: Thermal,
    pub i2t: I2t,
    pub cap: ForceCap,
    /// Board temperature from the NTC, deg C (MOSFETs: derate 100 to 125).
    pub t_board: f32,
    /// Share of the supply budget given by the hub, A of phase current (0 = no share yet,
    /// meaning no extra limit).
    pub supply_share: f32,
    /// Force cap in effect (N) and the factors, for the status frame.
    pub f_cap: f32,
    pub derate: f32,
}

impl Limits {
    pub fn new(p: &UnitParams, t_ambient: f32) -> Self {
        Self { thermal: Thermal::new(t_ambient), i2t: I2t::new(p), cap: ForceCap::default(), t_board: t_ambient, supply_share: 0.0, f_cap: p.f_cap_peak, derate: 1.0 }
    }

    /// Updates the models with the last period's currents and the tendon force, returns the
    /// |iq| limit.
    pub fn limit_iq(&mut self, p: &UnitParams, id: f32, iq: f32, force: f32, dt: f32) -> f32 {
        self.thermal.step(p, id, iq, dt);
        let i = super::math::sqrt(id * id + iq * iq);
        self.i2t.step(p, i, dt);
        self.f_cap = self.cap.step(p, force, dt);
        let k = derate(self.thermal.t_winding, p.t_warn, p.t_max).min(derate(self.t_board, 100.0, 125.0));
        self.derate = k;
        let mut lim = (self.f_cap / p.force_per_amp()).min(self.i2t.limit(p)) * k;
        if self.supply_share > 0.0 {
            lim = lim.min(self.supply_share);
        }
        lim
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_force_is_capped_then_drops_to_hold() {
        let p = UnitParams::FINGER;
        let mut l = Limits::new(&p, 30.0);
        let dt = 1e-3;
        let first = l.limit_iq(&p, 0.0, 0.0, 0.0, dt);
        assert!((first * p.force_per_amp() - p.f_cap_peak).abs() < 0.1, "{}", first * p.force_per_amp());
        let mut lim = first;
        for _ in 0..1600 {
            lim = l.limit_iq(&p, 0.0, lim, lim * p.force_per_amp(), dt);
        }
        assert!((lim * p.force_per_amp() - p.f_cap_hold).abs() < 0.5, "{}", lim * p.force_per_amp());
    }

    #[test]
    fn i2t_allows_the_peak_for_its_budget() {
        let p = UnitParams::FINGER;
        let mut t = I2t::new(&p);
        let mut s = 0.0f32;
        while t.limit(&p) == p.i_peak && s < 10.0 {
            t.step(&p, p.i_peak, 1e-3);
            s += 1e-3;
        }
        assert!((s - I2T_PEAK_S).abs() < 0.01, "{s}");
    }

    #[test]
    fn thermal_model_heats_at_rated_current_and_derates() {
        let p = UnitParams::FINGER;
        let mut th = Thermal::new(35.0);
        for _ in 0..600_000 {
            th.step(&p, 0.0, p.i_cont, 1e-3);
        }
        // Steady state about 35 + 1.5 * 144 * 0.025 * (hot R) * 10 K/W = about 95 deg C.
        assert!(th.t_winding > 80.0 && th.t_winding < 110.0, "{}", th.t_winding);
        assert_eq!(derate(80.0, 90.0, 120.0), 1.0);
        assert!((derate(105.0, 90.0, 120.0) - 0.5).abs() < 1e-6);
        assert_eq!(derate(130.0, 90.0, 120.0), 0.0);
    }
}
