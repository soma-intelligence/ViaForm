//! E4 (deviation, prismatic solid description) and the command layer (schemas, session,
//! record).

mod common;

use common::{scan_of, tmp};
use serde_json::{Value, json};
use viaform_measure::MeasureRecord;
use viaform_scancad::commands::{self, COMMANDS, Session};
use viaform_scancad::geom::Xform;
use viaform_scancad::io;
use viaform_scancad::ransac::{Kind, Options};
use viaform_scancad::scan;
use viaform_scancad::schema;
use viaform_scancad::solid::{self, LoopRole, Operation, SolidOptions};
use viaform_scancad::{V3, synth};

#[test]
fn deviation_small_on_clean_part_and_grows_with_a_dent() {
    let mut m = synth::plate_with_hole(80.0, 50.0, 10.0, 30.0, 25.0, 8.0, 160, 14, 8);
    synth::add_noise(&mut m, 0.02, 3);
    let mut s = scan_of(&m, "dev");
    scan::segment(&mut s, Options::default()).unwrap();
    let prims = s.segmentation.as_ref().unwrap().fit.primitives.clone();
    let d = viaform_scancad::deviation::to_primitives(&s.samples, &prims, 0.1).unwrap();
    assert!(d.p95_mm < 0.06 && d.max_mm < 0.15, "{d:?}");
    assert!(d.within_tolerance > 0.99);
    assert_eq!(d.regions.len(), prims.len());
    // A 1 mm dent on the top face shows up in max, not in the median-like figures.
    let mut dented = m.clone();
    for p in &mut dented.positions {
        if p.z > 9.9 && (p.x - 65.0).abs() < 5.0 && (p.y - 25.0).abs() < 5.0 {
            p.z -= 1.0;
        }
    }
    let mut s2 = scan_of(&dented, "dev2");
    s2.segmentation = s.segmentation.clone();
    let d2 = viaform_scancad::deviation::to_primitives(&s2.samples, &prims, 0.1).unwrap();
    assert!(d2.max_mm > 0.9, "{d2:?}");
}

#[test]
fn stepped_part_becomes_two_extrusions() {
    let mut m = synth::stepped_part();
    synth::add_noise(&mut m, 0.03, 17);
    let mut s = scan_of(&m, "solid");
    scan::segment(&mut s, Options::default()).unwrap();
    let d = solid::to_solid(&s, &SolidOptions::default()).unwrap();
    assert!(d.refused.is_none(), "{:?}", d.refused);
    assert!(d.direction.unwrap().z > 0.999);
    assert_eq!(d.features.len(), 2, "{:#?}", d.features);
    let (a, b) = (&d.features[0], &d.features[1]);
    assert_eq!(a.operation, Operation::NewBody);
    assert_eq!(b.operation, Operation::Join);
    assert!((a.distance_mm - 10.0).abs() < 0.05, "{}", a.distance_mm);
    assert!((b.distance_mm - 15.0).abs() < 0.05, "{}", b.distance_mm);
    assert!((b.from_mm - 10.0).abs() < 0.05);
    let roles: Vec<LoopRole> = a.sketch.loops.iter().map(|l| l.role).collect();
    assert!(roles.contains(&LoopRole::Outer) && roles.contains(&LoopRole::Hole), "{roles:?}");
    assert_eq!(b.sketch.loops.len(), 1);
    let dev = d.deviation.unwrap();
    assert!(dev.p95_mm < 0.2 && dev.max_mm < 0.5, "{dev:?}");
    // The engine can replay it from JSON.
    let v = serde_json::to_value(&s.doc).unwrap();
    assert_eq!(v["schema"], "viaform.scan/1");
}

#[test]
fn sphere_is_refused_with_a_reason() {
    let m = synth::sphere(V3::ZERO, 30.0, 96);
    let mut s = scan_of(&m, "sphere");
    scan::segment(&mut s, Options::default()).unwrap();
    assert!(s.segmentation.as_ref().unwrap().fit.primitives.iter().any(|p| p.kind == Kind::Sphere));
    let d = solid::to_solid(&s, &SolidOptions::default()).unwrap();
    let r = d.refused.expect("a sphere is not prismatic");
    assert!(r.contains("prismatic") || r.contains("nothing to extrude"), "{r}");
    assert!(!d.primitives.is_empty(), "primitives stay usable as references");
}

#[test]
fn every_command_has_schemas() {
    for c in COMMANDS {
        let i = (c.input)();
        let o = (c.output)();
        assert_eq!(i["$schema"], "https://json-schema.org/draft/2020-12/schema", "{}", c.name);
        assert!(o["$schema"].is_string(), "{}", c.name);
        assert_eq!(i["type"], "object");
        assert!(c.name.starts_with("scan."));
    }
    assert_eq!(COMMANDS.len(), 9);
}

#[test]
fn bad_input_is_refused_with_paths() {
    let mut s = Session::new();
    let e = s.execute("scan.align", &json!({"scan": "x", "mode": "sideways", "extra": 1})).unwrap_err();
    assert!(e.message.contains("$.mode") && e.message.contains("`extra`"), "{e}");
    let e = s.execute("scan.insert", &json!({})).unwrap_err();
    assert!(e.message.contains("missing `path`"), "{e}");
    assert!(s.execute("scan.nope", &json!({})).is_err());
}

