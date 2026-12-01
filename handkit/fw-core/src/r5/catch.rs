//! Catch controller on the hub: turns the policy's catch command (from the host, decided by the
//! simulator-trained policy) into the twelve unit setpoints, every 1 ms.
//!
//! Modes (`CatchMode`):
//! - `Track`: the host sends unit setpoints directly ([`super::link`] UNITS); passed through.
//! - `Preshape`: open the hand to `aperture` (0 closed .. 1 open), thumb in opposition, wrist
//!   held; flexors in `Move` at a moderate force cap; extensors keep their tendons taut.
//! - `Anticipate`: preshape now, then start closing at t_close = time of contact (`ttc`) minus
//!   the closure time the units can do (bang-bang estimate from the reflected mass and the
//!   peak force cap) minus the bus latency, so the fingers arrive as the ball does.
//! - `Hold`: every flexor in `Force` at `hold_n` tendon N (80 N default, about 10 N at the
//!   fingertip; the unit falls back to its hold cap after 1.5 s).
//! - `Open`: release (flexors back to 0, extensors pull open).
//! In `Anticipate` (closing phase) each flexor that reports an impact switches to the compliant
//! give: a soft `Impedance` round its current excursion for `give_s`, so the ball's energy goes
//! into the tendon spring and the damping instead of bouncing off a stiff finger, then `Hold`.

use super::driver::Status;
use super::driver::flag;
use super::math::{clamp, sqrt};
use super::muscle::{Mode, Setpoint};
use super::{EDC, EPL, FLEXOR_OF_FINGER, N_UNITS, OPP, params};

/// Finger tendon excursion for full flexion, m (MCP 90 + PIP 105 deg; actuator.json).
pub const X_FULL: f32 = 0.022;
/// Thumb (FPL) excursion for full flexion, m (assumed: 80 % of a finger).
pub const X_FULL_THUMB: f32 = 0.0176;
/// Opposition unit travel, m.
pub const X_OPP: f32 = 0.012;
/// Bus and control latency budget, s (one bus cycle + one FOC settle).
pub const LATENCY_S: f32 = 0.002;
/// Extensor tension while flexors work, N.
pub const EXT_TENSION: f32 = 3.0;
/// Contact force that also counts as an impact, N.
pub const CONTACT_N: f32 = 6.0;
/// Compliant give: stiffness N/m, damping N s/m.
pub const GIVE_K: f32 = 1500.0;
pub const GIVE_B: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum CatchMode {
    #[default]
    Track = 0,
    Preshape = 1,
    Anticipate = 2,
    Hold = 3,
    Open = 4,
}

