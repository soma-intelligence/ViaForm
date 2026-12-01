//! A quiet, efficient propeller for the 5-inch quad (`drone5`, XING2 2306 1755KV on 6S), grown
//! by `viaform_generative::prop` and checked against the identified Gemfan 51466 (spec
//! docs/specs/2026-11-28-prop5-design.md, sections 5 to 7).
//!
//! What a run does, in order:
//!
//! 1. Loads the NeuralFoil polars and builds the optimiser `Context` (motor, 6S pack, sea level
//!    air, the 51466 identified from the iFlight bench point, ruling R8).
//! 2. Validation (spec 6): NeuralFoil E387 against the UIUC wind tunnel polars, the 51466
//!    identification and the estimated (unidentified) 51466, the UIUC static CT and CP of two
//!    measured props (R7), Gutin against the FW-H loading term, BPM against the NASA RP-1218
//!    tables D2 and D3, the beam against a uniform cantilever in closed form.
//! 3. The Pareto scan (`optimize::pareto`): one DE run plus a Nelder-Mead refine per blade count
//!    (2 to 6) and objective weight, every design re-evaluated at full acoustic settings
//!    (`refine_final`), the chosen design picked by `optimize::pick` (lowest hover dBA within 2 %
//!    of the best hover power among feasible designs).
//! 4. Best design per blade count, from the same front.
//! 5. Diameter sensitivity: fixed diameters 5.1 to 5.5 in, frame fit off, same method with its
//!    own smaller budget. It says what a larger frame would buy; it is not the chosen design.
//! 6. Baseline (identified 51466 at full acoustic settings, `Context::baseline_full_settings`)
//!    and chosen design in full: hover and full throttle points, dBA at 1 m and 10 m for theta
//!    90, 135 and 180 deg, the quad, structure per material, frame fit, radial loads (R1), an rpm
//!    sweep from hover to full throttle; the momentum theory bound (spec 2).
//! 7. Writes `results.json`, the PNG plots, `prop5.stl`, `prop5.3mf` and `baseline51466.stl`.
//!
//! `cargo run --release -p viaform-generative --example prop5 -- quick` (10 generations x 20,
//! one weight, into docs/generative/prop5/quick/) or `-- full` (150 x 60, seven weights, into
//! docs/generative/prop5/). Deterministic: the seed is fixed and printed. Progress goes to
//! stderr with the elapsed time. Every number written comes from the computation.

use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use serde_json::{json, Value};

use viaform_generative::prop::acoustics::{
    bpm_segment, gutin, quad, spectrum_with, tonal, BpmGeometry, BpmSegment, Observer, Spectrum, ThicknessModel, Trip, SPL_FLOOR_DB, THIRD_OCTAVE_NOMINAL,
};
use viaform_generative::prop::bemt::{solve, Performance, StationLoad};
use viaform_generative::prop::blade::{even_azimuths, gemfan_51466, gemfan_51466_identified, Bezier4, Blade, Rotor, HUB_BLEND_END, REF_51466_CURRENT_A, REF_51466_POWER_W, REF_51466_THRUST_N};
use viaform_generative::prop::loft;
use viaform_generative::prop::motor::{full_throttle, hover, point, OperatingPoint, Supply};
use viaform_generative::prop::optimize::{pareto, pick, refine_final, Context, Design, IX_BLADES, MATERIALS};
use viaform_generative::prop::plot::{self, Series};
use viaform_generative::prop::polar::PolarSet;
use viaform_generative::prop::structure::{self, check_result, mode_frequencies, Material, Spanwise, MAX_HARMONIC, MODE_NAMES};
use viaform_generative::prop::validate::{static_comparison, StaticData};
use viaform_generative::prop::{Air, HOVER_THRUST_N};
use viaform_generative::solid::export;

/// Seed of every DE run (one run seed per blade count and weight is derived from it).
const SEED: u64 = 20_261_128;
/// Diameters of the sensitivity study, inches.
const SENS_DIAMETERS_IN: [f64; 5] = [5.1, 5.2, 5.3, 5.4, 5.5];
/// Observer polar angles from the rotor axis (thrust direction), degrees: 90 in the disc plane,
/// 135 is 45 deg below the disc (the optimiser's observer), 180 on the axis below.
const ANGLES_DEG: [f64; 3] = [90.0, 135.0, 180.0];
/// The optimiser's observer angle, degrees.
const THETA_OPT_DEG: f64 = 135.0;
/// Mesh resolution of the exported rotors (spanwise rings, chordwise points per side).
const MESH_RES: (usize, usize) = (60, 40);
/// Points of the rpm sweep from hover to full throttle.
const SWEEP_POINTS: usize = 14;
/// Dynamic range of the spectrum plots below their loudest level, dB.
const SPECTRUM_RANGE_DB: f64 = 60.0;
/// Points of the Campbell diagram from 0 to 1.15 x the full throttle rpm.
const CAMPBELL_POINTS: usize = 40;
/// E387 lift curve range used for the linear-range polar check, degrees: the measured UIUC
/// curves at Re 100k and 200k are straight from about -3 to +8 deg (stall bends them above).
const E387_LINEAR_DEG: (f64, f64) = (-3.0, 8.0);
/// Spec 6 targets for the E387 check.
const E387_CL_TOL: f64 = 0.1;
const E387_CD_TOL: f64 = 0.20;
/// Spec 6 targets for the BEMT against the UIUC static tests: CT within 10 %, CP within 15 %.
const UIUC_CT_TOL: f64 = 0.10;
const UIUC_CP_TOL: f64 = 0.15;
/// Kinematic viscosity and speed of sound of the BPM prediction code (NASA RP-1218, appendix D,
/// program PREDICT, DATA VISC and DATA C0), used for the table comparison.
const BPM_NU: f64 = 1.4529e-5;
const BPM_C0: f64 = 340.46;

const BASE_COL: [u8; 3] = [205, 70, 55];
const CHOSEN_COL: [u8; 3] = [40, 90, 190];
const FEAS_COL: [u8; 3] = [60, 150, 80];
const INFEAS_COL: [u8; 3] = [170, 170, 170];

/// Budget of one mode.
struct Budget {
    name: &'static str,
    generations: usize,
    pop: usize,
    weights: Vec<f64>,
    nm_evals: usize,
    sens_generations: usize,
    sens_pop: usize,
    sens_weights: Vec<f64>,
    sens_nm_evals: usize,
}

impl Budget {
    fn quick() -> Budget {
        Budget { name: "quick", generations: 10, pop: 20, weights: vec![0.5], nm_evals: 300, sens_generations: 4, sens_pop: 10, sens_weights: vec![0.5], sens_nm_evals: 40 }
    }

    fn full() -> Budget {
        Budget {
            name: "full",
            generations: 150,
            pop: 60,
            weights: (0..7).map(|k| k as f64 / 6.0).collect(),
            nm_evals: 300,
            sens_generations: 30,
            sens_pop: 30,
            sens_weights: vec![0.5],
            sens_nm_evals: 100,
        }
    }

    /// Evaluations of one optimiser run (DE: pop initial members then pop per generation; the
    /// Nelder-Mead tail: about `nm` more; the final evaluate: 1).
    fn run_evals(pop: usize, generations: usize, nm: usize) -> usize {
        pop.max(4) * (generations + 1) + nm + 1
    }

    fn main_evals(&self, blade_counts: usize) -> usize {
        blade_counts * self.weights.len() * Budget::run_evals(self.pop, self.generations, self.nm_evals)
    }