fn check_out(name: &str, v: &Value) {
    let spec = commands::spec(name).unwrap();
    if let Err(e) = schema::check(&(spec.output)(), v) {
        panic!("{name} output does not match its schema: {e:?}\n{v:#}");
    }
}

#[test]
fn session_runs_the_whole_loop_and_writes_a_package() {
    let d = tmp("session");
    let mut m = synth::stepped_part();
    synth::add_noise(&mut m, 0.03, 23);
    m.transform(&Xform::scale(0.98));
    std::fs::write(d.join("part.ply"), io::write_ply(&m)).unwrap();
    let mut s = Session::new();
    let mut run = |name: &str, p: Value| {
        let v = s.execute(name, &p).unwrap_or_else(|e| panic!("{e}"));
        check_out(name, &v);
        v
    };
    let ins = run("scan.insert", json!({"path": d.join("part.ply").display().to_string(), "units": "mm"}));
    assert_eq!(ins["scale_verified"], false);
    let id = ins["scan"].as_str().unwrap().to_string();
    run("scan.align", json!({"scan": id, "mode": "floor"}));
    let seg = run("scan.segment", json!({"scan": id}));
    assert!(seg["regions"].as_array().unwrap().iter().any(|r| r["id"] == 0 && r["guess"] == "free"));
    let fit = run("scan.fit", json!({"scan": id, "create": "construction"}));
    let boss = fit["primitives"].as_array().unwrap().iter()
        .find(|p| p["kind"] == "cylinder" && (p["radius"].as_f64().unwrap() - 9.8).abs() < 0.2).unwrap().clone();
    let sc = run("scan.scale", json!({"scan": id, "feature": boss["id"], "measured": "20 mm", "source": "caliper"}));
    assert!((sc["factor"].as_f64().unwrap() - 1.0 / 0.98).abs() < 1e-3, "{sc}");
    let by_seed = run("scan.fit", json!({"scan": id, "seed": [60.0 + 10.0, 25.0, 18.0]}));
    let _ = by_seed;
    let sec = run("scan.section_sketch", json!({"scan": id, "plane": "XY", "offset": 5.0}));
    assert_eq!(sec["closed"], true);
    run("scan.deviation", json!({"scan": id}));
    let so = run("scan.to_solid", json!({"scan": id, "strategy": "primitives"}));
    assert!(so["refused"].is_null(), "{}", so["refused"]);
    let pr = run("scan.to_solid", json!({"scan": id, "strategy": "prismatic"}));
    assert_eq!(pr["delegate"], "mesh.convert");
    // A bare mesh needs a target path; the package then reads back.
    assert!(s.execute("scan.record", &json!({"scan": id, "share": false})).is_err());
    let pkg = d.join("part.vfscan");
    let rec = s.execute("scan.record", &json!({"scan": id, "share": true, "path": pkg.display().to_string()})).unwrap();
    check_out("scan.record", &rec);
    assert!(rec["shareable"].is_object());
    let text = std::fs::read_to_string(pkg.join("scan.json")).unwrap();
    let r = MeasureRecord::from_json_validated(&text).unwrap();
    assert!(r.consent.shared_model);
    let cad: Value = serde_json::from_str(&std::fs::read_to_string(pkg.join("cad.json")).unwrap()).unwrap();
    assert_eq!(cad["measure"], r.fingerprint());
    if let Err(e) = schema::check(&viaform_scancad::package::scan_doc_schema(), &cad) {
        panic!("cad.json does not match viaform.scan/1: {e:?}");
    }
    assert!(cad["commands"].as_array().unwrap().len() >= 9);
    assert!(cad["fits"].as_array().unwrap().iter().all(|f| f["accepted"] == true));
    assert!(cad["conversion"]["features"].as_array().unwrap().len() == 2);
    // Reopened, the package lands in the same frame and scale.
    let mut s2 = Session::new();
    let ins2 = s2.execute("scan.insert", &json!({"path": pkg.display().to_string()})).unwrap();
    assert_eq!(ins2["scale_verified"], true);
    let (a, b) = (ins2["bbox_mm"].as_array().unwrap(), s.scan(&id).unwrap().reference().bbox_mm);
    for k in 0..3 {
        assert!((a[k].as_f64().unwrap() - b[k]).abs() < 1e-3, "{a:?} {b:?}");
    }
    // Bounding box of noisy vertices (sigma 0.03 mm): about four sigmas wider on each side.
    assert!((b[0] - 80.0).abs() < 0.35 && (b[2] - 25.0).abs() < 0.35, "{b:?}");
}

#[test]
fn script_runner() {
    let d = tmp("script");
    std::fs::write(d.join("p.ply"), io::write_ply(&synth::plate_with_hole(40.0, 30.0, 6.0, 20.0, 15.0, 5.0, 96, 8, 4))).unwrap();
    let mut s = Session::new();
    let script = json!([
        {"name": "scan.insert", "params": {"path": d.join("p.ply").display().to_string()}},
        {"name": "scan.fit", "params": {"scan": "scan1", "kinds": ["plane", "cylinder"]}}
    ]);
    let out = commands::run_script(&mut s, &script).unwrap();
    assert_eq!(out.len(), 2);
    assert!(out[1]["result"]["primitives"].as_array().unwrap().len() >= 7);
}
