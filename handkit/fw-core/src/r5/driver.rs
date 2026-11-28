//! One HK-MD muscle driver: everything the RP2354A does except touching registers.
//!
//! `tick` runs once per 20 kHz PWM period with the ADC samples (taken at the PWM centre, low
//! sides on), the encoder frame and the RUN line, and returns the three duties. `on_setpoint`
//! takes the hub's command for this unit (1 kHz); `status` builds the reply.
//!
//! States: `Calibrate` (current-sense offsets, bridge off, 50 ms) -> `Align` (5 A on the d axis
//! at a fixed angle, 300 ms, gives the encoder-to-rotor offset) -> `Home` (release the tendon
//! at 2 N until the spool stops against its soft stop for 200 ms) -> `Ready`. Any fault ->
//! `Fault` (bridge off) until the hub sends clear. RUN low (e-stop loop open) disables the
//! bridge at once, in every state; the hub cuts 12 V in hardware too.
//!
//! Encoder: a frame that fails its CRC, reports a bad field, jumps from the tracker's
//! prediction or repeats while the rotor turns is not used. The bridge is off for that period
//! (no steering on an old angle) and the unit carries on at the next good frame; 20 bad
//! frames in a row latch `Fault::Encoder`.
//!
//! 12 V bus: from `V_FOLD` down to `V_FOLD_ZERO` the driving (motoring) current limit folds
//! back to zero, so a sagging bus sheds load instead of collapsing; braking current is not cut
//! (it lifts the bus). Under `V_MIN` the bridge is off and the unit rides through (flag
//! `UNDERVOLT`, no latched fault, no re-homing: the logic runs on the hub's 5 V) and resumes
//! above `V_RESUME`. A catch is not dropped by a sag.
//! No setpoint for 20 ms: the unit holds its tendon where it is at the hold cap (it does not
//! drop a held object), and reports `BUS_TIMEOUT`.

use super::UnitParams;
use super::encoder::{self, Tracker};
use super::foc::CurrentLoop;
use super::limits::Limits;
use super::math::{abs, clamp, wrap_2pi};
use super::muscle::{Mode, Muscle, Setpoint};

pub const F_PWM: f32 = 20_000.0;
pub const DT: f32 = 1.0 / F_PWM;
/// INA181A1 (gain 20) on 2 mOhm, 1.65 V reference, 12-bit ADC at 3.3 V: counts per amp.
pub const ADC_PER_AMP: f32 = 0.002 * 20.0 * 4095.0 / 3.3;
/// Bus voltage divider 100k / 10k.
pub const VBUS_PER_COUNT: f32 = 3.3 / 4095.0 * 11.0;
/// Instantaneous phase current trip, A.
pub const I_TRIP: f32 = 40.0;
/// Under-voltage foldback start and zero, ride-through threshold and resume, V. The DRV8300's
/// gate supply (GVDD tied to VM) works from 5 V and the 30 V MOSFETs are fully on at 7 V.
pub const V_FOLD: f32 = 10.0;
pub const V_FOLD_ZERO: f32 = 8.0;
pub const V_MIN: f32 = 7.0;
pub const V_RESUME: f32 = 7.5;
/// Bad encoder frames in a row before `Fault::Encoder`.
pub const ENC_BAD_MAX: u32 = 20;
/// Over-voltage trip. The bus rises above 12 V when units brake (regeneration): the driver
/// bay's chopper clamps at 15.0 V and `regen_limit` starts at `V_REGEN`. 18 V leaves the
/// DRV8300 (GVDD tied to VM, 20 V recommended, 21.5 V absolute) and the 30 V MOSFETs margin.
pub const V_MAX: f32 = 18.0;
/// Regeneration limit: above `V_REGEN` the braking (regenerative) q current is scaled down to
/// zero at `V_REGEN_ZERO`, and up to `I_DUMP` of d current burns the braking energy in the
/// copper instead of returning it to the bus.
pub const V_REGEN: f32 = 14.5;
pub const V_REGEN_ZERO: f32 = 16.5;
pub const I_DUMP: f32 = 20.0;
/// Vector current ceiling for the d-axis dump, A (under `I_TRIP` with margin).
pub const I_VECTOR_MAX: f32 = 36.0;
pub const BUS_TIMEOUT_TICKS: u32 = (0.020 * F_PWM) as u32;

