//! Item versions and labels, read from the project history.
//!
//! A version of an item is one distinct source hash. A commit holds a version when its
//! `compat/interfaces/<item>.json` carries that hash. Labels are per-item tags
//! `<item-id>/<label>`; a version without a tag shows `V<number>`.

use crate::entries::{Entries, CONTRACTS, EVIDENCE, FIRMWARE, CABLES, INTERFACES, ITEMS};
use crate::model::{version_ref, Contract, Evidence, Item, ItemKind, ItemState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use viaform_history::{check_ref_name, ObjectId, Snapshot, Store};

/// Reads the compat entries of one commit. Only tree entries under the compat prefixes are
/// opened, so the design blob and every other project file stay untouched.
pub fn load_entries(store: &Store, commit: &ObjectId) -> Result<Entries, String> {
    let tree = store.commit_tree(commit).map_err(|e| e.to_string())?;
    let prefixes = [ITEMS, INTERFACES, CONTRACTS, EVIDENCE, FIRMWARE, CABLES];
    let mut files = Snapshot::new();
    for (path, blob) in tree {
        if prefixes.iter().any(|p| path.starts_with(p)) {
            files.insert(path, store.blob(&blob).map_err(|e| e.to_string())?);
        }
    }
    Entries::from_files(&files)
}

/// One version of one item.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ItemVersion {
    pub item: String,
    pub source_hash: String,
    /// `<item>@<12 hex>`.
    pub vref: String,
    /// Order of first appearance on the walk, from 1.
    pub number: u32,
    /// The tag label when one exists, else `V<number>`.
    pub label: String,
    /// Full id of the oldest commit holding this version.
    pub first_commit: String,
    /// Every commit on the walk holding this version, oldest first.
    pub commits: Vec<String>,
    /// Every tag label on those commits for this item, sorted.
    pub tags: Vec<String>,
    /// Time of the first commit.
    pub date: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CommitView {
    pub id: String,
    pub time: i64,
    pub message: String,
    /// Item to version ref.
    pub items: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ItemMeta {
    pub kind: ItemKind,
    pub name: String,
}

/// An item tag on a commit of the walk.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TagAt {
    pub item: String,
    pub label: String,
    pub commit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Timeline {
    /// Oldest first.
    pub commits: Vec<CommitView>,
    /// Kind and name of every item, as of the newest commit that held it.
    pub meta: BTreeMap<String, ItemMeta>,
    /// Every item tag on a commit of the walk, where the item exists, oldest commit first.
    pub tagged: Vec<TagAt>,
    pub versions: BTreeMap<String, Vec<ItemVersion>>,
}

/// What the cache keeps per commit.
#[derive(Default, Serialize, Deserialize)]
struct CachedCommit {
    items: BTreeMap<String, Item>,
    states: BTreeMap<String, ItemState>,
}

fn cached(store: &Store, id: &ObjectId, cache: Option<&Path>) -> Result<CachedCommit, String> {
    let file = cache.map(|dir| dir.join(format!("{}.json", id.to_hex())));
    if let Some(f) = &file {
        if let Ok(bytes) = std::fs::read(f) {
            if let Ok(c) = serde_json::from_slice::<CachedCommit>(&bytes) {
                return Ok(c);
            }
        }
    }
    let e = load_entries(store, id)?;
    let c = CachedCommit { items: e.items, states: e.states };
    // A cache that cannot be written only costs time on the next run.
    if let Some(f) = &file {
        let _ = write_cache(f, &c);
    }
    Ok(c)
}

/// What the view cache keeps per commit: every entry a view reads, without the raw
/// firmware and cable files.
#[derive(Default, Serialize, Deserialize)]
struct CachedViewEntries {
    items: BTreeMap<String, Item>,
    states: BTreeMap<String, ItemState>,
    contracts: BTreeMap<String, Contract>,
    evidence: BTreeMap<String, Evidence>,
}

/// The entries of a commit for a view (items, states, contracts, evidence), kept in
/// `<cache>/views/<commit>.json`. A commit never changes, so the file is never stale; an
/// unreadable file falls back to the store. The result equals `load_entries` without `files`.
pub fn load_view_entries(store: &Store, commit: &ObjectId, cache: Option<&Path>) -> Result<Entries, String> {
    let file = cache.map(|dir| dir.join("views").join(format!("{}.json", commit.to_hex())));
    if let Some(f) = &file {
        if let Some(c) = std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<CachedViewEntries>(&b).ok()) {
            return Ok(Entries { items: c.items, states: c.states, contracts: c.contracts, evidence: c.evidence, files: Snapshot::new() });
        }
    }
    let e = load_entries(store, commit)?;
    if let Some(f) = &file {
        let c = CachedViewEntries { items: e.items.clone(), states: e.states.clone(), contracts: e.contracts.clone(), evidence: e.evidence.clone() };
        let _ = write_cache(f, &c);
    }
    Ok(Entries { files: Snapshot::new(), ..e })
}

fn write_cache<T: Serialize>(file: &Path, c: &T) -> Result<(), String> {
    let dir = file.parent().ok_or_else(|| "cache path has no folder".to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(c).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{}.{}.tmp", std::process::id(), file.file_name().and_then(|n| n.to_str()).unwrap_or("c")));
    let done = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done.map_err(|e| e.to_string())
}

/// Walks the history of `rev` oldest first and lists every item's versions.
pub fn timeline(store: &Store, rev: &str, cache: Option<&Path>) -> Result<Timeline, String> {
    let mut log = store.log(rev, None).map_err(|e| e.to_string())?;
    log.reverse();
    let tags = store.tags().map_err(|e| e.to_string())?;
    // commit hex -> (item, label) for every item tag.
    let mut tags_at: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (name, id) in &tags {
        if let Some((item, label)) = name.split_once('/') {
            tags_at.entry(id.to_hex()).or_default().push((item.to_string(), label.to_string()));
        }
    }

    let mut commits = Vec::new();
    let mut versions: BTreeMap<String, Vec<ItemVersion>> = BTreeMap::new();
    let mut meta: BTreeMap<String, ItemMeta> = BTreeMap::new();
    let mut tagged: Vec<TagAt> = Vec::new();
    for entry in &log {
        let hex = entry.id.to_hex();
        let c = cached(store, &entry.id, cache)?;
        let time = entry.commit.author.time;
        let mut view = BTreeMap::new();
        for (id, it) in &c.items {
            meta.insert(id.clone(), ItemMeta { kind: it.kind, name: it.name.clone() });
        }
        for (item, state) in &c.states {
            let list = versions.entry(item.clone()).or_default();
            let at = match list.iter().position(|v| v.source_hash == state.source_hash) {
                Some(i) => i,
                None => {
                    let number = list.len() as u32 + 1;
                    list.push(ItemVersion {
                        item: item.clone(),
                        source_hash: state.source_hash.clone(),
                        vref: version_ref(item, &state.source_hash),
                        number,
                        label: format!("V{number}"),
                        first_commit: hex.clone(),
                        commits: Vec::new(),
                        tags: Vec::new(),
                        date: time,
                    });
                    list.len() - 1
                }
            };
            let v = &mut list[at];
            v.commits.push(hex.clone());
            if let Some(ts) = tags_at.get(&hex) {
                for (ti, label) in ts {
                    if ti == item && !tagged.iter().any(|t| t.item == *item && t.label == *label) {
                        tagged.push(TagAt { item: item.clone(), label: label.clone(), commit: hex.clone() });
                    }
                    if ti == item && !v.tags.contains(label) {
                        v.tags.push(label.clone());
                    }
                }
            }
            view.insert(item.clone(), v.vref.clone());
        }
        commits.push(CommitView { id: hex, time, message: entry.commit.message.clone(), items: view });
    }
    for list in versions.values_mut() {
        for v in list {
            v.tags.sort();
            v.tags.dedup();
            if let Some(first) = v.tags.first() {
                v.label = first.clone();
            }
        }
    }
    Ok(Timeline { commits, meta, tagged, versions })
}

/// Tags a version of `item` as `<item>/<label>` at its first commit. Without `vref` the
/// version at HEAD is tagged. Returns the tag name.
pub fn tag_version(store: &Store, item: &str, label: &str, vref: Option<&str>) -> Result<String, String> {
    let name = format!("{item}/{label}");
    check_ref_name(&name).map_err(|e| e.to_string())?;
    let tl = timeline(store, "HEAD", None)?;
    let list = tl.versions.get(item).ok_or_else(|| format!("item {item:?} has no versions"))?;
    let version = match vref {
        Some(r) => list.iter().find(|v| v.vref == r).ok_or_else(|| format!("version {r:?} not found"))?,
        None => {
            let head = tl.commits.last().ok_or_else(|| "the history has no commit".to_string())?;
            let r = head.items.get(item).ok_or_else(|| format!("item {item:?} is not in the latest commit"))?;
            list.iter().find(|v| &v.vref == r).ok_or_else(|| format!("version {r:?} not found"))?
        }
    };
    store.create_tag(&name, &version.first_commit).map_err(|e| e.to_string())?;
    Ok(name)
}
