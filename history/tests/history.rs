//! End to end tests of the history: commits, branches, merges, integrity and sync.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use viaform_history::*;

/// A scratch folder removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("viaform-history-{tag}-{}-{n}", std::process::id()));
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

fn files(pairs: &[(&str, &str)]) -> Snapshot {
    pairs.iter().map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())).collect()
}

fn meta(message: &str, time: i64) -> NewCommit {
    NewCommit {
        author: Signature { name: "Test".into(), email: "test@example.com".into(), time },
        message: message.into(),
        engine_revision: "viaform 0.1.0, solidcraft-container/1".into(),
    }
}

const NONE: &BTreeMap<String, Resolution> = &BTreeMap::new();

#[test]
fn successive_commits_log_and_checkout() {
    let dir = Scratch::new("commits");
    let store = Store::init(dir.path()).unwrap();
    assert_eq!(store.head().unwrap(), Head::Branch("main".into()));
    assert_eq!(store.head_commit().unwrap(), None);

    let c1 = store.commit(&files(&[("design.solidcraft", "d1"), ("board.pcbcraft", "b1")]), &meta("first", 10)).unwrap();
    let c2 = store.commit(&files(&[("design.solidcraft", "d2"), ("board.pcbcraft", "b1")]), &meta("lid thicker", 20)).unwrap();
    let c3 = store
        .commit(&files(&[("design.solidcraft", "d2"), ("drawings/lid.json", "sheet")]), &meta("drawing, no board", 30))
        .unwrap();

    let log = store.log("HEAD", None).unwrap();
    assert_eq!(log.iter().map(|e| e.id).collect::<Vec<_>>(), vec![c3, c2, c1]);
    assert_eq!(log[2].commit.parents, Vec::<ObjectId>::new());
    assert_eq!(log[0].commit.parents, vec![c2]);
    assert_eq!(log[0].commit.engine_revision, "viaform 0.1.0, solidcraft-container/1");
    assert_eq!(store.log("main", Some(2)).unwrap().len(), 2);

    // Unchanged files share one blob.
    let t1 = store.commit_tree(&c1).unwrap();
    let t2 = store.commit_tree(&c2).unwrap();
    assert_eq!(t1["board.pcbcraft"], t2["board.pcbcraft"]);

    let diff = store.diff(&c1.to_hex(), "HEAD").unwrap();
    let kinds: Vec<_> = diff.iter().map(|c| (c.path.as_str(), c.kind)).collect();
    assert_eq!(
        kinds,
        vec![
            ("board.pcbcraft", ChangeKind::Removed),
            ("design.solidcraft", ChangeKind::Modified),
            ("drawings/lid.json", ChangeKind::Added),
        ]
    );
    assert_eq!(diff[1].old, Some(t1["design.solidcraft"]));
    assert_eq!(diff[1].new, Some(t2["design.solidcraft"]));

    // Tag a version, check out an old commit (detached), then come back to the branch.
    store.create_tag("v1.0", &c2.to_hex()).unwrap();
    assert!(matches!(store.create_tag("v1.0", "HEAD"), Err(Error::AlreadyExists(_))));
    let old = store.checkout("v1.0").unwrap();
    assert_eq!(old.commit, c2);
    assert_eq!(old.head, Head::Detached(c2));
    assert_eq!(old.files, files(&[("design.solidcraft", "d2"), ("board.pcbcraft", "b1")]));
    let back = store.checkout("main").unwrap();
    assert_eq!(back.commit, c3);
    assert_eq!(store.head().unwrap(), Head::Branch("main".into()));
    assert_eq!(store.resolve(&c1.to_hex()[..8]).unwrap(), c1);
    assert_eq!(store.tags().unwrap()["v1.0"], c2);

    // The store reopens as is.
    let reopened = Store::open(dir.path()).unwrap();
    assert_eq!(reopened.head_commit().unwrap(), Some(c3));
    assert!(reopened.verify().unwrap().is_empty());
}

