//! Blade optimiser (spec 4.7): differential evolution with integer and categorical variables,
//! one seeded run per blade count and objective weight, rayon over the population and over the
//! runs, then a Nelder-Mead refine of the continuous variables.
//!
//! Design vector `x` (indices `IX_*`, bounds in `Bounds`, SI units):
//!
//! | index | variable | kind | default range |
//! |---|---|---|---|
//! | 0 | blade count B | integer | 2 to 6 |
//! | 1 | diameter D, m | real | 0.110 to 0.1318 (frame disc) |
//! | 2..6 | chord law c/R, Bezier control values P0..P3 over t = (r - rh)/(R - rh) | real | see `Bounds::frame` |
//! | 6..10 | twist law, deg, Bezier control values P0..P3 | real | see `Bounds::frame` |
//! | 10 | root airfoil (index in `PolarSet::names()`) | categorical | all |
//! | 11 | tip airfoil | categorical | all |
//! | 12 | t/c at the root | real | 0.06 to 0.12 |
//! | 13 | t/c at the tip | real | 0.06 to 0.12 |
//! | 14 | tip sweep, deg | real | 0 to 35 |
//! | 15 | tip rake, m | real | -3e-3 to +3e-3 |
//! | 16 | azimuth modulation amplitude, rad | real | 0 to 0.25 |
//! | 17 | hub t/c `tc_hub` (ruling R14) | real | 0.20 to 0.45 |
//! | 18 | hub thickening ramp end r/R `hub_ramp_end` (R14) | real | 0.30 to 0.50 |
//!
//! Fixed: hub radius 6.5 mm (the 13 mm hub of `loft`), sweep and rake start at r/R 0.85 (as the
//! 51466), root chord floor `Blade::DEFAULT_ROOT_CHORD_MIN` (R12, R14). Categorical variables are
//! integers to the optimiser: an index has no order, but DE mutation only needs a value to round,
//! and every index is reachable with the same probability (each integer owns a unit interval,
//! see `de`). The azimuth amplitude feeds `modulated_azimuths`, which keeps even spacing for
//! B <= 3 (ruling R5) and always returns a balanced rotor.
//!
//! Chord and twist ranges (physical sense, and the identified 51466 inside, test
//! `identified_51466_inside_bounds_and_reproduced`; its values are P = (0.070, 0.102, 0.159,
//! 0.046) for c/R and (72.8, 22.3, 26.4, 17.8) deg for twist):
//! - c/R: P0 and P1, P2 from 0.03 to 0.40 (root and mid span; real 5 inch blades peak near
//!   c/R 0.25, 0.40 leaves room for wide quiet blades), P3 (the tip) from 0.02 to 0.20.
//! - twist: P0 (at the hub, r/R about 0.1) 20 to 80 deg (a 4.7 in pitch is 71 deg there), P1
//!   5 to 60, P2 5 to 50, P3 (tip) 0 to 30 deg (pitch/diameter about 0 to 1.8).
//!
//! Evaluation (`evaluate`), every failure an infeasible design, never a panic:
//! - hover: `motor::hover`, the rotor solved to `HOVER_THRUST_N` per motor by `rpm_for_thrust`,
//!   battery side electrical power on the pack; Err (thrust out of reach, throttle above 1,
//!   pack limit) is the violation "hover".
//! - full throttle on the same motor, pack and air: thrust at least the identified 51466's
//!   (computed once in `Context`).
//! - structure (`structure::check_result` at the full throttle point) passes in at least one of
//!   PA66-GF30, PA-CF FDM, PC (tried in that order; the first pass is reported).
//! - tip Mach below 0.6 (the larger of hover and full throttle).
//! - hub overlap <= 0 and imbalance below 1e-9.
//! - no hover station with an `extrapolated` polar lookup beyond r/R 0.3.
//! - loft guards (ruling R15): `loft::frame_fit_rotor` builds the rings without meshing and
//!   returns Err on a self-intersecting ring or less than 0.2 mm between blades; its `ok` (the
//!   6.8 mm band over the hub base and radius 65.9 mm) is a constraint only when
//!   `Context::frame_fit` is true (false for the diameter sensitivity, which widens the bounds).
//! - noise: single rotor hover `Spectrum` A-weighted at 1 m and 10 m, theta 135 deg (45 deg below
//!   the disc, the observer of the baseline numbers: identified 51466 67.2 dBA at 1 m), with the
//!   R10/R11 stall and low-Re broadband shares reported, the dBA unchanged; also full throttle
//!   at 1 m (reported, not in the objective). Inside the loop the acoustics run at 256 samples,
//!   10 harmonics, 6 chordwise thickness panels, and only for designs with no violation (the
//!   score of an infeasible design does not use it); `refine_final` re-runs the picked design at
//!   full settings (1024 samples, 20 harmonics, 16 panels, noise always).
//!
//! Scalar objective (ruling R16; spec: weighted sum of hover power and hover dBA), for weight w:
//!   J = w P_hover / P_ref + (1 - w) 10^((dBA_1m - dBA_ref) / 20)
//! with P_ref and dBA_ref from the identified 51466 hover in `Context`, so both terms are 1 at
//! the baseline and the noise term is a sound pressure ratio (a dB difference keeps its meaning
//! across designs). An infeasible design scores J = 1e6 + the sum of its normalised violations:
//! it ranks after every feasible design and the search still moves toward feasibility.
//! Violations (each 0 when met): thrust shortfall 1 - T/T_ref; structure, for the best material,
//! the sum of max(0, 1 - SF/2), max(0, deflection/0.05 - 1), max(0, 1 - margin/0.10),
//! max(0, 1 - k/0.25) (plus 1 if it still does not pass); tip Mach M/0.6 - 1; hub overlap over
//! the hub circumference; imbalance; the share of outboard hover stations extrapolated; frame
//! band excess in mm; 1 for a loft guard or full throttle Err, 5 for a hover Err (the structure
//! and thrust terms cannot be computed then).

use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use super::acoustics::{spectrum_with, NoiseOptions, Observer, Spectrum, ThicknessModel, DEFAULT_SAMPLES};
use super::bemt::{BemtOptions, Performance};
use super::blade::{gemfan_51466_identified, modulated_azimuths, Bezier4, Blade, Rotor};
use super::loft::{frame_fit_rotor, FrameFit, HUB_RADIUS_MM};
use super::motor::{full_throttle, hover, Motor, OperatingPoint, Pack, Supply};
use super::polar::PolarSet;
use super::structure::{self, check_result, Material, StructureReport, MIN_CAMPBELL_MARGIN, MIN_FLUTTER_K, MIN_SAFETY_FACTOR, MAX_TIP_DEFLECTION};
use super::{Air, FRAME_MAX_DIAMETER_M};

