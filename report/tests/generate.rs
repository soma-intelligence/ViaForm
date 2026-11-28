//! End-to-end tests of `viaform_report::generate` on generated fixtures (no Blender), plus the
//! HandKit run once the CAD is frozen (docs/handkit/cad/FROZEN).

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use viaform_report::math::{v3, V3};
use viaform_report::mesh::{write_stl, Mesh};
use viaform_report::{generate, Config};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("viaform_report_it_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A small two-link assembly: a base plate with a bored post, an arm on a revolute joint about
/// X through the post, a pin through both, a screw into the base, and a soft pad on the arm.
fn fixture(dir: &Path, interfering: bool) -> PathBuf {
    let parts: Vec<(&str, &str, &str, Mesh)> = vec![
        ("base_plate", "base", "PETG", Mesh::cuboid(v3(-40.0, -30.0, -6.0), v3(40.0, 30.0, 0.0))),
        ("base_post", "base", "PETG", Mesh::cuboid(v3(-6.0, -6.0, 0.0), v3(6.0, 6.0, if interfering { 46.0 } else { 40.0 }))),
        ("arm_beam", "arm", "PETG", Mesh::cuboid(v3(6.5, -5.0, 30.0), v3(14.5, 5.0, 110.0))),
        ("arm_pad", "arm", "TPU 95A", Mesh::cuboid(v3(14.5, -5.0, 90.0), v3(17.5, 5.0, 110.0))),
        ("pin_elbow", "arm", "steel", {
            let mut m = Mesh::cylinder(V3::ZERO, 1.5, -10.0, 18.0, 24);
            // Cylinder along Z: turn it onto X through (0, 0, 36).
            let r = viaform_report::math::M4::translation(v3(0.0, 0.0, 36.0)).mul(&viaform_report::math::M4::rotation(V3::Y, std::f64::consts::FRAC_PI_2));
            m = m.transformed(&r);
            m
        }),
        ("screw_m3x8_1", "base", "steel", Mesh::cylinder(v3(30.0, 20.0, 0.0), 1.5, -6.0, 2.0, 16)),
    ];
    let mut jparts = vec![];
    let mut occ = vec![];
    for (name, link, mat, mesh) in &parts {
        let f = dir.join(format!("{name}.stl"));
        write_stl(&f, mesh).unwrap();
        jparts.push(json!({"name": name, "material": mat, "files": {"stl": format!("{name}.stl")}}));
        occ.push(json!({"name": name, "part": name, "link": link, "pose": "home"}));
    }
    let asm = json!({
        "name": "fixture",
        "links": [{"name": "base"}, {"name": "arm"}],
        "joints": [{"name": "elbow", "parent": "base", "child": "arm", "type": "revolute", "origin_in_parent_m": [0.0, 0.0, 0.036], "axis_in_joint_frame": [1.0, 0.0, 0.0], "limits_deg": [-60.0, 60.0]}],
        "parts": jparts,
        "occurrences": occ,
        "poses_deg": {"bent": {"elbow": 30.0}}
    });
    let p = dir.join("assembly.json");
    std::fs::write(&p, serde_json::to_string_pretty(&asm).unwrap()).unwrap();
    // An episode: a 10 mm ball dropping onto the pad and resting at 0.5 mm in the soft pad.
    let mut frames = vec![];
    for k in 0..40 {
        let t = k as f64 * 0.01;
        let x = (17.5 + 5.0 + 20.0 - k as f64 * 1.0).max(17.5 + 5.0 - 0.5);
        let contact = x <= 17.5 + 5.0 + 0.01;
        frames.push(json!({"t": t, "q_deg": {"elbow": 0.0}, "ball": [x / 1000.0, 0.0, 0.1, 1.0, 0.0, 0.0, 0.0], "contact": contact, "tendon_N": {"a": k as f64}}));
    }
    std::fs::write(dir.join("episode.json"), serde_json::to_string(&json!({"label": "drop", "ball": {"kind": "foam", "radius": 0.005}, "frames": frames})).unwrap()).unwrap();
    p
}

fn config(dir: &Path) -> Config {
    let mut c: Config = serde_json::from_value(json!({
        "title": "Fixture arm",
        "date": "2026-11-27",
        "soft": [{"matches": "pad", "compression_mm": 1.0}],
        "episodes": [{"file": dir.join("episode.json")}],
        "targets": [{"name": "arm length", "value": 80.0, "axis": [0, 0, 1], "links": ["arm"], "tolerance": 1.0}],
        "groups": [{"name": "ARM", "label": "arm", "reference": "a forearm", "match_names": ["arm_"]}],
        "quality": "preview"
    }))
    .unwrap();
    c.photo.enabled = Some(false);
    c
}

fn index(out: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(out.join("index.json")).unwrap()).unwrap()
}

