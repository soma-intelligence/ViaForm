//! Versions from the project history: scratch stores, commits built with `Entries`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use viaform_compat::graph::{load_entries, tag_version, timeline};
use viaform_compat::edges::{edges_of, Edge, EdgeState, View};
use viaform_compat::model::{version_ref, Contract, Evidence, Interface, Item, ItemKind, ItemState, Origin, Outcome, Role};
use viaform_compat::query;
use viaform_compat::Entries;
use viaform_history::{NewCommit, ObjectId, Signature, Snapshot, Store};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("viaform-compat-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hash(c: char) -> String {
    c.to_string().repeat(64)
}

fn item(id: &str) -> Item {
    Item {
        id: id.into(),
        kind: ItemKind::Part,
        name: id.into(),
        sources: vec![],
        uses: vec![],
        origin: None,
        accepted: BTreeMap::new(),
        manual: vec![],
    }
}

/// One commit holding the given (item, source hash) pairs plus a design blob.
fn commit(store: &Store, states: &[(&str, char)], msg: &str, time: i64) -> ObjectId {
    let mut e = Entries::default();
    for (id, h) in states {
        e.items.insert(id.to_string(), item(id));
        e.states.insert(
            id.to_string(),
            ItemState { item: id.to_string(), source_hash: hash(*h), interfaces: vec![], error: None, extractor: "t/1".into() },
        );
    }
    let mut files = Snapshot::new();
    e.write_files(&mut files);
    files.insert("design.solidcraft".into(), format!("design {msg}").into_bytes());
    let new = NewCommit {
        author: Signature { name: "T".into(), email: "t@example.com".into(), time },
        message: msg.into(),
        engine_revision: "test".into(),
    };
    store.commit(&files, &new).unwrap()
}

fn three(store: &Store) -> (ObjectId, ObjectId, ObjectId) {
    let c1 = commit(store, &[("board", 'a'), ("fw", 'b')], "c1", 10);
    let c2 = commit(store, &[("board", 'a'), ("fw", 'c')], "c2", 20);
    let c3 = commit(store, &[("board", 'd'), ("fw", 'c')], "c3", 30);
    (c1, c2, c3)
}

#[test]
fn a_version_exists_only_when_the_source_hash_changes() {
    let dir = Scratch::new("versions");
    let store = Store::init(dir.path()).unwrap();
    let (c1, c2, c3) = three(&store);
    let tl = timeline(&store, "HEAD", None).unwrap();
    assert_eq!(tl.commits.len(), 3);
    assert_eq!(tl.commits[0].id, c1.to_hex());
    let board = &tl.versions["board"];
    assert_eq!(board.len(), 2);
    assert_eq!((board[0].number, board[0].label.as_str()), (1, "V1"));
    assert_eq!((board[1].number, board[1].label.as_str()), (2, "V2"));
    assert_eq!(board[0].first_commit, c1.to_hex());
    assert_eq!(board[1].first_commit, c3.to_hex());
    assert_eq!(board[0].commits, vec![c1.to_hex(), c2.to_hex()]);
    assert_eq!(board[0].vref, format!("board@{}", "a".repeat(12)));
    assert_eq!(board[0].date, 10);
    let fw = &tl.versions["fw"];
    assert_eq!(fw.len(), 2);
    assert_eq!(fw[1].first_commit, c2.to_hex());
    assert_eq!(tl.commits[2].items["board"], board[1].vref);
}

#[test]
fn a_tag_names_the_version() {
    let dir = Scratch::new("tag");
    let store = Store::init(dir.path()).unwrap();
    let (c1, _, _) = three(&store);
    let first = timeline(&store, "HEAD", None).unwrap().versions["board"][0].vref.clone();
    let name = tag_version(&store, "board", "rev-c", Some(&first)).unwrap();
    assert_eq!(name, "board/rev-c");
    assert_eq!(store.tags().unwrap()["board/rev-c"], c1);
    let tl = timeline(&store, "HEAD", None).unwrap();
    assert_eq!(tl.versions["board"][0].label, "rev-c");
    assert_eq!(tl.versions["board"][0].tags, vec!["rev-c".to_string()]);
    assert_eq!(tl.versions["board"][1].label, "V2");
    // Default: the version at HEAD.
    assert_eq!(tag_version(&store, "board", "latest", None).unwrap(), "board/latest");
    assert_eq!(timeline(&store, "HEAD", None).unwrap().versions["board"][1].label, "latest");
    let err = tag_version(&store, "board", "rev c", None).unwrap_err();
    assert!(err.contains("only letters, digits"), "{err}");
    assert!(err.contains("rev c"), "{err}");
}