/// Blade count.
pub const IX_BLADES: usize = 0;
/// Diameter, m.
pub const IX_DIAMETER: usize = 1;
/// First of the four chord control values (c/R).
pub const IX_CHORD: usize = 2;
/// First of the four twist control values (deg).
pub const IX_TWIST: usize = 6;
pub const IX_AIRFOIL_ROOT: usize = 10;
pub const IX_AIRFOIL_TIP: usize = 11;
pub const IX_TC_ROOT: usize = 12;
pub const IX_TC_TIP: usize = 13;
pub const IX_SWEEP: usize = 14;
pub const IX_RAKE: usize = 15;
pub const IX_AZ_AMP: usize = 16;
pub const IX_TC_HUB: usize = 17;
pub const IX_HUB_RAMP_END: usize = 18;
/// Length of the design vector.
pub const N_VARS: usize = 19;

/// r/R where sweep and rake start (fixed, as the 51466).
pub const TIP_START: f64 = 0.85;
/// Tip Mach limit.
pub const MAX_TIP_MACH: f64 = 0.6;
/// Stations beyond this r/R must not be extrapolated at hover.
pub const EXTRAPOLATION_FREE_FROM: f64 = 0.3;
/// Materials tried by the structure constraint, in order.
pub const MATERIALS: [Material; 3] = [structure::PA66_GF30, structure::PA_CF_FDM, structure::PC];
/// DE scale factor and crossover rate (DE/rand/1/bin, Storn and Price 1997).
pub const DE_F: f64 = 0.6;
pub const DE_CR: f64 = 0.9;
/// Score floor of an infeasible design.
pub const INFEASIBLE: f64 = 1e6;
/// Default DE generations and population for a full `prop5` run (see the task 10 report for
/// the run time estimate) and Nelder-Mead evaluations per run.
pub const DEFAULT_GENERATIONS: usize = 150;
pub const DEFAULT_POP: usize = 60;
pub const DEFAULT_NM_EVALS: usize = 300;
/// Default weights of the Pareto scan (w on power, 1 - w on noise).
pub const DEFAULT_WEIGHTS: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// Design variable bounds (inclusive). Integer and categorical ranges are inclusive index
/// ranges.
#[derive(Clone, Debug, PartialEq)]
pub struct Bounds {
    pub blades: (usize, usize),
    /// m.
    pub diameter: (f64, f64),
    /// c/R control values P0..P3.
    pub chord: [(f64, f64); 4],
    /// Twist control values P0..P3, deg.
    pub twist: [(f64, f64); 4],
    /// Airfoil index range (both root and tip).
    pub airfoils: (usize, usize),
    /// t/c at root and tip.
    pub tc: (f64, f64),
    pub sweep_deg: (f64, f64),
    /// m.
    pub rake: (f64, f64),
    /// rad.
    pub az_amp: (f64, f64),
    pub tc_hub: (f64, f64),
    pub hub_ramp_end: (f64, f64),
}

impl Bounds {
    /// The default bounds: inside the drone5 frame, every airfoil of a set of `n_airfoils`.
    pub fn frame(n_airfoils: usize) -> Bounds {
        Bounds {
            blades: (2, 6),
            diameter: (0.110, FRAME_MAX_DIAMETER_M),
            chord: [(0.03, 0.40), (0.03, 0.40), (0.03, 0.40), (0.02, 0.20)],
            twist: [(20.0, 80.0), (5.0, 60.0), (5.0, 50.0), (0.0, 30.0)],
            airfoils: (0, n_airfoils.saturating_sub(1)),
            tc: (0.06, 0.12),
            sweep_deg: (0.0, 35.0),
            rake: (-3e-3, 3e-3),
            az_amp: (0.0, 0.25),
            tc_hub: (0.20, 0.45),
            hub_ramp_end: (0.30, 0.50),
        }
    }

    /// `(lo, hi, int_mask)` over the design vector. The airfoil range is cut to `n_airfoils`.
    pub fn vectors(&self, n_airfoils: usize) -> (Vec<f64>, Vec<f64>, Vec<bool>) {
        let af = (self.airfoils.0.min(n_airfoils.saturating_sub(1)), self.airfoils.1.min(n_airfoils.saturating_sub(1)));
        let mut r: Vec<(f64, f64, bool)> = vec![(self.blades.0 as f64, self.blades.1 as f64, true), (self.diameter.0, self.diameter.1, false)];
        r.extend(self.chord.iter().map(|&(a, b)| (a, b, false)));
        r.extend(self.twist.iter().map(|&(a, b)| (a, b, false)));
        r.push((af.0 as f64, af.1 as f64, true));
        r.push((af.0 as f64, af.1 as f64, true));
        for b in [self.tc, self.tc, self.sweep_deg, self.rake, self.az_amp, self.tc_hub, self.hub_ramp_end] {
            r.push((b.0, b.1, false));
        }
        debug_assert_eq!(r.len(), N_VARS);
        (r.iter().map(|v| v.0).collect(), r.iter().map(|v| v.1).collect(), r.iter().map(|v| v.2).collect())
    }
}

/// Acoustic settings of one fidelity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseSettings {
    pub options: NoiseOptions,
    /// Chordwise thickness panels.
    pub chord_pts: usize,
    /// Compute the noise of infeasible designs too.
    pub always: bool,
}

impl NoiseSettings {
    /// Inside the loop: 256 samples, 10 harmonics, 6 panels, feasible designs only.
    pub fn fast() -> NoiseSettings {
        NoiseSettings { options: NoiseOptions { harmonics: 10, tonal_samples: 256, ..NoiseOptions::default() }, chord_pts: 6, always: false }
    }

    /// The picked design: 1024 samples, 20 harmonics, 16 panels, always.
    pub fn full() -> NoiseSettings {
        NoiseSettings { options: NoiseOptions { harmonics: 20, tonal_samples: DEFAULT_SAMPLES, ..NoiseOptions::default() }, chord_pts: 16, always: true }
    }
}