impl CatchMode {
    pub fn from_u8(v: u8) -> CatchMode {
        match v {
            1 => CatchMode::Preshape,
            2 => CatchMode::Anticipate,
            3 => CatchMode::Hold,
            4 => CatchMode::Open,
            _ => CatchMode::Track,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatchCmd {
    pub mode: CatchMode,
    /// 0 closed .. 1 open (Preshape, and before the close in Anticipate).
    pub aperture: f32,
    /// Time to contact from when the command was received, s (Anticipate).
    pub ttc: f32,
    /// Closure to reach, 0..1 of full flexion (Anticipate: about the ball size).
    pub close_to: f32,
    /// Grip force per finger, tendon N (Hold, and after the give). Fingertip force is about
    /// 0.12 to 0.14 of it (curled index, review 2026-11-27 finding 6).
    pub hold_n: f32,
    /// Compliant give duration, s.
    pub give_s: f32,
}

impl Default for CatchCmd {
    fn default() -> Self {
        Self { mode: CatchMode::Track, aperture: 1.0, ttc: 0.0, close_to: 0.8, hold_n: 80.0, give_s: 0.04 }
    }
}

/// Where the controller is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Phase {
    #[default]
    Track = 0,
    Preshape = 1,
    Armed = 2,
    Closing = 3,
    Holding = 4,
    Open = 5,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FingerState {
    #[default]
    Free = 0,
    Giving = 1,
    Holding = 2,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Catch {
    pub cmd: CatchCmd,
    pub phase: Phase,
    /// Time since the command, s.
    pub t: f32,
    /// Planned close start, s after the command.
    pub t_close: f32,
    pub finger: [FingerState; 5],
    give_t: [f32; 5],
    give_x: [f32; 5],
}

/// Rest-to-rest time-optimal move of `dx` (m) with force `f` on reflected plus finger mass.
pub fn closure_time(dx: f32, f: f32, m: f32) -> f32 {
    if dx <= 0.0 || f <= 0.0 {
        return 0.0;
    }
    2.0 * sqrt(dx * m / f)
}

impl Catch {
    pub fn command(&mut self, cmd: CatchCmd, status: &[Status; N_UNITS]) {
        self.cmd = cmd;
        self.t = 0.0;
        self.finger = [FingerState::Free; 5];
        self.phase = match cmd.mode {
            CatchMode::Track => Phase::Track,
            CatchMode::Preshape => Phase::Preshape,
            CatchMode::Anticipate => Phase::Armed,
            CatchMode::Hold => Phase::Holding,
            CatchMode::Open => Phase::Open,
        };
        if cmd.mode == CatchMode::Hold {
            self.finger = [FingerState::Holding; 5];
        }
        // Close start: the slowest finger from its preshape to the target.
        let mut t_move: f32 = 0.0;
        for (k, &u) in FLEXOR_OF_FINGER.iter().enumerate() {
            let p = params(u);
            let full = if k == 0 { X_FULL_THUMB } else { X_FULL };
            let from = status[u].x.max(full * (1.0 - cmd.aperture));
            let dx = full * clamp(cmd.close_to, 0.0, 1.0) - from;
            t_move = t_move.max(closure_time(dx, 0.9 * p.f_cap_peak, p.reflected_mass() + 0.03));
        }
        self.t_close = (cmd.ttc - t_move - LATENCY_S).max(0.0);
    }

    /// One 1 ms step: unit statuses in, setpoints out. `track` holds the host's direct
    /// setpoints (used in `Track`, and for the wrist units in every mode).
    pub fn step(&mut self, dt: f32, status: &[Status; N_UNITS], track: &[Setpoint; N_UNITS]) -> [Setpoint; N_UNITS] {
        self.t += dt;
        let c = self.cmd;
        let mut out = *track;
        if self.phase == Phase::Track {
            return out;
        }
        if self.phase == Phase::Armed && self.t >= self.t_close {
            self.phase = Phase::Closing;
        }
        let ext = |f: f32| Setpoint { mode: Mode::Force, f, v: 0.0, f_max: 20.0, ..Default::default() };
        let open = self.phase == Phase::Open;
        for (k, &u) in FLEXOR_OF_FINGER.iter().enumerate() {
            let p = params(u);
            let full = if k == 0 { X_FULL_THUMB } else { X_FULL };
            // Held at up to the peak cap: the unit drops to its hold cap by itself after
            // `limits::HOLD_AFTER_S` (1.5 s), so a catch holds 8 to 12 N at the tip for over 1 s.
            let hold = Setpoint { mode: Mode::Force, f: c.hold_n.min(p.f_cap_peak), v: 0.3, f_max: p.f_cap_peak, ..Default::default() };
            out[u] = match (self.phase, self.finger[k]) {
                (Phase::Open, _) => Setpoint { mode: Mode::Move, x: 0.0, f_max: 20.0, ..Default::default() },
                (Phase::Preshape | Phase::Armed, _) => Setpoint { mode: Mode::Move, x: full * (1.0 - clamp(c.aperture, 0.0, 1.0)), f_max: 25.0, ..Default::default() },
                (Phase::Holding, _) => hold,
                (Phase::Closing, FingerState::Free) => {
                    let st = status[u];
                    if st.flags & flag::IMPACT != 0 || st.f > CONTACT_N {
                        self.finger[k] = FingerState::Giving;
                        self.give_t[k] = 0.0;
                        self.give_x[k] = st.x;
                    }
                    Setpoint { mode: Mode::Move, x: full * clamp(c.close_to, 0.0, 1.0), f_max: p.f_cap_peak, ..Default::default() }
                }
                (Phase::Closing, FingerState::Giving) => {
                    self.give_t[k] += dt;
                    if self.give_t[k] >= c.give_s {
                        self.finger[k] = FingerState::Holding;
                    }
                    Setpoint { mode: Mode::Impedance, x: self.give_x[k], k: GIVE_K, b: GIVE_B, f: 0.5 * c.hold_n, f_max: p.f_cap_peak, ..Default::default() }
                }
                (Phase::Closing, FingerState::Holding) => hold,
                (Phase::Track, _) => out[u],
            };
        }
        if self.phase == Phase::Closing && self.finger.iter().all(|f| *f == FingerState::Holding) {
            self.phase = Phase::Holding;
        }
        // Extensors: pull open in Open, keep taut otherwise.
        out[EDC] = if open { Setpoint { mode: Mode::Force, f: 15.0, v: 0.5, f_max: 25.0, ..Default::default() } } else { ext(EXT_TENSION) };
        out[EPL] = if open { Setpoint { mode: Mode::Force, f: 10.0, v: 0.5, f_max: 25.0, ..Default::default() } } else { ext(EXT_TENSION) };
        out[OPP] = Setpoint { mode: Mode::Move, x: if open { 0.0 } else { X_OPP * 0.8 }, f_max: 30.0, ..Default::default() };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statuses() -> [Status; N_UNITS] {
        [Status::default(); N_UNITS]
    }

    #[test]
    fn anticipate_waits_then_closes_in_time() {
        let st = statuses();
        let mut c = Catch::default();
        let cmd = CatchCmd { mode: CatchMode::Anticipate, aperture: 1.0, ttc: 0.150, close_to: 0.7, hold_n: 15.0, give_s: 0.04 };
        c.command(cmd, &st);
        // 0.7 x 22 mm at 0.9 x 75 N on 1.46 kg: about 32 ms, so the close starts near 116 ms.
        assert!(c.t_close > 0.10 && c.t_close < 0.13, "{}", c.t_close);
        let tr = [Setpoint::default(); N_UNITS];
        let mut closing_at = None;
        for i in 0..200 {
            let sp = c.step(0.001, &st, &tr);
            if closing_at.is_none() && sp[1].x > 0.01 {
                closing_at = Some(i);
            }
        }
        let k = closing_at.unwrap() as f32 * 0.001;
        assert!((k - c.t_close).abs() < 0.0015, "{k}");
    }

    #[test]
    fn impact_gives_then_holds() {
        let mut st = statuses();
        let mut c = Catch::default();
        c.command(CatchCmd { mode: CatchMode::Anticipate, ttc: 0.0, ..Default::default() }, &st);
        let tr = [Setpoint::default(); N_UNITS];
        c.step(0.001, &st, &tr);
        assert_eq!(c.phase, Phase::Closing);
        for u in FLEXOR_OF_FINGER {
            st[u].flags = flag::IMPACT;
            st[u].x = 0.01;
        }
        let sp = c.step(0.001, &st, &tr);
        assert_eq!(c.finger[1], FingerState::Giving);
        let sp2 = c.step(0.001, &st, &tr);
        assert_eq!(sp2[0].mode, Mode::Impedance);
        assert!((sp2[0].x - 0.01).abs() < 1e-6 && sp2[0].k == GIVE_K);
        let _ = sp;
        for _ in 0..50 {
            c.step(0.001, &st, &tr);
        }
        assert_eq!(c.phase, Phase::Holding);
        let sp3 = c.step(0.001, &st, &tr);
        assert_eq!(sp3[0].mode, Mode::Force);
        assert!(sp3[0].f <= params(0).f_cap_peak);
    }

    #[test]
    fn track_passes_host_setpoints() {
        let st = statuses();
        let mut c = Catch::default();
        let mut tr = [Setpoint::default(); N_UNITS];
        tr[9] = Setpoint { mode: Mode::Move, x: 0.004, ..Default::default() };
        let sp = c.step(0.001, &st, &tr);
        assert_eq!(sp[9], tr[9]);
    }
}
