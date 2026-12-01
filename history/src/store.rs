//! The on-disk store: a folder holding objects, refs and HEAD.
//!
//! ```text
//! <root>/viaform-history.json   {"format":"viaform.history","version":1}
//! <root>/HEAD                    "ref: refs/heads/main" or a commit id (detached)
//! <root>/objects/ab/cdef...      encoded objects, named by id
//! <root>/refs/heads/<branch>     commit id
//! <root>/refs/tags/<tag>         commit id
//! ```
//!
//! Every file is written to a temporary name beside its target, flushed, then renamed over it,
//! so a crash leaves the old file or the new one, never a torn mix.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::object::{Commit, Kind, Object, Tree};
use crate::{Error, ObjectId, Result};

/// The format name written in the store's manifest and in packs.
pub const FORMAT: &str = "viaform.history";
/// The newest format version this build reads and writes.
pub const FORMAT_VERSION: u64 = 1;
const MANIFEST: &str = "viaform-history.json";
/// Prefix of branch refs.
pub const HEADS: &str = "refs/heads/";
/// Prefix of tag refs.
pub const TAGS: &str = "refs/tags/";

/// The format tag, for example `viaform.history/1`.
pub fn format_tag() -> String {
    format!("{FORMAT}/{FORMAT_VERSION}")
}

/// Full ref name to commit id.
pub type RefMap = BTreeMap<String, ObjectId>;

/// Where HEAD points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    /// On a branch (which may have no commit yet).
    Branch(String),
    /// On a commit, outside any branch (after checking out a tag or a commit id).
    Detached(ObjectId),
}

/// One problem found by [`Store::verify`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The object concerned, if the problem is about one object.
    pub object: Option<ObjectId>,
    /// What is wrong.
    pub what: String,
}