/// One evaluated design.
#[derive(Clone, Debug)]
pub struct Design {
    /// The design vector, integers rounded and every value inside the bounds.
    pub x: Vec<f64>,
    pub rotor: Rotor,
    /// Hover at `HOVER_THRUST_N` on the pack. NaN numbers and no loads when hover failed (see
    /// `violations`).
    pub hover: OperatingPoint,
    /// Full throttle on the pack, NaN when it failed or was not reached.
    pub full: OperatingPoint,
    /// Single rotor hover dBA at 1 m and 10 m, theta 135 deg. NaN when not computed (an
    /// infeasible design in the loop, or hover failed).
    pub dba_1m: f64,
    pub dba_10m: f64,
    /// Full throttle dBA at 1 m (reported, not in the objective).
    pub dba_full_1m: f64,
    /// Hover 1 m broadband stall and low-Re shares (rulings R10, R11).
    pub stall_share: f64,
    pub low_re_share: f64,
    /// Structure report of the first passing material, else of the least violating one.
    pub structure: StructureReport,
    /// Name of the passing material, None when none passes.
    pub material: Option<&'static str>,
    /// Frame fit from the loft rings, None when the loft guard failed.
    pub frame: Option<FrameFit>,
    pub feasible: bool,
    /// Sum of the normalised violations, 0 when feasible.
    pub violation: f64,
    /// Every nonzero violation by name.
    pub violations: Vec<(&'static str, f64)>,
    /// Weight of the run that found it (NaN from `evaluate`).
    pub weight: f64,
}

impl Design {
    /// The scalar objective of this design for weight `w`.
    pub fn objective(&self, w: f64, ctx: &Context) -> f64 {
        score(self.feasible, self.violation, self.hover.elec_power, self.dba_1m, w, ctx)
    }
}

/// Everything an evaluation needs, built once.
pub struct Context {
    pub polars: PolarSet,
    pub airfoils: PathBuf,
    pub motor: Motor,
    pub supply: Supply,
    pub air: Air,
    pub bemt: BemtOptions,
    pub bounds: Bounds,
    /// Frame band and disc as a constraint (true by default; false for the diameter sensitivity).
    pub frame_fit: bool,
    /// Loft resolution of the ring guards (spanwise rings, chordwise points per side).
    pub loft_res: (usize, usize),
    /// Nelder-Mead evaluations per run in `pareto`.
    pub nm_evals: usize,
    pub fast: NoiseSettings,
    pub full: NoiseSettings,
    thick_fast: ThicknessModel,
    thick_full: ThicknessModel,
    /// The identified 51466 (`gemfan_51466_identified`).
    pub baseline: Rotor,
    /// Its hover battery power on the pack, W (P_ref).
    pub ref_hover_power: f64,
    /// Its hover dBA at 1 m, 135 deg, loop settings (dBA_ref).
    pub ref_dba_1m: f64,
    /// Its full throttle thrust on the pack, N (the thrust floor).
    pub ref_full_thrust: f64,
}

impl Context {
    /// XING2 2306 1755KV on the 6S 21700 pack shared by the four motors of the quad (R21: hover
    /// and full throttle sag the pack with all four motors' current), sea level air, default
    /// BEMT, frame bounds, frame fit on. The baseline is identified (on the single-motor 24 V
    /// bench supply) and its hover and full throttle are evaluated once here on the same shared
    /// pack as every design, so the full-thrust floor compares like with like.
    pub fn new(polars: PolarSet, airfoils: &Path) -> Result<Context, String> {
        let motor = Motor::xing2_2306_1755();
        let supply = Supply::Pack(Pack::six_s_21700());
        let air = Air::sea_level();
        let bemt = BemtOptions::default();
        let (baseline, _) = gemfan_51466_identified(&polars, &motor, &air, &bemt)?;
        let names = polars.names().to_vec();
        let (fast, full) = (NoiseSettings::fast(), NoiseSettings::full());
        let thick_fast = ThicknessModel::with_names(&baseline, airfoils, &names, fast.chord_pts)?;
        let thick_full = ThicknessModel::with_names(&baseline, airfoils, &names, full.chord_pts)?;
        let h = hover(&baseline, &polars, &motor, &supply, &air, &bemt).map_err(|e| format!("baseline hover: {e}"))?;
        let f = full_throttle(&baseline, &polars, &motor, &supply, &air, &bemt).map_err(|e| format!("baseline full throttle: {e}"))?;
        let obs = Observer { distance: 1.0, theta: 135f64.to_radians() };
        let s = spectrum_with(&baseline, &h.perf, &thick_fast, &air, &obs, &fast.options);
        Ok(Context {
            bounds: Bounds::frame(names.len()),
            polars,
            airfoils: airfoils.to_path_buf(),
            motor,
            supply,
            air,
            bemt,
            frame_fit: true,
            loft_res: (16, 16),
            nm_evals: DEFAULT_NM_EVALS,
            fast,
            full,
            thick_fast,
            thick_full,
            baseline,
            ref_hover_power: h.elec_power,
            ref_dba_1m: s.dba,
            ref_full_thrust: f.perf.thrust,
        })
    }
}

impl Context {
    /// The identified 51466 evaluated at full acoustic settings (`refine_final`), the
    /// like-for-like reference for a design from `refine_final` (Task 12 tables).
    pub fn baseline_full_settings(&self) -> Design {
        refine_final(&evaluate(&encode(&self.baseline), self), self)
    }
}

/// The design vector of a rotor built from Bezier laws. The azimuth amplitude is not
/// recoverable from the azimuths: 0 is written. So this is the inverse of the decoding in
/// `evaluate` only for evenly spaced rotors (every B <= 3 rotor, and B >= 4 with even spacing);
/// for a modulated rotor with B >= 4 the decoded rotor is the even one.
pub fn encode(rotor: &Rotor) -> Vec<f64> {
    let b = &rotor.blade;
    let mut x = vec![0.0; N_VARS];
    x[IX_BLADES] = rotor.blade_count() as f64;
    x[IX_DIAMETER] = 2.0 * b.radius;
    x[IX_CHORD..IX_CHORD + 4].copy_from_slice(&b.chord.0);
    x[IX_TWIST..IX_TWIST + 4].copy_from_slice(&b.twist.0);
    x[IX_AIRFOIL_ROOT] = b.airfoil_root as f64;
    x[IX_AIRFOIL_TIP] = b.airfoil_tip as f64;
    x[IX_TC_ROOT] = b.tc_root;
    x[IX_TC_TIP] = b.tc_tip;
    x[IX_SWEEP] = b.sweep_deg;
    x[IX_RAKE] = b.rake;
    x[IX_AZ_AMP] = 0.0;
    x[IX_TC_HUB] = b.tc_hub;
    x[IX_HUB_RAMP_END] = b.hub_ramp_end;
    x
}

/// Rounds the integers and clamps every value into `[lo, hi]`.
fn snap(x: &[f64], lo: &[f64], hi: &[f64], int_mask: &[bool]) -> Vec<f64> {
    x.iter()
        .enumerate()
        .map(|(i, &v)| {
            let v = if int_mask[i] { v.round() } else { v };
            v.clamp(lo[i], hi[i])
        })
        .collect()
}

/// The rotor of a (snapped) design vector.
fn decode(x: &[f64]) -> Rotor {
    let b = x[IX_BLADES].round().max(1.0) as usize;
    let radius = 0.5 * x[IX_DIAMETER];
    let ctl = |i: usize| [x[i], x[i + 1], x[i + 2], x[i + 3]];
    Rotor {
        blade: Blade {
            radius,
            hub_radius: HUB_RADIUS_MM * 1e-3,
            chord: Bezier4(ctl(IX_CHORD)),
            twist: Bezier4(ctl(IX_TWIST)),
            airfoil_root: x[IX_AIRFOIL_ROOT].round().max(0.0) as usize,
            airfoil_tip: x[IX_AIRFOIL_TIP].round().max(0.0) as usize,
            tc_root: x[IX_TC_ROOT],
            tc_tip: x[IX_TC_TIP],
            tc_hub: x[IX_TC_HUB],
            root_chord_min: Blade::DEFAULT_ROOT_CHORD_MIN,
            hub_ramp_end: x[IX_HUB_RAMP_END],
            tip_start: TIP_START,
            sweep_deg: x[IX_SWEEP],
            rake: x[IX_RAKE],
            table: None,
        },
        azimuths: modulated_azimuths(b, x[IX_AZ_AMP]),
    }
}

/// The scalar objective (ruling R16, see the module doc): feasible designs
/// w P/P_ref + (1 - w) 10^((dBA - dBA_ref)/20), infeasible ones 1e6 + violation. At w = 1 only
/// the power term is computed and at w = 0 only the noise term, so a NaN in the unused term
/// cannot leak in (0 * NaN). A non-finite J of a design marked feasible scores 1e6 + 1, after
/// every truly feasible design.
pub fn score(feasible: bool, violation: f64, p: f64, dba: f64, w: f64, ctx: &Context) -> f64 {
    if !feasible {
        return INFEASIBLE + if violation.is_finite() { violation.max(0.0) } else { 1e6 };
    }
    let power = || p / ctx.ref_hover_power;
    let noise = || 10f64.powf((dba - ctx.ref_dba_1m) / 20.0);
    let j = if w >= 1.0 {
        power()
    } else if w <= 0.0 {
        noise()
    } else {
        w * power() + (1.0 - w) * noise()
    };
    if j.is_finite() { j } else { INFEASIBLE + 1.0 }
}

/// Violation of a design that passed every other constraint but whose hover dBA (1 m or 10 m)
/// is not a finite number: 1. None when the design is already infeasible or the noise is finite.
fn noise_violation(feasible: bool, dba_1m: f64, dba_10m: f64) -> Option<f64> {
    (feasible && !(dba_1m.is_finite() && dba_10m.is_finite())).then_some(1.0)
}

fn nan_point() -> OperatingPoint {
    let n = f64::NAN;
    OperatingPoint {
        perf: Performance { rpm: n, thrust: n, torque: n, power: n, ct: n, cp: n, fm: n, tip_mach: n, loads: Vec::new() },
        current: n,
        motor_current: n,
        voltage: n,
        elec_power: n,
        throttle: n,
    }
}

fn nan_structure() -> StructureReport {
    let n = f64::NAN;
    StructureReport { max_stress_mpa: n, safety_factor: n, tip_deflection_ratio: n, modes_hz: Vec::new(), campbell_margin: n, flutter_k: n, pass: false }
}

/// Normalised shortfall of a structure report (0 when it passes).
fn structure_violation(r: &StructureReport) -> f64 {
    if r.pass {
        return 0.0;
    }
    let finite = |v: f64, bad: f64| if v.is_finite() { v } else { bad };
    let v = (1.0 - finite(r.safety_factor, 0.0) / MIN_SAFETY_FACTOR).max(0.0)
        + (finite(r.tip_deflection_ratio, 1.0) / MAX_TIP_DEFLECTION - 1.0).max(0.0)
        + (1.0 - finite(r.campbell_margin, 0.0) / MIN_CAMPBELL_MARGIN).max(0.0)
        + (1.0 - finite(r.flutter_k, 0.0) / MIN_FLUTTER_K).max(0.0);
    // A strict inequality met with equality still fails: keep the score above 0.
    if v > 0.0 { v } else { 1.0 }
}

/// The design at `x` (loop settings: `ctx.fast`).
pub fn evaluate(x: &[f64], ctx: &Context) -> Design {
    evaluate_with(x, ctx, &ctx.fast, false)
}

/// The picked design again, with the acoustics at full settings (`ctx.full`) and the noise of
/// infeasible designs computed too.
pub fn refine_final(design: &Design, ctx: &Context) -> Design {
    let mut d = evaluate_with(&design.x, ctx, &ctx.full, true);
    d.weight = design.weight;
    d
}

fn evaluate_with(x: &[f64], ctx: &Context, noise: &NoiseSettings, full_fidelity: bool) -> Design {
    let (lo, hi, mask) = ctx.bounds.vectors(ctx.polars.names().len());
    let x = snap(x, &lo, &hi, &mask);
    let rotor = decode(&x);
    let mut v: Vec<(&'static str, f64)> = Vec::new();
    let mut add = |name: &'static str, amount: f64| {
        if amount > 0.0 || !amount.is_finite() {
            v.push((name, if amount.is_finite() { amount } else { 1.0 }));
        }
    };

    // Geometry.
    add("imbalance", if rotor.imbalance() < 1e-9 { 0.0 } else { rotor.imbalance() });
    add("hub_overlap", rotor.hub_overlap().max(0.0) / (2.0 * PI * rotor.blade.hub_radius));
    // Loft ring guards and frame band (R15), mesh free.
    let frame = match frame_fit_rotor(&rotor, &ctx.airfoils, ctx.loft_res.0, ctx.loft_res.1) {
        Ok(f) => {
            if ctx.frame_fit && !f.ok {
                let base = -super::loft::HUB_HALF_HEIGHT_MM;
                let top = base + super::FRAME_BAND_M * 1e3;
                let excess = (base - f.z_min).max(0.0) + (f.z_max - top).max(0.0) + (f.r_max - 0.5 * FRAME_MAX_DIAMETER_M * 1e3).max(0.0);
                add("frame_fit", excess.max(1e-3));
            }
            Some(f)
        }
        Err(_) => {
            add("loft_guard", 1.0);
            None
        }
    };

    // Hover and full throttle.
    let (p, m, s, a, o) = (&ctx.polars, &ctx.motor, &ctx.supply, &ctx.air, &ctx.bemt);
    let hov = hover(&rotor, p, m, s, a, o);
    if hov.is_err() {
        add("hover", 5.0);
    }
    let full = full_throttle(&rotor, p, m, s, a, o);
    match &full {
        Ok(f) => add("full_thrust", 1.0 - f.perf.thrust / ctx.ref_full_thrust),
        Err(_) => add("full_throttle", 1.0),
    }
    let mach = [hov.as_ref().map(|h| h.perf.tip_mach), full.as_ref().map(|f| f.perf.tip_mach)]
        .iter()
        .filter_map(|r| r.as_ref().ok().copied())
        .fold(0.0, f64::max);
    add("tip_mach", mach / MAX_TIP_MACH - 1.0);
    if let Ok(h) = &hov {
        let outboard: Vec<_> = h.perf.loads.iter().filter(|l| l.r / rotor.blade.radius > EXTRAPOLATION_FREE_FROM).collect();
        let bad = outboard.iter().filter(|l| l.extrapolated).count();
        add("extrapolated", bad as f64 / outboard.len().max(1) as f64);
    }

    // Structure at full throttle: first passing material, else the least violating.
    let (mut structure, mut material) = (nan_structure(), None);
    if let Ok(f) = &full {
        let mut best: Option<(f64, StructureReport)> = None;
        for mat in &MATERIALS {
            match check_result(&rotor, &f.perf, mat, &ctx.airfoils) {
                Ok(r) if r.pass => {
                    material = Some(mat.name);
                    best = Some((0.0, r));
                    break;
                }
                Ok(r) => {
                    let sv = structure_violation(&r);
                    if best.as_ref().is_none_or(|b| sv < b.0) {
                        best = Some((sv, r));
                    }
                }
                Err(_) => {}
            }
        }
        match best {
            Some((sv, r)) => {
                add("structure", sv);
                structure = r;
            }
            None => add("structure", 1.0),
        }
    } else {
        add("structure", 1.0);
    }

    let mut violation = v.iter().fold(0.0, |s, e| s + e.1);
    let mut feasible = v.is_empty();

    // Noise.
    let (mut dba_1m, mut dba_10m, mut dba_full_1m, mut stall_share, mut low_re_share) = (f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN);
    let thick = if full_fidelity { &ctx.thick_full } else { &ctx.thick_fast };
    if let (Ok(h), true) = (&hov, feasible || noise.always) {
        let at = |perf: &Performance, d: f64| -> Spectrum {
            spectrum_with(&rotor, perf, thick, a, &Observer { distance: d, theta: 135f64.to_radians() }, &noise.options)
        };
        let s1 = at(&h.perf, 1.0);
        dba_1m = s1.dba;
        stall_share = s1.broadband_stall_share;
        low_re_share = s1.broadband_low_re_share;
        dba_10m = at(&h.perf, 10.0).dba;
        if let Ok(f) = &full {
            dba_full_1m = at(&f.perf, 1.0).dba;
        }
    }
    // A feasible design must carry a finite hover dBA, or it cannot be scored or picked.
    if let Some(nv) = noise_violation(feasible, dba_1m, dba_10m) {
        v.push(("noise", nv));
        violation += nv;
        feasible = false;
    }

    Design {
        x,
        rotor,
        hover: hov.unwrap_or_else(|_| nan_point()),
        full: full.unwrap_or_else(|_| nan_point()),
        dba_1m,
        dba_10m,
        dba_full_1m,
        stall_share,
        low_re_share,
        structure,
        material,
        frame,
        feasible,
        violation,
        violations: v,
        weight: f64::NAN,
    }
}

/// SplitMix64 (Steele, Lea and Flood 2014): small, fast, deterministic for a seed.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform index in 0..n.
    fn below(&mut self, n: usize) -> usize {
        ((self.uniform() * n as f64) as usize).min(n - 1)
    }
}

