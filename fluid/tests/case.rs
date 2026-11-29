//! The general case API (docs/fluid/CASE.md): schema, validation, estimate, a small end-to-end
//! run per template, progress, cancellation and determinism.
//!
//! `cargo test --release -p viaform-fluid --test case -- --nocapture`

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use viaform_fluid::acoustics;
use viaform_fluid::call;
use viaform_fluid::case::{self, Case, RunControl};
use viaform_fluid::cases;

fn parse(v: &Value) -> Case {
    Case::from_json(v).unwrap_or_else(|e| panic!("{}: {}", e.code, e.message))
}

fn codes(v: &Value) -> (Vec<String>, Vec<String>) {
    let c = parse(v);
    let r = case::validate(&c);
    (
        r.errors.iter().map(|e| e.code.to_string()).collect(),
        r.warnings.iter().map(|e| e.code.to_string()).collect(),
    )
}

/// 2D Taylor-Couette cell: inner cylinder of radius R1 = 8 mm turning at `omega` rad/s inside
/// a fixed outer cylinder of radius R2 = 16 mm (an inside-out body), one periodic cell in z.
fn taylor_couette(omega: f64, seconds: f64) -> Value {
    json!({
        "name": "taylor couette",
        "units": "mm",
        "fluid": {"rho": 1000.0, "nu": 6.4e-5},
        "domain": {"size": [36, 36, 1], "cell": 1.0,
                   "faces": {"default": "wall", "z_min": "periodic", "z_max": "periodic"}},
        "bodies": [
            {"name": "rotor", "geometry": {"type": "cylinder", "center": [0, 0, 0], "axis": [0, 0, 1], "radius": 8.0, "length": 10.0},
             "motion": {"type": "rotation", "rpm": omega * 60.0 / (2.0 * std::f64::consts::PI), "axis": [0, 0, 1], "spin_up_s": 0.3}},
            {"name": "stator", "inside_out": true, "geometry": {"type": "cylinder", "center": [0, 0, 0], "axis": [0, 0, 1], "radius": 16.0, "length": 10.0},
             "outputs": {"loads": false}}
        ],
        "run": {"duration": {"seconds": seconds}, "mach": 0.1, "les": "off", "averaging": {"last_fraction": 0.25}}
    })
}

#[test]
fn schema_round_trip() {
    for (name, params) in [
        ("propeller_bench", json!({})),
        ("external_aero", json!({})),
        ("channel", json!({"kind": "pipe"})),
        ("cooling", json!({})),
    ] {
        let v = call("template", &json!({"name": name, "params": params})).unwrap();
        let c = parse(&v);
        let back = c.to_json();
        let c2 = parse(&back);
        assert_eq!(c.hash(), c2.hash(), "{name}");
        // The mesh index may reorder triangles on reload; the hash puts them in canonical order.
        if name != "propeller_bench" {
            assert_eq!(back, c2.to_json(), "{name}");
        }
        let val = case::validate(&c);
        assert!(val.ok, "{name}: {:?}", val.errors);
    }
    // Shorthands and defaults.
    let c = parse(&json!({"domain": {"size": [10, 10, 10], "cell": 1, "faces": {"x_min": {"type": "inlet", "velocity": [1, 0, 0]}, "x_max": "outlet"}}}));
    assert_eq!(c.units, case::LengthUnit::Mm);
    assert_eq!(c.run.mach, 0.1);
    let f = c.domain.faces.resolved();
    assert_eq!(f[2], case::FaceSpec::Slip);
    assert_eq!(f[1], case::FaceSpec::Outlet { pressure: 0.0 });
    // Fluid presets follow the temperature.
    let a20 = case::FluidProps::air(20.0);
    assert!((a20.rho - 1.204).abs() < 0.002 && (a20.nu - 1.516e-5).abs() < 0.03e-5 && (a20.c - 343.2).abs() < 0.5);
    let w20 = case::FluidProps::water(20.0);
    assert!((w20.rho - 998.2).abs() < 0.2 && (w20.nu - 1.003e-6).abs() < 0.02e-6 && (w20.c - 1482.0).abs() < 2.0);
    // Base64 of f32.
    let s = case::f32_base64([1.0, -2.5, 3.25]);
    assert_eq!(case::f32_from_base64(&s).unwrap(), vec![1.0f32, -2.5, 3.25]);
    assert_eq!(case::base64(b"Man"), "TWFu");
    assert_eq!(case::base64(b"Ma"), "TWE=");
}