#[test]
fn the_cache_gives_the_same_timeline() {
    let dir = Scratch::new("cache");
    let store = Store::init(dir.path().join("h")).unwrap();
    three(&store);
    let cache = dir.path().join("compat-cache");
    let plain = timeline(&store, "HEAD", None).unwrap();
    let first = timeline(&store, "HEAD", Some(&cache)).unwrap();
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 3);
    let second = timeline(&store, "HEAD", Some(&cache)).unwrap();
    assert_eq!(plain, first);
    assert_eq!(plain, second);
    // A damaged cache file is recomputed and rewritten.
    let victim = std::fs::read_dir(&cache).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&victim, b"{").unwrap();
    assert_eq!(timeline(&store, "HEAD", Some(&cache)).unwrap(), plain);
    serde_json::from_slice::<serde_json::Value>(&std::fs::read(&victim).unwrap()).unwrap();
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 3);
}

#[test]
fn each_branch_has_its_own_timeline() {
    let dir = Scratch::new("branch");
    let store = Store::init(dir.path()).unwrap();
    let (_, c2, _) = three(&store);
    store.create_branch("lid", Some(&c2.to_hex())).unwrap();
    store.checkout("lid").unwrap();
    commit(&store, &[("board", 'a'), ("fw", 'e')], "lid fw", 40);
    let lid = timeline(&store, "lid", None).unwrap();
    assert_eq!(lid.versions["fw"].len(), 3);
    assert_eq!(lid.versions["board"].len(), 1);
    let main = timeline(&store, "main", None).unwrap();
    assert_eq!(main.versions["fw"].len(), 2);
    assert_eq!(main.versions["board"].len(), 2);
}

#[test]
fn a_deleted_item_keeps_its_versions() {
    let dir = Scratch::new("deleted");
    let store = Store::init(dir.path()).unwrap();
    commit(&store, &[("board", 'a'), ("fw", 'b')], "c1", 10);
    commit(&store, &[("board", 'a'), ("fw", 'c')], "c2", 20);
    commit(&store, &[("board", 'a')], "c3", 30);
    let tl = timeline(&store, "HEAD", None).unwrap();
    assert_eq!(tl.versions["fw"].len(), 2);
    assert!(!tl.commits[2].items.contains_key("fw"));
}

#[test]
fn a_return_to_an_old_hash_is_the_old_version() {
    let dir = Scratch::new("return");
    let store = Store::init(dir.path()).unwrap();
    let c1 = commit(&store, &[("board", 'a')], "c1", 10);
    commit(&store, &[("board", 'b')], "c2", 20);
    let c3 = commit(&store, &[("board", 'a')], "c3", 30);
    let tl = timeline(&store, "HEAD", None).unwrap();
    let board = &tl.versions["board"];
    assert_eq!(board.len(), 2);
    assert_eq!(board[0].commits, vec![c1.to_hex(), c3.to_hex()]);
    assert_eq!(tl.commits[2].items["board"], board[0].vref);
}

#[test]
fn load_entries_skips_non_compat_paths() {
    let dir = Scratch::new("skip");
    let store = Store::init(dir.path()).unwrap();
    let c = commit(&store, &[("board", 'a')], "c1", 10);
    // The design blob is not JSON; it must never be parsed.
    let e = load_entries(&store, &c).unwrap();
    assert_eq!(e.items.len(), 1);
    assert_eq!(e.states["board"].source_hash, hash('a'));
    assert!(e.files.is_empty());
}

// ---- Task 7: edges, evidence and the queries ----

fn pinout(pins: &[(&str, &str)]) -> Contract {
    Contract::Pinout { part: "U1".into(), pins: pins.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }
}

/// Builds entries item by item. An interface is (name, role, contract, from).
struct W {
    e: Entries,
}

