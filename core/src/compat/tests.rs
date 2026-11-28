use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use viaform_compat::model::{Item, ItemKind, Role, Use};
use viaform_compat::Entries;
use viaform_history::Store;

use super::{extract, record, zipio, Compat};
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
    files.insert("firmware/fw/src/r5/link.rs".into(), LINK_RS.to_vec());
    let mut prior = Entries::default();
    for i in [item("brd", ItemKind::Board, &[]), item("fw", ItemKind::Firmware, &[])] {
        prior.items.insert(i.id.clone(), i);
    }
    let out = extract::extract_all(&files, &prior, None);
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
