use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use viaform_compat::model::{Item, ItemKind, Role, Use};
use viaform_compat::Entries;
use viaform_history::Store;

use super::{extract, record, zipio, Compat};
use solidcraft_engine::Session;
use crate::asm::{Assembly, Component, PartRef, Proxy};

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("viaform-compat-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn zip_with(path: &Path, entries: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (n, b) in entries {
        zip.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b).unwrap();
    }
    zip.finish().unwrap();
}

fn names(path: &Path) -> Vec<String> {
    zipio::read_entries(path).unwrap().into_keys().collect()
}

const MANIFEST: &[u8] = br#"{"format":"viaform","version":2}"#;

fn board_bytes() -> Vec<u8> {
    viaform_pcb::to_vfpcb(&viaform_pcb::Session::sample().project).into_bytes()
}

fn proxy_component(id: &str, bodies: &[&str], parts: &[&str]) -> Component {
    Component {
        id: id.into(),
        name: id.into(),
        bodies: bodies.iter().map(|b| b.to_string()).collect(),
        parts: parts.iter().map(|p| PartRef { part: p.to_string(), ..PartRef::default() }).collect(),
        proxy: Some(Proxy { min_mm: [0.0; 3], max_mm: [10.0, 10.0, 5.0], mass_kg: None }),
        ..Component::default()
    }
}

fn assembly_bytes(components: Vec<Component>) -> Vec<u8> {
    let asm = Assembly { name: "Rig".into(), components, ..Assembly::default() };
    serde_json::to_vec(&asm.to_json()).unwrap()
}

fn item(id: &str, kind: ItemKind, sources: &[&str]) -> Item {
    Item {
        id: id.into(),
        kind,
        name: id.into(),
        sources: sources.iter().map(|s| s.to_string()).collect(),
        uses: vec![],
        origin: None,
        accepted: BTreeMap::new(),
        manual: vec![],
    }
}

fn add(c: &mut Compat, it: &Item) {
    c.call("compat.item.add", &json!({"item": it}), None).unwrap();
}

const LINK_RS: &[u8] = b"pub const VERSION: u8 = 5;\npub const MAX_PAYLOAD: usize = 192;\npub const N_UNITS: usize = 12;\n";

#[test]
fn stage_writes_the_compat_entries_into_staging() {
    let t = Tmp::new();
    let staging = t.join("a.viaform");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes()), ("assembly.json", &assembly_bytes(vec![proxy_component("c1", &[], &[])]))]);
    let history = t.join("a.viaform-data").join("history");
    let mut c = Compat::default();
    let found = c.call("compat.discover", &json!({"project": staging}), None).unwrap();
    let items: Vec<Item> = serde_json::from_value(found["items"].clone()).unwrap();
    assert!(items.iter().any(|i| i.kind == ItemKind::Board) && items.iter().any(|i| i.kind == ItemKind::Assembly), "{items:?}");
    for i in &items {
        add(&mut c, i);
    }
    let r = c.call("compat.stage", &json!({"staging": staging, "history": history}), None).unwrap();
    assert_eq!(r["breaks"], json!([]));
    let got = names(&staging);
    for i in &items {
        assert!(got.contains(&format!("items/{}.json", i.id)), "{got:?}");
        assert!(got.contains(&format!("compat/interfaces/{}.json", i.id)), "{got:?}");
    }
    assert!(got.iter().any(|n| n.starts_with("compat/contracts/")), "{got:?}");
    assert!(got.contains(&"board.vfpcb".to_string()), "the rest of the project stays");
    let e = Entries::from_files(&zipio::read_entries(&staging).unwrap()).unwrap();
    let board = items.iter().find(|i| i.kind == ItemKind::Board).unwrap();
    assert!(e.states[&board.id].error.is_none());
    assert!(e.states[&board.id].interfaces.iter().any(|i| i.name == "outline"));
    assert!(!c.pending_items.is_empty(), "the edits wait for the save");
    c.call("compat.saved", &json!({"project": staging, "staged": true}), None).unwrap();
    assert!(c.pending_items.is_empty());
}

#[test]
fn a_save_without_the_stage_carries_every_compat_entry() {
    let t = Tmp::new();
    let source = t.join("s.viaform");
    let carried = [
        "items/arm.json",
        "compat/interfaces/arm.json",
        "compat/contracts/aa.json",
        "compat/evidence/bb.json",
        "firmware/fw/src/lib.rs",
        "cables/k.json",
    ];
    let mut entries: Vec<(&str, &[u8])> = vec![("viaform.json", MANIFEST), ("design.solidcraft", b"old"), ("board.vfpcb", b"old")];
    entries.extend(carried.iter().map(|n| (*n, b"{}".as_slice())));
    zip_with(&source, &entries);
    let staging = t.join("s.viaform.1.saving");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("design.solidcraft", b"new"), ("board.vfpcb", b"new")]);
    let dest = t.join("d.viaform");
    let r = crate::project::finish_save(&staging, Some(&source), &dest, &[]).unwrap();
    assert_eq!(r["carried"].as_array().unwrap().len(), carried.len(), "{r}");
    let got = names(&dest);
    for n in carried {
        assert!(got.contains(&n.to_string()), "{n} lost: {got:?}");
    }
}

#[test]
fn recording_the_same_project_twice_makes_one_commit() {
    let t = Tmp::new();
    let project = t.join("r.viaform");
    zip_with(&project, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = record::history_dir(&project);
    assert!(history.ends_with("r.viaform-data/history"), "{history:?}");
    assert!(record::cache_dir(&project).ends_with("r.viaform-data/compat-cache"));
    let first = record::record(&project, &history, "first", "Quentin").unwrap();
    assert!(first.is_some());
    assert_eq!(record::record(&project, &history, "again", "Quentin").unwrap(), None);
    zip_with(&project, &[("viaform.json", MANIFEST), ("board.vfpcb", b"changed")]);
    assert!(record::record(&project, &history, "third", "").unwrap().is_some());
    assert_eq!(Store::open(&history).unwrap().log("HEAD", None).unwrap().len(), 2);
}

#[test]
fn discover_gives_stable_unique_ids() {
    let mut files = viaform_history::Snapshot::new();
    files.insert(
        "assembly.json".into(),
        assembly_bytes(vec![proxy_component("c1", &["Arm Block", "Arm-Block"], &["lib:feetech/STS3215"]), proxy_component("c2", &["Ärm"], &[])]),
    );
    let found = extract::discover(&files, &BTreeMap::new());
    let ids: Vec<&str> = found.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["rig", "arm-block", "arm-block-2", "rm", "lib-feetech-sts3215"]);
    assert_eq!(found[1].sources, ["body:Arm Block"]);
    assert_eq!(found[4].kind, ItemKind::Bought);
    let again = extract::discover(&files, &BTreeMap::new());
    assert_eq!(found, again, "same input, same ids");
    let known: BTreeMap<String, Item> = found.into_iter().map(|i| (i.id.clone(), i)).collect();
    assert!(extract::discover(&files, &known).is_empty(), "known items are left out");
}