/// Search box of the DE: an integer variable in [lo, hi] searches [lo - 0.5, hi + 0.5) so every
/// integer owns a unit interval (equal probability), a real one [lo, hi].
fn search_box(lo: &[f64], hi: &[f64], int_mask: &[bool]) -> (Vec<f64>, Vec<f64>) {
    let e = 1e-9;
    let sl = lo.iter().zip(int_mask).map(|(&l, &m)| if m { l - 0.5 + e } else { l }).collect();
    let sh = hi.iter().zip(int_mask).map(|(&h, &m)| if m { h + 0.5 - e } else { h }).collect();
    (sl, sh)
}

/// Differential evolution DE/rand/1/bin (Storn and Price 1997), F 0.6, CR 0.9, on the box
/// `[lo, hi]`; integer variables (`int_mask`) are rounded when evaluated. `pop` (at least 4)
/// members, `generations` generations, the population evaluated in parallel with rayon.
/// Deterministic for a seed: every random draw happens on one thread before the parallel
/// evaluation. A mutant outside the box is put halfway between its base vector and the bound
/// it crossed. A trial replaces its target when it scores no worse. Returns the best snapped
/// vector and its score.
pub fn de(f: impl Fn(&[f64]) -> f64 + Sync, lo: &[f64], hi: &[f64], int_mask: &[bool], seed: u64, generations: usize, pop: usize) -> (Vec<f64>, f64) {
    de_seeded(&f, lo, hi, int_mask, &vec![false; lo.len()], seed, generations, pop, &[])
}

