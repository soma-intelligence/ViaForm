//! Spool control of one muscle unit in tendon coordinates (x = tendon pulled in at the spool,
//! m; F = tendon tension, N), run every PWM period on the HK-MD.
//!
//! Modes (set by the hub over RS-485, see [`super::bus`]):
//! - `Off`: no torque (bridge disabled by the driver).
//! - `Move`: time-optimal move to `x` (bang-bang profile with the acceleration the force cap
//!   allows, speed limit `v`), inertia feed-forward plus a stiff PD on the profile. A tendon
//!   that meets an object stops at the force cap: the move is compliant by construction.
//! - `Impedance`: F = k (x_ref - x) + b (v_ref - v) + f.
//! - `Force`: tendon tension `f` (closed on the series-elastic estimate), speed-limited to `v`
//!   when the finger runs free.
//!
//! Series-elastic force estimate: the tendon (UHMWPE) and the printed cycloid are the series
//! spring between the motor and the finger. Their tension is not measured; a momentum observer
//! on the reflected motor inertia gives it from iq and the encoder speed without
//! differentiating the speed: F_hat = -K (M v - integral(F_drive - F_hat) - M v0). Bandwidth
//! `OBS_BW` = 300 Hz. The observer also flags impacts (fast rise of F_hat while moving), which the
//! hub's catch controller uses for the compliant give.

use super::UnitParams;
use super::math::{abs, clamp, sign, sqrt};

pub const OBS_BW: f32 = 2.0 * core::f32::consts::PI * 300.0;
/// Impact: F_hat rising faster than this (N/s) while the tendon moves in.
pub const IMPACT_RATE: f32 = 2500.0;
/// Impact: or F_hat above the expected drive force by this much (N).
pub const IMPACT_JUMP: f32 = 10.0;
/// Share of the observed tendon tension fed forward in `Move`.
pub const DOB_GAIN: f32 = 0.8;
/// Damping in `Force` mode, N s/m (about 0.5 of critical on the rotor-tendon mode).
pub const FORCE_DAMPING: f32 = 150.0;
/// Tendon (UHMWPE line plus the printed stage) stiffness at the spool, N/m. Model value, the
/// same as the SIL plant; measured at bring-up (spool held, tendon pulled on a scale).
pub const TENDON_K: f32 = 20_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Mode {
    #[default]
    Off = 0,
    Move = 1,
    Impedance = 2,
    Force = 3,
}

