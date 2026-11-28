//! Review findings on the build: missing bodies become checks, the bundle copy is the checked
//! project, and verify ignores the app version.
mod fixture;

use std::path::Path;

use fixture::{Fixture, tmp};
use serde_json::json;
use viaform_make::{PartSettings, Request, Settings, Severity};

fn req(p: &Path, out: &Path) -> Request {
    Request { project: p.to_path_buf(), renders: None, out: Some(out.to_path_buf()), built_on: "2026-11-27".into(), settings: None }
}

fn ok(_: u64, _: u64, _: &str) -> bool {
    true
}

/// The fixture with one more assembly component, `Ghost`, naming a body the design does not have.
fn with_ghost(dir: &Path) -> std::path::PathBuf {
    let p = fixture::project(dir, Fixture { assembly: true, ..Fixture::default() });
    let asm = viaform_core::asm::model::Assembly::from_json(&json!({
        "format": "viaform-asm",
        "version": 1,
        "name": "Robot",
        "ground": "Base",
        "components": [
            {"id": "Base", "name": "Base", "bodies": ["Base"]},
            {"id": "Arm", "name": "Arm", "bodies": ["Arm"]},
            {"id": "Ghost", "name": "Ghost", "bodies": ["Ghost"]}
        ],
        "joints": []
    }))
    .unwrap();
    viaform_core::asm::store::write_into(&p, &asm).unwrap();
    p
}

#[test]
fn a_component_without_its_body_is_an_error_check_not_a_failed_job() {
    let p = with_ghost(&tmp("rb-ghost"));
    let out = tmp("rb-ghost-out").join("bundle");
    let r = viaform_make::build(&req(&p, &out), &mut ok).expect("a report, not a failed job");
    let c = r.checks.iter().find(|c| c.id == "part.missing_body").unwrap_or_else(|| panic!("{:#?}", r.checks));
    assert_eq!(c.severity, Severity::Error);
    assert!(c.title.contains("Ghost"), "{}", c.title);
    assert!(!c.hint.is_empty());
    assert_eq!(c.target.as_ref().unwrap().stage, "assemble");
    assert_eq!(r.dir, None);
    assert!(!out.exists());
}

#[test]
fn a_machined_or_bought_part_without_its_body_is_an_error_check_too() {
    for process in ["machine", "buy"] {
        let p = with_ghost(&tmp(&format!("rb-ghost-{process}")));
        let mut s = Settings::default();
        s.parts.insert("Ghost".into(), PartSettings { process: Some(process.into()), ..PartSettings::default() });
        let out = tmp(&format!("rb-ghost-{process}-out")).join("bundle");
        let r = viaform_make::build(&Request { settings: Some(s), ..req(&p, &out) }, &mut ok).expect("a report, not a failed job");
        let c = r.checks.iter().find(|c| c.id == "part.missing_body").unwrap_or_else(|| panic!("{process}: {:#?}", r.checks));
        assert_eq!(c.severity, Severity::Error);
        assert_eq!(r.dir, None);
    }
}

#[test]
fn the_bundle_copies_the_project_bytes_that_were_checked() {
    let dir = tmp("rb-bytes");
    let p = fixture::project(&dir, Fixture { bom: true, ..Fixture::default() });
    let checked = std::fs::read(&p).unwrap();
    let other = fixture::project(&tmp("rb-bytes-other"), Fixture::default());
    let out = tmp("rb-bytes-out").join("bundle");
    let path = p.clone();
    // The file is saved again while the bundle is being written.
    let r = viaform_make::build(&req(&p, &out), &mut |_, _, label: &str| {
        if label.starts_with("Writing source/") {
            std::fs::copy(&other, &path).unwrap();
        }
        true
    })
    .unwrap();
    assert!(r.dir.is_some(), "{:#?}", r.checks);
    assert_eq!(std::fs::read(out.join("source/Robot.viaform")).unwrap(), checked);
}

#[test]
fn verify_ignores_the_app_version_and_says_so() {
    let p = fixture::project(&tmp("rb-app"), Fixture { bom: true, ..Fixture::default() });
    let out = tmp("rb-app-out").join("bundle");
    viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    let path = out.join("manifest.json");
    let mut m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    m["app"] = json!("0.0.1");
    std::fs::write(&path, serde_json::to_string_pretty(&m).unwrap() + "\n").unwrap();
    let v = viaform_make::verify(&out, &mut ok).unwrap();
    assert!(v.same, "{v:?}");
    assert!(v.differing.is_empty(), "{v:?}");
    assert!(v.info.iter().any(|i| i.contains("0.0.1")), "{v:?}");

    // Any other manifest change still counts.
    m["warnings"] = json!(99);
    std::fs::write(&path, serde_json::to_string_pretty(&m).unwrap() + "\n").unwrap();
    let v = viaform_make::verify(&out, &mut ok).unwrap();
    assert!(!v.same);
    assert_eq!(v.differing, ["manifest.json"]);
}
