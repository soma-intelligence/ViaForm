//! Demonstration CLI for the `scan.*` commands.
//!
//! ```text
//! viaform-scancad list                      commands and titles
//! viaform-scancad schema <command>          input and output JSON schemas
//! viaform-scancad schema viaform.scan/1     schema of cad.json
//! viaform-scancad run <script.json>         run [{"name": ..., "params": {...}}, ...]
//! viaform-scancad demo [dir]                synthetic scan to solid, end to end
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::{Value, json};
use viaform_measure::{Consent, Instrument, InstrumentKind, MeasureRecord, Measured, Measurement, ScanContent, ScanMethod, Unit};
use viaform_scancad::commands::{self, COMMANDS, Session};
use viaform_scancad::geom::{V3, Xform};
use viaform_scancad::io::{self, MeshFormat};
use viaform_scancad::package::{self, FrameMode, ScanDoc};
use viaform_scancad::{scan, synth};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("list") => {
            for c in COMMANDS {
                println!("{:<22} {}{}", c.name, c.title, if c.undoable { "" } else { " (not undoable)" });
            }
            Ok(())
        }
        Some("schema") if args.get(1).map(String::as_str) == Some("viaform.scan/1") => {
            println!("{}", pretty(&package::scan_doc_schema()));
            Ok(())
        }
        Some("schema") => match args.get(1).and_then(|n| commands::spec(n)) {
            Some(c) => {
                println!("{}", pretty(&json!({"command": c.name, "input": (c.input)(), "output": (c.output)()})));
                Ok(())
            }
            None => Err(format!("usage: viaform-scancad schema <{}|viaform.scan/1>", commands::names().join("|"))),
        },
        Some("run") => match args.get(1) {
            Some(p) => run(p),
            None => Err("usage: viaform-scancad run <script.json>".into()),
        },
        Some("demo") => demo(args.get(1).map(PathBuf::from)),
        _ => Err("usage: viaform-scancad list | schema <command> | run <script.json> | demo [dir]".into()),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn run(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
    let script: Value = serde_json::from_str(&text).map_err(|e| format!("`{path}`: {e}"))?;
    let mut s = Session::new();
    let out = commands::run_script(&mut s, &script).map_err(|e| e.to_string())?;
    println!("{}", pretty(&Value::Array(out)));
    Ok(())
}

