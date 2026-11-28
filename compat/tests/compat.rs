//! Versions from the project history: scratch stores, commits built with `Entries`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use viaform_compat::graph::{load_entries, tag_version, timeline};
use viaform_compat::model::{ItemState, Item, ItemKind};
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