#[test]
fn validation_codes() {
    let base = || json!({"domain": {"size": [40, 20, 20], "cell": 1, "faces": {"x_min": {"type": "inlet", "velocity": [5, 0, 0]}, "x_max": "outlet"}},
                       "bodies": [{"name": "ball", "geometry": {"type": "sphere", "center": [0, 0, 0], "radius": 4}}], "run": {"duration": {"steps": 10}}});
    assert_eq!(codes(&base()), (vec![], vec![]));

    let mut v = base();
    v["run"]["mach"] = json!(0.4);
    assert!(codes(&v).0.contains(&"mach_too_high".into()));

    let mut v = base();
    v["bodies"][0]["geometry"]["center"] = json!([18, 0, 0]);
    assert!(codes(&v).0.contains(&"body_crosses_domain".into()));
    v["bodies"][0]["geometry"]["center"] = json!([100, 0, 0]);
    assert!(codes(&v).0.contains(&"body_outside_domain".into()));

    let mut v = base();
    v["domain"]["cell"] = json!(0.05);
    let c = parse(&v);
    let r = case::validate(&c);
    let e = r.errors.iter().find(|e| e.code == "cell_budget").expect("cell_budget");
    assert!(e.message.contains("GB"), "{}", e.message);

    // A fast rotor: the physical tip Mach number is above 0.3.
    let mut v = base();
    v["bodies"][0]["motion"] = json!({"type": "rotation", "rpm": 300000, "axis": [0, 0, 1]});
    let (errs, warns) = codes(&v);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(warns.contains(&"compressibility".into()), "{warns:?}");

    let mut v = base();
    v["domain"]["faces"] = json!({"default": "slip"});
    assert!(codes(&v).0.contains(&"no_velocity_scale".into()));

    let mut v = base();
    v["probes"] = json!([{"type": "point", "name": "far", "position": [0, 50, 0]}]);
    assert!(codes(&v).0.contains(&"probe_outside_domain".into()));

    let mut v = base();
    v["acoustics"] = json!({"surfaces": [{"type": "solid", "body": "nope"}], "observers": [{"position": [0, 0, 1000]}]});
    assert!(codes(&v).0.contains(&"unknown_body".into()));
    v["acoustics"] = json!({"surfaces": [{"type": "permeable_box", "half": [5, 5, 5]}], "observers": []});
    assert!(codes(&v).0.contains(&"no_observers".into()));

    let mut v = base();
    v["thermal"] = json!({});
    v["bodies"][0]["motion"] = json!({"type": "rotation", "rpm": 100});
    assert!(codes(&v).0.contains(&"not_available".into()));

    let mut v = base();
    v["domain"]["faces"]["y_min"] = json!("periodic");
    assert!(codes(&v).0.contains(&"bad_face".into()));

    let mut v = base();
    v["run"]["duration"] = json!({"steps": 10, "seconds": 1});
    assert!(codes(&v).0.contains(&"bad_duration".into()));

    // Unknown fields are refused at parse time with a message naming them.
    let e = Case::from_json(&json!({"domain": {"size": [1, 1, 1], "cell": 1}, "colour": "red"})).unwrap_err();
    assert_eq!(e.code, "bad_case");
    assert!(e.message.contains("colour"), "{}", e.message);
    // Running an invalid case gives the first error's code.
    let mut v = base();
    v["run"]["mach"] = json!(0.4);
    assert_eq!(call("run", &json!({"case": v})).unwrap_err().code, "mach_too_high");
}