impl Mode {
    pub fn from_u8(v: u8) -> Mode {
        match v {
            1 => Mode::Move,
            2 => Mode::Impedance,
            3 => Mode::Force,
            _ => Mode::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Setpoint {
    pub mode: Mode,
    /// Target excursion, m.
    pub x: f32,
    /// Speed: feed-forward (Impedance) or limit (Move, Force), m/s; 0 = unit default.
    pub v: f32,
    /// Stiffness N/m and damping N s/m (Impedance).
    pub k: f32,
    pub b: f32,
    /// Force N: target (Force) or feed-forward (Impedance).
    pub f: f32,
    /// Force ceiling asked by the hub, N (0 = the unit's cap).
    pub f_max: f32,
}

/// Momentum observer (series-elastic tension estimate).
#[derive(Clone, Copy, Debug, Default)]
pub struct ForceObserver {
    pub f_hat: f32,
    integ: f32,
    p0: f32,
    started: bool,
    last: f32,
    /// d F_hat / dt, N/s (filtered).
    pub rate: f32,
}

impl ForceObserver {
    /// `m`: reflected mass, `v`: tendon speed, `f_drive`: motor force at the tendon.
    pub fn step(&mut self, m: f32, v: f32, f_drive: f32, dt: f32) -> f32 {
        let p = m * v;
        if !self.started {
            self.started = true;
            self.p0 = p;
        }
        // Generalised momentum: d p / dt = F_drive - F_tension.
        self.integ += (f_drive - self.f_hat) * dt;
        self.f_hat = -(OBS_BW * (p - self.integ - self.p0));
        // The tendon cannot push: clamp at zero (slack).
        let est = self.f_hat.max(0.0);
        let r = (est - self.last) / dt;
        self.rate += (r - self.rate) * (dt * 2000.0).min(1.0);
        self.last = est;
        est
    }
}

/// Default speed limit, m/s at the tendon (motor at about 85 % of no-load speed at 12 V).
pub fn v_limit(p: &UnitParams, vbus: f32) -> f32 {
    0.85 * vbus / 1.732 / p.ke() * p.spool_r / p.ratio
}

#[derive(Clone, Copy, Debug)]
pub struct Muscle {
    pub p: UnitParams,
    /// Profile state (Move).
    pub x_ref: f32,
    pub v_ref: f32,
    pub a_ref: f32,
    pub obs: ForceObserver,
    /// Latched impact flag (cleared by a new setpoint with a different mode or target).
    pub impact: bool,
    /// Force integrator (Force mode).
    f_int: f32,
    /// Finger mass assumed at the tendon for the feed-forward, kg.
    pub m_load: f32,
    last_sp: Setpoint,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MuscleOut {
    pub iq_ref: f32,
    pub f_cmd: f32,
    pub f_hat: f32,
}

impl Muscle {
    pub fn new(p: UnitParams) -> Self {
        Self { p, x_ref: 0.0, v_ref: 0.0, a_ref: 0.0, obs: ForceObserver::default(), impact: false, f_int: 0.0, m_load: 0.03, last_sp: Setpoint::default() }
    }

    /// Re-anchors the profile at the measured state (mode change, homing, fault clear).
    pub fn reset_to(&mut self, x: f32, v: f32) {
        self.x_ref = x;
        self.v_ref = v;
        self.a_ref = 0.0;
        self.f_int = 0.0;
    }

    /// One control period. `x`, `v`: tendon excursion and speed from the encoder; `iq`: the
    /// measured q current; `iq_lim`: the ceiling from [`super::limits::Limits`].
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, sp: &Setpoint, x: f32, v: f32, iq: f32, iq_lim: f32, vbus: f32, dt: f32) -> MuscleOut {
        let p = self.p;
        let fpa = p.force_per_amp();
        let m = p.reflected_mass();
        let f_hat = self.obs.step(m, v, fpa * iq, dt);
        if sp.mode != self.last_sp.mode || sp.x != self.last_sp.x {
            if sp.mode != self.last_sp.mode {
                self.reset_to(x, v);
            }
            self.impact = false;
        }
        self.last_sp = *sp;
        let mut f_cap = iq_lim * fpa;
        if sp.f_max > 0.0 {
            f_cap = f_cap.min(sp.f_max);
        }
        let vmax = if sp.v > 0.0 { sp.v.min(v_limit(&p, vbus)) } else { v_limit(&p, vbus) };
        let f_cmd = match sp.mode {
            Mode::Off => {
                self.reset_to(x, v);
                0.0
            }
            Mode::Move => {
                // Acceleration the cap allows on the motor inertia plus the finger.
                let a_max = 0.9 * f_cap / (m + self.m_load);
                // The target is the finger's excursion: add the tendon stretch at the observed
                // tension (series-elastic tendon, `TENDON_K`) so the finger, not the spool, gets
                // there.
                let stretch = clamp(f_hat, 0.0, f_cap) / TENDON_K;
                let target = clamp(sp.x + stretch, p.spool_min * p.spool_r, p.spool_max * p.spool_r);
                let d = target - self.x_ref;
                let v_stop = sqrt(2.0 * a_max * abs(d)) * sign(d);
                let v_des = clamp(v_stop, -vmax, vmax);
                let dv = clamp(v_des - self.v_ref, -a_max * dt, a_max * dt);
                self.a_ref = dv / dt;
                self.v_ref += dv;
                self.x_ref += self.v_ref * dt;
                if abs(d) < 2e-6 && abs(self.v_ref) < a_max * dt {
                    self.x_ref = target;
                    self.v_ref = 0.0;
                    self.a_ref = 0.0;
                }
                // Stiff PD on the profile: 40 kN/m, damping ratio 0.7 on the reflected mass,
                // plus the tendon tension the observer sees (disturbance feed-forward, gain
                // `DOB_GAIN`): the finger's passive spring no longer leaves a steady error.
                let k = 40_000.0;
                let b = 2.0 * 0.7 * sqrt(k * (m + self.m_load));
                let f = (m + self.m_load) * self.a_ref + k * (self.x_ref - x) + b * (self.v_ref - v) + DOB_GAIN * f_hat;
                if self.impact && f_hat > 0.5 * f_cap {
                    // Pressing on an object: the PD sits at the cap, where its own damping is
                    // clipped away. Press at 90 % of the cap and damp the rotor-tendon mode
                    // outside the clip.
                    clamp(f, -0.9 * f_cap, 0.9 * f_cap) - FORCE_DAMPING * v
                } else {
                    f
                }
            }
            Mode::Impedance => sp.k * (sp.x - x) + sp.b * (sp.v - v) + sp.f,
            Mode::Force => {
                // Feed-forward plus a slow integral on the estimate, damping above the speed limit.
                self.f_int = clamp(self.f_int + 20.0 * (sp.f - f_hat) * dt, -10.0, 10.0);
                let over = (abs(v) - vmax).max(0.0) * sign(v);
                // Active damping of the rotor-on-tendon mode (1.4 kg of reflected inertia on a
                // 12 to 20 kN/m tendon and object: 15 to 19 Hz, undamped otherwise).
                sp.f + self.f_int - FORCE_DAMPING * v - 400.0 * over
            }
        };
        // Impact detection while pulling in.
        if sp.mode != Mode::Off && v > 0.02 && (self.obs.rate > IMPACT_RATE || f_hat > abs(f_cmd) + IMPACT_JUMP) {
            if !self.impact && sp.mode == Mode::Move {
                // A move that meets an object: drop the profile where the tendon is, so the PD
                // brakes the rotor's momentum at once instead of driving it into the object.
                // The profile then starts again from rest and presses at the force cap.
                self.x_ref = x;
                self.v_ref = 0.0;
                self.a_ref = 0.0;
                self.impact = true;
                let b = 2.0 * 0.7 * sqrt(40_000.0 * (m + self.m_load));
                let f = clamp(DOB_GAIN * f_hat - b * v, -f_cap, f_cap);
                return MuscleOut { iq_ref: f / fpa, f_cmd: f, f_hat };
            }
            self.impact = true;
        }
        // Soft travel limits: a virtual wall 1 mm inside each end.
        let x_hi = p.spool_max * p.spool_r;
        let x_lo = p.spool_min * p.spool_r;
        let mut f = f_cmd;
        if x > x_hi - 0.001 && f > 0.0 {
            f = f.min(20_000.0 * (x_hi - x).max(0.0));
        }
        if x < x_lo + 0.001 && f < 0.0 {
            f = f.max(-20_000.0 * (x - x_lo).max(0.0));
        }
        let f = clamp(f, -f_cap, f_cap);
        MuscleOut { iq_ref: f / fpa, f_cmd: f, f_hat }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observer_reads_a_constant_tension() {
        // Motor held still by a tendon at 40 N: drive force 40 N, speed 0.
        let p = UnitParams::FINGER;
        let mut o = ForceObserver::default();
        let mut f = 0.0;
        for _ in 0..2000 {
            f = o.step(p.reflected_mass(), 0.0, 40.0, 5e-5);
        }
        assert!((f - 40.0).abs() < 0.5, "{f}");
    }

    #[test]
    fn force_cap_bounds_the_command() {
        let p = UnitParams::FINGER;
        let mut m = Muscle::new(p);
        let sp = Setpoint { mode: Mode::Impedance, x: 0.02, k: 1e6, f_max: 25.0, ..Default::default() };
        let o = m.step(&sp, 0.0, 0.0, 0.0, 30.0, 12.0, 5e-5);
        assert!((o.f_cmd - 25.0).abs() < 1e-3, "{}", o.f_cmd);
    }
}