type Ifc<'a> = (&'a str, Role, Contract, Option<&'a str>);

impl W {
    fn new() -> W {
        W { e: Entries::default() }
    }
    fn add(&mut self, id: &str, kind: ItemKind, h: char, ifs: Vec<Ifc>) -> &mut W {
        let mut it = item(id);
        it.kind = kind;
        self.e.items.insert(id.to_string(), it);
        let interfaces = ifs
            .into_iter()
            .map(|(name, role, c, from)| Interface {
                item: id.to_string(),
                name: name.to_string(),
                role,
                contract: self.e.put_contract(c),
                from: from.map(String::from),
                want: None,
                origin: Origin::Extracted,
            })
            .collect();
        self.e.states.insert(
            id.to_string(),
            ItemState { item: id.to_string(), source_hash: hash(h), interfaces, error: None, extractor: "t/1".into() },
        );
        self
    }
    fn view(&self) -> View {
        View::from_entries(&self.e, &[])
    }
}

fn vref(id: &str, h: char) -> String {
    version_ref(id, &hash(h))
}

fn ev(check: &str, inputs: Vec<String>, result: Outcome, date: i64) -> Evidence {
    Evidence { check: check.into(), inputs, result, numbers: BTreeMap::new(), tool: "t".into(), date }
}

fn fw_board(board_pin: &str, fw_pin: &str) -> W {
    let mut w = W::new();
    w.add("board", ItemKind::Board, 'a', vec![("pinout.U1", Role::Provides, pinout(&[("1", board_pin)]), None)]);
    w.add("fw", ItemKind::Firmware, 'b', vec![("pinout.U1", Role::Requires, pinout(&[("1", fw_pin)]), Some("board"))]);
    w
}

fn only(v: &View) -> Edge {
    let mut e = edges_of(v);
    assert_eq!(e.len(), 1, "{e:?}");
    e.remove(0)
}

#[test]
fn states_follow_contracts_and_evidence() {
    let w = fw_board("GND", "GND");
    let inputs = vec![vref("fw", 'b'), vref("board", 'a')];
    let e = only(&w.view());
    assert_eq!(e.state, EdgeState::Compatible);
    assert_eq!((e.requirer.clone(), e.provider.clone()), (vref("fw", 'b'), Some(vref("board", 'a'))));
    assert_eq!(e.evidence, None);

    // Pass evidence, inputs in the opposite order to the vrefs of the edge.
    let pass = ev("fit", inputs.clone(), Outcome::Pass, 100);
    let v = View::from_entries(&w.e, &[pass.clone()]);
    let e = only(&v);
    assert_eq!(e.state, EdgeState::Verified);
    assert_eq!(e.evidence, Some(pass.sha()));

    // A newer failing record: broken.
    let fail = ev("fit", inputs.clone(), Outcome::Fail, 200);
    let v = View::from_entries(&w.e, &[pass.clone(), fail.clone()]);
    let e = only(&v);
    assert_eq!(e.state, EdgeState::Broken);
    assert_eq!(e.evidence, Some(fail.sha()));
    // An older failing one followed by a pass: verified.
    let old_fail = ev("fit", inputs.clone(), Outcome::Fail, 50);
    assert_eq!(only(&View::from_entries(&w.e, &[old_fail, pass.clone()])).state, EdgeState::Verified);

    // The board pin changed: broken with the pin reason.
    let w = fw_board("VCC", "GND");
    let e = only(&View::from_entries(&w.e, &[pass]));
    assert_eq!(e.state, EdgeState::Broken);
    let reason = e.reason.unwrap();
    assert!(reason.contains("pin 1") && reason.contains("board has VCC") && reason.contains("firmware expects GND"), "{reason}");

    // A requirement whose contract cannot be resolved: unknown.
    let mut w = fw_board("GND", "GND");
    let sha = w.e.states["fw"].interfaces[0].contract.clone();
    w.e.contracts.remove(&sha);
    let e = only(&w.view());
    assert_eq!(e.state, EdgeState::Unknown);
    assert!(e.reason.unwrap().contains("not found"));
}