#[test]
fn estimate_numbers() {
    let v = taylor_couette(10.0, 1.0);
    let c = parse(&v);
    let e = case::estimate(&c, None).unwrap();
    assert_eq!(e.cells, 36 * 36);
    assert_eq!(e.grid, [36, 36, 1]);
    // u_ref = omega R1 = 0.08 m/s at lattice Mach 0.1: dt = 0.1 cs dx / u.
    let dt = 0.1 / 3f64.sqrt() * 1e-3 / 0.08;
    assert!((e.dt_s - dt).abs() < 1e-12 * dt.max(1.0), "{} {dt}", e.dt_s);
    assert_eq!(e.steps, (1.0 / dt).round() as u64);
    assert!((e.memory_cpu_gb - e.cells as f64 * case::CPU_BYTES_PER_CELL / 1e9).abs() < 1e-15);
    assert!((e.wall_cpu_s - e.updates / (case::CPU_MLUPS * 1e6)).abs() < 1e-9);
    assert!(e.wall_gpu_s.unwrap() < e.wall_cpu_s);

    // The propeller bench is refined: three levels, finer levels counted 2^l times.
    let v = cases::template("propeller_bench", &json!({"cells_per_diameter": 16})).unwrap();
    let e = case::estimate(&parse(&v), Some((10.0, 1000.0))).unwrap();
    assert_eq!(e.cells_per_level.len(), 3);
    let per: f64 = e.cells_per_level.iter().enumerate().map(|(l, c)| *c as f64 * (1u64 << l) as f64).sum();
    assert!((e.updates - per * e.steps as f64).abs() < 1.0);
    assert!(e.wall_gpu_s.is_none(), "no refinement on the GPU yet");
    assert_eq!(e.backend, "cpu_refined");
    assert!(e.memory_cpu_gb > 0.0 && e.memory_cpu_gb < 1.0, "{}", e.memory_cpu_gb);
    println!("propeller estimate: {}", serde_json::to_string(&e).unwrap());
}

#[test]
fn taylor_couette_torque() {
    // Analytic torque per length on the inner cylinder: -4 pi mu omega R1^2 R2^2 / (R2^2 - R1^2).
    let omega = 10.0;
    let t0 = Instant::now();
    let c = parse(&taylor_couette(omega, 3.0));
    let mut reports = 0;
    let mut cb = |_: &case::Progress| reports += 1;
    let r = case::run_case(&c, RunControl { cancel: None, progress: Some(&mut cb) }).unwrap();
    let (r1, r2, mu, len) = (8e-3, 16e-3, 1000.0 * 6.4e-5, 1e-3);
    let analytic = -4.0 * std::f64::consts::PI * mu * omega * r1 * r1 * r2 * r2 / (r2 * r2 - r1 * r1) * len;
    let b = &r.bodies[0];
    let tq = b["axis_torque_nm"]["mean"].as_f64().unwrap();
    let power = b["power_w"]["mean"].as_f64().unwrap();
    println!(
        "Taylor-Couette: torque {tq:.4e} N m, analytic {analytic:.4e}, ratio {:.4}, power {power:.4e} W, {} steps, {:.1} s, {reports} reports",
        tq / analytic,
        r.steps,
        t0.elapsed().as_secs_f64()
    );
    assert!(tq < 0.0, "the fluid resists the rotation");
    assert!((tq / analytic - 1.0).abs() < 0.12, "ratio {}", tq / analytic);
    assert!((power + tq * omega).abs() < 1e-9 * power.abs().max(1e-30) + 1e-15);
    assert!(power > 0.0);
    assert!(reports >= 10);
    assert_eq!(r.provenance["backend"], "cpu");
    assert_eq!(r.provenance["case_hash"], c.hash());
    let n = r.series["t_s"].as_array().unwrap().len();
    assert!(n > 100);
    assert_eq!(r.series["bodies"][0]["axis_torque_nm"].as_array().unwrap().len(), n);
}

