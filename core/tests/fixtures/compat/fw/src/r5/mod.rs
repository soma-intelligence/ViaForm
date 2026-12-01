//! SPEC revision R5: twelve "muscle units" (2207 BLDC + 6:1 cycloid + tendon spool + MT6701
//! encoder), each driven by its own HK-MD driver (RP2354A, FOC at 20 kHz), all chained on one
//! RS-485 bus to the HK-HUB (Pico 2 in the elbow cap), which talks to the host over USB.
//!
//! - [`math`]: no_std f32 helpers (sin/cos, sqrt).
//! - [`foc`]: Clarke/Park, space-vector PWM, the dq current loop.
//! - [`encoder`]: MT6701 SSI frame decode, multi-turn tracker, speed estimate.
//! - [`limits`]: tendon force caps, I2t, winding thermal model and derating.
//! - [`muscle`]: spool position / impedance / force control, series-elastic force estimate.
//! - [`driver`]: one HK-MD: 20 kHz current tick + 1 kHz control tick, faults, e-stop (RUN).
//! - [`bus`]: hub <-> driver RS-485 frames (setpoints broadcast, status replies).
//! - [`catch`]: catch modes (track, preshape, anticipatory close, compliant give, hold).
//! - [`hub`]: the HK-HUB 1 kHz loop: host link, catch controller, bus, supply budget.
//! - [`link`]: host <-> hub USB protocol v5.
//! - [`slot`]: driver-side reply timing (RX timeout timestamp, TIMER alarms, cost model).
//! - [`plant`]: muscle-unit plant model (motor, cycloid, spool, tendon, finger) for tests and
//!   the simulator.
//!
//! The R3 modules (servo bus, `Firmware`) are kept unchanged beside this one so the simulator
//! keeps building; R5 code is all in this tree. Numbers: `handkit/actuator.json`.

pub mod bus;
pub mod catch;
pub mod driver;
pub mod encoder;
pub mod foc;
pub mod hub;
pub mod ident;
pub mod limits;
pub mod link;
pub mod math;
pub mod muscle;
pub mod plant;
pub mod slot;

/// Muscle units, bus addresses 1..=12 (index = address - 1).
pub const N_UNITS: usize = 12;
/// Firmware version (major << 8 | minor) for R5.
pub const FW_VERSION: u16 = 0x0500;

/// Unit names, SPEC 4T order: four finger flexors, the extensor (whiffletree), thumb flexor,
/// thumb extensor, opposition, wrist flexion, wrist deviation, pronation, then the thumb's
/// second motorised axis (abduction, added 2026-11-27 as address 12 so addresses 1 to 11 keep
/// their units).
pub const UNIT_NAMES: [&str; N_UNITS] = ["FDP2", "FDP3", "FDP4", "FDP5", "EDC", "FPL", "EPL", "OPP", "WFX", "WDV", "PRO", "TAB"];

/// Fingers of the catch controller (thumb, index, middle, ring, little) -> flexor unit index.
pub const FLEXOR_OF_FINGER: [usize; 5] = [5, 0, 1, 2, 3];
/// Extensor unit (common to the four fingers).
pub const EDC: usize = 4;
pub const EPL: usize = 6;
pub const OPP: usize = 7;
pub const WFX: usize = 8;
pub const WDV: usize = 9;
pub const PRO: usize = 10;
/// Thumb abduction (second thumb axis): a finger-type unit (8.5 mm spool).
pub const TAB: usize = 11;

/// Electrical, mechanical and thermal constants of one muscle unit. Source: actuator.json
/// (vendor-verified motor numbers; inertia, Kt from KV, inductance and thermal numbers are
/// estimates to be measured at bring-up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitParams {
    /// Motor KV, rpm per volt (vendor).
    pub kv: f32,
    pub pole_pairs: u8,
    /// Phase resistance, ohm (half the 50 mOhm interphase value).
    pub r_phase: f32,
    /// Phase inductance, H (estimate, not on the vendor page).
    pub l_phase: f32,
    /// Lead resistance and inductance per phase between the driver (in the elbow cap) and the
    /// motor: at most 0.25 m of 18 AWG plus the crimp, ohm and H. Counts for the current loop
    /// and the bus, not for the winding temperature.
    pub r_lead: f32,
    pub l_lead: f32,
    /// Rotor inertia, kg m2 (estimate).
    pub j_rotor: f32,
    /// Cycloid ratio and efficiency (model).
    pub ratio: f32,
    pub eta: f32,
    /// Spool radius, m.
    pub spool_r: f32,
    /// Phase current limits, A: peak (I2t budget, `limits::I2T_PEAK_S` at the peak) and
    /// continuous.
    pub i_peak: f32,
    pub i_cont: f32,
    /// Tendon force caps, N: peak and hold (sustained grip).
    pub f_cap_peak: f32,
    pub f_cap_hold: f32,
    /// Winding thermal model: resistance to ambient K/W, capacity J/K; derate from `t_warn`
    /// to zero current at `t_max`, deg C.
    pub r_th: f32,
    pub c_th: f32,
    pub t_warn: f32,
    pub t_max: f32,
    /// Spool travel limits, rad (0 = home against the soft stop; positive = pull).
    pub spool_min: f32,
    pub spool_max: f32,
    /// Antagonist cable loop (wrist and pronation): no soft stop to home against. The unit
    /// takes its zero where it stands after the electrical alignment (the joint held at its
    /// neutral in the bring-up jig, or the hand at rest), with travel on both sides.
    pub closed_loop: bool,
}