#[test]
fn evidence_for_other_versions_does_not_verify() {
    let old = fw_board("GND", "GND");
    let evidence = ev("fit", vec![vref("board", 'a'), vref("fw", 'b')], Outcome::Pass, 100);
    // Board is now version 'c'.
    let mut w = fw_board("GND", "GND");
    w.e.states.get_mut("board").unwrap().source_hash = hash('c');
    assert_eq!(only(&View::from_entries(&old.e, &[evidence.clone()])).state, EdgeState::Verified);
    let e = only(&View::from_entries(&w.e, &[evidence]));
    assert_eq!(e.state, EdgeState::Compatible);
    assert_eq!(e.evidence, None);
}

#[test]
fn impact_lists_only_new_breaks_with_reasons() {
    let board = |pin: &str| -> W {
        let mut w = W::new();
        w.add(
            "board",
            ItemKind::Board,
            'a',
            vec![
                ("pinout.U1", Role::Provides, pinout(&[("1", pin)]), None),
                ("pinout.U2", Role::Provides, pinout(&[("1", "TX")]), None),
            ],
        );
        w.add("fw", ItemKind::Firmware, 'b', vec![("pinout.U1", Role::Requires, pinout(&[("1", "GND")]), Some("board"))]);
        // Already broken at HEAD: the cable wants RX on U2 pin 1.
        w.add("cable", ItemKind::Cable, 'c', vec![("pinout.U2", Role::Requires, pinout(&[("1", "RX")]), Some("board"))]);
        w
    };
    let head = board("GND").view();
    let working = board("VCC").view();
    let b = query::impact(&head, &working, None);
    assert_eq!(b.len(), 1, "{b:?}");
    assert_eq!((b[0].requirer.as_str(), b[0].provider.as_str(), b[0].interface.as_str()), ("fw", "board", "pinout.U1"));
    assert!(b[0].reason.contains("board has VCC"), "{}", b[0].reason);
    assert!(query::impact(&head, &head, None).is_empty());
    assert_eq!(query::impact(&head, &working, Some("fw")).len(), 1);
    assert_eq!(query::impact(&head, &working, Some("board")).len(), 1);
    assert!(query::impact(&head, &working, Some("cable")).is_empty());
}

#[test]
fn renamed_interface_shows_as_removed() {
    let conn = Contract::Count { what: "pins".into(), n: 4, at_least: None };
    let mk = |name: &str| {
        let mut w = W::new();
        w.add("board", ItemKind::Board, 'a', vec![(name, Role::Provides, conn.clone(), None)]);
        w.add("cable", ItemKind::Cable, 'b', vec![("connector.J9", Role::Requires, conn.clone(), Some("board"))]);
        w
    };
    let head = mk("connector.J9").view();
    let working = mk("connector.J10").view();
    let b = query::impact(&head, &working, None);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].interface, "connector.J9");
    assert_eq!(b[0].reason, "board has no connector.J9");
}

#[test]
fn removed_item_breaks_its_requirers() {
    let c = Contract::Count { what: "m3".into(), n: 4, at_least: None };
    let mut head = W::new();
    head.add("handkit.hk-md-l", ItemKind::Board, 'a', vec![("m3", Role::Provides, c.clone(), None)]);
    head.add("fw", ItemKind::Firmware, 'b', vec![("m3", Role::Requires, c.clone(), Some("handkit.hk-md-l"))]);
    let mut working = W::new();
    working.add("fw", ItemKind::Firmware, 'b', vec![("m3", Role::Requires, c, Some("handkit.hk-md-l"))]);
    let e = only(&working.view());
    assert_eq!((e.state, e.provider.clone()), (EdgeState::Broken, None));
    assert_eq!(e.provider_item.as_deref(), Some("handkit.hk-md-l"));
    let b = query::impact(&head.view(), &working.view(), None);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].reason, "item handkit.hk-md-l was removed");
}

/// asm requires `a` from mid, mid requires `b` from leaf.
fn chain(leaf_pin: &str) -> W {
    let mut w = W::new();
    w.add("leaf", ItemKind::Board, 'a', vec![("b", Role::Provides, pinout(&[("1", leaf_pin)]), None)]);
    w.add(
        "mid",
        ItemKind::Part,
        'b',
        vec![("a", Role::Provides, pinout(&[("1", "X")]), None), ("b", Role::Requires, pinout(&[("1", "GND")]), Some("leaf"))],
    );
    w.add("asm", ItemKind::Assembly, 'c', vec![("a", Role::Requires, pinout(&[("1", "X")]), Some("mid"))]);
    w.add("other", ItemKind::Part, 'd', vec![("z", Role::Requires, pinout(&[("1", "Q")]), Some("leaf"))]);
    w
}