#[test]
fn sphere_drag_matches_the_wind_tunnel_op() {
    // Re 10 sphere, D = 8 cells, in a 48 x 32 x 32 mm tunnel: the case API and the legacy `run`
    // op solve the same problem, so they must agree; Schiller and Naumann sets the scale
    // (the blockage of a 32 mm tunnel raises the drag).
    let (u, d, nu, rho) = (0.1, 8e-3, 8e-5, 1.2);
    let legacy = call(
        "run",
        &json!({"domain_mm": [48, 32, 32], "voxel_mm": 1, "fluid": {"density": rho, "viscosity": nu}, "inlet_velocity": u,
                "obstacles": [{"type": "sphere", "center": [16, 16, 16], "radius": 4}], "steps": 6000, "tolerance": 1e-6}),
    )
    .unwrap();
    let ramp_s = 48e-3 / u;
    let v = json!({
        "fluid": {"rho": rho, "nu": nu},
        "domain": {"size": [48, 32, 32], "origin": [0, 0, 0], "cell": 1,
                   "faces": {"x_min": {"type": "inlet", "velocity": [u, 0, 0]}, "x_max": "outlet"}},
        "bodies": [{"name": "sphere", "geometry": {"type": "sphere", "center": [16, 16, 16], "radius": 4},
                    "outputs": {"reference": {"area": std::f64::consts::PI * 16.0, "length": 8}}}],
        "run": {"duration": {"seconds": 6000.0 * 0.1 / 3f64.sqrt() * 1e-3 / u}, "inlet_ramp_s": ramp_s,
                "convergence": {"tolerance": 1e-6, "check_every": 100}, "averaging": {"last_fraction": 0.05}}
    });
    let r = case::run_case(&parse(&v), RunControl::none()).unwrap();
    let ours = r.bodies[0]["drag_n"].as_f64().unwrap();
    let theirs = legacy["drag_n"].as_f64().unwrap();
    let re = u * d / nu;
    let cd_sn = 24.0 / re * (1.0 + 0.15 * re.powf(0.687));
    let cd = r.bodies[0]["cd"].as_f64().unwrap();
    println!(
        "sphere Re {re}: case drag {ours:.4e} N (cd {cd:.3}), legacy {theirs:.4e} N, Schiller-Naumann cd {cd_sn:.3}, converged {:?}, {} steps",
        r.converged, r.steps
    );
    assert!((ours / theirs - 1.0).abs() < 0.03, "{ours} vs {theirs}");
    assert!(cd / cd_sn > 0.9 && cd / cd_sn < 1.7, "cd {cd} vs {cd_sn}");
    assert!((r.bodies[0]["reynolds"].as_f64().unwrap() - re).abs() < 1e-9);
}