impl UnitParams {
    /// Finger and thumb units: 8.5 mm spool.
    pub const FINGER: UnitParams = UnitParams {
        kv: 1855.0,
        pole_pairs: 7,
        r_phase: 0.025,
        l_phase: 6.0e-6,
        r_lead: 0.006,
        l_lead: 0.25e-6,
        j_rotor: 2.3e-6,
        ratio: 6.0,
        eta: 0.85,
        spool_r: 0.0085,
        i_peak: 34.0,
        i_cont: 12.0,
        f_cap_peak: 90.0,
        f_cap_hold: 40.0,
        r_th: 10.0,
        c_th: 14.0,
        t_warn: 90.0,
        t_max: 120.0,
        spool_min: -0.05,
        // Full finger excursion (catch::X_FULL, 22 mm) plus the series spring and line stretch
        // at the peak cap (muscle::SeriesSpring::FLEXOR at 90 N on CHAIN_K: 15.8 mm) plus the
        // 1 mm soft wall: 38.8 mm, 4.6 rad on the 8.5 mm spool. The CAD spool takes 0.97 turn
        // (6.1 rad, docs/handkit/cad/checks.json tendons.spool_turns, FDP3), so the limit is
        // the firmware's. At 3.2 rad the spring ate the travel and a held catch stalled at 58 N.
        spool_max: 4.6,
        closed_loop: false,
    };
    /// Wrist and pronation units: 6 mm spool.
    /// Wrist travel: -60 .. +68 deg on a 14 mm pulley is about +-16 mm of loop, +-2.7 spool rad;
    /// +-3.5 rad leaves margin (pronation +-80 deg on the same spool).
    pub const WRIST: UnitParams = UnitParams { spool_r: 0.006, f_cap_peak: 120.0, f_cap_hold: 50.0, spool_min: -3.5, spool_max: 3.5, closed_loop: true, ..UnitParams::FINGER };

    /// Electrical resistance and inductance seen by the bridge per phase (motor + lead).
    pub fn r_total(&self) -> f32 {
        self.r_phase + self.r_lead
    }
    pub fn l_total(&self) -> f32 {
        self.l_phase + self.l_lead
    }
    /// Torque constant in the amplitude-invariant dq frame, N m per A of iq (8.27 / KV).
    pub fn kt(&self) -> f32 {
        8.27 / self.kv
    }
    /// Tendon force per amp of iq at the spool, N/A.
    pub fn force_per_amp(&self) -> f32 {
        self.kt() * self.ratio * self.eta / self.spool_r
    }
    /// Motor inertia reflected to the tendon, kg (rotor x 1.25 for the cam and discs).
    pub fn reflected_mass(&self) -> f32 {
        let n = self.ratio / self.spool_r;
        self.j_rotor * 1.25 * n * n
    }
    /// Back-EMF constant, V per rad/s mechanical, line-to-neutral peak (dq frame).
    pub fn ke(&self) -> f32 {
        self.kt() * 2.0 / 3.0
    }
}

/// Design impact load on a flexor tendon, N: the peak of a full-speed closure into a rigid
/// object (the rotor's momentum on the series tendon, over the 90 N current cap because no
/// current can stop it), measured in `tests/r5_loop.rs` up to 2 x the estimated rotor
/// inertia, rounded up. The tendon, its knots, the spool pin and the stage are sized for it
/// with a factor 2 (docs/handkit/fea/load_cases-input.json).
pub const F_IMPACT_DESIGN: f32 = 170.0;

/// Parameters of unit `i` (0-based).
pub fn params(i: usize) -> UnitParams {
    if (WFX..=PRO).contains(&i) { UnitParams::WRIST } else { UnitParams::FINGER }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_numbers_match_actuator_json() {
        let f = UnitParams::FINGER;
        // actuator.json: 80.2 N at 30 A on the 8.5 mm spool.
        assert!((f.force_per_amp() * 30.0 - 80.2).abs() < 0.5, "{}", f.force_per_amp() * 30.0);
        assert!((f.reflected_mass() - 1.43).abs() < 0.05, "{}", f.reflected_mass());
        assert!(params(10).spool_r < params(0).spool_r);
        assert_eq!(params(TAB), UnitParams::FINGER);
        assert_eq!(UNIT_NAMES[TAB], "TAB");
        assert_eq!(UNIT_NAMES[FLEXOR_OF_FINGER[0]], "FPL");
    }
}