/// A local history.
#[derive(Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// Creates a new empty history in `root` (created if needed), HEAD on branch `main`.
    pub fn init(root: impl AsRef<Path>) -> Result<Store> {
        Store::init_with_branch(root, "main")
    }

    /// Creates a new empty history with HEAD on `branch`.
    pub fn init_with_branch(root: impl AsRef<Path>, branch: &str) -> Result<Store> {
        check_ref_name(branch)?;
        let root = root.as_ref().to_path_buf();
        if root.join(MANIFEST).exists() {
            return Err(Error::AlreadyExists(format!("a history in {}", root.display())));
        }
        fs::create_dir_all(root.join("objects"))?;
        fs::create_dir_all(root.join(HEADS))?;
        fs::create_dir_all(root.join(TAGS))?;
        let store = Store { root };
        store.write_head(&Head::Branch(branch.to_owned()))?;
        let manifest = json!({"format": FORMAT, "version": FORMAT_VERSION});
        atomic_write(&store.root.join(MANIFEST), &serde_json::to_vec_pretty(&manifest).unwrap_or_default())?;
        Ok(store)
    }

    /// Opens an existing history. A history written by a newer ViaForm is refused.
    pub fn open(root: impl AsRef<Path>) -> Result<Store> {
        let root = root.as_ref().to_path_buf();
        let bytes = fs::read(root.join(MANIFEST))
            .map_err(|e| Error::NotAHistory(format!("{}: {e}", root.join(MANIFEST).display())))?;
        let manifest: Value =
            serde_json::from_slice(&bytes).map_err(|e| Error::NotAHistory(format!("unreadable manifest: {e}")))?;
        if manifest.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(Error::NotAHistory("the manifest does not name viaform.history".into()));
        }
        let version = manifest.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version > FORMAT_VERSION {
            return Err(Error::NewerFormat { found: format!("{FORMAT}/{version}") });
        }
        if version == 0 {
            return Err(Error::NotAHistory("the manifest has no version".into()));
        }
        Ok(Store { root })
    }

    /// The folder holding this history.
    pub fn root(&self) -> &Path {
        &self.root
    }

    // ---- objects -------------------------------------------------------------------------

    fn object_path(&self, id: &ObjectId) -> PathBuf {
        let hex = id.to_hex();
        self.root.join("objects").join(&hex[..2]).join(&hex[2..])
    }

    /// Whether the store holds `id`.
    pub fn has(&self, id: &ObjectId) -> bool {
        self.object_path(id).is_file()
    }

    /// Stores an object and returns its id. Storing an object already present is a no-op.
    pub fn put(&self, object: &Object) -> Result<ObjectId> {
        let bytes = object.encode();
        let id = ObjectId::of(&bytes);
        self.write_object(&id, &bytes)?;
        Ok(id)
    }

    /// Stores encoded object bytes received from elsewhere, after checking they parse. Returns
    /// the id they hash to.
    pub fn put_raw(&self, bytes: &[u8]) -> Result<ObjectId> {
        let id = ObjectId::of(bytes);
        Object::parse(bytes).map_err(|reason| Error::Corrupt { id: id.to_hex(), reason })?;
        self.write_object(&id, bytes)?;
        Ok(id)
    }

    fn write_object(&self, id: &ObjectId, bytes: &[u8]) -> Result<()> {
        let path = self.object_path(id);
        if path.is_file() {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        atomic_write(&path, bytes)
    }

    /// The encoded bytes of `id`, checked against the id.
    pub fn get_raw(&self, id: &ObjectId) -> Result<Vec<u8>> {
        let bytes = match fs::read(self.object_path(id)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Error::MissingObject(*id)),
            Err(e) => return Err(e.into()),
        };
        let actual = ObjectId::of(&bytes);
        if actual != *id {
            return Err(Error::Corrupt { id: id.to_hex(), reason: format!("content hashes to {actual}") });
        }
        Ok(bytes)
    }

    /// Reads and checks an object.
    pub fn get(&self, id: &ObjectId) -> Result<Object> {
        Object::decode(id, &self.get_raw(id)?)
    }

    /// Reads a commit.
    pub fn commit_object(&self, id: &ObjectId) -> Result<Commit> {
        match self.get(id)? {
            Object::Commit(c) => Ok(c),
            other => Err(wrong_kind(id, Kind::Commit, other.kind())),
        }
    }

    /// Reads a tree.
    pub fn tree_object(&self, id: &ObjectId) -> Result<Tree> {
        match self.get(id)? {
            Object::Tree(t) => Ok(t),
            other => Err(wrong_kind(id, Kind::Tree, other.kind())),
        }
    }

    /// Reads a blob.
    pub fn blob(&self, id: &ObjectId) -> Result<Vec<u8>> {
        match self.get(id)? {
            Object::Blob(b) => Ok(b),
            other => Err(wrong_kind(id, Kind::Blob, other.kind())),
        }
    }

    /// Every object id in the store, sorted.
    pub fn object_ids(&self) -> Result<BTreeSet<ObjectId>> {
        let mut out = BTreeSet::new();
        let objects = self.root.join("objects");
        for dir in fs::read_dir(&objects)? {
            let dir = dir?;
            let prefix = dir.file_name().to_string_lossy().to_string();
            if prefix.len() != 2 || !dir.file_type()?.is_dir() {
                continue;
            }
            for file in fs::read_dir(dir.path())? {
                let name = format!("{prefix}{}", file?.file_name().to_string_lossy());
                if let Ok(id) = name.parse::<ObjectId>() {
                    out.insert(id);
                }
            }
        }
        Ok(out)
    }

    /// Checks every object (hash and parse), that every commit and tree only points at objects
    /// of the right kind that are present, and that every ref and HEAD point at a commit.
    /// Returns the problems found; an empty list means the history is sound.
    pub fn verify(&self) -> Result<Vec<Problem>> {
        let mut problems = Vec::new();
        let mut kinds = BTreeMap::new();
        let mut decoded = Vec::new();
        for id in self.object_ids()? {
            match self.get(&id) {
                Ok(obj) => {
                    kinds.insert(id, obj.kind());
                    decoded.push((id, obj));
                }
                Err(e) => problems.push(Problem { object: Some(id), what: e.to_string() }),
            }
        }
        let expect = |problems: &mut Vec<Problem>, from: ObjectId, to: &ObjectId, kind: Kind| match kinds.get(to) {
            Some(k) if *k == kind => {}
            Some(k) => problems.push(Problem { object: Some(from), what: format!("points at {to}, a {k:?}, not a {kind:?}") }),
            None => problems.push(Problem { object: Some(from), what: format!("points at missing object {to}") }),
        };
        for (id, obj) in &decoded {
            match obj {
                Object::Blob(_) => {}
                Object::Tree(t) => t.entries.iter().for_each(|e| expect(&mut problems, *id, &e.blob, Kind::Blob)),
                Object::Commit(c) => {
                    expect(&mut problems, *id, &c.tree, Kind::Tree);
                    c.parents.iter().for_each(|p| expect(&mut problems, *id, p, Kind::Commit));
                }
            }
        }
        for (name, target) in self.refs()? {
            if kinds.get(&target) != Some(&Kind::Commit) {
                problems.push(Problem { object: Some(target), what: format!("{name} does not point at a stored commit") });
            }
        }
        if let Head::Detached(id) = self.head()?
            && kinds.get(&id) != Some(&Kind::Commit)
        {
            problems.push(Problem { object: Some(id), what: "HEAD does not point at a stored commit".into() });
        }
        Ok(problems)
    }

    // ---- refs ----------------------------------------------------------------------------

    fn ref_path(&self, full: &str) -> PathBuf {
        self.root.join(full)
    }

    /// The commit a full ref (`refs/heads/main`, `refs/tags/v1`) points at, if it exists.
    pub fn read_ref(&self, full: &str) -> Result<Option<ObjectId>> {
        check_full_ref(full)?;
        let path = self.ref_path(full);
        if !path.is_file() {
            return Ok(None);
        }
        let text = fs::read_to_string(&path)?;
        let id = text.trim().parse().map_err(|_| Error::Corrupt { id: full.into(), reason: "ref is not a commit id".into() })?;
        Ok(Some(id))
    }

    /// Points a full ref at `id`, creating it if needed.
    pub fn write_ref(&self, full: &str, id: &ObjectId) -> Result<()> {
        check_full_ref(full)?;
        let path = self.ref_path(full);
        if path.is_dir() {
            return Err(Error::AlreadyExists(format!("a ref group named {full}")));
        }
        // `a` and `a/b` cannot both exist as files: refuse rather than fail half way.
        let mut parent = path.parent();
        while let Some(dir) = parent {
            if dir == self.root {
                break;
            }
            if dir.is_file() {
                return Err(Error::AlreadyExists(format!("a ref named {}", dir.strip_prefix(&self.root).unwrap_or(dir).display())));
            }
            parent = dir.parent();
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        atomic_write(&path, format!("{id}\n").as_bytes())
    }

    /// Deletes a full ref. Returns whether it existed.
    pub fn delete_ref(&self, full: &str) -> Result<bool> {
        check_full_ref(full)?;
        let path = self.ref_path(full);
        if !path.is_file() {
            return Ok(false);
        }
        fs::remove_file(&path)?;
        // Tidy empty group folders (`refs/heads/feature/` after deleting `feature/x`).
        let stop = if full.starts_with(HEADS) { self.root.join(HEADS) } else { self.root.join(TAGS) };
        let mut dir = path.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d == stop || fs::remove_dir(&d).is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
        Ok(true)
    }

    /// Every branch and tag, by full name.
    pub fn refs(&self) -> Result<RefMap> {
        let mut out = RefMap::new();
        for prefix in [HEADS, TAGS] {
            let base = self.root.join(prefix);
            if base.is_dir() {
                self.collect_refs(&base, prefix.trim_end_matches('/'), &mut out)?;
            }
        }
        Ok(out)
    }

    fn collect_refs(&self, dir: &Path, prefix: &str, out: &mut RefMap) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue; // temporary files of an interrupted write
            }
            let full = format!("{prefix}/{name}");
            if entry.file_type()?.is_dir() {
                self.collect_refs(&entry.path(), &full, out)?;
            } else if let Some(id) = self.read_ref(&full)? {
                out.insert(full, id);
            }
        }
        Ok(())
    }

    /// Where HEAD points.
    pub fn head(&self) -> Result<Head> {
        let text = fs::read_to_string(self.root.join("HEAD"))?;
        let text = text.trim();
        if let Some(full) = text.strip_prefix("ref: ") {
            let branch = full
                .strip_prefix(HEADS)
                .ok_or_else(|| Error::Corrupt { id: "HEAD".into(), reason: format!("points at {full}") })?;
            return Ok(Head::Branch(branch.to_owned()));
        }
        let id = text.parse().map_err(|_| Error::Corrupt { id: "HEAD".into(), reason: "unreadable".into() })?;
        Ok(Head::Detached(id))
    }

    /// Moves HEAD.
    pub fn write_head(&self, head: &Head) -> Result<()> {
        let text = match head {
            Head::Branch(b) => {
                check_ref_name(b)?;
                format!("ref: {HEADS}{b}\n")
            }
            Head::Detached(id) => format!("{id}\n"),
        };
        atomic_write(&self.root.join("HEAD"), text.as_bytes())
    }
}