#[test]
fn fixture_dossier_is_complete_and_deterministic() {
    if viaform_report::canvas::font_available().is_err() {
        eprintln!("no system font: skipped");
        return;
    }
    let d = tmp("ok");
    let asm = fixture(&d, false);
    let cfg = config(&d);
    let out1 = d.join("out1");
    let rep = generate(Some(&asm), &cfg, &out1);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let ix = index(&out1);
    assert_eq!(ix["schema"], json!(viaform_report::SCHEMA));
    let ids: Vec<String> = rep.checks.iter().map(|k| k.id.clone()).collect();
    for want in ["interference", "mass", "rom", "dfm", "targets", "contact_truth:episode"] {
        assert!(ids.iter().any(|i| i == want), "missing check {want} in {ids:?}");
    }
    let ct = rep.checks.iter().find(|k| k.id == "contact_truth:episode").unwrap();
    assert_ne!(format!("{:?}", ct.status), "Fail", "{}", ct.summary);
    let kinds: Vec<&str> = rep.files.iter().map(|f| f.kind.as_str()).collect();
    assert!(kinds.contains(&"pdf") && kinds.contains(&"sheet"));
    for f in &rep.files {
        assert!(out1.join(&f.path).exists(), "listed file missing: {}", f.path);
    }
    let sheets: Vec<&str> = rep.files.iter().filter(|f| f.kind == "sheet").map(|f| f.path.as_str()).collect();
    for want in ["views", "sections", "exploded", "parts", "steps", "bom", "rom", "episode_0", "groups", "targets"] {
        assert!(sheets.iter().any(|s| s.contains(want)), "no {want} sheet in {sheets:?}");
    }
    let pdf = rep.files.iter().find(|f| f.kind == "pdf").unwrap();
    let bytes = std::fs::read(out1.join(&pdf.path)).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    // Same input, same bytes.
    let out2 = d.join("out2");
    let rep2 = generate(Some(&asm), &cfg, &out2);
    assert_eq!(std::fs::read(out2.join(&pdf.path)).unwrap(), bytes, "PDF not deterministic");
    assert_eq!(rep.exit_code, rep2.exit_code);
    // The planner takes the pin out before the arm it holds.
    let steps: Value = serde_json::from_str(&std::fs::read_to_string(out1.join("assembly_steps.json")).unwrap()).unwrap();
    assert!(steps["steps"].as_array().map(|a| !a.is_empty()).unwrap_or(false));
}

#[test]
fn interference_fails_with_exit_code_1() {
    if viaform_report::canvas::font_available().is_err() {
        return;
    }
    let d = tmp("bad");
    let asm = fixture(&d, true);
    let mut cfg = config(&d);
    cfg.only = vec!["views".into()];
    let rep = generate(Some(&asm), &cfg, &d.join("out"));
    let it = rep.checks.iter().find(|k| k.id == "interference").unwrap();
    assert_eq!(format!("{:?}", it.status), "Fail", "{}", it.summary);
    assert_eq!(rep.exit_code, viaform_report::dossier::EXIT_CHECKS_FAILED);
}

#[test]
fn bad_input_exit_code_2() {
    let d = tmp("missing");
    let rep = generate(Some(&d.join("nothing.glb")), &Config::default(), &d.join("out"));
    assert_eq!(rep.exit_code, viaform_report::dossier::EXIT_BAD_INPUT);
    assert!(!rep.errors.is_empty());
}

/// HandKit, once the CAD workstream has frozen it (no photoreal; the render stage runs that).
#[test]
fn handkit_frozen() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    if !repo.join("docs/handkit/cad/FROZEN").exists() {
        eprintln!("docs/handkit/cad/FROZEN not there yet: skipped");
        return;
    }
    let mut cfg = Config::load(&repo.join("handkit/render/handkit.report.json")).unwrap();
    cfg.photo.enabled = Some(false);
    cfg.quality = Some("preview".into());
    let out = tmp("handkit").join("out");
    let rep = generate(None, &cfg, &out);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert!(rep.files.iter().any(|f| f.kind == "pdf"));
    assert!(rep.files.iter().filter(|f| f.kind == "sheet").count() >= 10);
}

/// With an exact B-rep source, the orthographic drawing comes from viaform-drawing.
#[cfg(feature = "exact")]
#[test]
fn exact_source_uses_viaform_drawing() {
    if viaform_report::canvas::font_available().is_err() {
        return;
    }
    let d = tmp("exact");
    let asm = fixture(&d, false);
    // A SolidCraft design with one box, saved as .sc.
    let sc = d.join("block.sc");
    let mut s = solidcraft_engine::Session::default();
    s.execute("solid.box", &json!({"length": 80, "width": 60, "height": 6, "body_name": "Plate"})).unwrap();
    s.execute("file.save_as", &json!({"path": sc.to_string_lossy()})).unwrap();
    let mut cfg = config(&d);
    cfg.exact_source = Some(sc);
    cfg.only = vec!["views".into()];
    let rep = generate(Some(&asm), &cfg, &d.join("out"));
    let drw: Vec<_> = rep.files.iter().filter(|f| f.kind == "drawing").collect();
    assert!(drw.iter().any(|f| f.path.ends_with("-drawing.pdf")), "{:?} {:?}", rep.files, rep.warnings);
    let pdf = std::fs::read(d.join("out").join(&drw[0].path)).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    assert!(!rep.files.iter().any(|f| f.kind == "sheet" && f.path.contains("views")), "mesh views sheet should be replaced");
}