#[test]
fn branch_management() {
    let dir = Scratch::new("branches");
    let store = Store::init(dir.path()).unwrap();
    assert!(matches!(store.create_branch("x", None), Err(Error::NotFound(_))));
    let c1 = store.commit(&files(&[("a", "1")]), &meta("one", 1)).unwrap();
    store.create_branch("feature/lid", None).unwrap();
    store.create_branch("try", Some("main")).unwrap();
    assert!(matches!(store.create_branch("try", None), Err(Error::AlreadyExists(_))));
    assert!(matches!(store.create_branch("feature", None), Err(Error::AlreadyExists(_))));
    for bad in ["", "../x", "a..b/.c", "with space", "HEAD", "x.lock", "a//b"] {
        assert!(matches!(store.create_branch(bad, None), Err(Error::InvalidName(_))), "{bad:?}");
    }
    let names: Vec<_> = store.branches().unwrap().into_iter().map(|b| (b.name, b.current)).collect();
    assert_eq!(names, vec![("feature/lid".into(), false), ("main".into(), true), ("try".into(), false)]);

    store.rename_branch("main", "trunk").unwrap();
    assert_eq!(store.head().unwrap(), Head::Branch("trunk".into()));
    assert!(matches!(store.delete_branch("trunk"), Err(Error::Invalid(_))));
    store.delete_branch("feature/lid").unwrap();
    assert!(!dir.path().join("refs/heads/feature").exists(), "empty group folder is tidied");
    assert!(matches!(store.delete_branch("feature/lid"), Err(Error::NotFound(_))));
    let names: Vec<_> = store.branches().unwrap().into_iter().map(|b| b.name).collect();
    assert_eq!(names, vec!["trunk", "try"]);
    assert_eq!(store.resolve("try").unwrap(), c1);
}

#[test]
fn diverging_branches_merge_without_conflict() {
    let dir = Scratch::new("merge-clean");
    let store = Store::init(dir.path()).unwrap();
    let base = store.commit(&files(&[("design", "d1"), ("board", "b1"), ("notes", "n1")]), &meta("base", 1)).unwrap();
    store.create_branch("pcb", None).unwrap();

    // main changes the design and adds a drawing.
    let ours = store.commit(&files(&[("design", "d2"), ("board", "b1"), ("notes", "n1"), ("sheet", "s")]), &meta("design", 2)).unwrap();
    // pcb changes the board and deletes the notes.
    store.checkout("pcb").unwrap();
    let theirs = store.commit(&files(&[("design", "d1"), ("board", "b2")]), &meta("board", 3)).unwrap();
    store.checkout("main").unwrap();

    assert_eq!(store.merge_base("main", "pcb").unwrap(), Some(base));
    let outcome = store.merge("pcb", &meta("merge pcb", 4), NONE).unwrap();
    let MergeOutcome::Merged(m) = outcome else { panic!("expected a merge commit, got {outcome:?}") };
    let commit = store.commit_object(&m).unwrap();
    assert_eq!(commit.parents, vec![ours, theirs]);
    assert_eq!(store.files("HEAD").unwrap(), files(&[("design", "d2"), ("board", "b2"), ("sheet", "s")]));
    assert_eq!(store.merge_base("main", "pcb").unwrap(), Some(theirs));

    // Merging again is a no-op; the other way round is a fast-forward.
    assert_eq!(store.merge("pcb", &meta("again", 5), NONE).unwrap(), MergeOutcome::UpToDate);
    store.checkout("pcb").unwrap();
    assert_eq!(store.merge("main", &meta("ff", 6), NONE).unwrap(), MergeOutcome::FastForward(m));
    assert_eq!(store.resolve("pcb").unwrap(), m);
    assert!(store.verify().unwrap().is_empty());
}