/// Writes a ScanKit-like package (metres, Y up, 1.5 % scale error, turned and moved), then runs
/// insert, gravity floor alignment, fit, scale on the plate length, section, deviation,
/// conversion and record.
fn demo(dir: Option<PathBuf>) -> Result<(), String> {
    let dir = dir.unwrap_or_else(|| std::env::temp_dir().join("viaform-scancad-demo"));
    let pkg = dir.join("part.vfscan");
    let _ = std::fs::remove_dir_all(&pkg);
    // The part in mm, Z up, with 0.03 mm noise, then into the capture frame.
    let mut part = synth::stepped_part();
    synth::add_noise(&mut part, 0.03, 11);
    let turn = 0.4f64;
    let (c, s) = (turn.cos(), turn.sin());
    let world = Xform::from_frame(V3::new(c, s, 0.0), V3::new(-s, c, 0.0), V3::Z, V3::new(-30.0, 12.0, 0.0));
    part.transform(&world);
    part.transform(&Xform::scale(1.015));
    // Z up mm to Y up metres: (x, y, z) -> (x, z, -y) / 1000.
    let to_capture = Xform::from_frame(V3::X, V3::Z, -V3::Y, V3::ZERO).after(&Xform::scale(0.001));
    part.transform(&to_capture);
    let bytes = io::write_ply(&part);
    let b = part.bounds().size() * 1000.0;
    let content = ScanContent {
        method: ScanMethod::ObjectCapture,
        instrument: "cam".into(),
        mesh: viaform_measure::BlobRef { uri: "mesh.ply".into(), media_type: "model/ply".into(), sha256: None, bytes: None },
        mesh_unit: Unit::Metre,
        bbox_mm: [b.x, b.y, b.z],
        coverage: Some(0.93),
        surface_sigma: Some(Measured::exact(0.03, Unit::Millimetre)),
        scale_references: Vec::new(),
        scale_factor: None,
        alignment: None,
    };
    let mut rec = MeasureRecord::new(
        &package::content_id(&bytes),
        &package::now_utc(),
        scan::producer(),
        Consent::local_only(scan::NOTICE_VERSION),
        Measurement::Scan(content),
    );
    rec.instruments.push(Instrument {
        id: "cam".into(),
        kind: InstrumentKind::IphoneCamera,
        model: Some("iPhone 17 Pro".into()),
        serial: None,
        firmware: None,
        host: Some("iPhone18,2".into()),
        resolution: None,
        calibration: None,
        settings: BTreeMap::new(),
    });
    let mut doc = ScanDoc::new("", FrameMode::Gravity);
    package::write_package(&pkg, &mut rec, &bytes, MeshFormat::Ply, Some(&mut doc), None, &[])?;

    let mut s = Session::new();
    let mut step = |name: &str, p: Value| -> Result<Value, String> {
        let r = s.execute(name, &p).map_err(|e| e.to_string())?;
        Ok(r)
    };
    let ins = step("scan.insert", json!({"path": pkg.display().to_string()}))?;
    let id = ins["scan"].as_str().unwrap_or("scan1").to_string();
    let al = step("scan.align", json!({"scan": id, "mode": "gravity_floor"}))?;
    let fit = step("scan.fit", json!({"scan": id}))?;
    // Plate end faces: the two planes square to X, farthest apart.
    let prims = fit["primitives"].as_array().cloned().unwrap_or_default();
    let ends: Vec<&Value> = prims
        .iter()
        .filter(|p| p["kind"] == "plane" && p["axis"][0].as_f64().unwrap_or(0.0).abs() > 0.99)
        .collect();
    let (pa, pb) = ends
        .iter()
        .flat_map(|a| ends.iter().map(move |b| (*a, *b)))
        .max_by(|x, y| {
            let d = |p: &(&Value, &Value)| (p.0["origin"][0].as_f64().unwrap_or(0.0) - p.1["origin"][0].as_f64().unwrap_or(0.0)).abs();
            d(x).partial_cmp(&d(y)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .ok_or("no plate end faces found")?;
    let sc = step("scan.scale", json!({"scan": id, "feature": [pa["id"], pb["id"]], "measured": "80.00 mm", "source": "caliper"}))?;
    let refit = step("scan.fit", json!({"scan": id, "kinds": ["plane", "cylinder"]}))?;
    let holes: Vec<f64> = refit["primitives"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["kind"] == "cylinder")
        .filter_map(|p| p["radius"].as_f64())
        .map(|r| 2.0 * r)
        .collect();
    let sec = step("scan.section_sketch", json!({"scan": id, "plane": "XY", "offset": 5.0}))?;
    let dev = step("scan.deviation", json!({"scan": id}))?;
    let solid = step("scan.to_solid", json!({"scan": id, "strategy": "primitives"}))?;
    let rec = step("scan.record", json!({"scan": id, "share": false}))?;
    let summary = json!({
        "package": pkg.display().to_string(),
        "insert": {"bbox_mm": ins["bbox_mm"], "scale_verified": ins["scale_verified"], "sigma_mm": ins["sigma_mm"]},
        "align_rms_mm": al["rms_mm"],
        "primitives": fit["primitives"].as_array().map_or(0, Vec::len),
        "scale": {"factor": sc["factor"], "relative_u": sc["relative_u"], "u_per_100mm": sc["u_per_100mm"]},
        "diameters_mm_after_scale": holes,
        "section": {
            "closed": sec["closed"],
            "curves": sec["profiles"].as_array().map(|ps| ps.iter().map(|p| p["curves"].as_array().map(|c| c.iter().map(|c| c["type"].clone()).collect::<Vec<_>>())).collect::<Vec<_>>()),
            "rms_mm": sec["rms_mm"]
        },
        "deviation_to_primitives": {"max_mm": dev["max_mm"], "mean_mm": dev["mean_mm"], "p95_mm": dev["p95_mm"]},
        "solid": {
            "refused": solid["refused"],
            "features": solid["features"].as_array().map(|f| f.iter().map(|x| json!({"id": x["id"], "operation": x["operation"], "distance_mm": x["distance_mm"], "loops": x["sketch"]["loops"].as_array().map_or(0, Vec::len)})).collect::<Vec<_>>()),
            "deviation": solid["deviation"].as_object().map(|d| json!({"max_mm": d["max_mm"], "mean_mm": d["mean_mm"], "p95_mm": d["p95_mm"]}))
        },
        "record": {"id": rec["record_id"], "fingerprint": rec["fingerprint"]}
    });
    println!("{}", pretty(&summary));
    Ok(())
}
