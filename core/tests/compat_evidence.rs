//! Spec 8, evidence: interference between two jointed components verifies the edge between
//! them, a change to one of them drops the edge back, and the CLI records a firmware test.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use viaform_core::asm::{Assembly, Component, Joint, Proxy};
use viaform_core::compat::{record, zipio, Compat};

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("viaform-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (n, b) in entries {
        zip.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b).unwrap();
    }
    zip.finish().unwrap();
}

const MANIFEST: &[u8] = br#"{"format":"viaform","version":2}"#;

fn comp(id: &str, min: [f64; 3], max: [f64; 3]) -> Component {
    Component { id: id.into(), name: id.into(), proxy: Some(Proxy { min_mm: min, max_mm: max, mass_kg: None }), ..Component::default() }
}

/// `a` is the box 0..10 mm in x; `b` starts at `b_x` and is 10 mm wide; joint `Rev1` ties them.
fn assembly_bytes(b_x: f64) -> Vec<u8> {
    let asm = Assembly {
        name: "Rig".into(),
        components: vec![comp("a", [0.0, 0.0, 0.0], [10.0, 10.0, 5.0]), comp("b", [b_x, 0.0, 0.0], [b_x + 10.0, 10.0, 5.0])],
        joints: vec![Joint { id: "Rev1".into(), parent: "a".into(), child: "b".into(), origin: [10.0, 5.0, 0.0], axis: [0.0, 0.0, 1.0], ..Joint::default() }],
        ..Assembly::default()
    };
    serde_json::to_vec(&asm.to_json()).unwrap()
}

fn edge<'a>(edges: &'a [Value], requirer: &str, interface: &str) -> &'a Value {
    edges.iter().find(|e| e["requirer_item"] == requirer && e["interface"] == interface).unwrap_or_else(|| panic!("no edge {requirer} {interface}: {edges:?}"))
}

/// A recorded project with the two components as items.
fn recorded_rig(tag: &str) -> (Tmp, PathBuf, PathBuf, Compat) {
    let tmp = Tmp::new(tag);
    let project = tmp.0.join("rig.viaform");
    let history = record::history_dir(&project);
    write_zip(&project, &[("viaform.json", MANIFEST), ("assembly.json", &assembly_bytes(11.0))]);
    let mut c = Compat::default();
    let found = c.call("compat.discover", &json!({"project": project}), None).unwrap();
    for i in found["items"].as_array().unwrap() {
        c.call("compat.item.add", &json!({"item": i}), None).unwrap();
    }
    let staged = c.call("compat.stage", &json!({"staging": project, "history": history}), None).unwrap();
    assert_eq!(staged["breaks"], json!([]), "{staged}");
    c.call("compat.record", &json!({"project": project, "history": history, "message": "rig"}), None).unwrap();
    (tmp, project, history, c)
}

#[test]
fn interference_evidence_verifies_then_a_change_drops_the_edge() {
    let (_tmp, project, history, mut c) = recorded_rig("evidence");

    // Boxes 1 mm apart do not touch: the joint edge from a to b is verified.
    let r = c.call("compat.verify", &json!({"project": project, "history": history}), None).unwrap();
    let e = edge(r["edges"].as_array().unwrap(), "component-b", "joint.Rev1");
    assert_eq!(e["state"], "verified", "{e}");
    assert_eq!(e["provider_item"], "component-a");
    c.call("compat.stage", &json!({"staging": project, "history": history}), None).unwrap();
    c.call("compat.record", &json!({"project": project, "history": history, "message": "verified"}), None).unwrap();

    // Move b 3 mm into a: a new version of b, and the old evidence no longer covers it.
    let moved = BTreeMap::from([("assembly.json".to_string(), assembly_bytes(7.0))]);
    zipio::write_entries(&project, &moved, &[]).unwrap();
    let staged = c.call("compat.stage", &json!({"staging": project, "history": history}), None).unwrap();
    // The assembly's accepted envelope of b no longer holds; the joint edge of b does not break.
    let breaks = staged["breaks"].as_array().unwrap();
    assert!(!breaks.is_empty() && breaks.iter().all(|b| b["requirer"] == "rig"), "{staged}");
    let cfg = c.call("compat.config", &json!({"history": history, "root": "component-b"}), None).unwrap();
    let state = edge(cfg["interfaces"].as_array().unwrap(), "component-b", "joint.Rev1")["state"].clone();
    assert_eq!(state, "compatible", "{cfg}");

    let r = c.call("compat.verify", &json!({"project": project, "history": history}), None).unwrap();
    let e = edge(r["edges"].as_array().unwrap(), "component-b", "joint.Rev1").clone();
    assert_eq!(e["state"], "broken", "{e}");
    // A second verify replaces the pending records instead of piling up copies.
    let pending = c.pending_evidence.len();
    c.call("compat.verify", &json!({"project": project, "history": history}), None).unwrap();
    assert_eq!(c.pending_evidence.len(), pending, "{:?}", c.pending_evidence);
    assert!(e["reason"].as_str().unwrap().contains("asm.interference"), "{e}");
}