/// Probability that a categorical variable on crossover takes a uniform random category
/// instead of the base vector's.
pub const DE_CAT_RESET: f64 = 0.1;

/// `de` with some initial members given (snapped into the box; the rest random) and
/// categorical variables (`cat_mask`, integers with no order): on crossover a categorical
/// variable takes the base vector's (r1) category, or with probability `DE_CAT_RESET` a uniform
/// random one, never an arithmetic difference. The draws stay on one thread (deterministic).
#[allow(clippy::too_many_arguments)]
fn de_seeded(f: &(impl Fn(&[f64]) -> f64 + Sync), lo: &[f64], hi: &[f64], int_mask: &[bool], cat_mask: &[bool], seed: u64, generations: usize, pop: usize, init: &[Vec<f64>]) -> (Vec<f64>, f64) {
    let n = lo.len();
    let np = pop.max(4);
    let (sl, sh) = search_box(lo, hi, int_mask);
    let mut rng = Rng(seed ^ 0xD1B5_4A32_D192_ED03);
    let mut xs: Vec<Vec<f64>> = (0..np)
        .map(|k| match init.get(k) {
            Some(v) => (0..n).map(|i| v[i].clamp(sl[i], sh[i])).collect(),
            None => (0..n).map(|i| sl[i] + rng.uniform() * (sh[i] - sl[i])).collect(),
        })
        .collect();
    let score = |v: &Vec<f64>| -> f64 {
        let y = f(&snap(v, lo, hi, int_mask));
        if y.is_nan() { f64::INFINITY } else { y }
    };
    let mut fs: Vec<f64> = xs.par_iter().map(score).collect();
    for _ in 0..generations {
        let trials: Vec<Vec<f64>> = (0..np)
            .map(|i| {
                let pick = |rng: &mut Rng, not: &[usize]| loop {
                    let r = rng.below(np);
                    if !not.contains(&r) {
                        break r;
                    }
                };
                let r1 = pick(&mut rng, &[i]);
                let r2 = pick(&mut rng, &[i, r1]);
                let r3 = pick(&mut rng, &[i, r1, r2]);
                let jrand = rng.below(n);
                (0..n)
                    .map(|j| {
                        if j == jrand || rng.uniform() < DE_CR {
                            let base = xs[r1][j];
                            if cat_mask[j] {
                                return if rng.uniform() < DE_CAT_RESET {
                                    let k = rng.below((hi[j] - lo[j]).round() as usize + 1);
                                    lo[j] + k as f64
                                } else {
                                    base.round().clamp(lo[j], hi[j])
                                };
                            }
                            let m = base + DE_F * (xs[r2][j] - xs[r3][j]);
                            if m < sl[j] {
                                0.5 * (base + sl[j])
                            } else if m > sh[j] {
                                0.5 * (base + sh[j])
                            } else {
                                m
                            }
                        } else {
                            xs[i][j]
                        }
                    })
                    .collect()
            })
            .collect();
        let ft: Vec<f64> = trials.par_iter().map(score).collect();
        for (i, (t, y)) in trials.into_iter().zip(ft).enumerate() {
            if y <= fs[i] {
                xs[i] = t;
                fs[i] = y;
            }
        }
    }
    let best = (0..np).min_by(|&a, &b| fs[a].total_cmp(&fs[b])).unwrap();
    (snap(&xs[best], lo, hi, int_mask), fs[best])
}