#[test]
fn config_is_whole_only_when_every_reached_interface_matches() {
    let ok = query::config(&chain("GND").view(), "asm");
    assert_eq!(ok["root"], "asm");
    assert_eq!(ok["whole"], true);
    // Two edges reached: asm->mid and mid->leaf. `other` is not reached.
    assert_eq!(ok["interfaces"].as_array().unwrap().len(), 2);
    let bad = query::config(&chain("VCC").view(), "asm");
    assert_eq!(bad["whole"], false);
    let states: Vec<&str> = bad["interfaces"].as_array().unwrap().iter().map(|e| e["state"].as_str().unwrap()).collect();
    assert!(states.contains(&"broken") && states.contains(&"compatible"), "{states:?}");
    // A root that does not exist is not whole.
    assert_eq!(query::config(&chain("GND").view(), "nope")["whole"], false);
}

/// One commit holding `w` plus the evidence in `evidence`.
fn commit_w(store: &Store, w: &W, evidence: &[Evidence], msg: &str, time: i64) -> ObjectId {
    let mut e = w.e.clone();
    for x in evidence {
        e.add_evidence(x.clone());
    }
    let mut files = Snapshot::new();
    e.write_files(&mut files);
    files.insert("design.solidcraft".into(), format!("design {msg}").into_bytes());
    let new = NewCommit {
        author: Signature { name: "T".into(), email: "t@example.com".into(), time },
        message: msg.into(),
        engine_revision: "test".into(),
    };
    store.commit(&files, &new).unwrap()
}

fn view_at(store: &Store) -> impl Fn(&str) -> View + '_ {
    move |id: &str| {
        let oid: ObjectId = id.parse().unwrap();
        View::from_entries(&load_entries(store, &oid).unwrap(), &[])
    }
}

#[test]
fn latest_good_picks_the_newest_fully_verified_commit() {
    let dir = Scratch::new("good");
    let store = Store::init(dir.path()).unwrap();
    let pass = |h: char| ev("fit", vec![vref("fw", 'b'), vref("board", h)], Outcome::Pass, 100);
    let all = [pass('a'), pass('c')];
    let c1 = commit_w(&store, &fw_board("GND", "GND"), &all, "c1", 10);
    let mut w2 = fw_board("GND", "GND");
    w2.e.states.get_mut("board").unwrap().source_hash = hash('c');
    let c2 = commit_w(&store, &w2, &all, "c2", 20);
    // c3: the pin changed, broken.
    let mut w3 = fw_board("VCC", "GND");
    w3.e.states.get_mut("board").unwrap().source_hash = hash('e');
    let c3 = commit_w(&store, &w3, &all, "c3", 30);
    let _ = c1;
    let tl = timeline(&store, "HEAD", None).unwrap();
    let views = view_at(&store);
    let good = query::latest_good(&tl, &views, "fw").unwrap();
    assert_eq!(good["commit"], c2.to_hex());
    assert_eq!(good["versions"]["fw"], vref("fw", 'b'));
    assert_eq!(good["versions"]["board"], vref("board", 'c'));
    assert_ne!(good["commit"], c3.to_hex());
    // Without evidence nothing is verified.
    let dir = Scratch::new("good-none");
    let store = Store::init(dir.path()).unwrap();
    commit_w(&store, &fw_board("GND", "GND"), &[], "c1", 10);
    let tl = timeline(&store, "HEAD", None).unwrap();
    assert!(query::latest_good(&tl, &view_at(&store), "fw").is_none());
}

