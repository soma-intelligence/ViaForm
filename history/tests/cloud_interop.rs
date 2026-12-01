//! The pack format shared with the ViaForm cloud (`cloud/internal/pack`, media type
//! `application/x-viaform-pack`): one binary format on both sides, checked both ways through
//! files in `cloud/testdata`.
//!
//! - `history-push.vfpack`: written here, read and re-encoded to the same bytes by the cloud
//!   (`TestReadsHistoryCratePack`), then pushed and fetched back (`TestHistoryCratePackThroughTheCloud`).
//! - `history-fetch.vfpack`: the pack the cloud returned for that fetch, received here.
//!
//! `VIAFORM_WRITE_TESTDATA=1 cargo test` rewrites `history-push.vfpack`; then
//! `VIAFORM_WRITE_TESTDATA=1 go test ./internal/app/` in `cloud/` rewrites `history-fetch.vfpack`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use viaform_history::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("viaform-history-interop-{tag}-{}-{n}", std::process::id()));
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

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../cloud/testdata").join(name)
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

/// A small, fully deterministic history: two commits on main, a branch, a tag.
fn sample(dir: &Path) -> Store {
    let store = Store::init(dir).unwrap();
    store.commit(&files(&[("design.solidcraft", "d1"), ("board.pcbcraft", "b1")]), &meta("first", 1_795_780_800)).unwrap();
    store.create_tag("v1", "HEAD").unwrap();
    store.create_branch("lid", None).unwrap();
    store
        .commit(&files(&[("design.solidcraft", "d2"), ("board.pcbcraft", "b1"), ("drawings/lid.json", "sheet")]), &meta("lid", 1_795_780_900))
        .unwrap();
    store
}

#[test]
fn push_pack_testdata_matches_what_the_crate_encodes() {
    let dir = Scratch::new("push");
    let a = sample(dir.path());
    let pack = a.pack_for(&RefMap::new()).unwrap();
    let bytes = pack.encode();
    let path = testdata("history-push.vfpack");
    if std::env::var_os("VIAFORM_WRITE_TESTDATA").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
    }
    let on_disk = std::fs::read(&path).unwrap_or_default();
    assert!(on_disk == bytes, "{} is stale: run VIAFORM_WRITE_TESTDATA=1 cargo test", path.display());
    assert_eq!(Pack::decode(&on_disk).unwrap(), pack);
    assert!(pack.refs.contains_key("refs/heads/main") && pack.refs.contains_key("refs/tags/v1"));
}

#[test]
fn pack_fetched_from_the_cloud_is_received_and_reencodes_identically() {
    let path = testdata("history-fetch.vfpack");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (run VIAFORM_WRITE_TESTDATA=1 go test ./internal/app/ in cloud/)", path.display()));
    let fetched = Pack::decode(&bytes).expect("the cloud's pack must decode");
    assert!(fetched.refs.is_empty(), "a fetched pack carries no refs: they come from the refs API");
    assert_eq!(fetched.encode(), bytes, "re-encoding the cloud's pack must give the same bytes");

    // The same objects, in the same order, as the pack this crate pushed.
    let src = Scratch::new("src");
    let a = sample(src.path());
    let pushed = a.pack_for(&RefMap::new()).unwrap();
    assert_eq!(fetched.objects, pushed.objects);

    // A fresh store takes the objects, then the refs (as read from the cloud's refs API).
    let dst = Scratch::new("dst");
    let b = Store::init(dst.path()).unwrap();
    let report = b.receive_pack(&fetched).unwrap();
    assert_eq!(report.objects_added, pushed.objects.len());
    let refs = b.receive_pack(&Pack { refs: a.refs().unwrap(), objects: Vec::new() }).unwrap();
    assert!(refs.refs.iter().all(|(_, _, u)| *u == RefUpdate::Created));
    assert_eq!(b.files("main").unwrap(), a.files("main").unwrap());
    assert_eq!(b.files("lid").unwrap(), a.files("lid").unwrap());
    assert!(b.verify().unwrap().is_empty());
}