#[test]
fn firmware_import_skips_build_trees_and_refuses_large_folders() {
    let t = Tmp::new();
    let fw = t.join("fw");
    for d in ["src", "target/debug", ".git", ".hidden"] {
        std::fs::create_dir_all(fw.join(d)).unwrap();
    }
    std::fs::write(fw.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    std::fs::write(fw.join("src/lib.rs"), LINK_RS).unwrap();
    std::fs::write(fw.join("src/blob.rs"), [0xff, 0xfe, 0x00, 0x9f]).unwrap();
    std::fs::write(fw.join("src/notes.txt"), "not source").unwrap();
    std::fs::write(fw.join("target/debug/huge.rs"), vec![b'a'; 3 * 1024 * 1024]).unwrap();
    std::fs::write(fw.join(".git/x.rs"), "x").unwrap();
    std::fs::write(fw.join(".hidden/y.rs"), "y").unwrap();
    std::os::unix::fs::symlink(fw.join("src/lib.rs"), fw.join("src/link.rs")).unwrap();
    let mut c = Compat::default();
    add(&mut c, &item("fw", ItemKind::Firmware, &[]));
    c.call("compat.firmware.import", &json!({"item": "fw", "folder": fw}), None).unwrap();
    let got: Vec<&str> = c.pending_files.keys().map(String::as_str).collect();
    assert_eq!(got, ["firmware/fw/Cargo.toml", "firmware/fw/src/lib.rs"]);
    assert_eq!(c.pending_items["fw"].as_ref().unwrap().origin.as_deref(), Some(fw.to_str().unwrap()));

    let big = t.join("big");
    std::fs::create_dir_all(big.join("src")).unwrap();
    std::fs::write(big.join("src/a.rs"), vec![b'a'; 3 * 1024 * 1024]).unwrap();
    let err = c.call("compat.firmware.import", &json!({"item": "fw", "folder": big}), None).unwrap_err();
    assert!(err.contains("firmware folder too large (3 MB, at most 2 MB): pick the crate folder"), "{err}");
    assert_eq!(c.pending_files.len(), 2, "a refused import changes nothing");
}

#[test]
fn a_corrupt_board_gives_an_unknown_item_and_the_rest_extracts() {
    let mut files = viaform_history::Snapshot::new();
    files.insert("board.vfpcb".into(), b"x".to_vec());
    let mut prior = Entries::default();
    prior.files.insert("firmware/fw/src/r5/link.rs".into(), LINK_RS.to_vec());
    for i in [item("brd", ItemKind::Board, &[]), item("fw", ItemKind::Firmware, &[])] {
        prior.items.insert(i.id.clone(), i);
    }
    let out = extract::extract_all(&files, &prior, None, &mut extract::FactsCache::default());
    let b = &out.states["brd"];
    assert!(b.error.is_some() && b.interfaces.is_empty(), "{b:?}");
    let f = &out.states["fw"];
    assert!(f.error.is_none(), "{f:?}");
    assert!(f.interfaces.iter().any(|i| i.name == "protocol.r5.link"), "{f:?}");
    assert!(out.files.contains_key("firmware/fw/src/r5/link.rs"));
}

#[test]
fn the_first_stage_accepts_the_providers_contract() {
    let t = Tmp::new();
    let board = board_bytes();
    let pinout = viaform_pcb::compat::board_interfaces(&viaform_pcb::from_vfpcb(std::str::from_utf8(&board).unwrap()).unwrap())
        .into_iter()
        .map(|(n, _)| n)
        .find(|n| n.starts_with("pinout."))
        .expect("the sample board has an IC pinout");
    let staging = t.join("p.viaform");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board)]);
    let history = t.join("p.viaform-data/history");
    let mut c = Compat::default();
    add(&mut c, &item("brd", ItemKind::Board, &[]));
    let mut fw = item("fw", ItemKind::Firmware, &[]);
    fw.uses = vec![Use { item: "brd".into(), interface: pinout.clone() }];
    add(&mut c, &fw);
    c.pending_files.insert("firmware/fw/src/r5/link.rs".into(), LINK_RS.to_vec());
    c.call("compat.stage", &json!({"staging": staging, "history": history}), None).unwrap();
    let e = Entries::from_files(&zipio::read_entries(&staging).unwrap()).unwrap();
    let sha = e.items["fw"].accepted.get(&pinout).expect("the requirement was accepted").clone();
    let req = e.states["fw"].interfaces.iter().find(|i| i.role == Role::Requires && i.name == pinout).unwrap();
    // A firmware requirement keeps the accepted part and only the pins the firmware drives.
    let (rc, ac) = (&e.contracts[&req.contract], &e.contracts[&sha]);
    match (rc, ac) {
        (viaform_compat::Contract::Pinout { part: rp, pins: rpins }, viaform_compat::Contract::Pinout { part: ap, pins: apins }) => {
            assert_eq!(rp, ap, "the accepted part, not an empty one");
            assert!(!ap.is_empty() && rpins.len() <= apins.len());
        }
        other => panic!("{other:?}"),
    }
    let provided = e.states["brd"].interfaces.iter().find(|i| i.name == pinout).unwrap();
    assert_eq!(provided.contract, sha, "it is the provider's contract");
    assert!(e.contracts.contains_key(&sha));
    let second = c.call("compat.stage", &json!({"staging": staging, "history": history}), None).unwrap();
    assert_eq!(second["breaks"], json!([]));
}

#[test]
fn removing_an_item_drops_its_owned_files_on_the_next_stage() {
    let t = Tmp::new();
    let staging = t.join("x.viaform");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = t.join("x.viaform-data/history");
    let mut c = Compat::default();
    add(&mut c, &item("fw", ItemKind::Firmware, &[]));
    c.pending_files.insert("firmware/fw/src/r5/link.rs".into(), LINK_RS.to_vec());
    c.call("compat.stage", &json!({"staging": staging, "history": history}), None).unwrap();
    let got = names(&staging);
    assert!(got.contains(&"firmware/fw/src/r5/link.rs".to_string()) && got.contains(&"items/fw.json".to_string()), "{got:?}");
    c.call("compat.item.remove", &json!({"id": "fw"}), None).unwrap();
    let r: Value = c.call("compat.stage", &json!({"staging": staging, "history": history}), None).unwrap();
    assert_eq!(r["states"], json!([]));
    let got = names(&staging);
    assert!(!got.iter().any(|n| n.starts_with("firmware/") || n.starts_with("items/") || n.starts_with("compat/interfaces/")), "{got:?}");
    assert!(got.contains(&"board.vfpcb".to_string()));
}

fn stage(c: &mut Compat, staging: &Path, history: &Path) -> Value {
    c.call("compat.stage", &json!({"staging": staging, "history": history}), None).unwrap()
}

fn read_entries_of(path: &Path) -> Entries {
    Entries::from_files(&zipio::read_entries(path).unwrap()).unwrap()
}