/// Nelder-Mead (Nelder and Mead 1965; coefficients 1, 2, 0.5, 0.5) over the variables where
/// `free` is true, the others held, every point clamped into `[lo, hi]`. Initial simplex: x0
/// plus 5 % of the range along each free axis (toward the inside of the box). Stops after
/// `max_evals` evaluations. Returns the best point and its score (never worse than x0).
fn nelder_mead(f: &(impl Fn(&[f64]) -> f64 + Sync), x0: &[f64], f0: f64, lo: &[f64], hi: &[f64], free: &[bool], max_evals: usize) -> (Vec<f64>, f64) {
    let axes: Vec<usize> = (0..x0.len()).filter(|&i| free[i] && hi[i] > lo[i]).collect();
    let d = axes.len();
    if d == 0 || max_evals == 0 {
        return (x0.to_vec(), f0);
    }
    // Simplex in coordinates u in [0, 1] per free axis.
    let to_x = |u: &[f64]| -> Vec<f64> {
        let mut x = x0.to_vec();
        for (k, &i) in axes.iter().enumerate() {
            x[i] = lo[i] + u[k].clamp(0.0, 1.0) * (hi[i] - lo[i]);
        }
        x
    };
    let eval = |u: &[f64]| -> f64 {
        let y = f(&to_x(u));
        if y.is_nan() { f64::INFINITY } else { y }
    };
    let u0: Vec<f64> = axes.iter().map(|&i| (x0[i] - lo[i]) / (hi[i] - lo[i])).collect();
    let mut simplex: Vec<Vec<f64>> = vec![u0.clone()];
    for k in 0..d {
        let mut u = u0.clone();
        u[k] += if u[k] + 0.05 <= 1.0 { 0.05 } else { -0.05 };
        simplex.push(u);
    }
    let mut fv: Vec<f64> = vec![f0];
    fv.extend(simplex[1..].par_iter().map(|u| eval(u)).collect::<Vec<_>>());
    let mut evals = d;
    while evals < max_evals {
        let mut idx: Vec<usize> = (0..=d).collect();
        idx.sort_by(|&a, &b| fv[a].total_cmp(&fv[b]));
        simplex = idx.iter().map(|&i| simplex[i].clone()).collect();
        fv = idx.iter().map(|&i| fv[i]).collect();
        let c: Vec<f64> = (0..d).map(|k| simplex[..d].iter().map(|u| u[k]).sum::<f64>() / d as f64).collect();
        let along = |t: f64| -> Vec<f64> { (0..d).map(|k| (c[k] + t * (simplex[d][k] - c[k])).clamp(0.0, 1.0)).collect() };
        let xr = along(-1.0);
        let fr = eval(&xr);
        evals += 1;
        if fr < fv[0] {
            let xe = along(-2.0);
            let fe = eval(&xe);
            evals += 1;
            if fe < fr {
                simplex[d] = xe;
                fv[d] = fe;
            } else {
                simplex[d] = xr;
                fv[d] = fr;
            }
        } else if fr < fv[d - 1] {
            simplex[d] = xr;
            fv[d] = fr;
        } else {
            let (xc, fc) = if fr < fv[d] {
                let p = along(-0.5);
                let y = eval(&p);
                (p, y)
            } else {
                let p = along(0.5);
                let y = eval(&p);
                (p, y)
            };
            evals += 1;
            if fc < fv[d].min(fr) {
                simplex[d] = xc;
                fv[d] = fc;
            } else {
                // Shrink toward the best vertex.
                let best = simplex[0].clone();
                let shrunk: Vec<Vec<f64>> = simplex[1..].iter().map(|u| (0..d).map(|k| best[k] + 0.5 * (u[k] - best[k])).collect()).collect();
                let fs: Vec<f64> = shrunk.par_iter().map(|u| eval(u)).collect();
                evals += d;
                for (k, (u, y)) in shrunk.into_iter().zip(fs).enumerate() {
                    simplex[k + 1] = u;
                    fv[k + 1] = y;
                }
            }
        }
    }
    let b = (0..=d).min_by(|&a, &b| fv[a].total_cmp(&fv[b])).unwrap();
    if fv[b] < f0 { (to_x(&simplex[b]), fv[b]) } else { (x0.to_vec(), f0) }
}

/// Seed of one run, from the scan seed, the blade count and the weight index.
fn run_seed(seed: u64, blades: usize, k: usize) -> u64 {
    let mut r = Rng(seed ^ (blades as u64).wrapping_mul(0xA24B_AED4_963E_E407) ^ (k as u64).wrapping_mul(0x9FB2_1C65_1E98_DF25));
    r.next_u64()
}

/// The Pareto scan: one DE run (DE/rand/1/bin, `generations` x `pop`) per blade count in
/// `ctx.bounds.blades` and weight in `weights`, each seeded from `seed`, the blade count and
/// the weight index, its population seeded with the identified 51466 at that blade count; then
/// a Nelder-Mead refine of the continuous variables (`ctx.nm_evals` evaluations). Runs go in
/// parallel (rayon), the result order is fixed: blade count, then weight. One design per run,
/// its `weight` set.
pub fn pareto(ctx: &Context, weights: &[f64], seed: u64, generations: usize, pop: usize) -> Vec<Design> {
    let (lo, hi, mask) = ctx.bounds.vectors(ctx.polars.names().len());
    let runs: Vec<(usize, usize, f64)> = (ctx.bounds.blades.0..=ctx.bounds.blades.1)
        .flat_map(|b| weights.iter().enumerate().map(move |(k, &w)| (b, k, w)))
        .collect();
    runs.par_iter()
        .map(|&(b, k, w)| {
            let (mut l, mut h) = (lo.clone(), hi.clone());
            l[IX_BLADES] = b as f64;
            h[IX_BLADES] = b as f64;
            if b <= 3 {
                // Modulation has no effect for B <= 3 (R5: even spacing): hold it at 0.
                l[IX_AZ_AMP] = 0.0;
                h[IX_AZ_AMP] = 0.0;
            }
            let f = |x: &[f64]| evaluate(x, ctx).objective(w, ctx);
            let mut start = encode(&ctx.baseline);
            start[IX_BLADES] = b as f64;
            start[IX_AZ_AMP] = start[IX_AZ_AMP].clamp(l[IX_AZ_AMP], h[IX_AZ_AMP]);
            let mut cat = vec![false; N_VARS];
            cat[IX_AIRFOIL_ROOT] = true;
            cat[IX_AIRFOIL_TIP] = true;
            let (x, fx) = de_seeded(&f, &l, &h, &mask, &cat, run_seed(seed, b, k), generations, pop, &[start]);
            let free: Vec<bool> = mask.iter().map(|m| !m).collect();
            let (x, _) = nelder_mead(&f, &x, fx, &l, &h, &free, ctx.nm_evals);
            let mut d = evaluate(&x, ctx);
            d.weight = w;
            d
        })
        .collect()
}