/// NTC 10k B3950 to GND with a 10k pull-up: (ADC counts, deg C), counts falling.
const NTC: [(u16, f32); 18] = [
    (3740, -20.0), (3495, -10.0), (3156, 0.0), (2738, 10.0), (2278, 20.0), (1825, 30.0), (1419, 40.0), (1081, 50.0), (815, 60.0),
    (613, 70.0), (462, 80.0), (350, 90.0), (267, 100.0), (206, 110.0), (160, 120.0), (126, 130.0), (100, 140.0), (80, 150.0),
];

/// Regeneration limit (see `V_REGEN`): returns (id_ref, iq_ref). `w`: motor speed, rad/s.
pub fn regen_limit(iq_ref: f32, w: f32, vbus: f32) -> (f32, f32) {
    if vbus <= V_REGEN {
        return (0.0, iq_ref);
    }
    let k = clamp((V_REGEN_ZERO - vbus) / (V_REGEN_ZERO - V_REGEN), 0.0, 1.0);
    let braking = iq_ref * w < 0.0;
    let iq = if braking { iq_ref * k } else { iq_ref };
    let room = super::math::sqrt((I_VECTOR_MAX * I_VECTOR_MAX - iq * iq).max(0.0));
    let id = if braking { (I_DUMP * (1.0 - k)).min(room) } else { 0.0 };
    (id, iq)
}

