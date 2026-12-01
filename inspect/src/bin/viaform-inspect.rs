//! Demonstration CLI of `viaform-inspect`.
//!
//! ```text
//! viaform-inspect schemas                 every command and its JSON Schema
//! viaform-inspect call <command> [json]   run one command in a fresh session
//! viaform-inspect run <script.json>       run [{"cmd": ..., "params": {...}}, ...] in one session
//! viaform-inspect demo [out_dir]          synthetic end to end: witness, compensation, scan, verdict
//! ```

use std::process::ExitCode;

use serde_json::{Value, json};
use viaform_inspect::geom::{Rigid, Rng, rotation_from_vector};
use viaform_inspect::profile::{CompModel, Compensation};
use viaform_inspect::session::Session;
use viaform_inspect::{commands, io, profile, synth};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("schemas") => {
            println!("{}", serde_json::to_string_pretty(&commands()).unwrap_or_default());
            Ok(())
        }
        Some("call") if args.len() >= 2 => {
            let params: Value = match args.get(2) {
                Some(t) => match serde_json::from_str(t) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("parameters are not JSON: {e}");
                        return ExitCode::from(2);
                    }
                },
                None => json!({}),
            };
            run_one(&mut Session::new(), &args[1], &params)
        }
        Some("run") if args.len() == 2 => run_script(&args[1]),
        Some("demo") => demo(args.get(1).map(String::as_str).unwrap_or("inspect-demo")),
        _ => {
            eprintln!(
                "usage: viaform-inspect schemas | call <command> [json] | run <script.json> | demo [out_dir]"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run_one(s: &mut Session, cmd: &str, params: &Value) -> Result<(), String> {
    let out = s.call(cmd, params).map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    Ok(())
}

fn run_script(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
    let steps: Vec<Value> = serde_json::from_str(&text).map_err(|e| format!("`{path}` is not a JSON list: {e}"))?;
    let mut s = Session::new();
    for (i, step) in steps.iter().enumerate() {
        let cmd = step.get("cmd").and_then(Value::as_str).ok_or(format!("step {i}: no `cmd`"))?;
        let params = step.get("params").cloned().unwrap_or(json!({}));
        println!("# {cmd}");
        run_one(&mut s, cmd, &params).map_err(|e| format!("step {i} ({cmd}): {e}"))?;
    }
    Ok(())
}

fn call(s: &mut Session, cmd: &str, params: Value) -> Result<Value, String> {
    s.call(cmd, &params).map_err(|e| format!("{cmd}: {e}"))
}

fn demo(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create `{dir}`: {e}"))?;
    let path = |name: &str| format!("{dir}/{name}");
    let mut s = Session::new();
    // The printer as it really behaves (unknown to the user).
    let truth = Compensation {
        scale: [0.9952, 0.9961, 0.9985],
        contour_mm: 0.04,
        hole_mm: 0.11,
        ..Compensation::identity(CompModel::ScaleHoles)
    };

    println!("E0  profile, witness part, caliper readings, compensation");
    call(&mut s, "compensate.profile.new", json!({
        "id": "a1-petg", "machine": {"vendor": "Bambu Lab", "model": "A1", "nozzle_mm": 0.4},
        "material": {"family": "PETG", "brand": "Bambu", "product": "PETG Basic"},
        "settings": {"layer_mm": 0.2, "walls": 3, "infill": 0.15, "plate": "textured_pei"}
    }))?;
    let w = call(&mut s, "compensate.artifact.generate", json!({"profile_id": "a1-petg", "size": "m", "path": path("witness.obj")}))?;
    call(&mut s, "inspect.check.new", json!({"part": "witness-m", "revision": "witness", "profile_id": "a1-petg", "check_id": "witness-1"}))?;
    let mut rng = Rng::new(42);
    for e in w["characteristics"].as_array().cloned().unwrap_or_default() {
        let id = e["id"].as_str().unwrap_or_default();
        let nominal = e["nominal_mm"].as_f64().unwrap_or(0.0);
        let kind = match e["axis"].as_str() {
            Some("x") => profile::DimKind::Length(0),
            Some("y") => profile::DimKind::Length(1),
            Some("z") => profile::DimKind::Length(2),
            _ => profile::DimKind::Hole,
        };
        for _ in 0..2 {
            let value = truth.predict(kind, nominal) + 0.01 * rng.normal();
            call(&mut s, "inspect.measure.add", json!({
                "check_id": "witness-1", "characteristic": id, "value_mm": (value * 100.0).round() / 100.0,
                "uncertainty_mm": 0.012,
                "instrument": {"id": "caliper", "kind": "ble_caliper", "model": "Sylvac S_Cal EVO", "resolution_mm": 0.01}
            }))?;
        }
    }
    let fit = call(&mut s, "compensate.profile.fit", json!({"profile_id": "a1-petg", "model": "scale_holes", "checks": ["witness-1"]}))?;
    println!(
        "    error before: max {:.3} mm; expected after: {:.3} mm (leave-one-out)",
        fit["error_before_mm"]["max"].as_f64().unwrap_or(0.0),
        fit["expected_error_after_mm"].as_f64().unwrap_or(0.0)
    );
    println!("    slicer: {}", fit["slicer"]);
    call(&mut s, "compensate.apply", json!({"profile_id": "a1-petg", "part": "witness-m", "make_item": path("witness-slicer.3mf"), "target": "slicer_params"}))?;
    call(&mut s, "compensate.apply", json!({"profile_id": "a1-petg", "part": "witness-m", "make_item": path("witness-mesh.3mf"), "target": "mesh"}))?;
    println!("    wrote witness-slicer.3mf and witness-mesh.3mf");

    println!("E1  scan of the uncompensated print: spheres, ICP on datums, deviation map");
    let design = viaform_inspect::artifact::generate(viaform_inspect::artifact::Size::M).mesh;
    let printed = profile::simulate_print(&design, &truth);
    let spec = synth::SynthSpec {
        seed: 3,
        points: 40_000,
        noise_mm: 0.02,
        pose: Rigid {
            r: rotation_from_vector([0.0, 0.0, 0.05]),
            t: [12.0, -7.0, 0.0],
        },
        scan_scale: 1.003,
        sphere_centers: synth::equilateral_spheres([12.0, -7.0, 0.0], 150.0, 12.7),
        ..synth::SynthSpec::default()
    };
    let pts = synth::scan(&printed, &spec);
    std::fs::write(path("scan.ply"), io::write_ply(&pts, None, &[])).map_err(|e| e.to_string())?;
    call(&mut s, "inspect.check.new", json!({"part": "witness-m", "revision": "witness", "profile_id": "a1-petg", "check_id": "scan-1"}))?;
    call(&mut s, "inspect.scan.import", json!({"check_id": "scan-1", "path": path("scan.ply"), "source": "external", "u_mm": 0.02, "device": "synthetic scanner"}))?;
    let sc = call(&mut s, "inspect.scale.solve", json!({"check_id": "scan-1", "method": "spheres", "sphere_diameter_mm": 12.7, "sphere_spacing_mm": 150.0}))?;
    println!("    scale {:.5} (truth {:.5}), accepted {}", sc["factor"].as_f64().unwrap_or(0.0), 1.0 / 1.003, sc["accepted"]);
    let al = call(&mut s, "inspect.align", json!({"check_id": "scan-1", "method": "datums", "datums": ["bottom", "y-", "x-"]}))?;
    println!("    aligned: RMS {:.3} mm over {} points", al["rms_mm"].as_f64().unwrap_or(0.0), al["points"]);
    let dv = call(&mut s, "inspect.deviation", json!({"check_id": "scan-1", "map_path": path("deviation.f32")}))?;
    println!(
        "    deviation: mean {:+.3} mm, RMS {:.3} mm, p95 {:.3} mm",
        dv["stats"]["mean_mm"].as_f64().unwrap_or(0.0),
        dv["stats"]["rms_mm"].as_f64().unwrap_or(0.0),
        dv["stats"]["p95_abs_mm"].as_f64().unwrap_or(0.0)
    );

    println!("E2  features, caliper, verdict, report, record");
    let d8 = call(&mut s, "inspect.feature.fit", json!({"check_id": "scan-1", "face": "hole_d8", "kind": "cylinder",
        "characteristic": {"id": "D8", "kind": "diameter", "nominal": 8.0, "lower": -0.1, "upper": 0.1}}))?;
    println!("    hole 8: {:.3} mm", d8["size_mm"].as_f64().unwrap_or(0.0));
    call(&mut s, "inspect.feature.fit", json!({"check_id": "scan-1", "face": "top", "kind": "plane", "criterion": "minimum_zone",
        "characteristic": {"id": "P1", "kind": "flatness", "upper": 0.1}}))?;
    call(&mut s, "inspect.measure.add", json!({"check_id": "scan-1", "characteristic": "D3", "value_mm": 2.79,
        "uncertainty_mm": 0.012, "lower": -0.1, "upper": 0.1,
        "instrument": {"id": "caliper", "kind": "ble_caliper", "model": "Sylvac S_Cal EVO"}}))?;
    let j = call(&mut s, "inspect.judge", json!({"check_id": "scan-1", "tolerances": "profile_default"}))?;
    for c in j["characteristics"].as_array().cloned().unwrap_or_default() {
        println!(
            "    {:<3} {:>8.3} +/- {:.3} mm  [{:+.2}, {:+.2}]  {}",
            c["id"].as_str().unwrap_or(""),
            c["measured"].as_f64().unwrap_or(0.0),
            c["expanded"].as_f64().unwrap_or(0.0),
            c["lower"].as_f64().unwrap_or(0.0),
            c["upper"].as_f64().unwrap_or(0.0),
            c["verdict"].as_str().unwrap_or("")
        );
    }
    println!("    overall: {}", j["verdict"].as_str().unwrap_or(""));
    call(&mut s, "inspect.report", json!({"check_id": "scan-1", "format": "json", "path": path("report.json")}))?;
    call(&mut s, "inspect.report", json!({"check_id": "scan-1", "format": "csv", "path": path("report.csv")}))?;
    let r = call(&mut s, "inspect.record", json!({"check_id": "scan-1", "path": path("record.json"), "map_path": path("deviation.f32"), "map_uri": "inspect/checks/scan-1/deviation.f32"}))?;
    println!("    record {} ({})", r["id"].as_str().unwrap_or(""), r["fingerprint"].as_str().unwrap_or(""));
    println!("files in {dir}/");
    Ok(())
}