    fn sens_evals(&self, blade_counts: usize) -> usize {
        SENS_DIAMETERS_IN.len() * blade_counts * self.sens_weights.len() * Budget::run_evals(self.sens_pop, self.sens_generations, self.sens_nm_evals)
    }
}

fn main() {
    let t0 = Instant::now();
    let log = |msg: &str| eprintln!("[{:>8.1} s] {msg}", t0.elapsed().as_secs_f64());
    let mode = std::env::args().nth(1).unwrap_or_default();
    let budget = match mode.as_str() {
        "quick" => Budget::quick(),
        "full" => Budget::full(),
        _ => {
            eprintln!("usage: cargo run --release -p viaform-generative --example prop5 -- quick|full");
            std::process::exit(2);
        }
    };
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5");
    let out = if budget.name == "quick" { docs.join("quick") } else { docs.clone() };
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("prop5: cannot create {}: {e}", out.display());
        std::process::exit(1);
    }
    let airfoils = docs.join("airfoils");
    log(&format!(
        "prop5 {} mode, seed {SEED}: {} generations x {} population, weights {:?}, Nelder-Mead {} evaluations; sensitivity {} x {}, weights {:?}, Nelder-Mead {}; output {}",
        budget.name,
        budget.generations,
        budget.pop,
        budget.weights,
        budget.nm_evals,
        budget.sens_generations,
        budget.sens_pop,
        budget.sens_weights,
        budget.sens_nm_evals,
        out.display()
    ));

    // Setup: without the polars, the context or the thickness model nothing can run, so a
    // failure here stops the run with the reason.
    let fatal = |what: &str, e: String| -> ! {
        eprintln!("prop5: {what}: {e}");
        std::process::exit(1);
    };
    let polars = PolarSet::load(&docs.join("polars.json")).unwrap_or_else(|e| fatal("polars", e));
    let mut ctx = Context::new(polars, &airfoils).unwrap_or_else(|e| fatal("optimiser context", e));
    ctx.nm_evals = budget.nm_evals;
    let names: Vec<String> = ctx.polars.names().to_vec();
    let thick = ThicknessModel::with_names(&ctx.baseline, &airfoils, &names, ctx.full.chord_pts).unwrap_or_else(|e| fatal("thickness model", e));
    log(&format!(
        "context ready: identified 51466 hover {:.2} W, dBA_ref {:.2} at 1 m, full throttle thrust floor {:.2} N",
        ctx.ref_hover_power, ctx.ref_dba_1m, ctx.ref_full_thrust
    ));

    // results.json is written after every phase, so a late failure keeps what was computed.
    let blades = ctx.bounds.blades;
    let n_b = blades.1 - blades.0 + 1;
    let main_evals = budget.main_evals(n_b);
    let sens_evals = budget.sens_evals(n_b);
    let mut results = json!({
        "run": {
            "mode": budget.name,
            "seed": SEED,
            "generations": budget.generations,
            "population": budget.pop,
            "weights": budget.weights,
            "nm_evals": budget.nm_evals,
            "evaluations_main": main_evals,
            "sensitivity": { "generations": budget.sens_generations, "population": budget.sens_pop, "weights": budget.sens_weights, "nm_evals": budget.sens_nm_evals, "evaluations": sens_evals },
            "observer_theta_deg_objective": THETA_OPT_DEG,
            "hover_thrust_n": HOVER_THRUST_N,
            "ref_hover_power_w": ctx.ref_hover_power,
            "ref_dba_1m_loop": ctx.ref_dba_1m,
            "ref_full_thrust_n": ctx.ref_full_thrust,
            "supply": supply_json(&ctx.supply),
            "motor": { "kv": ctx.motor.kv, "rm_ohm": ctx.motor.rm, "i0_a": ctx.motor.i0, "esc_eff": ctx.motor.esc_eff, "note": "i0 and esc_eff are estimates" },
            "airfoils": names,
            "complete": false,
        },
    });
    let save = |results: &Value, phase: &str| {
        let text = serde_json::to_string_pretty(results).unwrap_or_else(|e| format!("{{\"error\": \"results not serialisable: {e}\"}}"));
        match std::fs::write(out.join("results.json"), text) {
            Ok(()) => log(&format!("results.json written ({phase})")),
            Err(e) => log(&format!("ERROR: cannot write results.json ({phase}): {e}")),
        }
    };

    // Validation.
    results["validation"] = validation(&ctx, &docs);
    log("validation done");
    save(&results, "validation");

    // Baseline at full acoustic settings (like for like with refine_final).
    let baseline = ctx.baseline_full_settings();
    log(&format!("baseline at full settings: hover {:.2} W, {:.2} dBA at 1 m", baseline.hover.elec_power, baseline.dba_1m));
    results["baseline"] = summary_json(&baseline, &names);

    // Main Pareto scan, one blade count at a time so the progress is visible (the run seeds
    // depend only on the scan seed, the blade count and the weight index: same result as one
    // call over every blade count).
    log(&format!("Pareto scan: {} runs, about {main_evals} evaluations", n_b * budget.weights.len()));
    let t_main = Instant::now();
    let mut front_loop: Vec<Design> = Vec::new();
    for b in blades.0..=blades.1 {
        ctx.bounds.blades = (b, b);
        let tb = Instant::now();
        let part = pareto(&ctx, &budget.weights, SEED, budget.generations, budget.pop);
        let nf = part.iter().filter(|d| d.feasible).count();
        log(&format!("  B {b}: {} runs in {:.1} s, {nf} feasible", part.len(), tb.elapsed().as_secs_f64()));
        front_loop.extend(part);
    }
    ctx.bounds.blades = blades;
    let main_secs = t_main.elapsed().as_secs_f64();
    let per_eval_ms = 1e3 * main_secs / main_evals as f64;
    log(&format!("Pareto scan done in {main_secs:.1} s ({per_eval_ms:.2} ms wall per evaluation)"));
    results["run"]["seconds_main"] = json!(main_secs);
    results["run"]["ms_per_evaluation"] = json!(per_eval_ms);
    // The raw front (loop acoustic settings) first, in case the full settings re-run fails.
    results["pareto_loop_settings"] = Value::Array(front_loop.iter().map(|d| summary_json(d, &names)).collect());
    save(&results, "Pareto scan, loop settings");
    let front: Vec<Design> = front_loop.par_iter().map(|d| refine_final(d, &ctx)).collect();
    let chosen = pick(&front).clone();
    log(&format!(
        "chosen: B {}, D {:.1} mm, hover {:.2} W, {:.2} dBA at 1 m, feasible {}, violations {:?}",
        chosen.rotor.blade_count(),
        2e3 * chosen.rotor.blade.radius,
        chosen.hover.elec_power,
        chosen.dba_1m,
        chosen.feasible,
        chosen.violations
    ));
    results["pareto"] = Value::Array(front.iter().map(|d| summary_json(d, &names)).collect());
    results["chosen"] = summary_json(&chosen, &names);
    save(&results, "Pareto scan and chosen design");

    // Best per blade count, same rule as the chosen design.
    let per_blade: Vec<Design> = (blades.0..=blades.1)
        .filter_map(|b| {
            let sub: Vec<Design> = front.iter().filter(|d| d.x[IX_BLADES].round() as usize == b).cloned().collect();
            (!sub.is_empty()).then(|| pick(&sub).clone())
        })
        .collect();
    results["per_blade_count"] = Value::Array(per_blade.iter().map(|d| summary_json(d, &names)).collect());
    save(&results, "per blade count");

    // Diameter sensitivity: own budget, frame fit off, diameter fixed per point.
    log(&format!("diameter sensitivity: {} diameters, about {sens_evals} evaluations", SENS_DIAMETERS_IN.len()));
    let t_sens = Instant::now();
    let (saved_bounds, saved_fit, saved_nm) = (ctx.bounds.clone(), ctx.frame_fit, ctx.nm_evals);
    ctx.frame_fit = false;
    ctx.nm_evals = budget.sens_nm_evals;
    let mut sens: Vec<Value> = Vec::new();
    for &d_in in &SENS_DIAMETERS_IN {
        let d = d_in * 0.0254;
        ctx.bounds.diameter = (d, d);
        let ts = Instant::now();
        let f: Vec<Design> = pareto(&ctx, &budget.sens_weights, SEED, budget.sens_generations, budget.sens_pop).par_iter().map(|x| refine_final(x, &ctx)).collect();
        let best = pick(&f);
        log(&format!(
            "  D {d_in:.1} in: B {}, hover {:.2} W, {:.2} dBA at 1 m, feasible {} ({:.1} s)",
            best.rotor.blade_count(),
            best.hover.elec_power,
            best.dba_1m,
            best.feasible,
            ts.elapsed().as_secs_f64()
        ));
        sens.push(json!({
            "diameter_in": d_in,
            "diameter_m": d,
            "blades": best.rotor.blade_count(),
            "hover_power_w": best.hover.elec_power,
            "hover_shaft_power_w": best.hover.perf.power,
            "fm": best.hover.perf.fm,
            "dba_1m": best.dba_1m,
            "dba_10m": best.dba_10m,
            "full_thrust_n": best.full.perf.thrust,
            "feasible": best.feasible,
            "violation": best.violation,
            "violations": violations_json(best),
        }));
    }
    ctx.bounds = saved_bounds;
    ctx.frame_fit = saved_fit;
    ctx.nm_evals = saved_nm;
    let sens_secs = t_sens.elapsed().as_secs_f64();
    log(&format!("diameter sensitivity done in {sens_secs:.1} s"));
    results["diameter_sensitivity"] = Value::Array(sens);
    results["run"]["seconds_sensitivity"] = json!(sens_secs);
    save(&results, "diameter sensitivity");

    // Full reports of the baseline and the chosen design.
    let base_rep = DesignReport::new(&baseline, &ctx, &thick, &airfoils);
    let chosen_rep = DesignReport::new(&chosen, &ctx, &thick, &airfoils);
    log("baseline and chosen reports done");
    results["baseline"] = base_rep.json.clone();
    results["chosen"] = chosen_rep.json.clone();
    results["bound"] = bound_json(&baseline, &chosen, &ctx);
    save(&results, "baseline, chosen and bound");

    // Meshes.
    let mut meshes = json!({});
    for (file, label, rotor, three) in [("prop5", "Prop5", &chosen.rotor, true), ("baseline51466", "Baseline51466", &baseline.rotor, false)] {
        match loft::mesh(rotor, &airfoils, MESH_RES.0, MESH_RES.1) {
            Ok(m) => {
                let stl = export::stl(&m, label);
                let mut e = json!({ "stl_bytes": stl.len(), "triangles": m.indices.len() / 3, "volume_mm3": loft::volume_mm3(&m) });
                if let Err(err) = std::fs::write(out.join(format!("{file}.stl")), &stl) {
                    log(&format!("ERROR: cannot write {file}.stl: {err}"));
                    e["error"] = json!(format!("write {file}.stl: {err}"));
                }
                if three {
                    let tmf = export::three_mf(&m, label);
                    e["three_mf_bytes"] = json!(tmf.len());
                    if let Err(err) = std::fs::write(out.join(format!("{file}.3mf")), &tmf) {
                        log(&format!("ERROR: cannot write {file}.3mf: {err}"));
                        e["error_3mf"] = json!(format!("write {file}.3mf: {err}"));
                    }
                }
                let ff = loft::frame_fit(&m);
                e["frame_fit_mesh"] = json!({ "z_min_mm": ff.z_min, "z_max_mm": ff.z_max, "r_max_mm": ff.r_max, "ok": ff.ok });
                meshes[file] = e;
            }
            Err(err) => {
                log(&format!("BUG: loft::mesh failed for {file}: {err}"));
                meshes[file] = json!({ "error": err });
            }
        }
    }
    results["meshes"] = meshes;
    log("meshes done");
    save(&results, "meshes");

    // Plots (a failed file is logged and listed, the others still written).
    results["plot_errors"] = Value::Array(write_plots(&out, &baseline, &chosen, &base_rep, &chosen_rep, &front, &per_blade, &airfoils).into_iter().map(Value::String).collect());
    log("plots done");

    // Timing and the naive full-run extrapolation (wall time per evaluation of this run).
    let full = Budget::full();
    let est_full_s = per_eval_ms * 1e-3 * (full.main_evals(n_b) + full.sens_evals(n_b)) as f64;
    let total_secs = t0.elapsed().as_secs_f64();
    let other_s = total_secs - main_secs - sens_secs;
    log(&format!(
        "naive full run extrapolation (upper bound: a quick run has one run per blade count, so its sequential Nelder-Mead tail sets the wall time per evaluation, while a full run evaluates 7 runs x 60 members in parallel): {} + {} evaluations at {per_eval_ms:.2} ms = {:.1} min, plus about {:.1} min of the rest",
        full.main_evals(n_b),
        full.sens_evals(n_b),
        est_full_s / 60.0,
        other_s / 60.0
    ));
    results["run"]["seconds_total"] = json!(total_secs);
    results["run"]["naive_full_minutes_upper_bound"] = json!((est_full_s + other_s) / 60.0);
    results["run"]["complete"] = json!(true);
    save(&results, "final");
    log(&format!("done; total {:.1} min", t0.elapsed().as_secs_f64() / 60.0));
}