#[test]
fn where_used_names_requirers_and_tagged_configurations() {
    let dir = Scratch::new("used");
    let store = Store::init(dir.path()).unwrap();
    let mut w = fw_board("GND", "GND");
    w.add("cable", ItemKind::Cable, 'f', vec![("pinout.U1", Role::Requires, pinout(&[("1", "GND")]), Some("board"))]);
    let c1 = commit_w(&store, &w, &[], "c1", 10);
    // A later commit changes the board; the old version has other users no more.
    let mut w2 = fw_board("GND", "GND");
    w2.e.states.get_mut("board").unwrap().source_hash = hash('c');
    commit_w(&store, &w2, &[], "c2", 20);
    tag_version(&store, "fw", "rev-a", Some(&vref("fw", 'b'))).unwrap();
    let tl = timeline(&store, "HEAD", None).unwrap();
    let views = view_at(&store);
    let r = query::where_used(&tl, &views, "board", &vref("board", 'a'));
    let used = r["used_by"].as_array().unwrap();
    let items: Vec<&str> = used.iter().map(|u| u["item"].as_str().unwrap()).collect();
    assert_eq!(items, vec!["cable", "fw"]);
    assert_eq!(used[1]["interface"], "pinout.U1");
    assert_eq!(used[1]["vrefs"], serde_json::json!([vref("fw", 'b')]));
    let cfg = r["configurations"].as_array().unwrap();
    assert_eq!(cfg.len(), 1, "{cfg:?}");
    assert_eq!((cfg[0]["root"].as_str(), cfg[0]["tag"].as_str()), (Some("fw"), Some("rev-a")));
    assert_eq!(cfg[0]["commit"], c1.to_hex());
    // The second board version is used by fw only.
    let r2 = query::where_used(&tl, &views, "board", &vref("board", 'c'));
    assert_eq!(r2["used_by"].as_array().unwrap().len(), 1);
    assert!(r2["configurations"].as_array().unwrap().is_empty());
}

#[test]
fn graph_depth_limits_the_nodes() {
    let leaf = Contract::Count { what: "x".into(), n: 1, at_least: None };
    let mut w = W::new();
    w.add("d", ItemKind::Part, 'd', vec![("i", Role::Provides, leaf.clone(), None)]);
    w.add("c", ItemKind::Part, 'c', vec![("i", Role::Provides, leaf.clone(), None), ("j", Role::Requires, leaf.clone(), Some("d"))]);
    w.add("b", ItemKind::Part, 'b', vec![("i", Role::Provides, leaf.clone(), None), ("j", Role::Requires, leaf.clone(), Some("c"))]);
    w.add("a", ItemKind::Part, 'a', vec![("j", Role::Requires, leaf.clone(), Some("b"))]);
    let v = w.view();
    let ids = |g: &serde_json::Value| -> Vec<String> {
        let mut n: Vec<String> = g["nodes"].as_array().unwrap().iter().map(|n| n["item"].as_str().unwrap().to_string()).collect();
        n.sort();
        n
    };
    assert_eq!(ids(&query::graph(&v, "b", 0)), vec!["b"]);
    let g1 = query::graph(&v, "b", 1);
    assert_eq!(ids(&g1), vec!["a", "b", "c"]);
    assert_eq!(g1["edges"].as_array().unwrap().len(), 2);
    assert_eq!(ids(&query::graph(&v, "b", 2)), vec!["a", "b", "c", "d"]);
    assert_eq!(g1["nodes"][0].as_object().unwrap().keys().cloned().collect::<Vec<_>>(), vec!["id", "item", "kind", "label"]);
}

#[test]
fn items_lists_versions_current_and_dirty() {
    let dir = Scratch::new("items");
    let store = Store::init(dir.path()).unwrap();
    commit_w(&store, &fw_board("GND", "GND"), &[], "c1", 10);
    let mut w2 = fw_board("GND", "GND");
    w2.e.states.get_mut("board").unwrap().source_hash = hash('c');
    commit_w(&store, &w2, &[], "c2", 20);
    let tl = timeline(&store, "HEAD", None).unwrap();
    let clean = query::items(&tl, Some(&w2.view()));
    let list = clean.as_array().unwrap();
    let board = list.iter().find(|i| i["id"] == "board").unwrap();
    assert_eq!(board["kind"], "board");
    assert_eq!(board["current"], vref("board", 'c'));
    assert_eq!(board["number"], 2);
    assert_eq!(board["dirty"], false);
    assert_eq!(board["versions"].as_array().unwrap().len(), 2);
    assert_eq!(board["versions"][0]["commit"].as_str().unwrap().len(), 64);
    let mut w3 = fw_board("GND", "GND");
    w3.e.states.get_mut("board").unwrap().source_hash = hash('z');
    let dirty = query::items(&tl, Some(&w3.view()));
    let fw = dirty.as_array().unwrap().iter().find(|i| i["id"] == "fw").unwrap();
    assert_eq!(fw["worst"], "compatible");
    let board = dirty.as_array().unwrap().iter().find(|i| i["id"] == "board").unwrap();
    assert_eq!(board["dirty"], true);
}

