//! The compatibility graph inside a ViaForm window: which items a project holds, what each
//! one provides and requires, how that moved over the saves, and the stage that writes it into
//! the `.viaform` file. The data model and the matching live in `viaform-compat`; this module
//! reads the project, drives the extractors and answers the engine ops.
//!
//! Every Save of a project goes `compat.stage` (extract, write the compat entries into the
//! staging file), `finish_save` (with `drop` naming `OWNED` only when the stage ran), then
//! `compat.record` (one history commit, none when nothing changed).

pub mod extract;
pub mod record;
pub mod zipio;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use solidcraft_engine::Session;
use viaform_compat::edges::View;
use viaform_compat::entries::{CABLES, FIRMWARE, ITEMS, OWNED};
use viaform_compat::graph::{load_entries, tag_version, timeline, Timeline};
use viaform_compat::manual::{CableDoc, CableEnd};
use viaform_compat::model::{check_item_id, Evidence, Item, ItemKind, ItemState, Outcome, Role};
use viaform_compat::query::{self, Break};
use viaform_compat::{Contract, Entries};
use viaform_history::{ObjectId, Snapshot, Store};

use crate::asm::{Asm, Assembly};

/// One window's compat state: the edits not yet staged, and what the last extraction found.
#[derive(Default)]
pub struct Compat {
    /// Item edits waiting for the next stage; `None` removes the item.
    pub pending_items: BTreeMap<String, Option<Item>>,
    /// Firmware and cable files waiting for the next stage, by path in the project.
    pub pending_files: Snapshot,
    pub pending_evidence: Vec<Evidence>,
    /// The entries of the last extraction (the working copy), pending edits included.
    pub current: Option<Entries>,
    /// Contracts accepted since the last stage.
    pending_contracts: BTreeMap<String, Contract>,
    /// Assembly component id to the item that stands for it, from the last extraction.
    components: BTreeMap<String, String>,
}

fn text<'a>(p: &'a Value, key: &str) -> Result<&'a str, String> {
    p.get(key).and_then(Value::as_str).ok_or_else(|| format!("{key} is required"))
}

fn path(p: &Value, key: &str) -> Result<PathBuf, String> {
    text(p, key).map(PathBuf::from)
}

fn has_compat(files: &Snapshot) -> bool {
    files.keys().any(|k| k.starts_with(ITEMS) || k.starts_with("compat/") || k.starts_with(FIRMWARE) || k.starts_with(CABLES))
}

/// The entries at HEAD of a history; `None` when it has none yet.
fn head_entries(history: &Path) -> Result<Option<Entries>, String> {
    let Ok(store) = Store::open(history) else { return Ok(None) };
    match store.head_commit().map_err(|e| e.to_string())? {
        Some(id) => load_entries(&store, &id).map(Some),
        None => Ok(None),
    }
}

