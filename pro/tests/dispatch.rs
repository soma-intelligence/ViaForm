//! The pro dispatcher: schemas, one smoke call per domain, errors, session state.

use std::collections::HashSet;
use std::path::PathBuf;

use serde_json::{Value, json};
use viaform_pro::{run, schemas};

const DOMAINS: [&str; 5] = ["real", "generative", "mechanical", "electronics", "project"];

fn ok(id: &str, params: Value) -> Value {
    let r = run(id, &params);
    match r.get("ok") {
        Some(v) => v.clone(),
        None => panic!("{id} failed: {r}"),
    }
}

fn err_code(id: &str, params: Value) -> String {
    let r = run(id, &params);
    r["error"]["code"].as_str().unwrap_or_else(|| panic!("{id} did not fail: {r}")).to_string()
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("viaform-pro-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn schemas_are_unique_namespaced_and_complete() {
    let s = schemas();
    let list = s["commands"].as_array().expect("commands");
    assert!(list.len() > 100, "{} commands", list.len());
    let mut seen = HashSet::new();
    for c in list {
        let id = c["id"].as_str().expect("id");
        assert!(seen.insert(id.to_string()), "duplicate {id}");
        let domain = c["domain"].as_str().expect("domain");
        assert!(DOMAINS.contains(&domain), "{id}: domain {domain}");
        let prefix = id.split('.').next().unwrap();
        assert!(id.split('.').count() >= 2, "{id} is not namespaced");
        assert!(
            ["measure", "test", "inspect", "scan", "probe", "smooth", "surrogate", "learn", "gdt", "cam", "fatigue", "ecad", "sipi", "spice", "route", "system", "history"]
                .contains(&prefix),
            "{id}: unexpected namespace"
        );
        assert!(!c["summary"].as_str().unwrap_or_default().is_empty(), "{id}: no summary");
        assert!(c["input"].is_object(), "{id}: input schema");
        assert!(c["output"].is_object(), "{id}: output schema");
    }
    for d in DOMAINS {
        assert!(list.iter().any(|c| c["domain"] == d), "no command in {d}");
    }
}

#[test]
fn unknown_command() {
    assert_eq!(err_code("nope.nothing", json!({})), "unknown_command");
    assert_eq!(err_code("cam.nothing", json!({})), "unknown_command");
    assert_eq!(err_code("route.nothing", json!({})), "unknown_command");
    assert_eq!(err_code("fatigue.nothing", json!({})), "unknown_command");
    assert_eq!(err_code("", json!({})), "unknown_command");
}

#[test]
fn bad_params() {
    assert_eq!(err_code("gdt.iso286.limits", json!({"nominal_mm": "twenty"})), "bad_params");
    assert_eq!(err_code("ecad.impedance.calc", json!({"bogus": 1})), "bad_params");
    assert_eq!(err_code("spice.run", json!({})), "bad_params");
    assert_eq!(err_code("fatigue.rainflow", json!({"history": "x"})), "bad_params");
    assert_eq!(err_code("sipi.pi.target", json!({"voltage": "x"})), "bad_params");
    assert_eq!(err_code("measure.validate", json!({})), "bad_params");
    assert_eq!(err_code("test.ingest", json!({})), "bad_params");
    assert_eq!(err_code("scan.insert", json!({})), "bad_params");
    assert_eq!(err_code("route.start", json!({"session": "bad-params"})), "bad_params");
    assert_eq!(err_code("cam.offset", json!({})), "bad_params");
    assert_eq!(err_code("smooth.run", json!({"grid": 3})), "bad_params");
    assert_eq!(err_code("system.check", json!({})), "bad_params");
    assert_eq!(err_code("history.init", json!({})), "bad_params");
    // Not an object at all.
    assert_eq!(run("cam.tools", &json!([1, 2]))["error"]["code"], "bad_params");
}

#[test]
fn null_params_mean_empty() {
    assert!(run("cam.tools", &Value::Null).get("ok").is_some());
}

// ---------------------------------------------------------------- one smoke call per domain

#[test]
fn smoke_real() {
    let rec = ok("measure.example", json!({"kind": "deflection_test"}));
    let v = ok("measure.validate", json!({"record": rec}));
    assert_eq!(v["valid"], true, "{v}");
    assert!(v["fingerprint"].as_str().unwrap().starts_with("sha256:"));
    let c = ok("measure.create", json!({"kind": "deflection_test", "content": rec["content"], "model": rec["model"], "instruments": rec["instruments"]}));
    assert_eq!(c["valid"], true, "{c}");
    let u = ok("measure.units.convert", json!({"value": 1.0, "from": "in", "to": "mm"}));
    assert!((u["value"].as_f64().unwrap() - 25.4).abs() < 1e-9);

    // Inspection: a check against the generated witness part.
    let w = ok("inspect.compensate.artifact.generate", json!({"session": "smoke-real"}));
    assert!(w.is_object());
    let chk = ok("inspect.check.new", json!({"session": "smoke-real", "part": "witness-m", "revision": "r1"}));
    assert!(chk.is_object(), "{chk}");

    // Scan to CAD on a small OBJ cube.
    let dir = scratch("scan");
    let obj = dir.join("cube.obj");
    let mut t = String::new();
    for (x, y, z) in [(0, 0, 0), (10, 0, 0), (10, 10, 0), (0, 10, 0), (0, 0, 10), (10, 0, 10), (10, 10, 10), (0, 10, 10)] {
        t.push_str(&format!("v {x} {y} {z}\n"));
    }
    for f in ["1 3 2", "1 4 3", "5 6 7", "5 7 8", "1 2 6", "1 6 5", "2 3 7", "2 7 6", "3 4 8", "3 8 7", "4 1 5", "4 5 8"] {
        t.push_str(&format!("f {f}\n"));
    }
    std::fs::write(&obj, t).unwrap();
    let s = ok("scan.insert", json!({"session": "smoke-real", "path": obj.to_str().unwrap()}));
    assert_eq!(s["scan"], "scan1", "{s}");
    assert_eq!(ok("scan.list", json!({"session": "smoke-real"}))["scans"], json!(["scan1"]));

    // Simulated sensor hub.
    ok("probe.connect", json!({"session": "smoke-real", "signals": {"1:0": {"kind": "sine", "offset": 20, "amplitude": 15, "hz": 0.5}}}));
    let st = ok("probe.stream", json!({"session": "smoke-real", "seconds": 2}));
    assert!(st["frames"].as_u64().unwrap() > 0, "{st}");
    let rd = ok("probe.read", json!({"session": "smoke-real", "port": 1, "voie": 0, "max": 20}));
    assert_eq!(rd["raw"].as_array().unwrap().len(), 20, "{rd}");
    assert!(rd["values"].as_array().is_some(), "{rd}");
    ok("probe.reset", json!({"session": "smoke-real"}));
    assert_eq!(err_code("probe.read", json!({"session": "smoke-real", "port": 1})), "not_found");
}

#[test]
fn smoke_generative() {
    let s = schemas();
    let ex = s["commands"].as_array().unwrap().iter().find(|c| c["id"] == "smooth.run").unwrap()["example"].clone();
    let r = ok("smooth.run", ex);
    assert_eq!(r["method"], "taubin");

    let brief = json!({"mass_target_g": 50, "max_displacement_mm": 0.5});
    let result = json!({"mass_g": 48, "max_stress_mpa": 60, "max_displacement_mm": 0.3, "feasible": true, "converged": true});
    let sc = ok("learn.score", json!({"brief": brief, "result": result, "aesthetic": 0.8}));
    assert!(sc["verdict"]["score"].as_f64().is_some());
    ok("learn.add", json!({"session": "smoke-gen", "brief": brief, "result": result}));
    let l = ok("learn.list", json!({"session": "smoke-gen"}));
    assert_eq!(l["total"], 1);
    let e = ok("learn.export", json!({"session": "smoke-gen"}));
    assert_eq!(e["batches"].as_array().unwrap().len(), 1, "{e}");
    ok("learn.tune", json!({"session": "smoke-gen", "brief": brief, "options": {"candidates": 16}}));

    let dir = scratch("surrogate");
    let sy = ok("surrogate.synth", json!({"dir": dir.to_str().unwrap(), "count": 4, "nelx": 8, "nely": 4, "iterations": 4}));
    assert_eq!(sy["records"], 4, "{sy}");
}

#[test]
fn smoke_mechanical() {
    let f = ok("gdt.iso286.fit", json!({"nominal_mm": 20, "fit": "H7/g6"}));
    assert!(f.is_object());
    let s = schemas();
    let ex = s["commands"].as_array().unwrap().iter().find(|c| c["id"] == "gdt.stackup.quick").unwrap()["example"].clone();
    let q = ok("gdt.stackup.quick", ex);
    assert!(q.is_object(), "{q}");
    // Session state: a model, a datum on it, then the model has the datum.
    ok("gdt.model.new", json!({"session": "smoke-mech", "standard": "asme_y14_5_2018", "name": "bracket"}));
    ok("gdt.datum.add", json!({"session": "smoke-mech", "label": "A", "target": {"persistent_name": "face:bottom", "entity": "plane"}}));
    let m = ok("gdt.model.get", json!({"session": "smoke-mech"}));
    assert_eq!(m["datums"].as_array().unwrap().len(), 1, "{m}");

    assert!(ok("cam.tools", json!({})).is_array() || ok("cam.tools", json!({})).is_object());
    let rf = ok("fatigue.rainflow", json!({"history": [0, 100, -50, 80, -20, 120, 0]}));
    assert!(rf["total_count"].as_f64().unwrap() > 0.0, "{rf}");
}

#[test]
fn smoke_electronics() {
    let t = ok("ecad.stackup.templates", json!({}));
    assert!(t.is_object());
    let tgt = ok("sipi.pi.target", json!({"voltage": 1.0, "ripple": 0.03, "i_step": 2.0}));
    assert!((tgt["target"].as_f64().unwrap() - 0.015).abs() < 1e-12);
    let sp = ok("spice.run", json!({"netlist": "rc\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 5 10 10k\n"}));
    assert!(sp["datasets"].as_array().is_some_and(|d| !d.is_empty()), "{sp}");
    let proj = ok("system.demo", json!({"kind": "project"}));
    let chk = ok("system.check", json!({"project": proj}));
    assert!(chk["issues"].is_array(), "{chk}");
    ok("route.board.demo", json!({"session": "smoke-elec"}));
    let c = ok("route.board.check", json!({"session": "smoke-elec"}));
    assert!(c["violations"].is_array());
}

#[test]
fn smoke_project() {
    let dir = scratch("history");
    let path = dir.join("h");
    let s = json!("smoke-proj");
    let i = ok("history.init", json!({"session": s, "path": path.to_str().unwrap()}));
    assert_eq!(i["created"], true);
    ok("history.snapshot", json!({"session": s, "files": {"part.json": "{\"w\": 10}"}}));
    let c1 = ok("history.commit", json!({"session": s, "message": "first"}))["commit"].as_str().unwrap().to_string();
    ok("history.branch", json!({"session": s, "name": "lid"}));
    ok("history.commit", json!({"session": s, "message": "wider", "files": {"part.json": "{\"w\": 12}", "notes.txt": "hi"}}));
    let log = ok("history.log", json!({"session": s}));
    assert_eq!(log.as_array().unwrap().len(), 2);
    let d = ok("history.diff", json!({"session": s, "old": c1}));
    assert_eq!(d["changes"].as_array().unwrap().len(), 2, "{d}");
    let b = ok("history.branch", json!({"session": s}));
    assert_eq!(b["branches"].as_array().unwrap().len(), 2);
    let co = ok("history.checkout", json!({"session": s, "target": c1}));
    assert_eq!(co["files"]["part.json"], "{\"w\": 10}");
    // Reopening the same directory in another session sees the commits.
    let again = ok("history.init", json!({"session": "smoke-proj-2", "path": path.to_str().unwrap()}));
    assert_eq!(again["created"], false);
}

#[test]
fn route_session_state_persists_between_calls() {
    let s = "route-state";
    let d = ok("route.board.demo", json!({"session": s, "case": "bundle"}));
    let items = d["items"].as_u64().unwrap();
    ok("route.start", json!({"session": s, "at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu"}));
    ok("route.move", json!({"session": s, "to": {"x": 15.0, "y": 12.0}}));
    ok("route.commit", json!({"session": s}));
    let b = ok("route.board.get", json!({"session": s}));
    let after = b["items"].as_array().map(|a| a.len() as u64).unwrap_or(0);
    assert!(after > items, "routed board has {after} items, demo had {items}");
    // Another session does not see it.
    let other = ok("route.board.get", json!({"session": "route-other"}));
    assert_eq!(other["items"].as_array().map(|a| a.len()).unwrap_or(0), 0);
    // Undo is per session too.
    ok("route.history.undo", json!({"session": s}));
    let undone = ok("route.board.get", json!({"session": s}));
    assert_eq!(undone["items"].as_array().map(|a| a.len() as u64).unwrap_or(0), items);
    ok("route.reset", json!({"session": s}));
    let fresh = ok("route.board.get", json!({"session": s}));
    assert_eq!(fresh["items"].as_array().map(|a| a.len()).unwrap_or(0), 0);
}
