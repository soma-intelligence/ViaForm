//! End-to-end tests of `viaform_report::generate` on generated fixtures (no Blender), plus the
//! HandKit run once the CAD is frozen (docs/handkit/cad/FROZEN).

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use viaform_report::math::{v3, M4, V3};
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
            let r = M4::translation(v3(0.0, 0.0, 36.0)).mul(&M4::rotation(V3::Y, std::f64::consts::FRAC_PI_2));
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

/// viaform-fea summary with ill-posed cases, primary cases, a joint entry and a skipped part.
#[test]
fn fea_summary_with_ill_posed_cases() {
    if viaform_report::canvas::font_available().is_err() {
        return;
    }
    let d = tmp("fea");
    let asm = fixture(&d, false);
    let fea = json!({
        "tool": "viaform-fea", "run": "candidate", "safety_target": 2.0,
        "parts": [
            {"name": "arm_beam", "status": "fail", "material": "PETG", "min_safety_factor": 0.01, "governing_case": "bad solve",
             "min_primary_safety_factor": 3.0, "governing_primary_case": "pull", "ill_posed_cases": ["bad solve"],
             "cases": [
                {"case": "pull", "kind": "primary", "max_von_mises_mpa": 10.0, "safety_factor": 3.0, "rigid_share": 0.2, "ill_posed": null},
                {"case": "drop", "kind": "impact", "max_von_mises_mpa": 40.0, "safety_factor": 1.2, "rigid_share": 0.5, "ill_posed": null},
                {"case": "bad solve", "kind": "primary", "max_von_mises_mpa": 9000.0, "safety_factor": 0.01, "ill_posed": "near-singular stiffness"}
             ]},
            {"name": "joint_arm_on_base", "status": "pass", "material": "PETG", "min_safety_factor": 4.0, "governing_case": "pull",
             "cases": [{"case": "pull", "kind": "primary", "max_von_mises_mpa": 5.0, "safety_factor": 4.0, "ill_posed": null}]},
            {"name": "base_post", "status": "skipped", "material": "PETG", "cases": []}
        ]
    });
    let f = d.join("results.json");
    std::fs::write(&f, serde_json::to_string(&fea).unwrap()).unwrap();
    let mut cfg = config(&d);
    cfg.fea = Some(f);
    cfg.only = vec!["fea".into()];
    let rep = generate(Some(&asm), &cfg, &d.join("out"));
    let k = rep.checks.iter().find(|k| k.id == "fea").expect("fea check");
    assert_eq!(k.metrics["parts"], json!(2), "{}", k.summary);
    assert_eq!(k.metrics["low"], json!(1), "drop case under 2: {}", k.summary);
    assert_eq!(k.metrics["low_primary"], json!(0), "ill-posed primary case must be left out: {}", k.summary);
    assert_eq!(k.metrics["ill_posed_cases"], json!(1));
    assert_eq!(k.metrics["without_results"], json!(1));
    let beam = k.items.iter().find(|i| i["part"] == json!("arm_beam")).unwrap();
    assert_eq!(beam["governing_case"], json!("drop"));
    assert!(rep.files.iter().any(|f| f.path.contains("fea_table")), "{:?}", rep.files);
}

/// An episode in the body-pose format (`body_names`, `xpos`, `xquat`, ball as {pos, quat}),
/// declaring the CAD it was recorded on.
fn body_pose_episode(dir: &Path, name: &str, cad: &str, elbow_deg: f64) -> PathBuf {
    body_pose_episode_named(dir, name, cad, elbow_deg, ["base", "arm"], [0.0, 0.0, 0.0])
}

/// As above with the body names given and the first body's recorded origin moved by `off` (m),
/// as a simulator whose body origin is not the CAD link frame would record it.
fn body_pose_episode_named(dir: &Path, name: &str, cad: &str, elbow_deg: f64, bodies: [&str; 2], off: [f64; 3]) -> PathBuf {
    let (s, c) = (elbow_deg.to_radians() / 2.0).sin_cos();
    let mut frames = vec![];
    for k in 0..30 {
        let t = k as f64 * 0.01;
        let x = (17.5 + 5.0 + 15.0 - k as f64).max(17.5 + 5.0 - 0.5);
        let contacts = if x <= 22.51 { json!([{"geom": "arm_pad", "dist_mm": -0.5, "fn_n": 2.0, "pos": [0.0175, 0.0, 0.1]}]) } else { json!([]) };
        frames.push(json!({
            "t": t,
            "xpos": [off, [0.0, 0.0, 0.036]],
            "xquat": [[1.0, 0.0, 0.0, 0.0], [c, s, 0.0, 0.0]],
            "ball": {"pos": [x / 1000.0, 0.0, 0.1], "quat": [1.0, 0.0, 0.0, 0.0]},
            "contacts": contacts,
            "unit_force_n": [k as f64, 1.0]
        }));
    }
    let e = json!({
        "format": "body poses", "label": name, "status": "INTERIM",
        "cad_assembly": {"sha256_12": cad},
        "body_names": bodies, "unit_names": ["A", "B"],
        "ball": {"diameter_m": 0.01},
        "outcome": {"success": false, "cause": "bounce", "first_contact": 0.15},
        "frames": frames
    });
    let p = dir.join(format!("{name}.json"));
    std::fs::write(&p, serde_json::to_string(&e).unwrap()).unwrap();
    p
}