#[test]
fn rotor_tone_at_blade_passing() {
    // Two-blade test rotor, D = 16 mm on 1 mm cells, tip at 10 m/s, FW-H on a permeable
    // cylinder, observer 1 m away in the rotor plane. A symmetric two-blade rotor radiates at
    // the blade-passing frequency (2 per revolution), not at the shaft frequency. The fluid's
    // sound speed is 40 m/s, so the tip Mach number is 0.25: at a realistic tip Mach number
    // of 0.03 the steady loading tone is suppressed by the Bessel factor J_B(B M) and sinks
    // under the broadband noise of the moving staircase wall; the lattice run is the same.
    let d = 16.0;
    let omega = 10.0 / 8e-3;
    let rpm = omega * 60.0 / (2.0 * std::f64::consts::PI);
    let v = json!({
        "name": "tiny rotor",
        "fluid": {"rho": 1.2, "nu": 1e-3, "c": 40.0},
        "domain": {"size": [40, 40, 40], "cell": 1, "faces": {"default": "far_field"}},
        "bodies": [{"name": "rotor", "geometry": {"type": "mesh", "mesh": cases::test_rotor(d, 2, 20.0)},
                    "motion": {"type": "rotation", "rpm": rpm, "axis": [0, 0, 1], "spin_up_revolutions": 0.5},
                    "outputs": {"rotor": {"diameter": d, "blades": 2}}}],
        "acoustics": {"surfaces": [{"type": "permeable_cylinder", "radius": 0.6 * d + 2.0, "length": 0.6 * d + 4.0}],
                      "observers": [{"name": "in plane", "position": [1000, 0, 0]}],
                      "start_s": 1.0 * 60.0 / rpm, "harmonics": 3},
        "run": {"duration": {"revolutions": 3.0}, "mach": 0.1, "backend": "cpu", "averaging": {"last_revolutions": 1.5}}
    });
    let t0 = Instant::now();
    let r = case::run_case(&parse(&v), RunControl::none()).unwrap();
    let a = r.acoustics.as_ref().unwrap();
    let o = &a["observers"][0];
    let bpf = 2.0 * rpm / 60.0;
    let p: Vec<f64> = case::f32_from_base64(o["signal"]["pressure_pa"].as_str().unwrap()).unwrap().iter().map(|x| *x as f64).collect();
    let dt = o["signal"]["dt_s"].as_f64().unwrap();
    let t = acoustics::tones(&p, o["signal"]["t0_s"].as_f64().unwrap(), dt, &[0.5 * bpf, bpf]);
    println!(
        "rotor: {} samples, OASPL {:.1} dB, shaft tone {:.1} dB, BPF ({bpf:.0} Hz) tone {:.1} dB, power {:.3e} W, CT {:.4}, {:.1} s",
        p.len(),
        o["oaspl_db"].as_f64().unwrap(),
        t[0].spl,
        t[1].spl,
        r.bodies[0]["power_w"]["mean"].as_f64().unwrap(),
        r.bodies[0]["rotor"]["ct"].as_f64().unwrap(),
        t0.elapsed().as_secs_f64()
    );
    assert!((o["tones"][0]["f_hz"].as_f64().unwrap() - bpf).abs() < 1e-9);
    assert!(t[1].spl > t[0].spl + 6.0, "BPF {} dB vs shaft {} dB", t[1].spl, t[0].spl);
    assert!(o["oaspl_db"].as_f64().unwrap().is_finite());
    assert!(r.bodies[0]["power_w"]["mean"].as_f64().unwrap() > 0.0);
    assert!(o["psychoacoustics"]["loudness_sone"].as_f64().unwrap().is_finite());
}

#[test]
fn channel_pressure_gradient() {
    // Plane Poiseuille between plates 10 mm apart: dp/dx = 12 mu U / H^2 in the developed part.
    let v = cases::template(
        "channel",
        &json!({"kind": "plates", "length_mm": 100, "height_mm": 10, "cells_across": 10, "mean_velocity": 0.05,
                "fluid": {"rho": 1000, "nu": 2e-5}, "flow_throughs": 4}),
    )
    .unwrap();
    let mut v = v;
    v["run"]["mach"] = json!(0.1);
    v["probes"] = json!([
        {"type": "point", "name": "a", "position": [-25, 0, 0], "quantities": ["pressure", "velocity"]},
        {"type": "point", "name": "b", "position": [25, 0, 0], "quantities": ["pressure", "velocity"]}
    ]);
    let r = case::run_case(&parse(&v), RunControl::none()).unwrap();
    let last = |i: usize| {
        let d = case::f32_from_base64(r.probes[i]["data"].as_str().unwrap()).unwrap();
        d[d.len() - 4..].to_vec()
    };
    let (a, b) = (last(0), last(1));
    let dp = (a[0] - b[0]) as f64;
    let analytic = 12.0 * 1000.0 * 2e-5 * 0.05 / (10e-3f64).powi(2) * 50e-3;
    println!("channel: dp {dp:.4e} Pa, analytic {analytic:.4e}, centre u {:.4} m/s (1.5 U = 0.075), converged {:?}", b[1], r.converged);
    assert!((dp / analytic - 1.0).abs() < 0.1, "{dp} vs {analytic}");
    assert!((b[1] as f64 / 0.075 - 1.0).abs() < 0.05);
    assert!(r.faces["pressure_drop_pa"].as_f64().unwrap() > dp);
}

