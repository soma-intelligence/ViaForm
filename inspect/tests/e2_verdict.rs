//! E2: feature fits, ISO 14253-1 verdicts (conforming, nonconforming, indeterminate), report and
//! the validated `viaform.measure/1` record.

mod common;

use common::*;
use serde_json::{Value, json};
use viaform_inspect::geom::{Rigid, Rng, rotation_from_vector};
use viaform_inspect::{Session, io, synth};
use viaform_measure::{Anchor, Characteristic, CharacteristicKind, DecisionRule, MeasureRecord, Measured, Unit, Verdict};

fn caliper_check(s: &mut Session) {
    new_profile(s);
    call(s, "compensate.artifact.generate", json!({"size": "s"}));
    call(s, "inspect.check.new", json!({"part": "witness-s", "revision": "r7", "project": "prj-handkit", "profile_id": "a1-petg", "make_item": "palm.3mf"}));
}

fn add(s: &mut Session, id: &str, value: f64, u: f64, nominal: f64, lower: f64, upper: f64) {
    call(
        s,
        "inspect.measure.add",
        json!({"check_id": "check-1", "characteristic": id, "kind": "diameter", "face": format!("F{id}:hole"),
               "nominal": nominal, "lower": lower, "upper": upper, "value_mm": value, "uncertainty_mm": u,
               "instrument": caliper()}),
    );
}