#[test]
fn a_reimport_with_a_file_fewer_drops_the_stale_file() {
    let t = Tmp::new();
    let staging = t.join("i.viaform");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = t.join("i.viaform-data/history");
    let fw = t.join("fw");
    std::fs::create_dir_all(fw.join("src")).unwrap();
    std::fs::write(fw.join("src/lib.rs"), LINK_RS).unwrap();
    std::fs::write(fw.join("src/extra.rs"), "pub const X: u8 = 1;\n").unwrap();
    let mut c = Compat::default();
    add(&mut c, &item("fw", ItemKind::Firmware, &[]));
    c.call("compat.firmware.import", &json!({"item": "fw", "folder": fw}), None).unwrap();
    stage(&mut c, &staging, &history);
    assert!(names(&staging).contains(&"firmware/fw/src/extra.rs".to_string()));
    std::fs::remove_file(fw.join("src/extra.rs")).unwrap();
    c.call("compat.firmware.import", &json!({"item": "fw", "folder": fw}), None).unwrap();
    stage(&mut c, &staging, &history);
    let got = names(&staging);
    assert!(got.contains(&"firmware/fw/src/lib.rs".to_string()), "{got:?}");
    assert!(!got.contains(&"firmware/fw/src/extra.rs".to_string()), "stale file survived: {got:?}");
}

#[test]
fn a_corrupt_history_is_an_error_not_a_fresh_store() {
    let t = Tmp::new();
    let project = t.join("c.viaform");
    zip_with(&project, &[("viaform.json", MANIFEST)]);
    let history = t.join("c.viaform-data/history");
    std::fs::create_dir_all(&history).unwrap();
    std::fs::write(history.join("manifest.json"), "garbage").unwrap();
    assert!(record::record(&project, &history, "m", "q").is_err());
    assert!(!history.join("objects").exists(), "nothing was initialised over it");
}

#[test]
fn evidence_needs_a_working_copy_and_maps_a_component_to_its_version() {
    let t = Tmp::new();
    let mut c = Compat::default();
    let ev = json!({"evidence": [{"check": "fit", "components": ["c1"], "result": "pass"}]});
    assert_eq!(c.call("compat.evidence.add", &ev, None).unwrap_err(), "run compat.impact or compat.stage first");

    let staging = t.join("e.viaform");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes()), ("assembly.json", &assembly_bytes(vec![proxy_component("c1", &[], &[])]))]);
    let history = t.join("e.viaform-data/history");
    add(&mut c, &item("part-c1", ItemKind::Part, &["component:c1"]));
    add(&mut c, &item("brd", ItemKind::Board, &[]));
    stage(&mut c, &staging, &history);
    let st = read_entries_of(&staging).states["part-c1"].clone();
    let vref = viaform_compat::model::version_ref("part-c1", &st.source_hash);
    let r = c.call("compat.evidence.add", &json!({"evidence": [{"check": "fit", "components": ["c1"], "items": ["brd"], "result": "fail", "numbers": {"gap_mm": 0.2}}]}), None).unwrap();
    assert_eq!(r["added"], 1);
    let e = &c.pending_evidence[0];
    assert!(e.inputs.contains(&vref), "{:?}", e.inputs);
    assert_eq!(e.inputs.len(), 2);
    assert_eq!(e.numbers["gap_mm"], 0.2);
    let err = c.call("compat.evidence.add", &json!({"evidence": [{"check": "x", "items": ["nope"], "result": "pass"}]}), None).unwrap_err();
    assert!(err.contains("nope"), "{err}");
    // The next stage writes it; the saved save clears it.
    stage(&mut c, &staging, &history);
    assert_eq!(read_entries_of(&staging).evidence.len(), 1);
    c.call("compat.saved", &json!({"project": staging, "staged": true}), None).unwrap();
    assert!(c.pending_evidence.is_empty());
}

#[test]
fn write_entries_removes_replaced_prefixes_and_keeps_the_rest() {
    let t = Tmp::new();
    let z = t.join("w.viaform");
    zip_with(&z, &[("viaform.json", MANIFEST), ("items/a.json", b"old"), ("items/b.json", b"old"), ("compat/contracts/c.json", b"keep"), ("board.vfpcb", b"keep")]);
    let mut files = viaform_history::Snapshot::new();
    files.insert("items/a.json".into(), b"new".to_vec());
    files.insert("firmware/f/x.rs".into(), b"fw".to_vec());
    zipio::write_entries(&z, &files, &["items/", "firmware/"]).unwrap();
    let got = zipio::read_entries(&z).unwrap();
    assert_eq!(got["items/a.json"], b"new");
    assert!(!got.contains_key("items/b.json"), "an entry under a replaced prefix and not in files is removed");
    assert_eq!(got["firmware/f/x.rs"], b"fw");
    assert_eq!(got["compat/contracts/c.json"], b"keep");
    assert_eq!(got["board.vfpcb"], b"keep");
    assert!(!z.with_extension("viaform-compat-part").exists());
}

#[test]
fn a_board_whose_name_collides_gets_the_board_suffix() {
    let mut files = viaform_history::Snapshot::new();
    files.insert("board.vfpcb".into(), board_bytes());
    let found = extract::discover(&files, &BTreeMap::new());
    assert_eq!(found[0].id, "flight-controller");
    let known = BTreeMap::from([("flight-controller".to_string(), item("flight-controller", ItemKind::Part, &["body:x"]))]);
    let found = extract::discover(&files, &known);
    assert_eq!(found[0].kind, ItemKind::Board);
    assert_eq!(found[0].id, "flight-controller-board");
    // An assembly that carries the board's name takes it first.
    files.insert("assembly.json".into(), serde_json::to_vec(&Assembly { name: "Flight controller".into(), ..Assembly::default() }.to_json()).unwrap());
    let found = extract::discover(&files, &BTreeMap::new());
    let ids: Vec<&str> = found.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["flight-controller-board", "flight-controller"]);
}

#[test]
fn a_body_part_without_a_design_says_the_design_is_not_open() {
    let mut files = viaform_history::Snapshot::new();
    files.insert("assembly.json".into(), assembly_bytes(vec![proxy_component("c1", &["Arm"], &[]), proxy_component("c2", &[], &[])]));
    let mut prior = Entries::default();
    for i in [item("arm", ItemKind::Part, &["body:Arm"]), item("c2", ItemKind::Part, &["component:c2"])] {
        prior.items.insert(i.id.clone(), i);
    }
    let out = extract::extract_all(&files, &prior, None, &mut extract::FactsCache::default());
    assert_eq!(out.states["arm"].error.as_deref(), Some("the design is not open"));
    assert!(out.states["arm"].interfaces.is_empty());
    assert!(out.states["c2"].error.is_none(), "a component part reads from the assembly: {:?}", out.states["c2"]);
}

fn two_end_cable(brd: &str) -> Vec<u8> {
    let end = |item: &str| json!({"item": item, "connector": "J1", "pins": {"1": "GND"}});
    serde_json::to_vec(&json!({"ends": [end(brd), end(brd)]})).unwrap()
}