#[test]
fn cooling_heats_the_air() {
    let v = cases::template(
        "cooling",
        // 0.05 m/s on 2 mm cells: cell Peclet number 4.6, inside the D3Q7 solver's comfort zone.
        &json!({"block_mm": [10, 10, 5], "cells_per_block": 5, "velocity": 0.05, "block_c": 60, "inlet_c": 25, "flow_throughs": 2.0}),
    )
    .unwrap();
    assert!(case::validate(&parse(&v)).warnings.is_empty());
    let mut fast = v.clone();
    fast["domain"]["faces"]["x_min"]["velocity"] = json!([2.0, 0, 0]);
    assert!(case::validate(&parse(&fast)).warnings.iter().any(|w| w.code == "thermal_peclet"));
    let r = case::run_case(&parse(&v), RunControl::none()).unwrap();
    let th = r.thermal.as_ref().unwrap();
    let q = th["heat_w"]["mean"].as_f64().unwrap();
    let tmax = th["max_fluid_c"].as_f64().unwrap();
    let tmin = th["min_fluid_c"].as_f64().unwrap();
    println!("cooling: {q:.4} W, fluid {tmin:.3} to {tmax:.2} C, outlet {:.3} C", th["outlet_mean_c"].as_f64().unwrap());
    assert!(q > 0.0);
    assert!(tmax > 25.0 && tmax <= 60.0 + 1e-6);
    // The D3Q7 solver undershoots a little next to the hot corners (no limiter).
    assert!(tmin > 25.0 - 0.1 * 35.0, "{tmin}");
    assert!(th["outlet_mean_c"].as_f64().unwrap() > 25.0);
    assert!(r.bodies[0]["drag_n"].as_f64().unwrap() > 0.0);
}

#[test]
fn propeller_template_runs_refined() {
    // The bench template on its refined grid with the built-in test rotor, coarse and short.
    let v = cases::template(
        "propeller_bench",
        &json!({"cells_per_diameter": 12, "diameter_mm": 120, "rpm": 3000, "revolutions": 1.5, "acoustics": false, "backend": "cpu"}),
    )
    .unwrap();
    let mut v = v;
    v["bodies"][0]["motion"]["spin_up_revolutions"] = json!(0.5);
    v["run"]["averaging"] = json!({"last_revolutions": 0.5});
    let t0 = Instant::now();
    let r = case::run_case(&parse(&v), RunControl::none()).unwrap();
    let b = &r.bodies[0];
    println!(
        "propeller: levels {}, cells {}, thrust {} N, power {} W, CT {}, CP {}, FM {}, {:.1} s",
        r.summary["levels"], r.summary["cells"], b["thrust_n"]["mean"], b["power_w"]["mean"], b["rotor"]["ct"], b["rotor"]["cp"],
        b["rotor"]["fm"], t0.elapsed().as_secs_f64()
    );
    assert_eq!(r.summary["levels"], 3);
    assert_eq!(r.provenance["backend"], "cpu_refined");
    assert!(b["power_w"]["mean"].as_f64().unwrap() > 0.0);
    assert!(b["rotor"]["ct"].as_f64().unwrap().is_finite());
    // Two props side by side: two separate cases.
    let two = cases::template("propeller_bench", &json!({"compare": [{"rpm": 5000}, {"rpm": 6000, "diameter_mm": 100}]})).unwrap();
    let cs = two["cases"].as_array().unwrap();
    assert_eq!(cs.len(), 2);
    assert_eq!(cs[1]["bodies"][0]["outputs"]["rotor"]["diameter"], 100.0);
    assert!(case::validate(&parse(&cs[0])).ok && case::validate(&parse(&cs[1])).ok);
}

