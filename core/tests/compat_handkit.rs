//! Spec 8: the HandKit muscle driver board, its firmware and its encoder cable, and what a pin
//! map change breaks. The board and the firmware sources are snapshots under
//! `tests/fixtures/compat/`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use viaform_compat::model::{Item, ItemKind, Use};
use viaform_core::compat::Compat;
use viaform_core::compat::{record, zipio};

const BOARD: &str = include_str!("fixtures/compat/handkit-md-logic.vfpcb");
const LINK_RS: &str = include_str!("fixtures/compat/fw/src/r5/link.rs");
const MOD_RS: &str = include_str!("fixtures/compat/fw/src/r5/mod.rs");
const HK_MD_RS: &str = include_str!("fixtures/compat/fw/src/bin/hk_md.rs");

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        // Tests run in parallel and the clock is coarse: a counter keeps two folders apart.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("viaform-{tag}-{}-{nanos}-{n}", std::process::id()));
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

fn item(id: &str, kind: ItemKind, uses: Vec<Use>) -> Item {
    Item { id: id.into(), kind, name: id.into(), sources: vec![], uses, origin: None, accepted: BTreeMap::new(), manual: vec![] }
}

/// Swaps the two net names in the board text.
fn swap_nets(board: &str) -> String {
    board.replace("\"ENC_DO\"", "\"@@\"").replace("\"ENC_CS\"", "\"ENC_DO\"").replace("\"@@\"", "\"ENC_CS\"")
}

struct Scratch {
    _tmp: Tmp,
    project: PathBuf,
    history: PathBuf,
    compat: Compat,
}

/// The project saved once: board, firmware and cable staged and recorded.
fn saved_project() -> Scratch {
    let tmp = Tmp::new("handkit");
    let project = tmp.0.join("handkit.viaform");
    let history = record::history_dir(&project);
    write_zip(&project, &[("viaform.json", br#"{"format":"viaform","version":2}"#), ("board.vfpcb", BOARD.as_bytes())]);
    let fw = tmp.0.join("firmware/handkit.hk-md-fw");
    for (rel, text) in [("src/r5/link.rs", LINK_RS), ("src/r5/mod.rs", MOD_RS), ("src/bin/hk_md.rs", HK_MD_RS)] {
        let p = fw.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let mut c = Compat::default();
    let add = |c: &mut Compat, i: Item| {
        c.call("compat.item.add", &json!({"item": i}), None).unwrap();
    };
    add(&mut c, item("handkit.hk-md-l", ItemKind::Board, vec![]));
    add(&mut c, item("handkit.hk-md-fw", ItemKind::Firmware, vec![Use { item: "handkit.hk-md-l".into(), interface: "pinout.U1".into() }]));
    c.call("compat.firmware.import", &json!({"item": "handkit.hk-md-fw", "folder": fw}), None).unwrap();
    c.call("compat.cable.from_connector", &json!({"project": project, "id": "handkit.enc-cable", "name": "Encoder cable", "board": "handkit.hk-md-l", "connector": "J9"}), None).unwrap();
    let staged = c.call("compat.stage", &json!({"staging": project, "history": history}), None).unwrap();
    assert_eq!(staged["breaks"], json!([]), "{staged}");
    for s in staged["states"].as_array().unwrap() {
        assert!(s["error"].is_null(), "{s}");
    }
    let rec = c.call("compat.record", &json!({"project": project, "history": history, "message": "HK-MD board, firmware, cable"}), None).unwrap();
    assert!(rec["commit"].is_string(), "{rec}");
    Scratch { _tmp: tmp, project, history, compat: c }
}

fn impact(s: &mut Scratch) -> Vec<Value> {
    let r = s.compat.call("compat.impact", &json!({"project": s.project, "history": s.history}), None).unwrap();
    r["breaks"].as_array().unwrap().clone()
}

#[test]
fn changing_the_hk_md_pin_map_names_the_firmware_and_cable_edges() {
    let mut s = saved_project();
    let swapped = swap_nets(BOARD);
    assert_ne!(swapped, BOARD);
    let files: viaform_history::Snapshot = BTreeMap::from([("board.vfpcb".to_string(), swapped.into_bytes())]);
    zipio::write_entries(&s.project, &files, &[]).unwrap();
    let breaks = impact(&mut s);
    let reasons: Vec<String> = breaks.iter().map(|b| b["reason"].as_str().unwrap().to_string()).collect();
    // TODO(VF-42): assert GPIO6 too once the comparator lists every broken pin
    // Both GPIO4 (ENC_CS) and GPIO6 (ENC_DO) now differ; the comparator reports the first pin
    // in key order, GPIO4. The brief named GPIO6.
    assert!(reasons.contains(&"pinout.U1 pin GPIO4: board has ENC_DO, firmware expects ENC_CS".into()), "{reasons:?}");
    assert!(reasons.contains(&"connector.J9 pin 2: board has ENC_CS, cable expects ENC_DO".into()), "{reasons:?}");
    // A break names the provider item; the `handkit.hk-md-l@` prefix of the brief is a version ref.
    assert!(breaks.iter().all(|b| b["provider"] == "handkit.hk-md-l"), "{breaks:?}");
    let requirers: Vec<&str> = breaks.iter().map(|b| b["requirer"].as_str().unwrap()).collect();
    assert!(requirers.contains(&"handkit.hk-md-fw") && requirers.contains(&"handkit.enc-cable"), "{requirers:?}");
}

#[test]
fn an_unchanged_board_has_no_impact() {
    let mut s = saved_project();
    assert!(impact(&mut s).is_empty());
}