#[test]
fn cli_records_firmware_test_evidence() {
    let (_tmp, project, history, mut c) = recorded_rig("cli");
    let cli = |items: &str, result: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_viaform-compat"))
            .args(["evidence", "--project"])
            .arg(&project)
            .arg("--history")
            .arg(&history)
            .args(["--check", "fw.test", "--items", items, "--result", result, "--number", "tests=12"])
            .output()
            .unwrap()
    };
    let out = cli("component-a,component-b", "pass");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let commit = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(commit.len() >= 12 && commit.chars().all(|c| c.is_ascii_hexdigit()), "{commit:?}");
    let files = zipio::read_entries(&project).unwrap();
    let ev: Vec<&String> = files.keys().filter(|k| k.starts_with("compat/evidence/")).collect();
    assert_eq!(ev.len(), 1, "{ev:?}");
    let doc: Value = serde_json::from_slice(&files[ev[0]]).unwrap();
    assert_eq!(doc["check"], "fw.test");
    assert_eq!(doc["result"], "pass");
    assert_eq!(doc["numbers"]["tests"], 12.0);
    assert_eq!(doc["inputs"].as_array().unwrap().len(), 2);

    // The evidence is in the history and the graph reads it.
    let tl = c.call("compat.timeline", &json!({"history": history, "item": "component-a"}), None).unwrap();
    assert!(tl.to_string().contains("fw.test"), "{tl}");

    // An unknown item is refused with a message and exit 2.
    let bad = cli("nope", "fail");
    assert_eq!(bad.status.code(), Some(2));
    assert!(!bad.stderr.is_empty());

    // A number that is not finite is refused too.
    let nan = std::process::Command::new(env!("CARGO_BIN_EXE_viaform-compat"))
        .args(["evidence", "--project"])
        .arg(&project)
        .arg("--history")
        .arg(&history)
        .args(["--check", "fw.test", "--items", "component-a", "--result", "pass", "--number", "tests=nan"])
        .output()
        .unwrap();
    assert_eq!(nan.status.code(), Some(2));
}

#[test]
fn fw_evidence_tests_only_the_imported_firmware_copy() {
    let (tmp, project, history, mut c) = recorded_rig("fwscript");
    let krate = tmp.0.join("fw-crate");
    std::fs::create_dir_all(krate.join("src")).unwrap();
    std::fs::create_dir_all(krate.join("target/debug")).unwrap();
    std::fs::write(krate.join("Cargo.toml"), "[package]\nname = \"fw\"\n\n[lib]\npath = \"src/lib.rs\"\n").unwrap();
    std::fs::write(krate.join("src/lib.rs"), "pub const VERSION: u8 = 5;\n").unwrap();
    std::fs::write(krate.join("target/debug/built.rs"), "// build output, not imported\n").unwrap();
    let fw = json!({"id": "fw", "kind": "firmware", "name": "fw", "sources": [], "uses": []});
    c.call("compat.item.add", &json!({"item": fw}), None).unwrap();
    c.call("compat.firmware.import", &json!({"item": "fw", "folder": krate}), None).unwrap();
    c.call("compat.stage", &json!({"staging": project, "history": history}), None).unwrap();
    c.call("compat.record", &json!({"project": project, "history": history, "message": "fw"}), None).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/fw-evidence.sh");
    let run = || {
        std::process::Command::new("bash")
            .arg(&script)
            .arg(&project)
            .args(["fw", "component-a"])
            .env("VIAFORM_COMPAT", env!("CARGO_BIN_EXE_viaform-compat"))
            .env("VIAFORM_FW_TEST", "echo 'test result: ok. 3 passed; 0 failed'")
            .output()
            .unwrap()
    };
    let out = run();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let files = zipio::read_entries(&project).unwrap();
    let ev: Vec<Value> = files.iter().filter(|(k, _)| k.starts_with("compat/evidence/")).map(|(_, b)| serde_json::from_slice(b).unwrap()).collect();
    let fwt = ev.iter().find(|e| e["check"] == "fw.test").expect("fw.test recorded");
    assert_eq!(fwt["numbers"]["tests"], 3.0);

    // The crate moved on after the import: nothing is tested or recorded.
    std::fs::write(krate.join("src/lib.rs"), "pub const VERSION: u8 = 6;\n").unwrap();
    let out = run();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("firmware changed since import: re-import first"), "{}", String::from_utf8_lossy(&out.stderr));
    // A new source file counts as a change too.
    std::fs::write(krate.join("src/lib.rs"), "pub const VERSION: u8 = 5;\n").unwrap();
    std::fs::write(krate.join("src/extra.rs"), "\n").unwrap();
    assert_eq!(run().status.code(), Some(2));

    // A path dependency outside the crate folder is not in the imported copy: refused. One
    // inside it (`[lib] path` above, a vendored folder) is fine.
    std::fs::remove_file(krate.join("src/extra.rs")).unwrap();
    std::fs::create_dir_all(tmp.0.join("shared")).unwrap();
    let mut reimport = |toml: &str| {
        std::fs::write(krate.join("Cargo.toml"), toml).unwrap();
        c.call("compat.firmware.import", &json!({"item": "fw", "folder": krate}), None).unwrap();
        c.call("compat.stage", &json!({"staging": project, "history": history}), None).unwrap();
    };
    reimport("[package]\nname = \"fw\"\n\n[dependencies]\nshared = { path = \"../shared\" }\n");
    let out = run();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(err.contains("outside the crate") && err.contains("../shared"), "{err}");
    reimport("[package]\nname = \"fw\"\n\n[dependencies]\nserde.workspace = true\n");
    let out = run();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("workspace"), "{}", String::from_utf8_lossy(&out.stderr));
    reimport("[package]\nname = \"fw\"\n\n[dependencies]\nlocal = { path = \"vendor/local\" }\n");
    let out = run();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}