#[test]
fn conflicting_merge_is_reported_then_resolved() {
    let dir = Scratch::new("merge-conflict");
    let store = Store::init(dir.path()).unwrap();
    store.commit(&files(&[("design", "d1"), ("board", "b1"), ("bom", "x1")]), &meta("base", 1)).unwrap();
    store.create_branch("theirs", None).unwrap();
    let ours = store.commit(&files(&[("design", "mine"), ("board", "b1"), ("bom", "x2")]), &meta("mine", 2)).unwrap();
    store.checkout("theirs").unwrap();
    store.commit(&files(&[("design", "theirs"), ("board", "b9")]), &meta("theirs", 3)).unwrap();
    store.checkout("main").unwrap();

    let outcome = store.merge("theirs", &meta("merge", 4), NONE).unwrap();
    let MergeOutcome::Conflicts(conflicts) = outcome else { panic!("expected conflicts, got {outcome:?}") };
    let kinds: Vec<_> = conflicts.iter().map(|c| (c.path.as_str(), c.kind)).collect();
    assert_eq!(
        kinds,
        vec![
            ("bom", ConflictKind::ModifiedAndDeleted { deleted_by: Side::Theirs }),
            ("design", ConflictKind::BothModified),
        ]
    );
    // Nothing was written.
    assert_eq!(store.head_commit().unwrap(), Some(ours));

    // A partial answer still reports what is left; a stray answer is an error.
    let partial = BTreeMap::from([("design".to_string(), Resolution::KeepMine)]);
    let MergeOutcome::Conflicts(left) = store.merge("theirs", &meta("merge", 4), &partial).unwrap() else { panic!() };
    assert_eq!(left.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), vec!["bom"]);
    let stray = BTreeMap::from([("board".to_string(), Resolution::KeepMine)]);
    assert!(matches!(store.merge("theirs", &meta("merge", 4), &stray), Err(Error::Invalid(_))));

    let answers = BTreeMap::from([
        ("design".to_string(), Resolution::KeepMine),
        ("bom".to_string(), Resolution::KeepTheirs),
    ]);
    let MergeOutcome::Merged(m) = store.merge("theirs", &meta("merge", 4), &answers).unwrap() else { panic!() };
    // design: mine; board: theirs (one sided); bom: their deletion kept.
    assert_eq!(store.files(&m.to_hex()).unwrap(), files(&[("design", "mine"), ("board", "b9")]));
}

#[test]
fn corrupt_object_is_detected() {
    let dir = Scratch::new("corrupt");
    let store = Store::init(dir.path()).unwrap();
    let c = store.commit(&files(&[("design", "precious")]), &meta("one", 1)).unwrap();
    let blob = store.commit_tree(&c).unwrap()["design"];
    let hex = blob.to_hex();
    let path = dir.path().join("objects").join(&hex[..2]).join(&hex[2..]);
    let mut bytes = std::fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 0x20;
    std::fs::write(&path, bytes).unwrap();

    assert!(matches!(store.checkout("main"), Err(Error::Corrupt { .. })));
    let problems = store.verify().unwrap();
    assert!(problems.iter().any(|p| p.object == Some(blob)), "{problems:?}");

    // A missing object is reported too.
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(store.files("HEAD"), Err(Error::MissingObject(id)) if id == blob));
    assert!(!store.verify().unwrap().is_empty());
}