#[test]
fn a_removed_item_is_not_listed_again() {
    let dir = Scratch::new("removed");
    let store = Store::init(dir.path()).unwrap();
    commit_w(&store, &fw_board("GND", "GND"), &[], "c1", 10);
    let tl = timeline(&store, "HEAD", None).unwrap();
    let ids = |v: &serde_json::Value| -> Vec<String> { v.as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_string()).collect() };
    // The working copy no longer holds fw: before the save it is gone from the list.
    let mut w = fw_board("GND", "GND");
    w.e.items.remove("fw");
    w.e.states.remove("fw");
    assert_eq!(ids(&query::items(&tl, Some(&w.view()))), ["board"]);
    // After the save HEAD holds only the board; without a working copy the list follows HEAD.
    commit_w(&store, &w, &[], "c2", 20);
    let tl = timeline(&store, "HEAD", None).unwrap();
    assert_eq!(ids(&query::items(&tl, None)), ["board"]);
    assert_eq!(ids(&query::items(&tl, Some(&w.view()))), ["board"]);
    // Its versions stay in the timeline.
    assert!(tl.versions.contains_key("fw"));
}

#[test]
fn only_a_contract_break_of_an_accepted_part_requirement_is_acceptable() {
    let outline = |w: f64| Contract::BoardOutline { polygon: vec![[0.0, 0.0], [w, 0.0], [w, 10.0], [0.0, 10.0]], thickness_mm: 1.6, tol_mm: None };
    let build = |origin: Origin, kind: ItemKind| {
        let mut w = W::new();
        w.add("board", ItemKind::Board, 'a', vec![("outline", Role::Provides, outline(30.0), None)]);
        w.add("cap", kind, 'b', vec![("outline", Role::Requires, outline(20.0), Some("board"))]);
        w.e.states.get_mut("cap").unwrap().interfaces[0].origin = origin;
        w
    };
    let e = only(&build(Origin::Accepted, ItemKind::Part).view());
    assert_eq!((e.state, e.cause, e.acceptable), (EdgeState::Broken, Some("contract"), true), "{e:?}");
    // An extracted requirement (a part to part joint) cannot be accepted.
    let e = only(&build(Origin::Extracted, ItemKind::Part).view());
    assert_eq!((e.cause, e.acceptable), (Some("contract"), false));
    // Nor can a firmware's.
    let e = only(&build(Origin::Accepted, ItemKind::Firmware).view());
    assert!(!e.acceptable);
    // A failed check breaks a matching edge by evidence: not acceptable.
    let mut w = build(Origin::Accepted, ItemKind::Part);
    let same = w.e.put_contract(outline(30.0));
    w.e.states.get_mut("cap").unwrap().interfaces[0].contract = same;
    let fail = ev("fit", vec![vref("board", 'a'), vref("cap", 'b')], Outcome::Fail, 5);
    let e = only(&View::from_entries(&w.e, &[fail]));
    assert_eq!((e.state, e.cause, e.acceptable), (EdgeState::Broken, Some("evidence"), false), "{e:?}");
    // A removed provider: missing, not acceptable.
    let mut w = build(Origin::Accepted, ItemKind::Part);
    w.e.items.remove("board");
    w.e.states.remove("board");
    let e = only(&w.view());
    assert_eq!((e.state, e.cause, e.acceptable), (EdgeState::Broken, Some("missing"), false), "{e:?}");
    // A compatible edge has no cause.
    let e = only(&fw_board("GND", "GND").view());
    assert_eq!((e.cause, e.acceptable), (None, false));
}