fn owned_by(path: &str, id: &str) -> bool {
    path.starts_with(&format!("firmware/{id}/")) || path == format!("cables/{id}.json")
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Every contract an item or a state points at, and nothing else.
fn referenced(e: &Entries) -> Entries {
    let mut out = e.clone();
    out.contracts.clear();
    let shas = e
        .states
        .values()
        .flat_map(|s| s.interfaces.iter().map(|i| i.contract.clone()))
        .chain(e.items.values().flat_map(|i| i.accepted.values().cloned()))
        .chain(e.items.values().flat_map(|i| i.manual.iter().map(|m| m.contract.sha())));
    for sha in shas {
        if let Some(c) = e.contracts.get(&sha) {
            out.contracts.insert(sha, c.clone());
        }
    }
    out
}

impl Compat {
    /// The entries the next extraction starts from: the project file when it holds compat
    /// entries, else the last extraction (`current`), else HEAD of the history; then the
    /// pending edits. The fallbacks lose work that was never staged or recorded: a session
    /// that opens a project with no compat entries reads HEAD, so edits made in an earlier
    /// session and not staged are gone, and a project whose items were all removed and staged
    /// (no compat entries left) reads HEAD again.
    fn base(&self, project: Option<&Path>, history: Option<&Path>) -> Result<Entries, String> {
        let mut from_zip = None;
        if let Some(p) = project {
            let files = zipio::read_entries(p)?;
            if has_compat(&files) {
                from_zip = Some(Entries::from_files(&files)?);
            }
        }
        let mut e = match from_zip.or_else(|| self.current.clone()) {
            Some(e) => e,
            None => match history {
                Some(h) => head_entries(h)?.unwrap_or_default(),
                None => Entries::default(),
            },
        };
        for (id, item) in &self.pending_items {
            match item {
                Some(i) => {
                    e.items.insert(id.clone(), i.clone());
                }
                None => {
                    e.items.remove(id);
                    e.states.remove(id);
                    e.files.retain(|p, _| !owned_by(p, id));
                }
            }
        }
        // An import replaces the item's firmware folder in full.
        for id in e.items.keys().cloned().collect::<Vec<_>>() {
            if self.pending_files.keys().any(|p| owned_by(p, &id)) {
                e.files.retain(|p, _| !owned_by(p, &id));
            }
        }
        for (p, b) in &self.pending_files {
            e.files.insert(p.clone(), b.clone());
        }
        for (sha, c) in &self.pending_contracts {
            e.contracts.insert(sha.clone(), c.clone());
        }
        for ev in &self.pending_evidence {
            e.add_evidence(ev.clone());
        }
        Ok(e)
    }

    /// Extracts the project and remembers the result as the working copy.
    fn work(&mut self, project: &Path, history: Option<&Path>, cad: Option<&mut Session>) -> Result<Entries, String> {
        let files = zipio::read_entries(project)?;
        let prior = self.base(Some(project), history)?;
        let ext = extract::extract_all(&files, &prior, cad);
        self.components = extract::component_owners_of(&files, &ext.items);
        self.current = Some(ext.clone());
        Ok(ext)
    }

    /// Every evidence record known project wide: HEAD's, the working copy's and the pending.
    fn all_evidence(&self, head: Option<&Entries>) -> Vec<Evidence> {
        let mut v: Vec<Evidence> = head.map(|h| h.evidence.values().cloned().collect()).unwrap_or_default();
        if let Some(c) = &self.current {
            v.extend(c.evidence.values().cloned());
        }
        v.extend(self.pending_evidence.iter().cloned());
        v
    }

    fn breaks(&self, history: &Path, working: &Entries) -> Result<Vec<Break>, String> {
        let Some(head) = head_entries(history)? else { return Ok(vec![]) };
        let all = self.all_evidence(Some(&head));
        Ok(query::impact(&View::from_entries(&head, &all), &View::from_entries(working, &all), None))
    }

    /// The history as a timeline; an empty one when there is no commit yet.
    fn timeline(&self, history: &Path) -> Result<(Option<Store>, Timeline), String> {
        let empty = || Timeline { commits: vec![], meta: BTreeMap::new(), tagged: vec![], versions: BTreeMap::new() };
        let Ok(store) = Store::open(history) else { return Ok((None, empty())) };
        if store.head_commit().map_err(|e| e.to_string())?.is_none() {
            return Ok((Some(store), empty()));
        }
        let cache = history.parent().map(|d| d.join("compat-cache"));
        let t = timeline(&store, "HEAD", cache.as_deref())?;
        Ok((Some(store), t))
    }

    /// The view of the working copy (or HEAD when none was extracted) for the graph queries.
    fn working_view(&self, history: &Path) -> Result<View, String> {
        let head = head_entries(history)?;
        let all = self.all_evidence(head.as_ref());
        match (&self.current, &head) {
            (Some(c), _) => Ok(View::from_entries(c, &all)),
            (None, Some(h)) => Ok(View::from_entries(h, &all)),
            (None, None) => Ok(View::default()),
        }
    }

    /// Adds evidence entries: `{check, items | components, result | checks, numbers?}`. An entry
    /// with `checks` (a `pcb.checks` reply) takes its result and numbers from it.
    fn add_evidence(&mut self, list: &[Value]) -> Result<Value, String> {
        let cur = self.current.as_ref().ok_or("run compat.impact or compat.stage first")?;
        let mut made = Vec::new();
        for e in list {
            let check = e.get("check").and_then(Value::as_str).ok_or("evidence.check is required")?;
            let (result, from_checks) = match (e.get("result").and_then(Value::as_str), e.get("checks")) {
                (Some("pass"), _) => (Outcome::Pass, None),
                (Some("fail"), _) => (Outcome::Fail, None),
                (None, Some(c)) => {
                    let (o, n) = crate::asm::compat::pcb_evidence(c);
                    (o, Some(n))
                }
                _ => return Err("evidence.result must be \"pass\" or \"fail\"".into()),
            };
            let mut items: Vec<String> = e.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
            for c in e.get("components").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                items.push(self.components.get(c).cloned().ok_or_else(|| format!("component {c:?} has no item"))?);
            }
            let mut inputs = Vec::new();
            for id in &items {
                let st = cur.states.get(id).ok_or_else(|| format!("item {id:?} has no version yet"))?;
                inputs.push(viaform_compat::model::version_ref(id, &st.source_hash));
            }
            inputs.sort();
            inputs.dedup();
            if inputs.is_empty() {
                return Err("evidence names no item".into());
            }
            let numbers = from_checks.unwrap_or_else(|| {
                e.get("numbers")
                    .and_then(Value::as_object)
                    .map(|m| m.iter().filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n))).collect())
                    .unwrap_or_default()
            });
            made.push(Evidence { check: check.to_string(), inputs, result, numbers, tool: "viaform".into(), date: now() });
        }
        let shas: Vec<String> = made.iter().map(Evidence::sha).collect();
        // A repeated check of the same versions replaces its pending record.
        self.pending_evidence.retain(|old| !made.iter().any(|n| n.check == old.check && n.inputs == old.inputs));
        self.pending_evidence.extend(made);
        Ok(json!({"added": shas.len(), "evidence": shas}))
    }

    pub fn call(&mut self, op: &str, p: &Value, cad: Option<&mut Session>) -> Result<Value, String> {
        match op {
            "compat.items" => {
                let history = path(p, "history")?;
                let project = p.get("project").and_then(Value::as_str).map(PathBuf::from);
                let (_, tl) = self.timeline(&history)?;
                let working = match &project {
                    Some(pr) => Some(self.work(pr, Some(&history), cad)?),
                    None => self.current.clone(),
                };
                let head = head_entries(&history)?;
                let all = self.all_evidence(head.as_ref());
                let view = working.as_ref().map(|w| View::from_entries(w, &all));
                Ok(query::items(&tl, view.as_ref()))
            }
            "compat.discover" => {
                let project = path(p, "project")?;
                let files = zipio::read_entries(&project)?;
                let known = self.base(Some(&project), None)?.items;
                Ok(json!({"items": extract::discover(&files, &known)}))
            }
            "compat.item.add" => {
                let mut item: Item = serde_json::from_value(p.get("item").cloned().unwrap_or(Value::Null)).map_err(|e| format!("item: {e}"))?;
                check_item_id(&item.id)?;
                // An edit that leaves `accepted` empty keeps what the user accepted before.
                if item.accepted.is_empty() {
                    let before = self.pending_items.get(&item.id).cloned().flatten().or_else(|| self.current.as_ref().and_then(|c| c.items.get(&item.id).cloned()));
                    if let Some(b) = before {
                        item.accepted = b.accepted;
                    }
                }
                let id = item.id.clone();
                self.pending_items.insert(id.clone(), Some(item));
                Ok(json!({"item": id}))
            }
            "compat.item.remove" => {
                let id = text(p, "id")?.to_string();
                self.pending_items.insert(id.clone(), None);
                self.pending_files.retain(|path, _| !owned_by(path, &id));
                Ok(json!({"removed": id}))
            }
            "compat.firmware.import" => {
                let item = text(p, "item")?.to_string();
                let folder = path(p, "folder")?;
                let known = self.pending_items.get(&item).cloned().flatten().or_else(|| self.current.as_ref().and_then(|c| c.items.get(&item).cloned()));
                let mut it = known.ok_or_else(|| format!("item {item:?} is not known: add it first"))?;
                if it.kind != ItemKind::Firmware {
                    return Err(format!("item {item:?} is not a firmware item"));
                }
                let files = read_firmware_folder(&folder)?;
                self.pending_files.retain(|path, _| !owned_by(path, &item));
                let n = files.len();
                for (rel, bytes) in files {
                    self.pending_files.insert(format!("firmware/{item}/{rel}"), bytes);
                }
                it.origin = Some(folder.display().to_string());
                self.pending_items.insert(item.clone(), Some(it));
                Ok(json!({"item": item, "files": n}))
            }
            "compat.cable.from_connector" => {
                let id = text(p, "id")?.to_string();
                check_item_id(&id)?;
                let name = text(p, "name")?;
                let board = text(p, "board")?;
                let connector = text(p, "connector")?;
                let files = zipio::read_entries(&path(p, "project")?)?;
                let src = files.get("board.vfpcb").ok_or("the project has no board")?;
                let proj = viaform_pcb::from_vfpcb(std::str::from_utf8(src).map_err(|e| e.to_string())?).map_err(|e| format!("board.vfpcb: {e}"))?;
                let want = format!("connector.{connector}");
                let pins = viaform_pcb::compat::board_interfaces(&proj)
                    .into_iter()
                    .find_map(|(n, c)| match c {
                        Contract::Connector { pins, .. } if n == want => Some(pins),
                        _ => None,
                    })
                    .ok_or_else(|| format!("the board has no connector {connector}"))?;
                let doc = CableDoc {
                    ends: vec![
                        CableEnd { item: board.to_string(), connector: connector.to_string(), pins: pins.clone() },
                        CableEnd { item: String::new(), connector: connector.to_string(), pins },
                    ],
                };
                let item = Item {
                    id: id.clone(),
                    kind: ItemKind::Cable,
                    name: name.to_string(),
                    sources: vec![],
                    uses: vec![],
                    origin: None,
                    accepted: BTreeMap::new(),
                    manual: vec![],
                };
                let mut bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
                bytes.push(b'\n');
                self.pending_files.insert(format!("cables/{id}.json"), bytes);
                self.pending_items.insert(id.clone(), Some(item));
                Ok(json!({"item": id}))
            }
            "compat.accept" => {
                let id = text(p, "item")?;
                let name = text(p, "use")?;
                let cur = self.current.as_ref().ok_or("run compat.impact or compat.stage first")?;
                let item = cur.items.get(id).ok_or_else(|| format!("item {id:?} is not known"))?;
                let req = cur
                    .states
                    .get(id)
                    .and_then(|s| s.interfaces.iter().find(|i| i.role == Role::Requires && i.name == name))
                    .ok_or_else(|| format!("{id} has no requirement {name}"))?;
                let from = req.from.as_deref().ok_or_else(|| format!("{name} points at no item"))?;
                let want = req.want.as_deref().unwrap_or(&req.name);
                let sha = cur
                    .states
                    .get(from)
                    .and_then(|s| s.interfaces.iter().find(|i| i.role == Role::Provides && i.name == want))
                    .map(|i| i.contract.clone())
                    .ok_or_else(|| format!("{from} offers no {want}"))?;
                let contract = cur.contracts.get(&sha).cloned().ok_or_else(|| format!("contract {sha} not found"))?;
                let mut item = item.clone();
                item.accepted.insert(name.to_string(), sha.clone());
                self.pending_contracts.insert(sha.clone(), contract.clone());
                if let Some(c) = self.current.as_mut() {
                    c.contracts.insert(sha.clone(), contract);
                    c.items.insert(id.to_string(), item.clone());
                }
                self.pending_items.insert(id.to_string(), Some(item));
                Ok(json!({"accepted": sha}))
            }
            "compat.impact" => {
                let project = path(p, "project")?;
                let history = path(p, "history")?;
                let working = self.work(&project, Some(&history), cad)?;
                Ok(json!({"breaks": self.breaks(&history, &working)?}))
            }
            "compat.stage" => {
                let staging = path(p, "staging")?;
                let history = path(p, "history")?;
                let working = self.work(&staging, Some(&history), cad)?;
                let breaks = self.breaks(&history, &working)?;
                let keep = referenced(&working);
                let mut out = Snapshot::new();
                keep.write_files(&mut out);
                zipio::write_entries(&staging, &out, &OWNED)?;
                let states: Vec<&ItemState> = keep.states.values().collect();
                let reply = json!({"breaks": breaks, "states": states});
                self.pending_items.clear();
                self.pending_files.clear();
                self.pending_evidence.clear();
                self.pending_contracts.clear();
                self.current = Some(keep);
                Ok(reply)
            }
            "compat.record" => {
                let project = path(p, "project")?;
                let history = path(p, "history")?;
                let message = text(p, "message")?;
                let author = p.get("author").and_then(Value::as_str).unwrap_or("");
                let commit = record::record(&project, &history, message, author)?;
                Ok(json!({"commit": commit}))
            }
            "compat.tag" => {
                let store = Store::open(path(p, "history")?).map_err(|e| e.to_string())?;
                let tag = tag_version(&store, text(p, "item")?, text(p, "label")?, p.get("vref").and_then(Value::as_str))?;
                Ok(json!({"tag": tag}))
            }
            "compat.where_used" => {
                let history = path(p, "history")?;
                let (store, tl) = self.timeline(&history)?;
                let all = self.all_evidence(head_entries(&history)?.as_ref());
                let views = commit_views(store, all);
                Ok(query::where_used(&tl, &views, text(p, "item")?, text(p, "vref")?))
            }
            "compat.config" => {
                let history = path(p, "history")?;
                Ok(query::config(&self.working_view(&history)?, text(p, "root")?))
            }
            "compat.latest_good" => {
                let history = path(p, "history")?;
                let (store, tl) = self.timeline(&history)?;
                let all = self.all_evidence(head_entries(&history)?.as_ref());
                let views = commit_views(store, all);
                Ok(query::latest_good(&tl, &views, text(p, "root")?).unwrap_or(Value::Null))
            }
            "compat.graph" => {
                let history = path(p, "history")?;
                let depth = p.get("depth").and_then(Value::as_u64).unwrap_or(2) as usize;
                Ok(query::graph(&self.working_view(&history)?, text(p, "root")?, depth))
            }
            "compat.timeline" => {
                let history = path(p, "history")?;
                let item = text(p, "item")?;
                let (_, tl) = self.timeline(&history)?;
                let all = self.all_evidence(head_entries(&history)?.as_ref());
                let mut seen = std::collections::BTreeSet::new();
                let all: Vec<&Evidence> = all.iter().filter(|e| seen.insert(e.sha())).collect();
                let versions: Vec<Value> = tl
                    .versions
                    .get(item)
                    .map(|l| l.as_slice())
                    .unwrap_or(&[])
                    .iter()
                    .map(|v| {
                        let message = tl.commits.iter().find(|c| c.id == v.first_commit).map(|c| c.message.clone()).unwrap_or_default();
                        let mut checks: Vec<&Evidence> = all.iter().copied().filter(|e| e.inputs.contains(&v.vref)).collect();
                        checks.sort_by_key(|e| e.date);
                        json!({
                            "vref": v.vref, "label": v.label, "number": v.number, "commit": v.first_commit,
                            "date": v.date, "message": message, "tags": v.tags,
                            "checks": checks.iter().map(|e| json!({"check": e.check, "result": e.result, "date": e.date})).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                Ok(json!({"item": item, "versions": versions}))
            }
            "compat.evidence.add" => {
                let list = p.get("evidence").and_then(Value::as_array).ok_or("evidence is required")?;
                self.add_evidence(list)
            }
            "compat.verify" => {
                let project = path(p, "project")?;
                let history = path(p, "history")?;
                let mut cad = cad;
                self.work(&project, Some(&history), cad.as_deref_mut())?;
                let files = zipio::read_entries(&project)?;
                let bytes = files.get("assembly.json").ok_or("the project has no assembly")?;
                let doc = Assembly::from_json(&serde_json::from_slice(bytes).map_err(|e| format!("assembly.json: {e}"))?)?;
                let mut asm = Asm::new(doc)?;
                let params = json!({"include_adjacent": true});
                let reply = match cad {
                    Some(cad) => asm.call_with_cad("interference", &params, cad)?,
                    None => asm.call("interference", &params)?,
                };
                // A pair with a component no item stands for has nothing to record against.
                let list: Vec<Value> = reply["evidence"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|e| e["components"].as_array().into_iter().flatten().filter_map(Value::as_str).all(|c| self.components.contains_key(c)))
                    .cloned()
                    .collect();
                let added = self.add_evidence(&list)?;
                let view = self.working_view(&history)?;
                Ok(json!({"edges": viaform_compat::edges::edges_of(&view), "added": added["added"], "evidence": added["evidence"]}))
            }
            other => Err(format!("unknown compat op {other:?}")),
        }
    }
}

/// Builds the view of a commit from its id, with every evidence record known project wide.
fn commit_views(store: Option<Store>, all: Vec<Evidence>) -> impl Fn(&str) -> View {
    move |id: &str| {
        let Some(store) = &store else { return View::default() };
        match id.parse::<ObjectId>().ok().and_then(|oid| load_entries(store, &oid).ok()) {
            Some(e) => View::from_entries(&e, &all),
            None => View::default(),
        }
    }
}

const MAX_FIRMWARE_BYTES: u64 = 2 * 1024 * 1024;

/// The `*.rs` and `*.toml` files of a firmware crate folder, by path relative to it. Build
/// trees (`target/`), `.git/`, hidden folders, symlinks and files that are not UTF-8 are
/// skipped; more than 2 MB is refused.
fn read_firmware_folder(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut found: Vec<(String, PathBuf, u64)> = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
            let rel_path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if name != "target" {
                    stack.push((entry.path(), rel_path));
                }
            } else if meta.is_file() && (name.ends_with(".rs") || name.ends_with(".toml")) {
                found.push((rel_path, entry.path(), meta.len()));
            }
        }
    }
    let total: u64 = found.iter().map(|f| f.2).sum();
    if total > MAX_FIRMWARE_BYTES {
        let mb = total.div_ceil(1024 * 1024);
        return Err(format!("firmware folder too large ({mb} MB, at most 2 MB): pick the crate folder"));
    }
    let mut out = BTreeMap::new();
    for (rel, file, _) in found {
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if std::str::from_utf8(&bytes).is_ok() {
            out.insert(rel, bytes);
        }
    }
    if out.is_empty() {
        return Err(format!("{} holds no .rs or .toml files: pick the crate folder", root.display()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