// ---------------------------------------------------------------------------------------------
// Validation (spec 6)

fn airfoil_index(polars: &PolarSet, name: &str) -> Result<usize, String> {
    polars.names().iter().position(|n| n.to_lowercase().replace([' ', '-', '_'], "") == name).ok_or_else(|| format!("{name} not in the polar set"))
}

/// A check's value, or `{"error": ...}` so the other checks and the run go on.
fn or_error(r: Result<Value, String>) -> Value {
    r.unwrap_or_else(|e| {
        eprintln!("prop5: validation check failed: {e}");
        json!({ "error": e })
    })
}

fn validation(ctx: &Context, docs: &Path) -> Value {
    json!({
        "polar_e387": or_error(e387_check(&ctx.polars, docs)),
        "bemt_reference": or_error(reference_check(ctx)),
        "uiuc_static": or_error(uiuc_check(ctx, docs)),
        "gutin_vs_fwh": or_error(gutin_check(&ctx.polars)),
        "bpm_case": or_error(bpm_check()),
        "beam_closed_form": beam_check(),
    })
}

/// NeuralFoil E387 against the UIUC measured polars at Re 100k and 200k (spec 6: cl within 0.1
/// in the linear range, cd within 20 %).
fn e387_check(polars: &PolarSet, docs: &Path) -> Result<Value, String> {
    let path = docs.join("validation/e387_measured.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let data: Value = serde_json::from_str(&text).map_err(|e| format!("e387_measured.json: {e}"))?;
    let k = airfoil_index(polars, "e387")?;
    let mut per_re = Vec::new();
    for (re_s, rows) in data["re"].as_object().ok_or("e387_measured.json: no re table")? {
        let re: f64 = re_s.parse().map_err(|e| format!("e387_measured.json: Re key {re_s}: {e}"))?;
        let mut pts = Vec::new();
        let (mut cl_max, mut cl_sum, mut cd_max, mut cd_sum, mut n) = (0.0f64, 0.0, 0.0f64, 0.0, 0usize);
        for r in rows.as_array().ok_or("e387_measured.json: rows are not an array")? {
            let num = |i: usize| r[i].as_f64().ok_or_else(|| format!("e387_measured.json: bad row {r}"));
            let (a, cl_m, cd_m) = (num(0)?, num(1)?, num(2)?);
            let c = polars.eval(k, re, a.to_radians());
            let linear = a >= E387_LINEAR_DEG.0 && a <= E387_LINEAR_DEG.1;
            if linear {
                let (dcl, dcd) = ((c.cl - cl_m).abs(), ((c.cd - cd_m) / cd_m).abs());
                cl_max = cl_max.max(dcl);
                cd_max = cd_max.max(dcd);
                cl_sum += dcl;
                cd_sum += dcd;
                n += 1;
            }
            pts.push(json!({ "alpha_deg": a, "cl_meas": cl_m, "cl_model": c.cl, "cd_meas": cd_m, "cd_model": c.cd, "linear_range": linear }));
        }
        let nn = n.max(1) as f64;
        per_re.push(json!({
            "re": re,
            "points_linear": n,
            "cl_abs_err_max": cl_max,
            "cl_abs_err_mean": cl_sum / nn,
            "cd_rel_err_max": cd_max,
            "cd_rel_err_mean": cd_sum / nn,
            "cl_pass": cl_max <= E387_CL_TOL,
            "cd_pass_mean": cd_sum / nn <= E387_CD_TOL,
            "points": pts,
        }));
    }
    Ok(json!({
        "source": data["source"],
        "linear_range_deg": [E387_LINEAR_DEG.0, E387_LINEAR_DEG.1],
        "cl_tol": E387_CL_TOL,
        "cd_rel_tol": E387_CD_TOL,
        "per_re": per_re,
    }))
}

fn op_json(op: &OperatingPoint) -> Value {
    json!({
        "rpm": op.perf.rpm,
        "thrust_n": op.perf.thrust,
        "thrust_g": op.perf.thrust / 9.80665 * 1e3,
        "torque_nm": op.perf.torque,
        "shaft_power_w": op.perf.power,
        "elec_power_w": op.elec_power,
        "current_a": op.current,
        "motor_current_a": op.motor_current,
        "voltage_v": op.voltage,
        "throttle": op.throttle,
        "ct": op.perf.ct,
        "cp": op.perf.cp,
        "fm": op.perf.fm,
        "tip_mach": op.perf.tip_mach,
    })
}

/// The supply of hover and full throttle (R21: one pack shared by the quad's motors).
fn supply_json(s: &Supply) -> Value {
    match s {
        Supply::Fixed(v) => json!({ "kind": "fixed", "voltage_v": v }),
        Supply::Pack(p) => json!({
            "kind": "pack",
            "cells": p.cells,
            "v_cell": p.v_cell,
            "open_circuit_v": p.cells as f64 * p.v_cell,
            "r_int_ohm": p.r_int,
            "motors": p.motors,
            "note": "r_int is an estimate for the whole pack; every motor at the same point, sag r_int * motors * I per motor",
        }),
    }
}

/// The 51466 bench point (iFlight, 24 V, 100 %): the identification (R8) and the estimated
/// geometry before it, plus both hover points on the pack.
fn reference_check(ctx: &Context) -> Result<Value, String> {
    let (p, m, a, o) = (&ctx.polars, &ctx.motor, &ctx.air, &ctx.bemt);
    let fixed = Supply::Fixed(24.0);
    let (ident_rotor, id) = gemfan_51466_identified(p, m, a, o).map_err(|e| format!("identification: {e}"))?;
    let ident_full = full_throttle(&ident_rotor, p, m, &fixed, a, o).map_err(|e| format!("identified full throttle: {e}"))?;
    let est = gemfan_51466(p).map_err(|e| format!("estimated 51466: {e}"))?;
    let est_full = full_throttle(&est, p, m, &fixed, a, o);
    let est_hover = hover(&est, p, m, &ctx.supply, a, o);
    let ident_hover = hover(&ident_rotor, p, m, &ctx.supply, a, o);
    Ok(json!({
        "reference": { "thrust_n": REF_51466_THRUST_N, "elec_power_w": REF_51466_POWER_W, "current_a": REF_51466_CURRENT_A, "voltage_v": 24.0 },
        "identification": {
            "label": "baseline identified from the measured point (ruling R8): chord scale and pitch offset fitted, polars untouched",
            "chord_scale": id.chord_scale,
            "pitch_offset_deg": id.pitch_offset_deg,
            "thrust_err": id.thrust_err,
            "power_err": id.power_err,
            "current_a": id.current,
            "rpm": ident_full.perf.rpm,
            "full_24v": op_json(&ident_full),
        },
        "identified_hover_pack": ident_hover.as_ref().map(op_json).unwrap_or(Value::Null),
        "estimated": {
            "label": "51466 from published dimensions with an estimated chord (not identified), context only",
            "full_24v": est_full.as_ref().map(op_json).unwrap_or_else(|e| json!({ "error": e })),
            "thrust_err": est_full.as_ref().map(|f| f.perf.thrust / REF_51466_THRUST_N - 1.0).ok(),
            "power_err": est_full.as_ref().map(|f| f.elec_power / REF_51466_POWER_W - 1.0).ok(),
            "hover_pack": est_hover.as_ref().map(op_json).unwrap_or_else(|e| json!({ "error": e })),
        },
    }))
}

/// BEMT against the UIUC static tests of two props with measured geometry (ruling R7).
fn uiuc_check(ctx: &Context, docs: &Path) -> Result<Value, String> {
    let mut v = Vec::new();
    for f in ["uiuc_apcff_4.2x4.json", "uiuc_gwsdd_5x4.3.json"] {
        let data = StaticData::load(&docs.join("validation").join(f))?;
        let rotor = data.rotor(&ctx.polars)?;
        let rows = static_comparison(&rotor, &ctx.polars, &data, &ctx.bemt);
        let ct: Vec<f64> = rows.iter().map(|r| r.1 / r.2 - 1.0).collect();
        let cp: Vec<f64> = rows.iter().map(|r| r.3 / r.4 - 1.0).collect();
        let mean_abs = |e: &[f64]| e.iter().map(|x| x.abs()).sum::<f64>() / e.len().max(1) as f64;
        let max_abs = |e: &[f64]| e.iter().fold(0.0f64, |a, x| a.max(x.abs()));
        let mean = |e: &[f64]| e.iter().sum::<f64>() / e.len().max(1) as f64;
        v.push(json!({
            "file": f,
            "prop": data.prop,
            "diameter_m": data.diameter_m,
            "blades": data.blades,
            "ct_err_mean": mean(&ct),
            "ct_err_mean_abs": mean_abs(&ct),
            "ct_err_max_abs": max_abs(&ct),
            "cp_err_mean": mean(&cp),
            "cp_err_mean_abs": mean_abs(&cp),
            "cp_err_max_abs": max_abs(&cp),
            "ct_target": UIUC_CT_TOL,
            "cp_target": UIUC_CP_TOL,
            "rows": rows.iter().map(|r| json!({ "rpm": r.0, "ct_model": r.1, "ct_meas": r.2, "cp_model": r.3, "cp_meas": r.4 })).collect::<Vec<_>>(),
        }));
    }
    Ok(Value::Array(v))
}

/// FW-H loading term against Gutin for one compact station at 0.8 R (B 2, tip Mach 0.3, theta
/// 60 deg, 100 m), the case of `acoustics::tests::loading_matches_gutin`.
fn gutin_check(polars: &PolarSet) -> Result<Value, String> {
    let clark = airfoil_index(polars, "clarky")?;
    let (radius, b) = (0.1, 2usize);
    let blade = Blade {
        radius,
        hub_radius: 0.06,
        chord: Bezier4([0.01 / radius; 4]),
        twist: Bezier4([10.0; 4]),
        airfoil_root: clark,
        airfoil_tip: clark,
        tc_root: 0.0,
        tc_tip: 0.0,
        tc_hub: 0.0,
        root_chord_min: 0.0,
        hub_ramp_end: HUB_BLEND_END,
        tip_start: 1.0,
        sweep_deg: 0.0,
        rake: 0.0,
        table: None,
    };
    let rotor = Rotor { blade, azimuths: even_azimuths(b) };
    let st = rotor.stations(1);
    let air = Air::sea_level();
    let omega = 0.3 * air.c / radius;
    let rpm = omega * 30.0 / PI;
    let (t, q) = (5.0, 0.1);
    let dr = st[0].dr;
    let load = StationLoad { r: st[0].r, dt: t / (b as f64 * dr), dq: q / (b as f64 * dr), w: 0.0, phi: 0.0, alpha: 0.0, re: 0.0, cl: 0.0, cd: 0.0, dstar_top: 0.0, dstar_bot: 0.0, extrapolated: false };
    let perf = Performance { rpm, thrust: t, torque: q, power: q * omega, ct: 0.0, cp: 0.0, fm: 0.0, tip_mach: 0.3, loads: vec![load] };
    let obs = Observer { distance: 100.0, theta: 60f64.to_radians() };
    let tones = tonal(&rotor, &perf, &ThicknessModel::none(), &air, &obs, 3 * b);
    let rows: Vec<Value> = (1..=3)
        .map(|m| {
            let fwh = tones[m * b - 1].loading;
            let g = gutin(&rotor, &perf, &air, &obs, m);
            json!({ "m": m, "fwh_db": fwh, "gutin_db": g, "diff_db": fwh - g })
        })
        .collect();
    let worst = rows.iter().filter_map(|r| r["diff_db"].as_f64()).map(f64::abs).fold(0.0, f64::max);
    Ok(json!({ "case": "one compact station at 0.8 R, B 2, tip Mach 0.3, T 5 N, Q 0.1 N m, observer 100 m at theta 60 deg", "rows": rows, "worst_abs_diff_db": worst }))
}

/// BPM self-noise against NASA RP-1218 (Brooks, Pope and Marcolini 1989) appendix D, tables D2
/// (untripped NACA 0012, figure 45(a)) and D3 (tripped, 10 segments, rounded tip, figure 91).
/// The tabulated values are the report's published predictions (read from the NTRS PDF, see
/// `acoustics::tests::bpm_naca0012_case`).
fn bpm_check() -> Result<Value, String> {
    let geo = BpmGeometry { r: 1.22, theta: PI / 2.0, phi: PI / 2.0 };
    let nominal = THIRD_OCTAVE_NOMINAL.to_vec();
    let idx = |f: f64| THIRD_OCTAVE_NOMINAL.iter().position(|&x| x == f).ok_or_else(|| format!("{f} Hz is not a nominal third-octave band"));
    let total = |v: &[f64]| 10.0 * v.iter().map(|x| 10f64.powf(x / 10.0)).sum::<f64>().log10();
    let d2: [(f64, f64, f64, f64, f64, f64); 8] = [
        (100.0, 20.654, 28.704, -100.000, -17.142, 29.336),
        (400.0, 39.577, 44.949, 6.266, 6.820, 46.057),
        (1000.0, 47.581, 52.106, 38.756, 22.658, 53.568),
        (2500.0, 54.074, 57.750, 51.298, 47.262, 60.167),
        (3150.0, 55.570, 57.500, 50.766, 48.959, 60.496),
        (4000.0, 56.044, 56.082, 47.711, 41.796, 59.455),
        (10000.0, 50.638, 49.614, 30.419, 20.447, 53.192),
        (20000.0, 45.436, 43.863, -0.924, 8.466, 47.731),
    ];
    let seg = BpmSegment { chord: 0.3048, span: 0.4572, u: 71.3, alpha_deg: 1.516, trip: Trip::Untripped, dstar: None, bluntness: None, tip_alpha_deg: None };
    let b = bpm_segment(&seg, &geo, BPM_NU, BPM_C0, &nominal);
    let (mut rows2, mut worst2) = (Vec::new(), 0.0f64);
    for &(fr, p, s, a, l, tot) in &d2 {
        let i = idx(fr)?;
        let got = [b.pressure[i], b.suction[i], b.separation[i], b.lbl[i]];
        let g_tot = total(&got);
        let want = [p, s, a, l, tot];
        let gots = [got[0], got[1], got[2], got[3], g_tot];
        for k in 0..5 {
            worst2 = worst2.max((gots[k] - want[k]).abs());
        }
        rows2.push(json!({ "f_hz": fr, "model_total_db": g_tot, "table_total_db": tot, "diff_total_db": g_tot - tot }));
    }
    let d3: [(f64, f64, f64, f64, f64, f64); 7] = [
        (100.0, 19.913, 43.883, -19.803, -34.005, 43.900),
        (400.0, 39.024, 55.609, 52.245, 16.940, 57.320),
        (1000.0, 46.980, 60.940, 65.719, 38.475, 67.016),
        (2500.0, 53.456, 55.775, 56.383, 50.351, 60.580),
        (4000.0, 54.799, 52.336, 45.974, 52.694, 58.443),
        (10000.0, 48.936, 44.132, -0.755, 49.955, 53.078),
        (20000.0, 43.583, 35.650, -75.275, 41.466, 46.075),
    ];
    let seg = BpmSegment { chord: 0.1524, span: 0.0305, u: 71.3, alpha_deg: 5.4, trip: Trip::Tripped, dstar: None, bluntness: None, tip_alpha_deg: Some(7.7) };
    let b = bpm_segment(&seg, &geo, BPM_NU, BPM_C0, &nominal);
    let ten = 10.0 * 10f64.log10();
    let (mut rows3, mut worst3) = (Vec::new(), 0.0f64);
    for &(fr, p, s, a, t, tot) in &d3 {
        let i = idx(fr)?;
        let got = [b.pressure[i] + ten, b.suction[i] + ten, b.separation[i] + ten, b.tip[i]];
        let g_tot = total(&got);
        let want = [p, s, a, t, tot];
        let gots = [got[0], got[1], got[2], got[3], g_tot];
        for k in 0..5 {
            worst3 = worst3.max((gots[k] - want[k]).abs());
        }
        rows3.push(json!({ "f_hz": fr, "model_total_db": g_tot, "table_total_db": tot, "diff_total_db": g_tot - tot }));
    }
    Ok(json!({
        "source": "Brooks, Pope and Marcolini, Airfoil Self-Noise and Prediction, NASA RP-1218 (1989), appendix D, tables D2 and D3",
        "d2": { "case": "NACA 0012, chord 0.3048 m, span 0.4572 m, U 71.3 m/s, alpha 1.516 deg, untripped, observer 1.22 m at 90/90 deg", "rows": rows2, "worst_abs_diff_db": worst2 },
        "d3": { "case": "NACA 0012, tripped, 10 segments chord 0.1524 m span 0.0305 m, U 71.3 m/s, alpha 5.4 deg, rounded tip alpha_tip 7.7 deg", "rows": rows3, "worst_abs_diff_db": worst3 },
        "worst_abs_diff_db": worst2.max(worst3),
    }))
}

/// Beam modes of a uniform PC cantilever (8 x 1.5 mm, 90 mm long) against the closed forms:
/// flap (Euler-Bernoulli, beta L 1.8751 and 4.6941) and torsion f = sqrt(G J / (rho Ip)) / (4 L).
fn beam_check() -> Value {
    let (b, h) = (8e-3, 1.5e-3);
    let poly = [(0.0, 0.0), (b, 0.0), (b, h), (0.0, h)];
    let sp = Spanwise::prismatic(0.01, 0.1, &poly, b, 40);
    let mat: Material = structure::PC;
    let s = sp.sec[0];
    let l = sp.radius - sp.rh;
    let base = (mat.e * s.i_flap / (mat.rho * s.a * l.powi(4))).sqrt() / (2.0 * PI);
    let f = mode_frequencies(&sp, &mat, 0.0);
    let flap1 = 1.875_104_07f64.powi(2) * base;
    let flap2 = 4.694_091_13f64.powi(2) * base;
    let tors = (mat.g * s.j / (mat.rho * s.ip)).sqrt() / (4.0 * l);
    let row = |name: &str, model: f64, exact: f64| json!({ "mode": name, "model_hz": model, "closed_form_hz": exact, "rel_err": model / exact - 1.0 });
    json!({
        "case": "uniform PC cantilever, rectangle 8 x 1.5 mm, length 90 mm, 40 elements, not spinning",
        "rows": [row("flap1", f[0], flap1), row("flap2", f[1], flap2), row("torsion1", f[3], tors)],
    })
}

// ---------------------------------------------------------------------------------------------
// Design reports

fn violations_json(d: &Design) -> Value {
    Value::Array(d.violations.iter().map(|(n, a)| json!({ "name": n, "amount": a })).collect())
}

fn frame_json(d: &Design) -> Value {
    match &d.frame {
        Some(f) => json!({ "z_min_mm": f.z_min, "z_max_mm": f.z_max, "r_max_mm": f.r_max, "ok": f.ok }),
        None => json!({ "error": "loft guard failed" }),
    }
}

fn geometry_json(d: &Design, names: &[String]) -> Value {
    let b = &d.rotor.blade;
    json!({
        "blades": d.rotor.blade_count(),
        "diameter_m": 2.0 * b.radius,
        "diameter_in": 2.0 * b.radius / 0.0254,
        "hub_radius_m": b.hub_radius,
        "chord_over_r_bezier": b.chord.0,
        "twist_deg_bezier": b.twist.0,
        "airfoil_root": names.get(b.airfoil_root),
        "airfoil_tip": names.get(b.airfoil_tip),
        "tc_root": b.tc_root,
        "tc_tip": b.tc_tip,
        "tc_hub": b.tc_hub,
        "hub_ramp_end": b.hub_ramp_end,
        "root_chord_m": b.root_chord(),
        "sweep_deg": b.sweep_deg,
        "rake_m": b.rake,
        "tip_start": b.tip_start,
        "azimuths_deg": d.rotor.azimuths.iter().map(|a| a.to_degrees()).collect::<Vec<_>>(),
        "x": d.x,
    })
}

/// Short entry of a design (Pareto front, per blade count).
fn summary_json(d: &Design, names: &[String]) -> Value {
    json!({
        "weight": d.weight,
        "blades": d.rotor.blade_count(),
        "diameter_m": 2.0 * d.rotor.blade.radius,
        "hover_power_w": d.hover.elec_power,
        "hover_shaft_power_w": d.hover.perf.power,
        "hover_rpm": d.hover.perf.rpm,
        "fm": d.hover.perf.fm,
        "dba_1m": d.dba_1m,
        "dba_10m": d.dba_10m,
        "full_thrust_n": d.full.perf.thrust,
        "stall_share": d.stall_share,
        "low_re_share": d.low_re_share,
        "material": d.material,
        "feasible": d.feasible,
        "violation": d.violation,
        "violations": violations_json(d),
        "airfoil_root": names.get(d.rotor.blade.airfoil_root),
        "airfoil_tip": names.get(d.rotor.blade.airfoil_tip),
    })
}

fn loads_json(perf: &Performance) -> Value {
    json!({
        "r": perf.loads.iter().map(|l| l.r).collect::<Vec<_>>(),
        "dt": perf.loads.iter().map(|l| l.dt).collect::<Vec<_>>(),
        "dq": perf.loads.iter().map(|l| l.dq).collect::<Vec<_>>(),
    })
}

/// One point of the rpm sweep.
struct SweepPoint {
    rpm: f64,
    thrust: f64,
    elec_power: f64,
    dba_1m: f64,
}

/// Everything about one design the tables and plots need.
struct DesignReport {
    json: Value,
    sweep: Vec<SweepPoint>,
    /// Hover spectrum at 1 m, theta 135 deg; None when the design has no hover point.
    hover_1m: Option<Spectrum>,
}

impl DesignReport {
    fn new(d: &Design, ctx: &Context, thick: &ThicknessModel, airfoils: &Path) -> DesignReport {
        let names = ctx.polars.names();
        let at = |perf: &Performance, dist: f64, theta_deg: f64| {
            spectrum_with(&d.rotor, perf, thick, &ctx.air, &Observer { distance: dist, theta: theta_deg.to_radians() }, &ctx.full.options)
        };
        let ok = d.hover.perf.rpm.is_finite() && !d.hover.perf.loads.is_empty();
        let angles: Vec<Value> = if ok {
            ANGLES_DEG
                .par_iter()
                .map(|&th| {
                    let (s1, s10) = (at(&d.hover.perf, 1.0, th), at(&d.hover.perf, 10.0, th));
                    json!({
                        "theta_deg": th,
                        "dba_1m": s1.dba,
                        "dba_10m": s10.dba,
                        "tonal_dba_1m": s1.tonal_dba,
                        "broadband_dba_1m": s1.broadband_dba,
                        "quad_dba_1m": quad(&s1).dba,
                        "quad_dba_10m": quad(&s10).dba,
                        "stall_share_1m": s1.broadband_stall_share,
                        "low_re_share_1m": s1.broadband_low_re_share,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let hover_1m = ok.then(|| at(&d.hover.perf, 1.0, THETA_OPT_DEG));

        // Structure per material at full throttle.
        let structure: Vec<Value> = MATERIALS
            .iter()
            .map(|m| match check_result(&d.rotor, &d.full.perf, m, airfoils) {
                Ok(r) => json!({
                    "material": m.name,
                    "max_stress_mpa": r.max_stress_mpa,
                    "safety_factor": r.safety_factor,
                    "tip_deflection_ratio": r.tip_deflection_ratio,
                    "modes_hz": r.modes_hz.iter().map(|(n, f)| json!({ "mode": n, "hz": f })).collect::<Vec<_>>(),
                    "campbell_margin": r.campbell_margin,
                    "flutter_k": r.flutter_k,
                    "pass": r.pass,
                }),
                Err(e) => json!({ "material": m.name, "error": e }),
            })
            .collect();

        // rpm sweep from hover to full throttle.
        let (r0, r1) = (d.hover.perf.rpm, d.full.perf.rpm);
        let sweep: Vec<SweepPoint> = if r0.is_finite() && r1.is_finite() && r1 > r0 {
            (0..SWEEP_POINTS)
                .into_par_iter()
                .map(|i| {
                    let rpm = r0 + (r1 - r0) * i as f64 / (SWEEP_POINTS - 1) as f64;
                    let perf = solve(&d.rotor, &ctx.polars, rpm, 0.0, &ctx.air, &ctx.bemt);
                    let p = point(&ctx.motor, &ctx.supply, perf.clone()).map(|o| o.elec_power).unwrap_or(f64::NAN);
                    let dba = at(&perf, 1.0, THETA_OPT_DEG).dba;
                    SweepPoint { rpm, thrust: perf.thrust, elec_power: p, dba_1m: dba }
                })
                .collect()
        } else {
            Vec::new()
        };

        let json = json!({
            "geometry": geometry_json(d, names),
            "weight": d.weight,
            "hover": op_json(&d.hover),
            "full": op_json(&d.full),
            "dba_1m": d.dba_1m,
            "dba_10m": d.dba_10m,
            "dba_full_1m": d.dba_full_1m,
            "observer_theta_deg": THETA_OPT_DEG,
            "angles": angles,
            "stall_share": d.stall_share,
            "low_re_share": d.low_re_share,
            "structure": structure,
            "material": d.material,
            "frame_fit": frame_json(d),
            "violations": violations_json(d),
            "violation": d.violation,
            "feasible": d.feasible,
            "hover_loads": loads_json(&d.hover.perf),
            "full_loads": loads_json(&d.full.perf),
            "rpm_sweep": sweep.iter().map(|p| json!({ "rpm": p.rpm, "thrust_n": p.thrust, "elec_power_w": p.elec_power, "dba_1m": p.dba_1m })).collect::<Vec<_>>(),
            "hover_spectrum_1m": match &hover_1m {
                Some(s) => json!({
                    "bands": s.bands.iter().map(|b| [b.0, b.1]).collect::<Vec<_>>(),
                    "tones": s.tones.iter().filter(|t| t.spl > SPL_FLOOR_DB + 1.0).map(|t| [t.f, t.spl]).collect::<Vec<_>>(),
                }),
                None => json!({ "error": "no hover point" }),
            },
        });
        DesignReport { json, sweep, hover_1m }
    }
}

// ---------------------------------------------------------------------------------------------
// Momentum theory bound (spec 2)

/// Rotor thrust at the rpm where its battery power on the pack equals `p_target` (bisection
/// between 1,000 rpm and its full throttle rpm), with the rpm. NaN when out of reach.
fn thrust_at_power(d: &Design, ctx: &Context, p_target: f64, shaft: bool) -> (f64, f64) {
    let power = |rpm: f64| {
        let perf = solve(&d.rotor, &ctx.polars, rpm, 0.0, &ctx.air, &ctx.bemt);
        let p = if shaft { perf.power } else { point(&ctx.motor, &ctx.supply, perf.clone()).map(|o| o.elec_power).unwrap_or(f64::INFINITY) };
        (p, perf.thrust)
    };
    let (mut lo, mut hi) = (1000.0, d.full.perf.rpm);
    if !(hi.is_finite() && p_target.is_finite()) || power(hi).0 < p_target {
        return (f64::NAN, f64::NAN);
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if power(mid).0 < p_target {
            lo = mid
        } else {
            hi = mid
        }
    }
    let rpm = 0.5 * (lo + hi);
    (power(rpm).1, rpm)
}

fn bound_json(base: &Design, chosen: &Design, ctx: &Context) -> Value {
    let t = HOVER_THRUST_N;
    let rho = ctx.air.rho;
    let one = |d: &Design| {
        let area = PI * d.rotor.blade.radius.powi(2);
        let p_ideal = t.powf(1.5) / (2.0 * rho * area).sqrt();
        let fm = d.hover.perf.fm;
        json!({
            "diameter_m": 2.0 * d.rotor.blade.radius,
            "disc_area_m2": area,
            "p_ideal_w": p_ideal,
            "shaft_power_w": d.hover.perf.power,
            "elec_power_w": d.hover.elec_power,
            "fm": fm,
            // The real ceiling at this design's own disc: FM = 1.
            "ceiling_hover_power_gain_fm_1": 1.0 - fm,
            "ceiling_thrust_ratio_fm_1": (1.0 / fm).powf(2.0 / 3.0),
        })
    };
    let (fb, fc) = (base.hover.perf.fm, chosen.hover.perf.fm);
    let area_ratio = (chosen.rotor.blade.radius / base.rotor.blade.radius).powi(2);
    let (t_elec, rpm_elec) = thrust_at_power(chosen, ctx, base.hover.elec_power, false);
    let (t_shaft, rpm_shaft) = thrust_at_power(chosen, ctx, base.hover.perf.power, true);
    json!({
        "formula": "P_ideal = T^1.5 / sqrt(2 rho A), FM = P_ideal / P_shaft. Ceiling at a design's own disc: FM = 1, so power gain 1 - FM and thrust ratio (1/FM)^(2/3) at equal shaft power. Estimate between designs: T2/T1 = (FM2/FM1)^(2/3) (A2/A1)^(1/3) with both FM taken at hover; FM changes with thrust, so this is an estimate, not a bound (the measured ratios below can exceed it).",
        "hover_thrust_n": t,
        "baseline": one(base),
        "chosen": one(chosen),
        "hover_elec_power_gain": 1.0 - chosen.hover.elec_power / base.hover.elec_power,
        "hover_shaft_power_gain": 1.0 - chosen.hover.perf.power / base.hover.perf.power,
        // Estimates at equal shaft power from the hover FM of each design. FM varies with thrust,
        // so these are not bounds. The first ignores the change of disc area (as if both discs
        // were equal), the second includes it.
        "thrust_ratio_estimate_fm_hover_if_equal_area": (fc / fb).powf(2.0 / 3.0),
        "thrust_ratio_estimate_fm_hover_with_area": (fc / fb).powf(2.0 / 3.0) * area_ratio.powf(1.0 / 3.0),
        "area_ratio": area_ratio,
        "thrust_ratio_at_baseline_hover_elec_power": t_elec / t,
        "rpm_at_baseline_hover_elec_power": rpm_elec,
        "thrust_ratio_at_baseline_hover_shaft_power": t_shaft / t,
        "rpm_at_baseline_hover_shaft_power": rpm_shaft,
    })
}

// ---------------------------------------------------------------------------------------------
// Plots

/// Writes one PNG; a failure is logged and pushed to `errors`, the run goes on.
fn write_png(out: &Path, name: &str, png: Vec<u8>, errors: &mut Vec<String>) {
    if let Err(e) = std::fs::write(out.join(name), png) {
        eprintln!("prop5: cannot write {name}: {e}");
        errors.push(format!("{name}: {e}"));
    }
}

#[allow(clippy::too_many_arguments)]
/// Writes every plot; returns the errors (file not written, plot skipped), empty when all went.
fn write_plots(out: &Path, base: &Design, chosen: &Design, br: &DesignReport, cr: &DesignReport, front: &[Design], per_blade: &[Design], airfoils: &Path) -> Vec<String> {
    let mut errors: Vec<String> = Vec::new();
    let lbl_b = "51466 IDENTIFIED".to_string();
    let lbl_c = format!("PROP5 CHOSEN (B {})", chosen.rotor.blade_count());
    let sweep = |r: &DesignReport, f: fn(&SweepPoint) -> f64| r.sweep.iter().map(|p| (p.rpm, f(p))).collect::<Vec<_>>();
    let pair = |f: fn(&SweepPoint) -> f64| {
        vec![Series { label: lbl_b.clone(), xy: sweep(br, f), color: BASE_COL }, Series { label: lbl_c.clone(), xy: sweep(cr, f), color: CHOSEN_COL }]
    };
    write_png(out, "thrust_vs_rpm.png", plot::lines("THRUST VS RPM, HOVER TO FULL THROTTLE (6S PACK)", "RPM", "THRUST (N)", &pair(|p| p.thrust), false), &mut errors);
    write_png(out, "battery_power_vs_rpm.png", plot::lines("BATTERY POWER VS RPM, ONE MOTOR (6S PACK)", "RPM", "BATTERY POWER (W)", &pair(|p| p.elec_power), false), &mut errors);
    write_png(out, "dba_vs_rpm.png", plot::lines("NOISE VS RPM, ONE ROTOR, 1 M, 45 DEG BELOW DISC", "RPM", "LEVEL (DBA)", &pair(|p| p.dba_1m), false), &mut errors);

    // Levels more than SPECTRUM_RANGE_DB below the loudest band or tone add nothing to the
    // dBA and would stretch the axis down to the numerical floor: left out of the picture.
    let spec = |s: &Spectrum| -> (Vec<(f64, f64)>, Vec<(f64, f64)>) {
        let top = s.bands.iter().map(|b| b.1).chain(s.tones.iter().map(|t| t.spl)).fold(f64::MIN, f64::max);
        let keep = |l: f64| l > SPL_FLOOR_DB + 1.0 && l >= top - SPECTRUM_RANGE_DB;
        (s.bands.iter().copied().filter(|b| keep(b.1)).collect(), s.tones.iter().filter(|t| keep(t.spl)).map(|t| (t.f, t.spl)).collect())
    };
    for (file, r, name) in [("hover_spectrum_chosen.png", cr, lbl_c.as_str()), ("hover_spectrum_baseline.png", br, lbl_b.as_str())] {
        match &r.hover_1m {
            Some(s) => {
                let (bands, tones) = spec(s);
                let title = format!("HOVER SPECTRUM AT 1 M, {name}: {:.1} DBA", s.dba);
                write_png(out, file, plot::bars(&title, "FREQUENCY (HZ)", "SPL (DB RE 20 UPA)", &bands, &tones), &mut errors);
            }
            None => {
                eprintln!("prop5: {file} skipped: {name} has no hover point");
                errors.push(format!("{file}: skipped, no hover point"));
            }
        }
    }
    write_png(out, "blade_chosen.png", plot::blade_views(&chosen.rotor), &mut errors);
    write_png(out, "blade_baseline.png", plot::blade_views(&base.rotor), &mut errors);

    // Campbell diagram of the chosen design in its passing material (or the first tried).
    let mat = MATERIALS.iter().find(|m| Some(m.name) == chosen.material).unwrap_or(&MATERIALS[0]);
    let r_max = 1.15 * if chosen.full.perf.rpm.is_finite() { chosen.full.perf.rpm } else { 30_000.0 };
    let rpms: Vec<f64> = (0..CAMPBELL_POINTS).map(|i| r_max * i as f64 / (CAMPBELL_POINTS - 1) as f64).collect();
    match structure::campbell_result(&chosen.rotor, mat, airfoils, &rpms) {
        Ok(rows) => {
            let mode_cols = [[40, 90, 190], [120, 60, 170], [30, 150, 70], [205, 70, 55]];
            let mut series: Vec<Series> = (0..4)
                .map(|k| Series { label: MODE_NAMES[k].to_uppercase(), xy: rpms.iter().zip(&rows).map(|(&r, row)| (r, row[k])).collect(), color: mode_cols[k] })
                .collect();
            for k in 1..=MAX_HARMONIC {
                let g = (200 - 18 * k as i32).clamp(60, 200) as u8;
                series.push(Series { label: format!("{k}P"), xy: vec![(0.0, 0.0), (r_max, k as f64 * r_max / 60.0)], color: [g, g, g] });
            }
            let title = format!("CAMPBELL, PROP5 IN {}, FULL THROTTLE {:.0} RPM", mat.name.to_uppercase(), chosen.full.perf.rpm);
            write_png(out, "campbell_chosen.png", plot::lines(&title, "RPM", "FREQUENCY (HZ)", &series, false), &mut errors);
        }
        Err(e) => {
            eprintln!("prop5: campbell_chosen.png skipped: {e}");
            errors.push(format!("campbell_chosen.png: {e}"));
        }
    }

    // Pareto: hover battery power against hover dBA at 1 m.
    let pts = |f: &dyn Fn(&Design) -> bool| front.iter().filter(|d| f(d)).map(|d| (d.hover.elec_power, d.dba_1m)).collect::<Vec<_>>();
    let series = vec![
        Series { label: "FEASIBLE".into(), xy: pts(&|d| d.feasible), color: FEAS_COL },
        Series { label: "INFEASIBLE".into(), xy: pts(&|d| !d.feasible), color: INFEAS_COL },
        Series { label: lbl_b.clone(), xy: vec![(base.hover.elec_power, base.dba_1m)], color: BASE_COL },
        Series { label: lbl_c.clone(), xy: vec![(chosen.hover.elec_power, chosen.dba_1m)], color: CHOSEN_COL },
    ];
    write_png(out, "pareto.png", plot::scatter("PARETO SCAN: HOVER POWER VS HOVER NOISE, ONE ROTOR AT 1 M", "HOVER BATTERY POWER (W)", "LEVEL (DBA)", &series), &mut errors);

    // Best per blade count.
    let col = |d: &Design| if d.feasible { FEAS_COL } else { INFEAS_COL };
    let pc: Vec<(f64, f64, [u8; 3])> = per_blade.iter().map(|d| (d.rotor.blade_count() as f64, d.hover.elec_power, col(d))).collect();
    let dc: Vec<(f64, f64, [u8; 3])> = per_blade.iter().map(|d| (d.rotor.blade_count() as f64, d.dba_1m, col(d))).collect();
    let leg = [("FEASIBLE", FEAS_COL), ("INFEASIBLE (LEAST VIOLATING)", INFEAS_COL)];
    write_png(out, "per_blade_count_power.png", plot::columns("BEST DESIGN PER BLADE COUNT: HOVER BATTERY POWER", "BLADE COUNT", "HOVER BATTERY POWER (W)", &pc, 1, &leg), &mut errors);
    write_png(out, "per_blade_count_dba.png", plot::columns("BEST DESIGN PER BLADE COUNT: HOVER NOISE AT 1 M", "BLADE COUNT", "LEVEL (DBA)", &dc, 1, &leg), &mut errors);
    errors
}