#[test]
fn cancel_a_job() {
    let v = taylor_couette(10.0, 1000.0);
    let start = call("start", &json!({"case": v})).unwrap();
    let job = start["job"].as_u64().unwrap();
    let t0 = Instant::now();
    loop {
        let p = call("poll", &json!({"job": job})).unwrap();
        if p["progress"].is_object() {
            assert_eq!(p["state"], "running");
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(120), "no progress");
        std::thread::sleep(Duration::from_millis(20));
    }
    call("cancel", &json!({"job": job})).unwrap();
    let r = loop {
        let r = call("result", &json!({"job": job})).unwrap();
        if r["state"] != "running" {
            break r;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(r["state"], "cancelled");
    assert!(r["result"]["cancelled"].as_bool().unwrap());
    let steps = r["result"]["steps"].as_u64().unwrap();
    assert!(steps < start["summary"]["steps"].as_u64().unwrap());
    let p = call("poll", &json!({"job": job, "since": 0})).unwrap();
    assert_eq!(p["state"], "cancelled");
    assert!(!p["history"].as_array().unwrap().is_empty());
    call("drop", &json!({"job": job})).unwrap();
    assert_eq!(call("poll", &json!({"job": job})).unwrap_err().code, "unknown_job");

    // The in-process flag stops a run too.
    let flag = AtomicBool::new(false);
    let mut n = 0;
    let mut cb = |_: &case::Progress| {
        n += 1;
        if n == 3 {
            flag.store(true, Ordering::Relaxed);
        }
    };
    let r = case::run_case(&parse(&taylor_couette(10.0, 1000.0)), RunControl { cancel: Some(&flag), progress: Some(&mut cb) }).unwrap();
    assert!(r.cancelled && r.steps < 1_000_000);
}

#[test]
fn deterministic() {
    let mut v = taylor_couette(10.0, 0.4);
    v["probes"] = json!([{"type": "plane", "name": "slice", "axis": "z", "at": 0.0}]);
    let a = call("run", &json!({"case": v})).unwrap();
    let b = call("run", &json!({"case": v})).unwrap();
    assert_eq!(a["series"], b["series"]);
    assert_eq!(a["bodies"], b["bodies"]);
    assert_eq!(a["probes"], b["probes"]);
    let s = &a["probes"][0]["slices"][0];
    let n = s["dims"][0].as_u64().unwrap() * s["dims"][1].as_u64().unwrap();
    assert_eq!(case::f32_from_base64(s["velocity"].as_str().unwrap()).unwrap().len() as u64, 3 * n);
    assert_eq!(case::f32_from_base64(s["vorticity"].as_str().unwrap()).unwrap().len() as u64, n);
}

/// The same Taylor-Couette cell on the GPU backend (built with `--features gpu`): torque within
/// a few percent of the CPU run. Skipped when no GPU adapter is found.
#[cfg(feature = "gpu")]
#[test]
fn gpu_backend_matches_cpu() {
    let mut v = taylor_couette(10.0, 1.5);
    v["run"]["backend"] = json!("gpu");
    let c = parse(&v);
    let gpu = case::run_case(&c, RunControl::none()).unwrap();
    if gpu.provenance["backend"] != "gpu" {
        // No adapter: the run fell back to the CPU with a warning.
        assert!(gpu.warnings.iter().any(|w| w.code == "gpu_unavailable"));
        println!("no GPU, CPU fallback");
        return;
    }
    v["run"]["backend"] = json!("cpu");
    let cpu = case::run_case(&parse(&v), RunControl::none()).unwrap();
    let (a, b) = (
        gpu.bodies[0]["axis_torque_nm"]["mean"].as_f64().unwrap(),
        cpu.bodies[0]["axis_torque_nm"]["mean"].as_f64().unwrap(),
    );
    println!("GPU torque {a:.4e}, CPU {b:.4e}, ratio {:.4}, GPU wall {:.2} s", a / b, gpu.provenance["wall_s"].as_f64().unwrap());
    assert!((a / b - 1.0).abs() < 0.03, "{a} vs {b}");
}