fn wrong_kind(id: &ObjectId, want: Kind, got: Kind) -> Error {
    Error::Corrupt { id: id.to_hex(), reason: format!("expected a {want:?}, found a {got:?}") }
}

/// Checks a branch or tag short name: `/` separated parts of letters, digits, `-`, `_` and
/// `.`, no part empty or starting with `.`, not ending in `.lock`, not `HEAD`.
pub fn check_ref_name(name: &str) -> Result<()> {
    let bad = |why: &str| Err(Error::InvalidName(format!("{name:?}: {why}")));
    if name.is_empty() || name.len() > 200 {
        return bad("empty or longer than 200 characters");
    }
    if name == "HEAD" || name.ends_with(".lock") {
        return bad("reserved");
    }
    for part in name.split('/') {
        if part.is_empty() || part.starts_with('.') {
            return bad("empty part or part starting with a dot");
        }
        if !part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
            return bad("only letters, digits, '-', '_', '.' and '/' are allowed");
        }
    }
    Ok(())
}

fn check_full_ref(full: &str) -> Result<()> {
    let short = full
        .strip_prefix(HEADS)
        .or_else(|| full.strip_prefix(TAGS))
        .ok_or_else(|| Error::InvalidName(format!("{full:?}: refs live under refs/heads/ or refs/tags/")))?;
    check_ref_name(short)
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to a temporary file beside `path`, flushes it and renames it over `path`.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{name}.{}.{nanos}.{n}.tmp", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(Error::from)
}
