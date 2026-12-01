//! Commands: schemas, parameter checks, a full session, stable JSON.

use serde_json::{Value, json};
use viaform_gdt::{Session, commands};

#[test]
fn every_command_has_a_schema_and_a_handler() {
    let cmds = commands();
    assert!(cmds.len() >= 14);
    for c in &cmds {
        assert!(c.id.starts_with("gdt.") || c.id.starts_with("stackup."), "{}", c.id);
        assert_eq!(c.params["type"], "object");
        // Empty parameters: either accepted or refused by the schema, never by a missing handler.
        let mut s = Session::new();
        if let Err(e) = s.call(c.id, &json!({})) {
            assert_ne!(e.code, "unsupported", "{}: {e}", c.id);
        }
    }
    let mut s = Session::new();
    assert_eq!(s.call("gdt.nope", &json!({})).unwrap_err().code, "not_found");
}

#[test]
fn schema_errors_name_the_field() {
    let mut s = Session::new();
    let e = s.call("gdt.iso286.limits", &json!({"nominal_mm": -3, "class": "H7", "extra": 1})).unwrap_err();
    assert_eq!(e.code, "bad_params");
    assert!(e.message.contains("params.nominal_mm") && e.message.contains("params.extra: unknown parameter"), "{e}");
    let e = s
        .call("gdt.dimension.add", &json!({"id": "d", "target": {"persistent_name": "f", "entity": "cylinder"}, "kind": "diameter", "nominal": 10, "tolerance": {"type": "plusminus"}}))
        .unwrap_err();
    assert!(e.message.contains("params.tolerance.type: expected one of bilateral"), "{e}");
    let e = s.call("gdt.frame.add", &json!({"frame": {"id": "f", "target": {"persistent_name": "f", "entity": "blob"}, "symbol": "flatness", "tolerance_mm": 0.1}})).unwrap_err();
    assert!(e.message.contains("params.frame.target.entity"), "{e}");
}

fn ok(s: &mut Session, cmd: &str, p: Value) -> Value {
    s.call(cmd, &p).unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

#[test]
fn a_full_session() {
    let mut s = Session::new();
    let f = ok(&mut s, "gdt.iso286.fit", json!({"nominal_mm": 25, "fit": "H7/g6"}));
    assert_eq!(f["fit_type"], "clearance");
    assert_eq!(f["max_clearance_mm"], 0.041);

    ok(&mut s, "gdt.model.new", json!({"standard": "iso_1101_2017", "name": "plate"}));
    ok(&mut s, "gdt.datum.add", json!({"label": "A", "target": {"persistent_name": "face:base", "entity": "plane"}}));
    assert_eq!(s.call("gdt.datum.add", &json!({"label": "A", "target": {"persistent_name": "x", "entity": "plane"}})).unwrap_err().code, "invalid");
    let d = ok(
        &mut s,
        "gdt.dimension.add",
        json!({"id": "bore", "target": {"persistent_name": "face:bore", "entity": "cylinder", "internal": true}, "kind": "diameter", "nominal": 10, "tolerance": {"type": "fit", "class": "H7"}}),
    );
    assert_eq!(d["limits_mm"], json!([10.0, 10.015]));
    let r = ok(
        &mut s,
        "gdt.frame.add",
        json!({"frame": {"id": "flat", "target": {"persistent_name": "face:top", "entity": "plane"}, "symbol": "flatness", "tolerance_mm": 0.05, "datums": [{"labels": ["A"]}]}}),
    );
    assert_eq!(r["valid"], false);
    assert_eq!(r["issues"][0]["code"], "datums_forbidden");
    assert_eq!(ok(&mut s, "gdt.validate", json!({}))["valid"], false);
    ok(&mut s, "gdt.remove", json!({"id": "flat"}));
    ok(
        &mut s,
        "gdt.frame.add",
        json!({"frame": {"id": "flat", "target": {"persistent_name": "face:top", "entity": "plane"}, "symbol": "flatness", "tolerance_mm": 0.05}}),
    );
    assert_eq!(ok(&mut s, "gdt.validate", json!({}))["valid"], true);

    // Flatness on a checkerboard of +-0.01: 0.02, conforming with u = 0.002.
    let mut pts = Vec::new();
    for i in 0..10 {
        for j in 0..10 {
            pts.push(json!([i as f64 * 3.0, j as f64 * 3.0, if (i + j) % 2 == 0 { 0.01 } else { -0.01 }]));
        }
    }
    let e = ok(&mut s, "gdt.evaluate", json!({"frame_id": "flat", "points": pts, "u_mm": 0.002}));
    assert_eq!(e["verdict"], "conforming");
    assert_eq!(e["characteristic"]["kind"], "flatness");
    assert!((e["value_mm"].as_f64().unwrap() - 0.02).abs() < 1e-7);
    assert_eq!(s.call("gdt.evaluate", &json!({"frame_id": "nope"})).unwrap_err().code, "not_found");

    // Model round trip: get, load, get gives the same text.
    let m1 = serde_json::to_string(&ok(&mut s, "gdt.model.get", json!({}))).unwrap();
    let model: Value = serde_json::from_str(&m1).unwrap();
    ok(&mut s, "gdt.model.load", json!({"model": model}));
    let m2 = serde_json::to_string(&ok(&mut s, "gdt.model.get", json!({}))).unwrap();
    assert_eq!(m1, m2);

    // A stack-up through the commands.
    ok(&mut s, "stackup.new", json!({"id": "gap", "closure": {"type": "linear"}, "lsl_mm": 0.0}));
    let c = ok(&mut s, "stackup.contributor.add", json!({"stackup_id": "gap", "contributor": {"id": "bore", "nominal": 25, "iso_class": "H7"}}));
    assert_eq!(c["upper"], 0.021);
    ok(
        &mut s,
        "stackup.contributor.add",
        json!({"stackup_id": "gap", "contributor": {"id": "shaft", "nominal": 25, "iso_class": "g6", "variable": {"type": "linear", "sensitivity": -1}, "distribution": {"type": "uniform"}}}),
    );
    let a = ok(&mut s, "stackup.analyze", json!({"stackup_id": "gap", "samples": 20000, "seed": 3}));
    assert!((a["worst_case"]["min_mm"].as_f64().unwrap() - 0.007).abs() < 1e-12);
    assert_eq!(a["monte_carlo"]["nonconforming"], 0);
    let b = ok(&mut s, "stackup.analyze", json!({"stackup_id": "gap", "samples": 20000, "seed": 3}));
    assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
    assert_eq!(s.call("stackup.analyze", &json!({"stackup_id": "none"})).unwrap_err().code, "not_found");
}

#[test]
fn floats_round_trip() {
    let x: f64 = 0.1 + 0.2;
    let text = serde_json::to_string(&json!({"x": x})).unwrap();
    let back: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(back["x"].as_f64().unwrap().to_bits(), x.to_bits());
}
