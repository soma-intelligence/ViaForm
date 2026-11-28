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
/// Line stiffness at the spool, N/m: 0.7 mm UHMWPE 12-strand braid over about 0.3 m (CAD R5,
/// handkit/spec.json `tendon`), about 80 N/mm. Model value, the same as the SIL plant;
/// measured at bring-up (spool held, tendon pulled on a scale).
pub const LINE_K: f32 = 80_000.0;
/// The printed cycloid stage's compliance reflected to the tendon, N/m: the stage sits between
/// the rotor (where the encoder is) and the spool. 26.7 kN/m is what the earlier 20 kN/m
/// rotor-to-finger tendon model of the SIL (line plus stage) leaves once the line is taken out
/// at 80 kN/m; measured at bring-up with the line (spool held, then motor held).
pub const STAGE_K: f32 = 26_700.0;
/// Linear part of the chain from the rotor to the finger: line and stage in series, N/m
/// (20 kN/m). The plant and the observer's excursion correction use it with the spring law;
/// the law "at the spool" of the CAD (k_eff 5.3 N/mm) uses `LINE_K`.
pub const CHAIN_K: f32 = 1.0 / (1.0 / LINE_K + 1.0 / STAGE_K);

/// Series elastic law of one unit's tendon at the spool (R5 CAD, 2026-11-27,
/// docs/handkit/review/mechanics-r5-catch.md "Spring law for the firmware and the sim"):
/// a preloaded coil spring in series with the line. Spring stroke s = 0 below the preload,
/// then F = preload + k_spring s up to `f_solid`, where the spring is coil-bound and only the
/// line is left. With the line in series, at the spool (x = stretch past the slack):
/// - x up to preload / k_line: F = k_line x (line alone, the spring has not moved);
/// - then F = preload + k_eff (x - preload / k_line), k_eff = 1 / (1/k_spring + 1/k_line)
///   (5.3 N/mm for the flexors) up to `f_solid` (68 N);
/// - past it F = f_solid + k_line (x - x_solid) (coil bind, about 80 N/mm).
/// `k_spring` = 0: no spring (wrist, PRO, OPP and TAB loops: line only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeriesSpring {
    /// Spring rate, N/m (0 = no spring).
    pub k_spring: f32,
    /// Spring preload, N.
    pub preload: f32,
    /// Force at which the spring goes solid (coil bind), N; `f32::INFINITY` = no stop.
    pub f_solid: f32,
}

impl SeriesSpring {
    /// FDP x 4 and FPL: 1.1 mm music wire, 7.8 mm OD, 8.5 coils, 5.7 N/mm, 5 N preload,
    /// solid at 68 N (12 mm travel).
    pub const FLEXOR: SeriesSpring = SeriesSpring { k_spring: 5_700.0, preload: 5.0, f_solid: 68.0 };
    /// EDC extensor hood: 2 N/mm slack take-up spring, no solid stop in the useful range.
    pub const EXTENSOR: SeriesSpring = SeriesSpring { k_spring: 2_000.0, preload: 0.0, f_solid: f32::INFINITY };
    /// Wrist, PRO, OPP and TAB loops (and EPL): line only.
    pub const LINE: SeriesSpring = SeriesSpring { k_spring: 0.0, preload: 0.0, f_solid: f32::INFINITY };

    /// Law of unit `i` (0-based, `super::UNIT_NAMES` order).
    pub fn for_unit(i: usize) -> SeriesSpring {
        match i {
            0..=3 | 5 => SeriesSpring::FLEXOR,
            4 => SeriesSpring::EXTENSOR,
            _ => SeriesSpring::LINE,
        }
    }

    /// Default for a unit known only by its parameters: closed loops are line only, the
    /// others take the flexor law (the units that carry a spring are flexors but EDC).
    pub fn for_params(p: &UnitParams) -> SeriesSpring {
        if p.closed_loop { SeriesSpring::LINE } else { SeriesSpring::FLEXOR }
    }