#[test]
fn a_cable_gets_the_connector_footprint_on_the_first_stage() {
    let t = Tmp::new();
    let board = board_bytes();
    let staging = t.join("k.viaform");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board)]);
    let history = t.join("k.viaform-data/history");
    let mut c = Compat::default();
    add(&mut c, &item("brd", ItemKind::Board, &[]));
    c.call("compat.cable.from_connector", &json!({"id": "cab", "name": "Cable", "project": staging, "board": "brd", "connector": "J1"}), None).unwrap();
    // A second cable with two ends on the same connector names the second end.
    add(&mut c, &item("cab2", ItemKind::Cable, &[]));
    c.pending_files.insert("cables/cab2.json".into(), two_end_cable("brd"));
    stage(&mut c, &staging, &history);
    let e = read_entries_of(&staging);
    let provided = |name: &str| match &e.contracts[&e.states["brd"].interfaces.iter().find(|i| i.name == name).unwrap().contract] {
        Contract::Connector { footprint, .. } => footprint.clone(),
        other => panic!("{other:?}"),
    };
    let footprint = provided("connector.J1");
    assert!(!footprint.is_empty(), "the sample's J1 has a footprint");
    for (cable, req) in [("cab", "connector.J1"), ("cab2", "connector.J1"), ("cab2", "end.1.connector.J1")] {
        let i = e.states[cable].interfaces.iter().find(|i| i.role == Role::Requires && i.name == req).unwrap_or_else(|| panic!("{cable} lacks {req}: {:?}", e.states[cable]));
        assert!(e.items[cable].accepted.contains_key(req), "{cable} {req} accepted");
        match &e.contracts[&i.contract] {
            Contract::Connector { footprint: f, .. } => assert_eq!(*f, footprint, "{cable} {req}"),
            other => panic!("{other:?}"),
        }
    }
}

use viaform_compat::Contract;

#[test]
fn accept_takes_the_providers_current_contract_again() {
    let t = Tmp::new();
    let staging = t.join("a.viaform");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = t.join("a.viaform-data/history");
    let mut c = Compat::default();
    let err = c.call("compat.accept", &json!({"item": "cab", "use": "connector.J1"}), None).unwrap_err();
    assert_eq!(err, "run compat.impact or compat.stage first");
    add(&mut c, &item("brd", ItemKind::Board, &[]));
    c.call("compat.cable.from_connector", &json!({"id": "cab", "name": "Cable", "project": staging, "board": "brd", "connector": "J1"}), None).unwrap();
    stage(&mut c, &staging, &history);
    let good = read_entries_of(&staging).items["cab"].accepted["connector.J1"].clone();
    // The user's accepted contract is something else now.
    let mut it = read_entries_of(&staging).items["cab"].clone();
    it.accepted.insert("connector.J1".into(), "0".repeat(64));
    add(&mut c, &it);
    c.call("compat.impact", &json!({"project": staging, "history": history}), None).unwrap();
    assert_eq!(c.current.as_ref().unwrap().items["cab"].accepted["connector.J1"], "0".repeat(64));
    let r = c.call("compat.accept", &json!({"item": "cab", "use": "connector.J1"}), None).unwrap();
    assert_eq!(r["accepted"], json!(good));
    assert_eq!(c.pending_items["cab"].as_ref().unwrap().accepted["connector.J1"], good);
    stage(&mut c, &staging, &history);
    assert_eq!(read_entries_of(&staging).items["cab"].accepted["connector.J1"], good);
}