#[test]
fn newer_formats_are_refused() {
    let dir = Scratch::new("format");
    Store::init(dir.path()).unwrap();
    assert!(matches!(Store::init(dir.path()), Err(Error::AlreadyExists(_))));
    std::fs::write(dir.path().join("viaform-history.json"), br#"{"format":"viaform.history","version":2}"#).unwrap();
    let err = Store::open(dir.path()).unwrap_err();
    assert!(matches!(err, Error::NewerFormat { .. }));
    assert!(err.to_string().contains("viaform.history/2"), "{err}");
    assert!(err.to_string().contains("update ViaForm"), "{err}");

    let empty = Scratch::new("format-empty");
    assert!(matches!(Store::open(empty.path()), Err(Error::NotAHistory(_))));

    let mut pack = Pack::default().encode();
    pack.splice(0..17, b"viaform.history/7".iter().copied());
    assert!(matches!(Pack::decode(&pack), Err(Error::NewerFormat { .. })));
}

#[test]
fn two_stores_exchange_objects_until_equal() {
    let (da, db) = (Scratch::new("sync-a"), Scratch::new("sync-b"));
    let a = Store::init(da.path()).unwrap();
    let b = Store::init(db.path()).unwrap();

    a.commit(&files(&[("design", "d1"), ("board", "b1")]), &meta("base", 1)).unwrap();
    a.create_tag("v0.1", "HEAD").unwrap();

    // First push: b is empty, so it needs everything.
    let need = a.missing_for(&b.refs().unwrap()).unwrap();
    assert_eq!(need.len(), 4, "commit, tree, two blobs");
    let pack = Pack::decode(&a.pack_for(&b.refs().unwrap()).unwrap().encode()).unwrap();
    let report = b.receive_pack(&pack).unwrap();
    assert_eq!(report.objects_added, 4);
    assert!(report.refs.iter().all(|(_, _, u)| *u == RefUpdate::Created));
    assert_eq!(a.refs().unwrap(), b.refs().unwrap());
    assert!(a.missing_for(&b.refs().unwrap()).unwrap().is_empty());

    // Both sides work on main.
    a.commit(&files(&[("design", "d2"), ("board", "b1")]), &meta("a: design", 2)).unwrap();
    b.commit(&files(&[("design", "d1"), ("board", "b2")]), &meta("b: board", 3)).unwrap();
    b.create_branch("b-only", None).unwrap();

    // a sends only what b lacks: the new commit, tree and design blob.
    let pack = a.pack_for(&b.refs().unwrap()).unwrap();
    assert_eq!(pack.objects.len(), 3);
    let report = b.receive_pack(&Pack::decode(&pack.encode()).unwrap()).unwrap();
    let main = report.refs.iter().find(|(n, _, _)| n == "refs/heads/main").unwrap();
    assert_eq!(main.2, RefUpdate::Diverged);

    // b merges a's commit (now in its store) and sends the result back.
    let MergeOutcome::Merged(_) = b.merge(&main.1.to_hex(), &meta("merge a", 4), NONE).unwrap() else { panic!() };
    let pack = b.pack_for(&a.refs().unwrap()).unwrap();
    let report = a.receive_pack(&Pack::decode(&pack.encode()).unwrap()).unwrap();
    let main = report.refs.iter().find(|(n, _, _)| n == "refs/heads/main").unwrap();
    assert_eq!(main.2, RefUpdate::FastForwarded);

    // Equal: same refs, same objects, nothing left to send either way.
    assert_eq!(a.refs().unwrap(), b.refs().unwrap());
    assert_eq!(a.object_ids().unwrap(), b.object_ids().unwrap());
    assert!(a.missing_for(&b.refs().unwrap()).unwrap().is_empty());
    assert!(b.missing_for(&a.refs().unwrap()).unwrap().is_empty());
    assert_eq!(a.files("main").unwrap(), files(&[("design", "d2"), ("board", "b2")]));
    assert!(a.verify().unwrap().is_empty() && b.verify().unwrap().is_empty());
}

#[test]
fn damaged_or_incomplete_packs_are_refused() {
    let (da, db) = (Scratch::new("pack-a"), Scratch::new("pack-b"));
    let a = Store::init(da.path()).unwrap();
    let b = Store::init(db.path()).unwrap();
    a.commit(&files(&[("design", "d1")]), &meta("one", 1)).unwrap();
    let pack = a.pack_for(&RefMap::new()).unwrap();

    let mut bytes = pack.encode();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 1;
    assert!(Pack::decode(&bytes).is_err(), "checksum catches damage");

    // A pack missing an object leaves refs untouched.
    let mut partial = pack.clone();
    partial.objects.retain(|o| !o.starts_with(b"blob"));
    assert!(matches!(b.receive_pack(&partial), Err(Error::MissingObject(_))));
    assert!(b.refs().unwrap().is_empty());

    // An object swapped for garbage is refused.
    let mut forged = pack.clone();
    forged.objects.push(b"blob 99\0short".to_vec());
    assert!(matches!(b.receive_pack(&forged), Err(Error::Corrupt { .. })));
}
