//! Demonstration CLI of `viaform-gdt`.
//!
//! ```text
//! viaform-gdt schemas                 every command and its JSON Schema
//! viaform-gdt call <command> [json]   run one command in a fresh session
//! viaform-gdt run <script.json>       run [{"cmd": ..., "params": {...}}, ...] in one session
//! viaform-gdt demo                    a bracket: fit, datums, frames, a position check, a stack-up
//! ```

use std::process::ExitCode;

use serde_json::{Value, json};
use viaform_gdt::{Session, commands};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("schemas") => {
            println!("{}", serde_json::to_string_pretty(&commands()).unwrap_or_default());
            Ok(())
        }
        Some("call") if args.len() >= 2 => {
            let params: Value = match args.get(2).map(|t| serde_json::from_str(t)) {
                Some(Ok(v)) => v,
                Some(Err(e)) => {
                    eprintln!("parameters are not JSON: {e}");
                    return ExitCode::from(2);
                }
                None => json!({}),
            };
            run_one(&mut Session::new(), &args[1], &params)
        }
        Some("run") if args.len() == 2 => run_script(&args[1]),
        Some("demo") => demo(),
        _ => {
            eprintln!("usage: viaform-gdt schemas | call <command> [json] | run <script.json> | demo");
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
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let steps: Vec<Value> = serde_json::from_str(&text).map_err(|e| format!("{path} is not a JSON array: {e}"))?;
    let mut s = Session::new();
    for (i, step) in steps.iter().enumerate() {
        let cmd = step.get("cmd").and_then(Value::as_str).ok_or(format!("step {i}: missing cmd"))?;
        let params = step.get("params").cloned().unwrap_or_else(|| json!({}));
        println!("// {i}: {cmd}");
        run_one(&mut s, cmd, &params)?;
    }
    Ok(())
}

fn step(s: &mut Session, title: &str, cmd: &str, params: Value) -> Result<Value, String> {
    println!("\n== {title} ({cmd})");
    let out = s.call(cmd, &params).map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    Ok(out)
}

fn demo() -> Result<(), String> {
    let mut s = Session::new();
    step(&mut s, "Fit of the bearing seat", "gdt.iso286.fit", json!({"nominal_mm": 25.0, "fit": "H7/g6"}))?;
    step(&mut s, "Model", "gdt.model.new", json!({"standard": "asme_y14_5_2018", "name": "bracket"}))?;
    let plane = |n: &str| json!({"persistent_name": n, "entity": "plane"});
    step(&mut s, "Datum A", "gdt.datum.add", json!({"label": "A", "target": plane("face:base")}))?;
    step(&mut s, "Datum B", "gdt.datum.add", json!({"label": "B", "target": plane("face:back")}))?;
    step(&mut s, "Datum C", "gdt.datum.add", json!({"label": "C", "target": plane("face:side")}))?;
    let hole = json!({"persistent_name": "face:bore", "entity": "cylinder", "internal": true});
    step(
        &mut s,
        "Bore size",
        "gdt.dimension.add",
        json!({"id": "bore", "target": hole, "kind": "diameter", "nominal": 10.0, "tolerance": {"type": "bilateral", "upper": 0.1, "lower": 0.0}}),
    )?;
    step(
        &mut s,
        "Flatness of A",
        "gdt.frame.add",
        json!({"frame": {"id": "flat_a", "target": plane("face:base"), "symbol": "flatness", "tolerance_mm": 0.05}}),
    )?;
    step(
        &mut s,
        "Position of the bore at MMC",
        "gdt.frame.add",
        json!({"frame": {"id": "pos_bore", "target": hole, "symbol": "position", "tolerance_mm": 0.05, "zone": "diameter",
            "material": "mmc", "datums": [{"labels": ["A"]}, {"labels": ["B"]}, {"labels": ["C"]}], "size_dimension": "bore"}}),
    )?;
    step(
        &mut s,
        "A mistake: flatness referenced to A",
        "gdt.frame.add",
        json!({"frame": {"id": "bad", "target": plane("face:top"), "symbol": "flatness", "tolerance_mm": 0.05, "datums": [{"labels": ["A"]}]}}),
    )?;
    step(&mut s, "Remove it", "gdt.remove", json!({"id": "bad"}))?;
    // A measured bore: axis 0.03, 0.04 off its true position (20, 15), diameter 10.06.
    let mut pts = Vec::new();
    for k in 0..6 {
        for i in 0..24 {
            let a = i as f64 * std::f64::consts::TAU / 24.0;
            pts.push(json!([20.03 + 5.03 * a.cos(), 15.04 + 5.03 * a.sin(), 2.0 * k as f64]));
        }
    }
    step(
        &mut s,
        "Position checked on CMM points",
        "gdt.evaluate",
        json!({"frame_id": "pos_bore", "points": pts, "true_position": {"point": [20.0, 15.0, 0.0], "direction": [0.0, 0.0, 1.0]},
            "actual_size_mm": 10.06, "u_mm": 0.002}),
    )?;
    step(&mut s, "Chain", "stackup.new", json!({"id": "gap", "closure": {"type": "linear"}, "lsl_mm": 0.0, "usl_mm": 0.5}))?;
    for (id, nominal, tol, sens) in [("housing", 50.0, 0.1, 1.0), ("part_a", 20.0, 0.05, -1.0), ("part_b", 20.0, 0.05, -1.0), ("spacer", 9.8, 0.04, -1.0)] {
        s.call(
            "stackup.contributor.add",
            &json!({"stackup_id": "gap", "contributor": {"id": id, "nominal": nominal, "upper": tol, "lower": -tol, "variable": {"type": "linear", "sensitivity": sens}}}),
        )
        .map_err(|e| e.to_string())?;
    }
    step(&mut s, "Stack-up", "stackup.analyze", json!({"stackup_id": "gap", "samples": 200000}))?;
    Ok(())
}