fn verdict_of(j: &Value, id: &str) -> String {
    j["characteristics"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()["verdict"].as_str().unwrap().to_string()
}

#[test]
fn conforming_nonconforming_indeterminate() {
    let mut s = Session::new();
    caliper_check(&mut s);
    // Fit hole 3 H-like [0, +0.1]: U = 2u.
    add(&mut s, "C1", 3.05, 0.01, 3.0, 0.0, 0.1); // [3.03, 3.07] inside
    add(&mut s, "N1", 2.86, 0.02, 3.0, 0.0, 0.1); // [2.82, 2.90] fully below
    add(&mut s, "I1", 3.09, 0.01, 3.0, 0.0, 0.1); // [3.07, 3.11] straddles 3.10
    let j = call(&mut s, "inspect.judge", json!({"check_id": "check-1"}));
    assert_eq!(verdict_of(&j, "C1"), "conforming");
    assert_eq!(verdict_of(&j, "N1"), "nonconforming");
    assert_eq!(verdict_of(&j, "I1"), "indeterminate");
    assert_eq!(j["verdict"], "nonconforming");
    // The simple rule would pass I1.
    let simple = call(&mut s, "inspect.judge", json!({"check_id": "check-1", "decision_rule": "simple"}));
    assert_eq!(verdict_of(&simple, "I1"), "conforming");
    // Two readings average and their scatter enters the uncertainty.
    let r = call(
        &mut s,
        "inspect.measure.add",
        json!({"check_id": "check-1", "characteristic": "C1", "value_mm": 3.07, "uncertainty_mm": 0.01, "instrument": caliper()}),
    );
    assert!((r["measured_mm"].as_f64().unwrap() - 3.06).abs() < 1e-9);
    assert!(r["u_mm"].as_f64().unwrap() > 0.01);
    // Witness dimensions without limits need a tolerance source.
    let e = s.call("inspect.judge", &json!({"check_id": "check-1"}));
    assert!(e.is_ok(), "unmeasured witness dimensions are skipped");
    let e = s.call("inspect.judge", &json!({"check_id": "check-1", "tolerances": "drawing"})).unwrap_err();
    assert_eq!(e.code, "unsupported");
}

#[test]
fn under_four_uncertainties_is_never_conforming() {
    // Any value, any tolerance under 4 u: the guard band never says conforming (k = 2).
    let mut rng = Rng::new(17);
    for _ in 0..2000 {
        let u = 0.01 + rng.uniform() * 0.1;
        let width = rng.uniform() * 4.0 * u * 0.999;
        let lower = -width / 2.0;
        let c = Characteristic {
            id: "x".into(),
            kind: CharacteristicKind::Flatness,
            target: Anchor::Face { body: "b".into(), persistent_name: "F1:top".into() },
            nominal: 0.0,
            lower,
            upper: lower + width,
            measured: Measured::with_u((rng.uniform() - 0.5) * 8.0 * u, Unit::Millimetre, u, 2.0),
            instrument: "scan".into(),
            verdict: None,
        };
        assert_ne!(c.judge(DecisionRule::Iso14253Guard), Verdict::Conforming);
    }
    // Through the command: a phone-photo flatness (u 0.05 mm) against a 0.1 mm tolerance.
    let mut s = Session::new();
    caliper_check(&mut s);
    call(
        &mut s,
        "inspect.measure.add",
        json!({"check_id": "check-1", "characteristic": "P1", "kind": "flatness", "face": "top", "nominal": 0.0,
               "lower": 0.0, "upper": 0.1, "value_mm": 0.05, "uncertainty_mm": 0.05,
               "instrument": {"id": "cam", "kind": "manual_entry"}}),
    );
    let j = call(&mut s, "inspect.judge", json!({"check_id": "check-1"}));
    let p1 = &j["characteristics"][0];
    assert_eq!(p1["verdict"], "indeterminate");
    assert!(p1["capability"].as_f64().unwrap() < 1.0);
    assert!(p1["note"].as_str().unwrap().contains("4 times"));
}

/// A clean scan of the small witness (a good external scanner), through the whole chain.
fn scanned_check(s: &mut Session, dir: &std::path::Path) {
    caliper_check(s);
    let design = viaform_inspect::artifact::generate(viaform_inspect::artifact::Size::S).mesh;
    let spec = synth::SynthSpec {
        seed: 33,
        points: 40_000,
        noise_mm: 0.01,
        pose: Rigid { r: rotation_from_vector([0.0, 0.0, -0.04]), t: [3.0, 2.0, 0.0] },
        sphere_centers: synth::equilateral_spheres([3.0, 2.0, 0.0], 150.0, 12.7),
        ..synth::SynthSpec::default()
    };
    let path = dir.join("scan.ply");
    std::fs::write(&path, io::write_ply(&synth::scan(&design, &spec), None, &[])).unwrap();
    call(s, "inspect.scan.import", json!({"check_id": "check-1", "path": path.to_str().unwrap(), "source": "external", "u_mm": 0.005, "device": "bench scanner"}));
    call(s, "inspect.scale.solve", json!({"check_id": "check-1", "sphere_diameter_mm": 12.7, "sphere_spacing_mm": 150.0}));
    call(s, "inspect.align", json!({"check_id": "check-1", "method": "datums", "datums": ["bottom", "y-", "x-"]}));
    call(s, "inspect.deviation", json!({"check_id": "check-1"}));
}

#[test]
fn features_from_the_scan_and_the_record() {
    let dir = tmp("e2-record");
    let mut s = Session::new();
    scanned_check(&mut s, &dir);
    // A 64-gon hole of 8 mm: its least-squares cylinder sits slightly inside the circumcircle.
    let d8 = call(&mut s, "inspect.feature.fit", json!({"check_id": "check-1", "face": "hole_d8", "kind": "cylinder",
        "characteristic": {"id": "D8", "kind": "diameter", "nominal": 8.0, "lower": -0.1, "upper": 0.1}}));
    let size = d8["size_mm"].as_f64().unwrap();
    assert!((size - 8.0).abs() < 0.03, "D8 {size}");
    let axis = d8["axis"].as_array().unwrap();
    assert!(axis[2].as_f64().unwrap().abs() > 0.999);
    let flat = call(&mut s, "inspect.feature.fit", json!({"check_id": "check-1", "face": "top", "kind": "plane", "criterion": "minimum_zone",
        "characteristic": {"id": "P1", "kind": "flatness", "upper": 0.3}}));
    let ls = call(&mut s, "inspect.feature.fit", json!({"check_id": "check-1", "face": "top", "kind": "plane"}));
    assert!(flat["form_mm"].as_f64().unwrap() <= ls["form_mm"].as_f64().unwrap() + 1e-9);
    add(&mut s, "D3c", 2.86, 0.01, 3.0, 0.0, 0.1);
    let j = call(&mut s, "inspect.judge", json!({"check_id": "check-1", "tolerances": "profile_default"}));
    assert_eq!(verdict_of(&j, "D8"), "conforming");
    assert_eq!(verdict_of(&j, "P1"), "conforming");
    assert_eq!(verdict_of(&j, "D3c"), "nonconforming");

    // Report: JSON and CSV; the PDF comes later.
    let rep = call(&mut s, "inspect.report", json!({"check_id": "check-1", "format": "json", "path": dir.join("r.json").to_str().unwrap()}));
    assert_eq!(rep["report"]["verdict"], "nonconforming");
    let text = std::fs::read_to_string(dir.join("r.json")).unwrap();
    let back: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(back["schema"], "viaform.inspect.report/1");
    let csv = call(&mut s, "inspect.report", json!({"check_id": "check-1", "format": "csv"}));
    assert!(csv["text"].as_str().unwrap().lines().count() >= 4);
    assert_eq!(s.call("inspect.report", &json!({"check_id": "check-1", "format": "pdf"})).unwrap_err().code, "unsupported");

    // Record: validated viaform.measure/1, read back, shareable without operator.
    let rpath = dir.join("record.json");
    let mpath = dir.join("deviation.f32");
    let r = call(&mut s, "inspect.record", json!({"check_id": "check-1", "path": rpath.to_str().unwrap(),
        "map_path": mpath.to_str().unwrap(), "map_uri": "inspect/checks/check-1/deviation.f32",
        "operator": "op-7", "created_utc": "2026-11-27T10:12:00Z", "conditions": {"temperature_c": 21.5, "humidity": 0.48}}));
    let text = std::fs::read_to_string(&rpath).unwrap();
    let rec = MeasureRecord::from_json_validated(&text).unwrap();
    // Exact read back: rewriting what was read gives the same bytes, so the fingerprint (the
    // dedup key) survives a save and reopen (needs serde_json's float_roundtrip in measure).
    assert_eq!(rec.to_json(), text, "a record read back must rewrite to the same bytes");
    assert_eq!(rec.fingerprint(), r["fingerprint"].as_str().unwrap());
    assert_eq!(MeasureRecord::from_json(&rec.to_json()).unwrap(), rec);
    assert_eq!(rec.kind(), "inspection");
    assert_eq!(rec.id, r["id"].as_str().unwrap());
    let viaform_measure::Measurement::Inspection(c) = &rec.measurement else { panic!() };
    assert_eq!(c.verdict, Some(Verdict::Nonconforming));
    assert!(!c.alignment.as_ref().unwrap().allow_scale);
    assert!(c.deviation.as_ref().unwrap().map.as_ref().unwrap().sha256.is_some());
    assert_eq!(rec.fabrication.as_ref().unwrap().make_item.as_deref(), Some("palm.3mf"));
    assert!(rec.instruments.iter().any(|i| i.id == "scan"));
    let shared = rec.shareable().unwrap();
    assert!(shared.get("operator").is_none());
    assert!(shared["instruments"].as_array().unwrap().iter().all(|i| !i.get("serial").is_some_and(|s| s == "SY-118204")));
    // Same measurement, another id: same fingerprint.
    let r2 = call(&mut s, "inspect.record", json!({"check_id": "check-1", "id": "other", "created_utc": "2026-11-28T10:12:00Z", "accepted_utc": "2026-11-27T10:12:00Z",
        "operator": "op-7", "conditions": {"temperature_c": 21.5, "humidity": 0.48}, "map_path": mpath.to_str().unwrap(),
        "map_uri": "inspect/checks/check-1/deviation.f32"}));
    assert_eq!(r["fingerprint"], r2["fingerprint"]);
    // Local only.
    let r3 = call(&mut s, "inspect.record", json!({"check_id": "check-1", "share": false}));
    assert_eq!(r3["record"]["consent"]["shared_model"], false);
}

#[test]
fn every_command_has_a_schema_and_bad_params_name_the_field() {
    let mut s = Session::new();
    let all = s.call("inspect.schema", &json!({})).unwrap();
    let ids: Vec<&str> = all.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    for id in [
        "inspect.check.new", "inspect.scan.import", "inspect.scale.solve", "inspect.align", "inspect.deviation",
        "inspect.feature.fit", "inspect.measure.add", "inspect.judge", "inspect.report", "inspect.record",
        "compensate.artifact.generate", "compensate.profile.fit", "compensate.preview", "compensate.apply",
    ] {
        assert!(ids.contains(&id), "{id}");
    }
    let e = s.call("inspect.measure.add", &json!({"check_id": "c", "characteristic": "D1", "value_mm": "3"})).unwrap_err();
    assert!(e.message.contains("params.value_mm"), "{}", e.message);
    assert!(e.message.contains("params.uncertainty_mm: is required"));
    let e = s.call("inspect.judge", &json!({"check_id": "nope"})).unwrap_err();
    assert_eq!(e.code, "not_found");
}