pub fn ntc_celsius(raw: u16) -> f32 {
    if raw >= NTC[0].0 {
        return NTC[0].1;
    }
    for w in NTC.windows(2) {
        let (a, b) = (w[0], w[1]);
        if raw >= b.0 {
            return a.1 + (b.1 - a.1) * (a.0 - raw) as f32 / (a.0 - b.0) as f32;
        }
    }
    NTC[NTC.len() - 1].1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Calibrate = 0,
    Align = 1,
    Home = 2,
    Ready = 3,
    Fault = 4,
    Stopped = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Fault {
    None = 0,
    OverCurrent = 1,
    UnderVoltage = 2,
    OverVoltage = 3,
    Encoder = 4,
    OverTemp = 5,
    Align = 6,
}

/// Status flag bits.
pub mod flag {
    pub const IMPACT: u8 = 1 << 0;
    pub const SATURATED: u8 = 1 << 1;
    pub const DERATING: u8 = 1 << 2;
    pub const HOLD_CAP: u8 = 1 << 3;
    pub const BUS_TIMEOUT: u8 = 1 << 4;
    pub const RUN_LOW: u8 = 1 << 5;
    pub const HOMED: u8 = 1 << 6;
    /// Bus under `V_MIN`: bridge off, riding through.
    pub const UNDERVOLT: u8 = 1 << 7;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Samples {
    pub ia_raw: u16,
    pub ib_raw: u16,
    pub vbus_raw: u16,
    pub temp_raw: u16,
    pub enc: [u8; 3],
    /// RUN line from the hub (e-stop loop closed).
    pub run: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PwmOut {
    pub duty: [f32; 3],
    pub enable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    pub state: u8,
    pub flags: u8,
    pub fault: u8,
    /// Tendon excursion m, speed m/s, tension estimate N, q current A.
    pub x: f32,
    pub v: f32,
    pub f: f32,
    pub iq: f32,
    pub t_winding: f32,
    pub t_board: f32,
    pub vbus: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Driver {
    pub p: UnitParams,
    pub state: State,
    pub fault: Fault,
    pub cl: CurrentLoop,
    pub enc: Tracker,
    pub muscle: Muscle,
    pub lim: Limits,
    pub sp: Setpoint,
    /// Shunt offsets (counts).
    off_a: f32,
    off_b: f32,
    /// Encoder angle of electrical zero (rad mechanical).
    pub elec_zero: f32,
    /// Motor angle at the spool home (rad, multi-turn).
    pub home: f32,
    ticks: u32,
    phase_ticks: u32,
    still_ticks: u32,
    since_sp: u32,
    enc_bad_run: u32,
    /// Bus under `V_MIN` (ride-through), and periods spent there.
    pub undervolt: bool,
    pub undervolt_ticks: u32,
    /// Encoder frames not used (all causes).
    pub enc_rejects: u32,
    pub id: f32,
    pub iq: f32,
    pub vbus: f32,
    saturated: bool,
    acc_a: u32,
    acc_b: u32,
}

impl Driver {
    pub fn new(p: UnitParams) -> Self {
        Self {
            p,
            state: State::Calibrate,
            fault: Fault::None,
            cl: CurrentLoop::new(p.r_total(), p.l_total(), p.pole_pairs, p.ke(), DT, 2000.0),
            enc: Tracker::new(3000.0),
            muscle: Muscle::new(p),
            lim: Limits::new(&p, 35.0),
            sp: Setpoint::default(),
            off_a: 2048.0,
            off_b: 2048.0,
            elec_zero: 0.0,
            home: 0.0,
            ticks: 0,
            phase_ticks: 0,
            still_ticks: 0,
            since_sp: 0,
            enc_bad_run: 0,
            undervolt: false,
            undervolt_ticks: 0,
            enc_rejects: 0,
            id: 0.0,
            iq: 0.0,
            vbus: 0.0,
            saturated: false,
            acc_a: 0,
            acc_b: 0,
        }
    }

    /// Tendon excursion and speed from the encoder.
    pub fn x(&self) -> f32 {
        (self.enc.pos - self.home) / self.p.ratio * self.p.spool_r
    }
    pub fn v(&self) -> f32 {
        self.enc.vel / self.p.ratio * self.p.spool_r
    }

    pub fn on_setpoint(&mut self, sp: Setpoint, clear: bool) {
        self.sp = sp;
        self.since_sp = 0;
        if clear && self.state == State::Fault {
            self.fault = Fault::None;
            self.state = State::Calibrate;
            self.phase_ticks = 0;
            self.acc_a = 0;
            self.acc_b = 0;
            self.enc_bad_run = 0;
            self.enc.restart();
        }
    }

    /// Off for this period without a fault: current loop and motion profile restart from
    /// where the tendon is at the next period.
    fn coast(&mut self) -> PwmOut {
        self.cl.reset();
        self.muscle.reset_to(self.x(), self.v());
        self.id = 0.0;
        self.iq = 0.0;
        PwmOut { duty: [0.5; 3], enable: false }
    }

    fn trip(&mut self, f: Fault) -> PwmOut {
        self.fault = f;
        self.state = State::Fault;
        self.cl.reset();
        PwmOut { duty: [0.5; 3], enable: false }
    }

    pub fn tick(&mut self, s: &Samples) -> PwmOut {
        self.ticks = self.ticks.wrapping_add(1);
        self.phase_ticks += 1;
        self.since_sp = self.since_sp.saturating_add(1);
        self.vbus = s.vbus_raw as f32 * VBUS_PER_COUNT;
        self.lim.t_board = ntc_celsius(s.temp_raw);
        let enc_ok = self.enc.update(encoder::decode(s.enc), DT);
        self.enc_bad_run = if enc_ok { 0 } else { self.enc_bad_run + 1 };
        if !enc_ok {
            self.enc_rejects += 1;
        }
        // Low-side shunts: the amplifier output falls when current flows out of the phase into
        // the motor, so the sign is inverted.
        let ia = -(s.ia_raw as f32 - self.off_a) / ADC_PER_AMP;
        let ib = -(s.ib_raw as f32 - self.off_b) / ADC_PER_AMP;
        if !s.run {
            self.cl.reset();
            self.muscle.reset_to(self.x(), self.v());
            if self.state != State::Fault {
                self.state = State::Stopped;
            }
            return PwmOut { duty: [0.5; 3], enable: false };
        }
        if self.state == State::Stopped {
            self.state = State::Calibrate;
            self.phase_ticks = 0;
            self.acc_a = 0;
            self.acc_b = 0;
        }
        if self.state == State::Fault {
            return PwmOut { duty: [0.5; 3], enable: false };
        }
        if abs(ia) > I_TRIP || abs(ib) > I_TRIP || abs(ia + ib) > I_TRIP {
            return self.trip(Fault::OverCurrent);
        }
        if self.vbus > V_MAX {
            return self.trip(Fault::OverVoltage);
        }
        if self.enc_bad_run > ENC_BAD_MAX {
            return self.trip(Fault::Encoder);
        }
        if self.lim.t_board > 125.0 {
            return self.trip(Fault::OverTemp);
        }
        if self.vbus < V_MIN || (self.undervolt && self.vbus < V_RESUME) {
            self.undervolt = true;
            self.undervolt_ticks += 1;
            if self.state == State::Calibrate {
                return PwmOut { duty: [0.5; 3], enable: false };
            }
            return self.coast();
        }
        self.undervolt = false;
        if self.state != State::Calibrate && !enc_ok {
            // No steering on an angle that is not fresh and plausible.
            return self.coast();
        }
        let mech = self.enc.mech_angle();
        let theta_e = wrap_2pi((mech - self.elec_zero) * self.p.pole_pairs as f32);
        let w = self.enc.vel;
        match self.state {
            State::Calibrate => {
                self.acc_a += s.ia_raw as u32;
                self.acc_b += s.ib_raw as u32;
                if self.phase_ticks >= 1024 {
                    self.off_a = self.acc_a as f32 / self.phase_ticks as f32;
                    self.off_b = self.acc_b as f32 / self.phase_ticks as f32;
                    self.state = State::Align;
                    self.phase_ticks = 0;
                    self.cl.reset();
                }
                PwmOut { duty: [0.5; 3], enable: false }
            }
            State::Align => {
                // Lock the rotor at electrical angle 0 with 5 A on d; read where it sits.
                let o = self.cl.step(ia, ib, 0.0, 0.0, 5.0, 0.0, self.vbus);
                self.id = o.id;
                self.iq = o.iq;
                if self.phase_ticks >= (0.3 * F_PWM) as u32 {
                    let pp = self.p.pole_pairs as f32;
                    // mech angle of electrical zero, reduced to one electrical period.
                    self.elec_zero = wrap_2pi(mech * pp) / pp;
                    if abs(o.id - 5.0) > 2.0 {
                        return self.trip(Fault::Align);
                    }
                    self.state = State::Home;
                    self.phase_ticks = 0;
                    self.still_ticks = 0;
                    self.cl.reset();
                    self.home = self.enc.pos;
                    if self.p.closed_loop {
                        // Cable loop: zero where it stands (see `UnitParams::closed_loop`).
                        self.state = State::Ready;
                        self.muscle.reset_to(0.0, 0.0);
                    }
                }
                PwmOut { duty: o.duty, enable: true }
            }
            State::Home => {
                // Pay out at 2 N of tendon pull (the antagonist or the extension spring takes
                // the tendon to its soft stop), then call that spot zero.
                let iq_ref = -2.0 / self.p.force_per_amp();
                let o = self.cl.step(ia, ib, theta_e, w, 0.0, iq_ref, self.vbus);
                self.id = o.id;
                self.iq = o.iq;
                if abs(w) < 2.0 {
                    self.still_ticks += 1;
                } else {
                    self.still_ticks = 0;
                }
                if self.still_ticks > (0.2 * F_PWM) as u32 || self.phase_ticks > (3.0 * F_PWM) as u32 {
                    self.home = self.enc.pos;
                    self.state = State::Ready;
                    self.muscle.reset_to(0.0, 0.0);
                }
                PwmOut { duty: o.duty, enable: true }
            }
            State::Ready => {
                let mut sp = self.sp;
                if self.since_sp > BUS_TIMEOUT_TICKS && sp.mode != Mode::Off {
                    // Hold where we are, at no more than the hold cap.
                    sp = Setpoint { mode: Mode::Impedance, x: self.muscle.x_ref, k: 4000.0, b: 40.0, f_max: self.p.f_cap_hold, ..Default::default() };
                }
                if sp.mode == Mode::Off {
                    self.cl.reset();
                    self.muscle.reset_to(self.x(), self.v());
                    self.id = 0.0;
                    self.iq = 0.0;
                    return PwmOut { duty: [0.5; 3], enable: false };
                }
                let (x, v) = (self.x(), self.v());
                let f_now = self.muscle.obs.f_hat.max(0.0);
                let lim = self.lim.limit_iq(&self.p, self.id, self.iq, f_now, DT);
                let m = self.muscle.step(&sp, x, v, self.iq, lim, self.vbus, DT);
                let mut iq_cmd = clamp(m.iq_ref, -lim, lim);
                if iq_cmd * w >= 0.0 {
                    // Driving (or at rest): fold back on a sagging bus.
                    let k = clamp((self.vbus - V_FOLD_ZERO) / (V_FOLD - V_FOLD_ZERO), 0.0, 1.0);
                    iq_cmd *= k;
                }
                let (id_ref, iq_ref) = regen_limit(iq_cmd, w, self.vbus);
                let o = self.cl.step(ia, ib, theta_e, w, id_ref, iq_ref, self.vbus);
                self.id = o.id;
                self.iq = o.iq;
                self.saturated = o.saturated;
                PwmOut { duty: o.duty, enable: true }
            }
            State::Fault | State::Stopped => PwmOut { duty: [0.5; 3], enable: false },
        }
    }

    pub fn status(&self) -> Status {
        let mut flags = 0u8;
        if self.muscle.impact {
            flags |= flag::IMPACT;
        }
        if self.saturated {
            flags |= flag::SATURATED;
        }
        if self.lim.derate < 1.0 {
            flags |= flag::DERATING;
        }
        if self.lim.f_cap < self.p.f_cap_peak {
            flags |= flag::HOLD_CAP;
        }
        if self.since_sp > BUS_TIMEOUT_TICKS {
            flags |= flag::BUS_TIMEOUT;
        }
        if self.state == State::Stopped {
            flags |= flag::RUN_LOW;
        }
        if self.state == State::Ready {
            flags |= flag::HOMED;
        }
        if self.undervolt {
            flags |= flag::UNDERVOLT;
        }
        Status {
            state: self.state as u8,
            flags,
            fault: self.fault as u8,
            x: self.x(),
            v: self.v(),
            f: self.muscle.obs.f_hat.max(0.0),
            iq: self.iq,
            t_winding: self.lim.thermal.t_winding,
            t_board: self.lim.t_board,
            vbus: self.vbus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntc_table_reads_room_and_hot() {
        assert!((ntc_celsius(2048) - 25.0).abs() < 1.5, "{}", ntc_celsius(2048));
        assert!((ntc_celsius(350) - 90.0).abs() < 0.01);
        assert_eq!(ntc_celsius(4095), -20.0);
        assert_eq!(ntc_celsius(10), 150.0);
    }

    #[test]
    fn regen_limit_scales_braking_only() {
        assert_eq!(regen_limit(-20.0, 500.0, 12.0), (0.0, -20.0));
        // Driving (iq with w) is never touched.
        assert_eq!(regen_limit(20.0, 500.0, 16.0), (0.0, 20.0));
        let (id, iq) = regen_limit(-20.0, 500.0, 15.5);
        assert!((iq + 10.0).abs() < 1e-4, "{iq}");
        assert!((id - 10.0).abs() < 1e-4, "{id}");
        let (id, iq) = regen_limit(-34.0, 500.0, 17.0);
        assert_eq!(iq, 0.0);
        assert!((id - I_DUMP).abs() < 1e-4);
    }
}