/// The chosen design (spec 5): among feasible designs, the lowest hover dBA at 1 m among those
/// within 2 % of the best feasible hover electrical power. With no feasible design, the least
/// violating one (its `feasible` is false, so the caller sees it). Only feasible designs with a
/// finite hover power and dBA count as feasible here. Panics on an empty front.
pub fn pick(front: &[Design]) -> &Design {
    assert!(!front.is_empty(), "pick: empty front");
    let ok: Vec<&Design> = front
        .iter()
        .filter(|d| d.feasible && d.hover.elec_power.is_finite() && d.dba_1m.is_finite())
        .collect();
    if ok.is_empty() {
        return front.iter().min_by(|a, b| a.violation.total_cmp(&b.violation)).unwrap();
    }
    let p_best = ok.iter().map(|d| d.hover.elec_power).fold(f64::INFINITY, f64::min);
    ok.into_iter()
        .filter(|d| d.hover.elec_power <= 1.02 * p_best)
        .min_by(|a, b| a.dba_1m.total_cmp(&b.dba_1m))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::motor::hover;
    use std::sync::OnceLock;

    fn docs() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5")
    }

    fn ctx() -> &'static Context {
        static C: OnceLock<Context> = OnceLock::new();
        C.get_or_init(|| {
            let pol = PolarSet::load(&docs().join("polars.json")).expect("polars.json loads");
            Context::new(pol, &docs().join("airfoils")).expect("context builds")
        })
    }

    fn rosen3(x: &[f64]) -> f64 {
        (1.0 - x[0]).powi(2) + 100.0 * (x[1] - x[0] * x[0]).powi(2) + (x[2] - 3.0).powi(2)
    }

    #[test]
    fn de_finds_rosenbrock_with_integer() {
        let (x, f) = de(rosen3, &[-2.0, -2.0, 0.0], &[2.0, 2.0, 6.0], &[false, false, true], 7, 400, 40);
        assert!((x[0] - 1.0).abs() < 1e-3 && (x[1] - 1.0).abs() < 1e-3, "x {x:?} f {f}");
        assert_eq!(x[2], 3.0);
        assert!(f < 1e-6);
    }

    #[test]
    fn deterministic_for_seed() {
        let run = |s| de(rosen3, &[-2.0, -2.0, 0.0], &[2.0, 2.0, 6.0], &[false, false, true], s, 30, 16);
        let (a, b, c) = (run(11), run(11), run(12));
        assert_eq!(a, b);
        assert_ne!(a.0, c.0);
        let x = encode(&ctx().baseline);
        let (d1, d2) = (evaluate(&x, ctx()), evaluate(&x, ctx()));
        assert_eq!(d1.hover.elec_power.to_bits(), d2.hover.elec_power.to_bits());
        assert_eq!(d1.violation.to_bits(), d2.violation.to_bits());
    }

    #[test]
    fn infeasible_is_ranked_last() {
        let c = ctx();
        // Any infeasible design scores above any feasible one, however bad.
        let worst_ok = score(true, 0.0, 50.0 * c.ref_hover_power, c.ref_dba_1m + 60.0, 0.5, c);
        let barely_bad = score(false, 1e-9, 0.5 * c.ref_hover_power, c.ref_dba_1m - 20.0, 0.5, c);
        assert!(barely_bad > worst_ok && barely_bad >= 1e6);
        assert!(score(false, 2.0, 1.0, 1.0, 0.5, c) > score(false, 1.0, 1.0, 1.0, 0.5, c));
        // A rotor that cannot lift the quad is infeasible, not a panic.
        let mut x = encode(&c.baseline);
        x[IX_DIAMETER] = c.bounds.diameter.0;
        for k in 0..4 {
            x[IX_CHORD + k] = c.bounds.chord[k].0;
            x[IX_TWIST + k] = c.bounds.twist[k].0;
        }
        let d = evaluate(&x, c);
        assert!(!d.feasible && d.violation > 0.0 && d.violations.iter().any(|v| v.0 == "hover"), "{:?}", d.violations);
        assert!(d.objective(0.5, c) >= INFEASIBLE);
        // pick prefers a feasible design over a less noisy infeasible one.
        let base = evaluate(&encode(&c.baseline), c);
        let mut ok = base.clone();
        ok.feasible = true;
        ok.violation = 0.0;
        ok.dba_1m = 80.0;
        let mut quiet = base.clone();
        quiet.feasible = false;
        quiet.violation = 0.1;
        quiet.dba_1m = 30.0;
        let front = vec![quiet.clone(), ok.clone(), d.clone()];
        assert!(pick(&front).feasible);
        // Within 2 % of the best power the quieter one wins; beyond 2 % it does not.
        let mut close = ok.clone();
        close.hover.elec_power *= 1.015;
        close.dba_1m = 70.0;
        let mut far = ok.clone();
        far.hover.elec_power *= 1.03;
        far.dba_1m = 60.0;
        assert_eq!(pick(&[ok.clone(), close.clone(), far.clone()]).dba_1m, 70.0);
        // With nothing feasible, the least violating one, visibly infeasible.
        let none = vec![d.clone(), quiet.clone()];
        let p = pick(&none);
        assert!(!p.feasible && p.violation == 0.1);
    }

    #[test]
    fn non_finite_noise_is_never_feasible() {
        let c = ctx();
        // The evaluate hook: a design passing everything else but with NaN dBA gets "noise".
        assert_eq!(noise_violation(true, f64::NAN, 40.0), Some(1.0));
        assert_eq!(noise_violation(true, 60.0, f64::INFINITY), Some(1.0));
        assert_eq!(noise_violation(true, 60.0, 40.0), None);
        assert_eq!(noise_violation(false, f64::NAN, f64::NAN), None);
        // score: w = 1 ignores a NaN noise term, w = 0 a NaN power term, and a NaN that does
        // count ranks after every real infeasible design with violation below 1.
        let p = c.ref_hover_power;
        assert_eq!(score(true, 0.0, p, f64::NAN, 1.0, c), 1.0);
        assert_eq!(score(true, 0.0, f64::NAN, c.ref_dba_1m, 0.0, c), 1.0);
        let nan = score(true, 0.0, p, f64::NAN, 0.5, c);
        assert!(nan > score(false, 0.5, p, 60.0, 0.5, c) && nan.is_finite());
        // pick ignores a feasible design with NaN dBA, even with the lowest power.
        let base = evaluate(&encode(&c.baseline), c);
        let mut good = base.clone();
        good.feasible = true;
        good.violation = 0.0;
        good.dba_1m = 70.0;
        let mut bad = good.clone();
        bad.hover.elec_power *= 0.5;
        bad.dba_1m = f64::NAN;
        let front = vec![bad.clone(), good.clone()];
        let pk = pick(&front);
        assert_eq!(pk.dba_1m, 70.0);
        assert_eq!(pk.hover.elec_power, good.hover.elec_power);
    }

    #[test]
    fn categorical_takes_existing_categories() {
        // A categorical dimension only ever holds whole categories and still finds the optimum.
        let f = |x: &[f64]| (x[0] - 0.3).powi(2) + if x[1] == 4.0 { 0.0 } else { 1.0 + x[1] };
        let lo = [0.0, 0.0];
        let hi = [1.0, 6.0];
        let (x, y) = de_seeded(&f, &lo, &hi, &[false, true], &[false, true], 3, 60, 12, &[]);
        assert_eq!(x[1], 4.0);
        assert!((x[0] - 0.3).abs() < 1e-3 && y < 1e-6, "{x:?} {y}");
        let again = de_seeded(&f, &lo, &hi, &[false, true], &[false, true], 3, 60, 12, &[]);
        assert_eq!((x, y), again);
    }

    #[test]
    fn identified_51466_inside_bounds_and_reproduced() {
        let c = ctx();
        let x = encode(&c.baseline);
        let (lo, hi, mask) = c.bounds.vectors(c.polars.names().len());
        assert_eq!(x.len(), lo.len());
        for i in 0..x.len() {
            assert!(x[i] >= lo[i] - 1e-12 && x[i] <= hi[i] + 1e-12, "variable {i} = {} outside [{}, {}]", x[i], lo[i], hi[i]);
            if mask[i] {
                assert_eq!(x[i], x[i].round());
            }
        }
        let t0 = std::time::Instant::now();
        let d = evaluate(&x, c);
        let dt = t0.elapsed();
        let direct = hover(&c.baseline, &c.polars, &c.motor, &c.supply, &c.air, &c.bemt).unwrap();
        let err = d.hover.elec_power / direct.elec_power - 1.0;
        assert!(err.abs() < 0.01, "hover power {} vs {}", d.hover.elec_power, direct.elec_power);
        assert!((d.hover.elec_power / c.ref_hover_power - 1.0).abs() < 1e-9);
        assert!((d.full.perf.thrust / c.ref_full_thrust - 1.0).abs() < 1e-9);
        let r = c.baseline_full_settings();
        eprintln!("51466 identified: x {x:?}");
        eprintln!(
            "  evaluate {dt:?}; hover {:.2} W at {:.0} rpm, full {:.2} N, violations {:?}; full settings: dBA 1 m {:.2}, 10 m {:.2}, full throttle 1 m {:.2}, stall share {:.2}, low-Re share {:.2}; loop dBA_ref {:.2}",
            d.hover.elec_power, d.hover.perf.rpm, d.full.perf.thrust, d.violations, r.dba_1m, r.dba_10m, r.dba_full_1m, r.stall_share, r.low_re_share, c.ref_dba_1m
        );
        assert!(r.dba_1m.is_finite() && (r.dba_1m - c.ref_dba_1m).abs() < 1.0);
    }

    #[test]
    fn smoke_pareto_is_deterministic() {
        let pol = PolarSet::load(&docs().join("polars.json")).unwrap();
        let mut c = Context::new(pol, &docs().join("airfoils")).unwrap();
        c.bounds.blades = (3, 3);
        c.nm_evals = 8;
        let t0 = std::time::Instant::now();
        let a = pareto(&c, &[0.5], 5, 2, 8);
        let dt = t0.elapsed();
        let b = pareto(&c, &[0.5], 5, 2, 8);
        assert!(!a.is_empty());
        assert_eq!(a.len(), b.len());
        for (p, q) in a.iter().zip(&b) {
            assert_eq!(p.x, q.x);
            assert_eq!(p.violation.to_bits(), q.violation.to_bits());
            assert_eq!(p.rotor.blade_count(), 3);
            assert_eq!(p.weight, 0.5);
        }
        let d = &a[0];
        eprintln!(
            "smoke: {dt:?}, feasible {}, violation {:.4}, hover {:.2} W, dBA 1 m {:.2}, full thrust {:.2} N, {:?}",
            d.feasible, d.violation, d.hover.elec_power, d.dba_1m, d.full.perf.thrust, d.violations
        );
    }

    /// Wall time of one `evaluate` (release, one thread) on a spread of random designs. Run with
    /// --ignored --nocapture; numbers go into the task report.
    #[test]
    #[ignore = "timing only, about 10 s"]
    fn eval_timing() {
        let c = ctx();
        let (lo, hi, _) = c.bounds.vectors(c.polars.names().len());
        let mut rng = Rng(42);
        let xs: Vec<Vec<f64>> = (0..40).map(|_| (0..N_VARS).map(|i| lo[i] + rng.uniform() * (hi[i] - lo[i])).collect()).collect();
        let base = encode(&c.baseline);
        let t0 = std::time::Instant::now();
        let mut feas = 0;
        for x in &xs {
            feas += evaluate(x, c).feasible as usize;
        }
        let dt = t0.elapsed() / xs.len() as u32;
        let t1 = std::time::Instant::now();
        let n = 10;
        for _ in 0..n {
            let _ = evaluate(&base, c);
        }
        let db = t1.elapsed() / n;
        // A design with noise computed (fidelity full forces it) for the noisy share of the cost.
        let t2 = std::time::Instant::now();
        let _ = evaluate_with(&base, c, &NoiseSettings { always: true, ..c.fast }, false);
        let dn = t2.elapsed();
        eprintln!("evaluate: random designs {dt:?} each ({feas}/{} feasible), 51466 {db:?}, 51466 with loop noise {dn:?}", xs.len());
        // Breakdown on the 51466.
        let r = &c.baseline;
        let time = |name: &str, g: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..5 {
                g();
            }
            eprintln!("  {name}: {:?}", t.elapsed() / 5);
        };
        time("frame_fit_rotor", &|| {
            let _ = frame_fit_rotor(r, &c.airfoils, c.loft_res.0, c.loft_res.1);
        });
        time("hover", &|| {
            let _ = hover(r, &c.polars, &c.motor, &c.supply, &c.air, &c.bemt);
        });
        time("full_throttle", &|| {
            let _ = full_throttle(r, &c.polars, &c.motor, &c.supply, &c.air, &c.bemt);
        });
        let f = full_throttle(r, &c.polars, &c.motor, &c.supply, &c.air, &c.bemt).unwrap();
        time("structure, one material", &|| {
            let _ = check_result(r, &f.perf, &MATERIALS[0], &c.airfoils);
        });
        let h = hover(r, &c.polars, &c.motor, &c.supply, &c.air, &c.bemt).unwrap();
        time("spectrum, loop settings", &|| {
            let _ = spectrum_with(r, &h.perf, &c.thick_fast, &c.air, &Observer { distance: 1.0, theta: 135f64.to_radians() }, &c.fast.options);
        });
    }

    /// Parallel throughput of `pareto` (rayon over runs and population): every blade count, one
    /// weight, a short run. Run with --ignored --nocapture; numbers go into the task report.
    #[test]
    #[ignore = "timing only, about 20 s"]
    fn pareto_throughput() {
        let pol = PolarSet::load(&docs().join("polars.json")).unwrap();
        let mut c = Context::new(pol, &docs().join("airfoils")).unwrap();
        c.nm_evals = 20;
        let (gens, pop) = (4, 20);
        let t0 = std::time::Instant::now();
        let front = pareto(&c, &[0.5], 1, gens, pop);
        let dt = t0.elapsed();
        let runs = front.len();
        let evals = runs * (pop * (gens + 1) + c.nm_evals + 1);
        eprintln!("pareto: {runs} runs, about {evals} evaluations in {dt:?}: {:.2} ms per evaluation wall, {} threads", dt.as_secs_f64() * 1e3 / evals as f64, rayon::current_num_threads());
        for d in &front {
            eprintln!("  B {}: feasible {}, violation {:.3}, hover {:.2} W, {:?}", d.rotor.blade_count(), d.feasible, d.violation, d.hover.elec_power, d.violations);
        }
    }
}
