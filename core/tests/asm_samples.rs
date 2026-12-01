//! The sample projects (track A2): ordinary .viaform files whose joints live in the design.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use viaform_core::Workspace;
use viaform_core::asm::{Asm, sample, store};

fn tmp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("viaform-sample-{name}-{}-{nanos}.viaform", std::process::id()))
}

/// Opens a sample as the app does and mates it again from its design.
fn reopen(path: &Path) -> (Workspace, Asm) {
    let mut ws = Workspace::new(false);
    viaform_core::project::open(&mut ws, path).unwrap();
    let mut a = Asm::new(store::read_from(path).unwrap().expect("assembly.json")).unwrap();
    let r = a.call_with_cad("mate_cad", &json!({}), &mut ws.cad).unwrap();
    assert!(r["warnings"].as_array().unwrap().is_empty(), "{r}");
    assert!(r["added"].as_array().unwrap().is_empty(), "the saved assembly already matches its design: {r}");
    (ws, a)
}

#[test]
fn the_arm_sample_is_an_ordinary_project() {
    let p = tmp("arm");
    sample::arm_project(&p).unwrap();
    let (mut ws, mut a) = reopen(&p);
    assert_eq!(a.doc.joints.len(), 6);
    assert!(a.doc.joints.iter().all(|j| j.cad_joint.is_some() && j.motor.is_some()));
    assert!(a.call_with_cad("mass_props", &json!({}), &mut ws.cad).unwrap()["total"]["mass_kg"].as_f64().unwrap() > 0.0);
    assert!(a.call_with_cad("interference", &json!({"include_adjacent": false}), &mut ws.cad).unwrap()["pairs"].as_array().unwrap().is_empty());
    for j in a.doc.joints.clone() {
        let (_, hi) = j.range().unwrap();
        let r = a.call_with_cad("drive", &json!({"joint": j.id, "value": hi}), &mut ws.cad).unwrap();
        assert!(!r["design"].as_array().unwrap().is_empty(), "{} drives the design", j.id);
    }
    let _ = std::fs::remove_file(&p);
}

#[test]
fn the_hand_sample_is_the_handkit_hand_with_its_joints() {
    let p = tmp("hand");
    sample::hand_project(&p).unwrap();
    let (mut ws, mut a) = reopen(&p);
    assert_eq!(a.doc.joints.iter().filter(|j| j.kind.name() == "revolute").count(), 16);
    assert_eq!(a.doc.joints.iter().filter(|j| j.kind.name() == "fixed").count(), 1);
    assert_eq!(a.doc.ground.as_deref().map(|g| g.starts_with("Wrist")), Some(true));
    assert!(a.call_with_cad("interference", &json!({"include_adjacent": false}), &mut ws.cad).unwrap()["pairs"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_file(&p);
}

#[test]
fn the_samples_in_the_app_bundle_are_current() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apple/Resources/Samples");
    let makers: [(&str, fn(&Path) -> Result<Value, String>); 2] = [("arm", sample::arm_project), ("hand", sample::hand_project)];
    for (name, make) in makers {
        let fresh = tmp(name);
        make(&fresh).unwrap();
        let bundled = store::read_from(&dir.join(format!("{name}.viaform"))).unwrap().expect("committed sample");
        let now = store::read_from(&fresh).unwrap().unwrap();
        assert_eq!(bundled.fingerprint(), now.fingerprint(), "{name}.viaform is stale: cargo run -p viaform-core --example asm_samples -- apple/Resources/Samples");
        let _ = std::fs::remove_file(&fresh);
    }
}