    fn k_eff(&self, k_line: f32) -> f32 {
        if self.k_spring <= 0.0 { k_line } else { 1.0 / (1.0 / self.k_spring + 1.0 / k_line) }
    }

    /// Spool stretch past the slack at which the spring goes solid, m (INFINITY if never).
    pub fn x_solid(&self, k_line: f32) -> f32 {
        if self.k_spring <= 0.0 || !self.f_solid.is_finite() {
            return f32::INFINITY;
        }
        self.f_solid / k_line + (self.f_solid - self.preload) / self.k_spring
    }

    /// Tendon tension, N, at spool stretch `x` (m) past the slack, line stiffness `k_line`.
    pub fn force(&self, x: f32, k_line: f32) -> f32 {
        if x <= 0.0 || k_line <= 0.0 {
            return 0.0;
        }
        if self.k_spring <= 0.0 {
            return k_line * x;
        }
        let x1 = self.preload / k_line;
        if x <= x1 {
            return k_line * x;
        }
        let xs = self.x_solid(k_line);
        if x <= xs {
            self.preload + self.k_eff(k_line) * (x - x1)
        } else {
            self.f_solid + k_line * (x - xs)
        }
    }

    /// Spool stretch past the slack, m, at tension `f` (inverse of [`Self::force`]).
    pub fn stretch(&self, f: f32, k_line: f32) -> f32 {
        if f <= 0.0 || k_line <= 0.0 {
            return 0.0;
        }
        let line = f / k_line;
        if self.k_spring <= 0.0 || f <= self.preload {
            return line;
        }
        line + (f.min(self.f_solid) - self.preload) / self.k_spring
    }

    /// Local stiffness dF/dx at tension `f`, N/m.
    pub fn stiffness_at(&self, f: f32, k_line: f32) -> f32 {
        if self.k_spring <= 0.0 || f < self.preload || f >= self.f_solid { k_line } else { self.k_eff(k_line) }
    }
}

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
    /// Series elastic law of this unit's tendon (set per unit by the hub or the sim with
    /// [`SeriesSpring::for_unit`]; defaults from the parameters).
    pub spring: SeriesSpring,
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
        Self { p, x_ref: 0.0, v_ref: 0.0, a_ref: 0.0, obs: ForceObserver::default(), impact: false, f_int: 0.0, m_load: 0.03, spring: SeriesSpring::for_params(&p), last_sp: Setpoint::default() }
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
                // tension (series spring and line, `SeriesSpring`) so the finger, not the spool,
                // gets there.
                let stretch = self.spring.stretch(clamp(f_hat, 0.0, f_cap), CHAIN_K);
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
    fn flexor_spring_law_matches_the_cad() {
        let s = SeriesSpring::FLEXOR;
        // 5.3 N/mm in the spring range, 80 N/mm past coil bind at 68 N.
        let k = s.stiffness_at(30.0, LINE_K);
        assert!((k - 5_300.0).abs() < 50.0, "{k}");
        assert_eq!(s.stiffness_at(70.0, LINE_K), LINE_K);
        let xs = s.x_solid(LINE_K);
        assert!((s.force(xs, LINE_K) - 68.0).abs() < 1e-3);
        assert!((xs * 1000.0 - 11.9).abs() < 0.1, "{}", xs * 1000.0);
        // Continuous, monotonic, and stretch() inverts force().
        let mut last = 0.0;
        for i in 1..400 {
            let x = i as f32 * 5e-5;
            let f = s.force(x, LINE_K);
            assert!(f >= last);
            last = f;
            assert!((s.stretch(f, LINE_K) - x).abs() < 2e-6, "{x} {f}");
        }
        assert_eq!(SeriesSpring::for_unit(super::super::WFX), SeriesSpring::LINE);
        assert_eq!(SeriesSpring::for_unit(super::super::EDC), SeriesSpring::EXTENSOR);
        assert_eq!(SeriesSpring::for_unit(5), SeriesSpring::FLEXOR);
        assert!((SeriesSpring::LINE.force(1e-3, LINE_K) - 80.0).abs() < 1e-3);
    }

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