/// A project file with a board, a firmware item with its imported source and a cable, staged
/// and recorded by one Compat (another window, another day).
fn saved_project(t: &Tmp, name: &str) -> PathBuf {
    let project = t.join(&format!("{name}.viaform"));
    zip_with(&project, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = record::history_dir(&project);
    let mut c = Compat::default();
    add(&mut c, &item(&format!("{name}-brd"), ItemKind::Board, &[]));
    add(&mut c, &item(&format!("{name}-fw"), ItemKind::Firmware, &[]));
    c.pending_files.insert(format!("firmware/{name}-fw/src/r5/link.rs"), LINK_RS.to_vec());
    c.call("compat.cable.from_connector", &json!({"id": format!("{name}-cab"), "name": "Cable", "project": project, "board": format!("{name}-brd"), "connector": "J1"}), None).unwrap();
    stage(&mut c, &project, &history);
    project
}

fn owned_names(path: &Path) -> Vec<String> {
    names(path).into_iter().filter(|n| viaform_compat::entries::OWNED.iter().any(|o| n.starts_with(o))).collect()
}

#[test]
fn a_save_of_a_project_without_its_data_folder_keeps_every_entry() {
    let t = Tmp::new();
    let source = saved_project(&t, "a");
    let before = owned_names(&source);
    assert!(before.iter().any(|n| n.starts_with("items/")) && before.iter().any(|n| n.starts_with("firmware/")) && before.iter().any(|n| n.starts_with("cables/")), "{before:?}");
    // The file travelled alone: no history, and a window that never listed the items.
    std::fs::remove_dir_all(source.with_extension("viaform-data")).ok();
    let history = record::history_dir(&source);
    assert!(!history.exists());
    let staging = t.join(".a.viaform.1.saving");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let mut c = Compat::default();
    let r = c.call("compat.stage", &json!({"staging": staging, "history": history, "source": source}), None).unwrap();
    assert_eq!(r["breaks"], json!([]), "{r}");
    crate::project::finish_save(&staging, Some(&source), &source, &viaform_compat::entries::OWNED).unwrap();
    assert_eq!(owned_names(&source), before, "the save kept every item, firmware file and cable");
}

#[test]
fn opening_another_project_in_the_same_window_brings_none_of_the_first() {
    let t = Tmp::new();
    let a = saved_project(&t, "a");
    let b = t.join("b.viaform");
    zip_with(&b, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let (ha, hb) = (record::history_dir(&a), record::history_dir(&b));
    let mut c = Compat::default();
    // The window works on A: its items are listed and an import waits for the next save.
    let listed = c.call("compat.items", &json!({"history": ha, "project": a}), None).unwrap();
    assert!(listed.as_array().unwrap().iter().any(|i| i["id"] == "a-fw"), "{listed}");
    add(&mut c, &item("a-extra", ItemKind::Firmware, &[]));
    // Then it opens B, made before items existed.
    let listed = c.call("compat.items", &json!({"history": hb, "project": b}), None).unwrap();
    assert_eq!(listed, json!([]), "B lists none of A's items");
    let staging = t.join(".b.viaform.1.saving");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    c.call("compat.stage", &json!({"staging": staging, "history": hb, "source": b}), None).unwrap();
    assert_eq!(owned_names(&staging), Vec::<String>::new(), "no item, firmware or cable of A");
    // A stage from B in a window whose last extraction was A's starts from B's file, not from it.
    let mut c = Compat::default();
    c.call("compat.items", &json!({"history": ha, "project": a}), None).unwrap();
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    c.call("compat.stage", &json!({"staging": staging, "history": hb, "source": b}), None).unwrap();
    assert_eq!(owned_names(&staging), Vec::<String>::new());
    // compat.reset empties the state.
    c.call("compat.items", &json!({"history": ha, "project": a}), None).unwrap();
    c.call("compat.reset", &json!({}), None).unwrap();
    assert!(c.current.is_none() && c.pending_items.is_empty());
}

#[test]
fn a_cancelled_save_keeps_the_edits_the_stage_took() {
    let t = Tmp::new();
    let project = t.join("k.viaform");
    zip_with(&project, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = record::history_dir(&project);
    let fw = t.join("fw");
    std::fs::create_dir_all(fw.join("src")).unwrap();
    std::fs::write(fw.join("src/lib.rs"), LINK_RS).unwrap();
    let mut c = Compat::default();
    // The project already holds items (so a refresh reads them from the file).
    add(&mut c, &item("brd", ItemKind::Board, &[]));
    stage(&mut c, &project, &history);
    c.call("compat.saved", &json!({"project": project, "staged": true}), None).unwrap();
    c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    add(&mut c, &item("fw", ItemKind::Firmware, &[]));
    c.call("compat.firmware.import", &json!({"item": "fw", "folder": fw}), None).unwrap();
    // The save stages, then the user answers Cancel (or the move fails): no compat.saved.
    let staging = t.join(".k.viaform.1.saving");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    c.call("compat.stage", &json!({"staging": staging, "history": history, "source": project}), None).unwrap();
    std::fs::remove_file(&staging).unwrap();
    // A later refresh reads the unchanged project file and still has the import.
    let listed = c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    assert!(listed.as_array().unwrap().iter().any(|i| i["id"] == "fw"), "{listed}");
    assert!(c.current.as_ref().unwrap().files.contains_key("firmware/fw/src/lib.rs"));
    // The next save writes it, and compat.saved clears the pending edits.
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    c.call("compat.stage", &json!({"staging": staging, "history": history, "source": project}), None).unwrap();
    crate::project::finish_save(&staging, Some(&project), &project, &viaform_compat::entries::OWNED).unwrap();
    c.call("compat.saved", &json!({"project": project, "staged": true}), None).unwrap();
    assert!(c.pending_items.is_empty() && c.pending_files.is_empty());
    assert!(names(&project).contains(&"firmware/fw/src/lib.rs".to_string()));
    let listed = c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    assert!(listed.as_array().unwrap().iter().any(|i| i["id"] == "fw"), "{listed}");
}

#[test]
fn a_save_whose_stage_did_not_run_keeps_the_edits_for_the_next_one() {
    let t = Tmp::new();
    let a = t.join("a.viaform");
    zip_with(&a, &[("viaform.json", MANIFEST)]);
    let b = t.join("b.viaform");
    let mut c = Compat::default();
    c.call("compat.items", &json!({"history": record::history_dir(&a), "project": a}), None).unwrap();
    add(&mut c, &item("x", ItemKind::Part, &["component:c1"]));
    // Save As to B without a stage: the edits move with the window.
    std::fs::copy(&a, &b).unwrap();
    c.call("compat.saved", &json!({"project": b, "staged": false}), None).unwrap();
    let listed = c.call("compat.items", &json!({"history": record::history_dir(&b), "project": b}), None).unwrap();
    assert!(listed.as_array().unwrap().iter().any(|i| i["id"] == "x"), "{listed}");
}

#[test]
fn a_removed_item_stays_out_of_the_list() {
    let t = Tmp::new();
    let project = t.join("r.viaform");
    zip_with(&project, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = record::history_dir(&project);
    let mut c = Compat::default();
    add(&mut c, &item("brd", ItemKind::Board, &[]));
    add(&mut c, &item("fw", ItemKind::Firmware, &[]));
    c.pending_files.insert("firmware/fw/src/r5/link.rs".into(), LINK_RS.to_vec());
    stage(&mut c, &project, &history);
    record::record(&project, &history, "first", "").unwrap();
    let ids = |v: &Value| -> Vec<String> { v.as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_string()).collect() };
    c.call("compat.item.remove", &json!({"id": "fw"}), None).unwrap();
    let before = c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    assert_eq!(ids(&before), ["brd"], "gone before the save");
    stage(&mut c, &project, &history);
    c.call("compat.saved", &json!({"project": project, "staged": true}), None).unwrap();
    record::record(&project, &history, "second", "").unwrap();
    let after = c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    assert_eq!(ids(&after), ["brd"], "gone after the save");
    let without = c.call("compat.items", &json!({"history": history}), None).unwrap();
    assert_eq!(ids(&without), ["brd"]);
}

fn rig_with_part(t: &Tmp) -> (PathBuf, PathBuf, Compat) {
    let staging = t.join("e.viaform");
    let history = t.join("e.viaform-data/history");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("assembly.json", &assembly_bytes(vec![proxy_component("c1", &[], &[])]))]);
    let mut c = Compat::default();
    add(&mut c, &item("rig", ItemKind::Assembly, &[]));
    add(&mut c, &item("c1", ItemKind::Part, &["component:c1"]));
    stage(&mut c, &staging, &history);
    c.call("compat.saved", &json!({"project": staging, "staged": true}), None).unwrap();
    record::record(&staging, &history, "first", "").unwrap();
    (staging, history, c)
}

/// The part grows past the envelope the assembly accepted on the first stage.
fn grow_c1(staging: &Path) {
    let mut big = proxy_component("c1", &[], &[]);
    big.proxy = Some(Proxy { min_mm: [0.0; 3], max_mm: [20.0, 10.0, 5.0], mass_kg: None });
    let mut files = zipio::read_entries(staging).unwrap();
    files.insert("assembly.json".into(), assembly_bytes(vec![big]));
    zipio::write_entries(staging, &files, &[]).unwrap();
}

#[test]
fn accept_on_an_assembly_requirement_turns_the_edge_compatible_after_the_next_stage() {
    let t = Tmp::new();
    let (staging, history, mut c) = rig_with_part(&t);
    grow_c1(&staging);

    let r = c.call("compat.impact", &json!({"project": staging, "history": history}), None).unwrap();
    let breaks = r["breaks"].as_array().unwrap();
    assert_eq!(breaks.len(), 1, "{r}");
    assert_eq!((breaks[0]["requirer"].as_str(), breaks[0]["interface"].as_str()), (Some("rig"), Some("envelope.c1")));
    let g = c.call("compat.graph", &json!({"history": history, "root": "rig", "depth": 1}), None).unwrap();
    let edge = g["edges"].as_array().unwrap().iter().find(|e| e["interface"] == "envelope.c1").cloned().expect("the edge is there");
    assert_eq!((edge["state"].as_str(), edge["cause"].as_str(), edge["acceptable"].as_bool()), (Some("broken"), Some("contract"), Some(true)), "{edge}");

    c.call("compat.accept", &json!({"item": "rig", "use": "envelope.c1"}), None).unwrap();
    let staged = stage(&mut c, &staging, &history);
    assert_eq!(staged["breaks"], json!([]), "{staged}");
    let g = c.call("compat.graph", &json!({"history": history, "root": "rig", "depth": 1}), None).unwrap();
    let edge = g["edges"].as_array().unwrap().iter().find(|e| e["interface"] == "envelope.c1").expect("the edge is there");
    assert_eq!(edge["state"], "compatible", "{g}");
    let e = read_entries_of(&staging);
    assert_eq!(e.items["rig"].accepted["envelope.c1"], e.states["c1"].interfaces.iter().find(|i| i.name == "envelope").unwrap().contract);
}

#[test]
fn accept_refuses_an_edge_broken_by_a_failed_check() {
    let t = Tmp::new();
    let (staging, history, mut c) = rig_with_part(&t);
    c.call("compat.impact", &json!({"project": staging, "history": history}), None).unwrap();
    c.call("compat.evidence.add", &json!({"evidence": [{"check": "asm.interference", "items": ["rig", "c1"], "result": "fail"}]}), None).unwrap();
    let g = c.call("compat.graph", &json!({"history": history, "root": "rig", "depth": 1}), None).unwrap();
    let edge = g["edges"].as_array().unwrap().iter().find(|e| e["interface"] == "envelope.c1").cloned().unwrap();
    assert_eq!((edge["state"].as_str(), edge["cause"].as_str(), edge["acceptable"].as_bool()), (Some("broken"), Some("evidence"), Some(false)), "{edge}");
    let err = c.call("compat.accept", &json!({"item": "rig", "use": "envelope.c1"}), None).unwrap_err();
    assert!(err.contains("run the check again"), "{err}");
    stage(&mut c, &staging, &history);
    let g = c.call("compat.graph", &json!({"history": history, "root": "rig", "depth": 1}), None).unwrap();
    let edge = g["edges"].as_array().unwrap().iter().find(|e| e["interface"] == "envelope.c1").unwrap();
    assert_eq!(edge["state"], "broken", "{g}");
}

#[test]
fn evidence_names_the_version_the_check_ran_on() {
    let t = Tmp::new();
    let (staging, history, mut c) = rig_with_part(&t);
    c.call("compat.items", &json!({"history": history, "project": staging}), None).unwrap();
    let saved = viaform_compat::model::version_ref("c1", &read_entries_of(&staging).states["c1"].source_hash);
    // The part changes after the last extraction, then a check runs on the changed part.
    grow_c1(&staging);
    c.call("compat.evidence.add", &json!({"project": staging, "evidence": [{"check": "fea.stress", "items": ["c1"], "result": "pass"}]}), None).unwrap();
    let live = viaform_compat::model::version_ref("c1", &c.current.as_ref().unwrap().states["c1"].source_hash);
    assert_ne!(live, saved);
    assert_eq!(c.pending_evidence.last().unwrap().inputs, [live.clone()], "the fresh extraction, not the last one");
    // A check of the saved file names the versions the file records.
    c.call("compat.evidence.add", &json!({"project": staging, "versions": "file", "evidence": [{"check": "make.check", "items": ["c1"], "result": "pass"}]}), None).unwrap();
    assert_eq!(c.pending_evidence.last().unwrap().inputs, [saved]);
    let err = c.call("compat.evidence.add", &json!({"project": staging, "versions": "x", "evidence": []}), None).unwrap_err();
    assert!(err.contains("versions"), "{err}");
}

#[test]
fn a_firmware_item_uses_a_board_pinout_set_from_the_app() {
    let t = Tmp::new();
    let project = t.join("u.viaform");
    zip_with(&project, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let history = record::history_dir(&project);
    let mut c = Compat::default();
    add(&mut c, &item("brd", ItemKind::Board, &[]));
    add(&mut c, &item("fw", ItemKind::Firmware, &[]));
    c.pending_files.insert("firmware/fw/src/r5/link.rs".into(), LINK_RS.to_vec());
    c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    let u = c.call("compat.uses", &json!({"item": "fw"}), None).unwrap();
    assert_eq!(u["uses"], json!([]));
    let choice = u["choices"].as_array().unwrap().first().cloned().expect("the sample board has an IC pinout");
    assert_eq!(choice["item"], "brd");
    assert!(choice["interface"].as_str().unwrap().starts_with("pinout."));
    c.call("compat.uses.set", &json!({"item": "fw", "uses": [choice.clone()]}), None).unwrap();
    let err = c.call("compat.uses.set", &json!({"item": "fw", "uses": [{"item": "nope", "interface": "pinout.U1"}]}), None).unwrap_err();
    assert!(err.contains("nope"), "{err}");
    // The board must provide the named interface, and only a board can be used.
    let err = c.call("compat.uses.set", &json!({"item": "fw", "uses": [{"item": "brd", "interface": "pinout.NOPE"}]}), None).unwrap_err();
    assert!(err.contains("offers no") && err.contains("pinout.NOPE"), "{err}");
    let err = c.call("compat.uses.set", &json!({"item": "fw", "uses": [{"item": "fw", "interface": "pinout.U1"}]}), None).unwrap_err();
    assert!(err.contains("not a board"), "{err}");
    let err = c.call("compat.uses.set", &json!({"item": "brd", "uses": [choice.clone()]}), None).unwrap_err();
    assert!(err.contains("not a firmware"), "{err}");
    // A refused set changes nothing.
    assert_eq!(c.call("compat.uses", &json!({"item": "fw"}), None).unwrap()["uses"], json!([choice.clone()]));
    stage(&mut c, &project, &history);
    let e = read_entries_of(&project);
    let pinout = choice["interface"].as_str().unwrap();
    assert_eq!(e.items["fw"].uses.len(), 1);
    let req = e.states["fw"].interfaces.iter().find(|i| i.role == Role::Requires && i.name == pinout).expect("the firmware requires the pinout");
    assert_eq!(req.from.as_deref(), Some("brd"));
    let u = c.call("compat.uses", &json!({"item": "fw"}), None).unwrap();
    assert_eq!(u["uses"], json!([choice]));
}

/// A project file with an assembly of one component and no item yet.
fn bare_rig(t: &Tmp, name: &str, component: &str) -> (PathBuf, PathBuf) {
    let project = t.join(&format!("{name}.viaform"));
    zip_with(&project, &[("viaform.json", MANIFEST), ("assembly.json", &assembly_bytes(vec![proxy_component(component, &[], &[])]))]);
    (project.clone(), record::history_dir(&project))
}

fn staging_of(t: &Tmp, project: &Path) -> PathBuf {
    let staging = t.join(".rig.viaform.1.saving");
    std::fs::copy(project, &staging).unwrap();
    // The staging file of a save holds no compat entries: the stage seeds from `source`.
    let mut files = zipio::read_entries(&staging).unwrap();
    files.retain(|k, _| !viaform_compat::entries::OWNED.iter().any(|o| k.starts_with(o)));
    zipio::write_entries(&staging, &files, &viaform_compat::entries::OWNED).unwrap();
    staging
}

#[test]
fn a_cancelled_save_keeps_the_contracts_its_stage_accepted() {
    let t = Tmp::new();
    // The provider sorts after the requirer, so its contract is not in the map when the
    // requirer is extracted.
    let (project, history) = bare_rig(&t, "rig", "zpart");
    let mut c = Compat::default();
    c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    add(&mut c, &item("asm", ItemKind::Assembly, &[]));
    add(&mut c, &item("zpart", ItemKind::Part, &["component:zpart"]));
    let staging = staging_of(&t, &project);
    c.call("compat.stage", &json!({"staging": staging, "history": history, "source": project}), None).unwrap();
    // Cancel: no compat.saved, the project file is unchanged.
    std::fs::remove_file(&staging).unwrap();
    c.call("compat.items", &json!({"history": history, "project": project}), None).unwrap();
    let cur = c.current.clone().unwrap();
    let req = cur.states["asm"].interfaces.iter().find(|i| i.role == Role::Requires && i.name == "envelope.zpart").expect("the assembly requires the envelope");
    assert_eq!(req.origin, viaform_compat::model::Origin::Accepted, "{req:?}");
    let g = c.call("compat.graph", &json!({"history": history, "root": "asm", "depth": 1}), None).unwrap();
    let edge = g["edges"].as_array().unwrap().iter().find(|e| e["interface"] == "envelope.zpart").cloned().expect("the edge is there");
    assert_eq!(edge["state"], "compatible", "{edge}");
    // The next stage writes the accepted contract.
    let staging = staging_of(&t, &project);
    c.call("compat.stage", &json!({"staging": staging, "history": history, "source": project}), None).unwrap();
    let e = read_entries_of(&staging);
    let sha = &e.items["asm"].accepted["envelope.zpart"];
    assert!(e.contracts.contains_key(sha), "the accepted contract is in compat/interfaces/");
}

#[test]
fn evidence_of_many_pairs_is_one_call_and_skips_a_pair_with_no_item() {
    let t = Tmp::new();
    let (staging, _history, mut c) = rig_with_part(&t);
    let r = c
        .call(
            "compat.evidence.add",
            &json!({"project": staging, "evidence": [
                {"check": "asm.interference", "components": ["c1"], "result": "pass"},
                {"check": "asm.interference", "components": ["c1", "ghost"], "result": "pass"},
                {"check": "asm.fit", "components": ["c1"], "items": ["rig"], "result": "fail"}
            ]}),
            None,
        )
        .unwrap();
    assert_eq!(r["added"], 2, "{r}");
    assert_eq!(r["skipped"], json!([1]), "{r}");
    assert_eq!(c.pending_evidence.len(), 2);
}

#[test]
fn a_stage_from_another_project_brings_none_of_the_bound_one() {
    let t = Tmp::new();
    let a = saved_project(&t, "a");
    let b = t.join("b.viaform");
    zip_with(&b, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    let hb = record::history_dir(&b);
    let mut c = Compat::default();
    c.call("compat.items", &json!({"history": record::history_dir(&a), "project": a}), None).unwrap();
    add(&mut c, &item("a-extra", ItemKind::Firmware, &[]));
    // The window moved to B without a reset (a path the app missed): the stage from B refuses A's edits.
    let staging = t.join(".b.viaform.1.saving");
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    c.call("compat.stage", &json!({"staging": staging, "history": hb, "source": b}), None).unwrap();
    assert_eq!(owned_names(&staging), Vec::<String>::new(), "no item of A");
    // A stage with no source (a plain design saved as a new project) brings none of A either.
    let mut c = Compat::default();
    c.call("compat.items", &json!({"history": record::history_dir(&a), "project": a}), None).unwrap();
    add(&mut c, &item("a-extra", ItemKind::Firmware, &[]));
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    c.call("compat.stage", &json!({"staging": staging, "history": hb}), None).unwrap();
    assert_eq!(owned_names(&staging), Vec::<String>::new(), "no item of A");
    // A new design's own edits (no project yet) still reach its first save.
    let mut c = Compat::default();
    add(&mut c, &item("new-fw", ItemKind::Firmware, &[]));
    zip_with(&staging, &[("viaform.json", MANIFEST), ("board.vfpcb", &board_bytes())]);
    c.call("compat.stage", &json!({"staging": staging, "history": hb}), None).unwrap();
    assert!(owned_names(&staging).contains(&"items/new-fw.json".to_string()));
}

#[test]
fn evidence_added_while_the_save_asks_survives_the_save() {
    let t = Tmp::new();
    let (staging, history, mut c) = rig_with_part(&t);
    c.call("compat.items", &json!({"history": history, "project": staging}), None).unwrap();
    c.call("compat.evidence.add", &json!({"evidence": [{"check": "before", "items": ["c1"], "result": "pass"}]}), None).unwrap();
    stage(&mut c, &staging, &history);
    // A stress study finishes while the impact sheet is open.
    c.call("compat.evidence.add", &json!({"evidence": [{"check": "during", "items": ["c1"], "result": "pass"}]}), None).unwrap();
    c.call("compat.saved", &json!({"project": staging, "staged": true}), None).unwrap();
    let left: Vec<&str> = c.pending_evidence.iter().map(|e| e.check.as_str()).collect();
    assert_eq!(left, ["during"], "only what the stage wrote goes");
}

#[test]
fn where_used_and_latest_good_are_the_same_with_and_without_the_view_cache() {
    let t = Tmp::new();
    let (staging, history, mut c) = rig_with_part(&t);
    // A second commit: the part grows, the assembly accepts it.
    grow_c1(&staging);
    c.call("compat.impact", &json!({"project": staging, "history": history}), None).unwrap();
    c.call("compat.accept", &json!({"item": "rig", "use": "envelope.c1"}), None).unwrap();
    stage(&mut c, &staging, &history);
    c.call("compat.saved", &json!({"project": staging, "staged": true}), None).unwrap();
    record::record(&staging, &history, "second", "").unwrap();

    let cache = history.parent().unwrap().join("compat-cache");
    let timeline = c.call("compat.timeline", &json!({"history": history, "item": "c1"}), None).unwrap();
    let vrefs: Vec<String> = timeline["versions"].as_array().unwrap().iter().map(|v| v["vref"].as_str().unwrap().to_string()).collect();
    assert_eq!(vrefs.len(), 2, "{timeline}");
    let ask = |c: &mut Compat| -> Vec<Value> {
        let mut out: Vec<Value> = vrefs.iter().map(|v| c.call("compat.where_used", &json!({"history": history, "item": "c1", "vref": v}), None).unwrap()).collect();
        out.push(c.call("compat.latest_good", &json!({"history": history, "root": "rig"}), None).unwrap());
        out
    };
    let _ = std::fs::remove_dir_all(&cache);
    let cold = ask(&mut c);
    let views = cache.join("views");
    let written = std::fs::read_dir(&views).map(|d| d.count()).unwrap_or(0);
    assert_eq!(written, 2, "one view file per commit is written");
    let warm = ask(&mut c);
    assert_eq!(cold, warm);
    // A cache that cannot be read falls back to the history: same answers.
    for f in std::fs::read_dir(&views).unwrap() {
        std::fs::write(f.unwrap().path(), b"not json").unwrap();
    }
    assert_eq!(cold, ask(&mut c));
    let _ = std::fs::remove_dir_all(&cache);
    assert_eq!(cold, ask(&mut c));
    // The answers say something: the first part version is used by the rig.
    assert!(!cold[0]["used_by"].as_array().unwrap().is_empty(), "{}", cold[0]);
}

fn commits_of(project: &Path) -> Vec<String> {
    let store = Store::open(record::history_dir(project)).unwrap();
    store.log("HEAD", None).unwrap().iter().map(|e| e.commit.message.clone()).collect()
}

/// Two projects with different histories: `a` has one commit, `b` has two.
fn two_histories(t: &Tmp) -> (PathBuf, PathBuf) {
    let (a, b) = (t.join("a.viaform"), t.join("b.viaform"));
    zip_with(&a, &[("viaform.json", MANIFEST), ("note.txt", b"a")]);
    record::record(&a, &record::history_dir(&a), "a1", "").unwrap();
    zip_with(&b, &[("viaform.json", MANIFEST), ("note.txt", b"b1")]);
    record::record(&b, &record::history_dir(&b), "b1", "").unwrap();
    zip_with(&b, &[("viaform.json", MANIFEST), ("note.txt", b"b2")]);
    record::record(&b, &record::history_dir(&b), "b2", "").unwrap();
    (a, b)
}

#[test]
fn save_as_onto_a_project_with_a_history_keeps_it_and_adds_the_save_on_top() {
    let t = Tmp::new();
    let (a, b) = two_histories(&t);
    let mut c = Compat::default();
    let r = c.call("compat.history.adopt", &json!({"from": a, "to": b, "replace": false}), None).unwrap();
    assert_eq!(r["copied"], false, "{r}");
    assert!(r["backup"].is_null());
    assert_eq!(commits_of(&b), ["b2", "b1"]);
    // The save lands on top of B's own timeline, in one commit with no branch.
    zip_with(&b, &[("viaform.json", MANIFEST), ("note.txt", b"saved from a")]);
    record::record(&b, &record::history_dir(&b), "Saved b", "").unwrap();
    assert_eq!(commits_of(&b), ["Saved b", "b2", "b1"]);
    let store = Store::open(record::history_dir(&b)).unwrap();
    assert_eq!(store.branches().unwrap().len(), 1);
    assert_eq!(commits_of(&a), ["a1"], "the source is untouched");
}

#[test]
fn save_as_replacing_the_history_moves_the_old_one_aside_until_the_save_is_in_place() {
    let t = Tmp::new();
    let (a, b) = two_histories(&t);
    let mut c = Compat::default();
    let r = c.call("compat.history.adopt", &json!({"from": a, "to": b, "replace": true}), None).unwrap();
    assert_eq!(r["copied"], true, "{r}");
    let backup = PathBuf::from(r["backup"].as_str().expect("the old history is kept aside"));
    assert_eq!(commits_of(&b), ["a1"]);
    assert!(backup.exists());

    // The save failed: B's own history comes back and nothing of A's stays.
    c.call("compat.history.settle", &json!({"to": b, "copied": true, "backup": backup, "ok": false}), None).unwrap();
    assert_eq!(commits_of(&b), ["b2", "b1"]);
    assert!(!backup.exists());

    // The save went through: the backup goes, A's history stays.
    let r = c.call("compat.history.adopt", &json!({"from": a, "to": b, "replace": true}), None).unwrap();
    let backup = PathBuf::from(r["backup"].as_str().unwrap());
    c.call("compat.history.settle", &json!({"to": b, "copied": true, "backup": backup, "ok": true}), None).unwrap();
    assert_eq!(commits_of(&b), ["a1"]);
    assert!(!backup.exists());
    assert_eq!(commits_of(&a), ["a1"]);
}

#[test]
fn save_as_onto_a_project_without_a_history_copies_the_sources() {
    let t = Tmp::new();
    let (a, _) = two_histories(&t);
    let fresh = t.join("fresh.viaform");
    zip_with(&fresh, &[("viaform.json", MANIFEST)]);
    let mut c = Compat::default();
    let r = c.call("compat.history.adopt", &json!({"from": a, "to": fresh, "replace": false}), None).unwrap();
    assert_eq!((r["copied"].clone(), r["backup"].is_null()), (json!(true), true), "{r}");
    assert_eq!(commits_of(&fresh), ["a1"]);
    c.call("compat.history.settle", &json!({"to": fresh, "copied": true, "ok": false}), None).unwrap();
    assert!(!record::history_dir(&fresh).exists(), "a failed save removes the copy");
}

#[test]
fn two_extractions_of_the_same_design_revision_measure_it_once() {
    let t = Tmp::new();
    let (staging, history, mut c) = rig_with_part(&t);
    let mut design = Session::default();
    let mut items = |c: &mut Compat, design: &mut Session| c.call("compat.items", &json!({"history": history, "project": staging}), Some(design)).unwrap();
    let first = items(&mut c, &mut design);
    assert_eq!(c.facts.runs, 1);
    // The evidence hooks and every refresh extract again: the design did not change.
    let second = items(&mut c, &mut design);
    c.call("compat.evidence.add", &json!({"project": staging, "evidence": []}), Some(&mut design)).unwrap();
    assert_eq!(c.facts.runs, 1, "the design is measured once while it stays the same");
    assert_eq!(first, second, "the cache changes no answer");
    // A change to the design, or to the assembly file, measures again.
    design.revision += 1;
    items(&mut c, &mut design);
    assert_eq!(c.facts.runs, 2);
    grow_c1(&staging);
    items(&mut c, &mut design);
    assert_eq!(c.facts.runs, 3);
    // Another design in the same window is another key.
    let mut other = Session::default();
    items(&mut c, &mut other);
    assert_eq!(c.facts.runs, 4);
}

#[test]
fn items_carry_the_broken_requirements_a_depth_one_graph_gives() {
    let t = Tmp::new();
    let (staging, history, mut c) = rig_with_part(&t);
    grow_c1(&staging);
    let list = c.call("compat.items", &json!({"history": history, "project": staging}), None).unwrap();
    for item in list.as_array().unwrap() {
        let id = item["id"].as_str().unwrap();
        let g = c.call("compat.graph", &json!({"history": history, "root": id, "depth": 1}), None).unwrap();
        let from_graph: Vec<Value> = g["edges"].as_array().unwrap().iter().filter(|e| e["requirer_item"] == id && e["state"] == "broken" && e["acceptable"] == true).map(|e| e["interface"].clone()).collect();
        assert_eq!(item["broken_requirements"], json!(from_graph), "{id}");
    }
    let rig = list.as_array().unwrap().iter().find(|i| i["id"] == "rig").unwrap();
    assert_eq!(rig["broken_requirements"], json!(["envelope.c1"]), "{rig}");
    let only = c.call("compat.broken", &json!({"history": history}), None).unwrap();
    assert_eq!(only, json!({"rig": ["envelope.c1"]}));
}