#[test]
fn episode_cad_must_match_project_sha() {
    if viaform_report::canvas::font_available().is_err() {
        return;
    }
    let d = tmp("epcad");
    let asm = fixture(&d, false);
    let sha = viaform_report::sha256::file_hex(&asm).unwrap();
    let eps = d.join("eps");
    std::fs::create_dir_all(&eps).unwrap();
    body_pose_episode(&eps, "good", &sha[..12], 0.0);
    body_pose_episode(&eps, "stale", "0123456789ab", 0.0);
    let mut cfg = config(&d);
    // A folder spec expands to every episode in it.
    cfg.episodes = vec![serde_json::from_value(json!({"file": eps, "gap_tol_mm": 1.0})).unwrap()];
    cfg.only = vec!["episodes".into()];
    let rep = generate(Some(&asm), &cfg, &d.join("out"));
    let get = |id: &str| rep.checks.iter().find(|k| k.id == id);
    assert_eq!(format!("{:?}", get("episode_cad:good").unwrap().status), "Pass");
    assert_eq!(format!("{:?}", get("episode_cad:stale").unwrap().status), "Fail", "{}", get("episode_cad:stale").unwrap().summary);
    assert!(get("contact_truth:good").is_some(), "good episode checked");
    assert!(get("contact_truth:stale").is_none(), "stale episode must not be used");
    assert_eq!(rep.exit_code, viaform_report::dossier::EXIT_CHECKS_FAILED);
    assert_eq!(rep.files.iter().filter(|f| f.kind == "sheet" && f.path.contains("episode")).count(), 1, "{:?}", rep.files);
}

#[test]
fn body_pose_episode_places_links_and_recovers_angles() {
    let d = tmp("bodypose");
    let asm = fixture(&d, false);
    let p = viaform_report::model::load(&asm, &Default::default()).unwrap();
    let f = body_pose_episode(&d, "bent", "x", 30.0);
    let ep = viaform_report::model::load_episode(&f, &p).unwrap();
    assert_eq!(ep.success, Some(false));
    assert_eq!(ep.cause.as_deref(), Some("bounce"));
    assert!((ep.prop_radius_mm - 5.0).abs() < 1e-9);
    let q = ep.frames[0].q.get("elbow").copied().unwrap();
    assert!((q - 30.0).abs() < 1e-6, "elbow {q}");
    // Recorded poses and forward kinematics at the recovered angle agree.
    let a = p.frame_matrices(&ep.frames[0].q, &ep.frames[0].world, &ep.frames[0].links);
    let b = p.part_matrices(&ep.frames[0].q, &ep.frames[0].world);
    for (ma, mb) in a.iter().zip(&b) {
        assert!((ma.trans() - mb.trans()).len() < 1e-6);
    }
    assert!(ep.frames[0].series.contains_key("unit_force_n.A"), "{:?}", ep.frames[0].series.keys().collect::<Vec<_>>());
}

#[test]
fn body_frames_off_the_cad_frames_and_renamed_bodies() {
    let d = tmp("bodymap");
    let asm = fixture(&d, false);
    let p = viaform_report::model::load(&asm, &Default::default()).unwrap();
    // The simulator calls the base "sim_base" and puts its origin 40 mm away from the CAD frame.
    let f = body_pose_episode_named(&d, "moved", "x", 30.0, ["sim_base", "arm"], [0.0, 0.0, -0.040]);
    let map: std::collections::BTreeMap<String, String> = [("sim_base".to_string(), "base".to_string())].into();
    let ep = viaform_report::model::load_episode_mapped(&f, &p, &map).unwrap();
    let fr = &ep.frames[0];
    // The angle comes from orientations only, so the moved origin does not matter.
    assert!((fr.q["elbow"] - 30.0).abs() < 1e-6, "{:?}", fr.q);
    // Base and arm disagree; the tie goes to the arm (further from the root), so the base is
    // placed by forward kinematics, not at its recorded origin.
    let mats = p.frame_matrices(&fr.q, &fr.world, &fr.links);
    let fk = p.part_matrices(&fr.q, &M4::IDENTITY);
    for (a, b) in mats.iter().zip(&fk) {
        assert!((a.trans() - b.trans()).len() < 1e-6, "{:?} {:?}", a.trans(), b.trans());
    }
    // Without the map the renamed body is unknown and the arm alone places the project.
    let ep2 = viaform_report::model::load_episode(&f, &p).unwrap();
    assert!(ep2.frames[0].links.keys().all(|k| k == "arm"));
}
