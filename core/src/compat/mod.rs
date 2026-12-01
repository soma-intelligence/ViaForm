//! The compatibility graph inside a ViaForm window: which items a project holds, what each
//! one provides and requires, how that moved over the saves, and the stage that writes it into
//! the `.viaform` file. The data model and the matching live in `viaform-compat`; this module
//! reads the project, drives the extractors and answers the engine ops.
//!
//! Every Save of a project goes `compat.stage` (extract, write the compat entries into the
//! staging file), `finish_save` (with `drop` naming `OWNED` only when the stage ran),
//! `compat.saved` (the pending edits are in the file now), then `compat.record` (one history
//! commit, none when nothing changed).
//!
//! The state belongs to one project file. The extraction always starts from that file's own
//! compat entries plus the pending edits, never from another project or from the history: a
//! call that names another project starts from nothing (`bind`), and `compat.reset` clears it.

pub mod extract;
pub mod record;
pub mod zipio;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use solidcraft_engine::Session;
use viaform_compat::edges::View;
use viaform_compat::entries::{CABLES, FIRMWARE, ITEMS, OWNED};
use viaform_compat::graph::{load_entries, load_view_entries, tag_version, timeline, Timeline};
use viaform_compat::manual::{CableDoc, CableEnd};
use viaform_compat::model::{check_item_id, Evidence, Item, ItemKind, ItemState, Origin, Outcome, Role};
use viaform_compat::query::{self, Break};
use viaform_compat::{Contract, Entries};
use viaform_history::{ObjectId, Snapshot, Store};

use crate::asm::{Asm, Assembly};

/// One window's compat state: the edits not yet saved, and what the last extraction found.
#[derive(Default)]
pub struct Compat {
    /// The project file this state belongs to; `None` before any call named one.
    project: Option<PathBuf>,
    /// Item edits waiting for the next save; `None` removes the item. They stay until
    /// `compat.saved` says a staged save reached the file, so a cancelled or failed save
    /// keeps them.
    pub pending_items: BTreeMap<String, Option<Item>>,
    /// Firmware and cable files waiting for the next stage, by path in the project.
    pub pending_files: Snapshot,
    pub pending_evidence: Vec<Evidence>,
    /// The entries of the last extraction (the working copy), pending edits included.
    pub current: Option<Entries>,
    /// Contracts accepted since the last save.
    pending_contracts: BTreeMap<String, Contract>,
    /// The pending evidence the last stage wrote, by sha: `compat.saved` clears only these, so
    /// evidence added while the save asks waits for the next one.
    staged_evidence: Vec<String>,
    /// Assembly component id to the item that stands for it, from the last extraction.
    components: BTreeMap<String, String>,
    /// The CAD facts of the last extraction, reused while the design stays the same.
    pub facts: extract::FactsCache,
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

/// The compat entries a project file holds; none for a file without any.
fn seed(files: &Snapshot) -> Result<Entries, String> {
    if has_compat(files) {
        Entries::from_files(files)
    } else {
        Ok(Entries::default())
    }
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
    /// Points the state at `project`. A state that belonged to another project file starts
    /// from nothing: its items, pending edits and extraction never reach this one.
    fn bind(&mut self, project: &Path) {
        if self.project.as_deref().is_some_and(|p| p != project) {
            *self = Compat::default();
        }
        self.project = Some(project.to_path_buf());
    }

    /// The entries the next extraction starts from: `seed` (the project file's own compat
    /// entries), then the pending edits.
    fn base(&self, seed: Entries) -> Entries {
        let mut e = seed;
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
        e
    }

    /// Extracts the project file, starting from its own compat entries, and remembers the
    /// result as the working copy.
    fn work(&mut self, project: &Path, cad: Option<&mut Session>) -> Result<Entries, String> {
        self.bind(project);
        let files = zipio::read_entries(project)?;
        let start = seed(&files)?;
        Ok(self.work_from(&files, start, cad))
    }

    fn work_from(&mut self, files: &Snapshot, start: Entries, cad: Option<&mut Session>) -> Entries {
        let prior = self.base(start);
        let ext = extract::extract_all(files, &prior, cad, &mut self.facts);
        self.components = extract::component_owners_of(files, &ext.items);
        self.current = Some(ext.clone());
        ext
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

    /// Adds evidence entries: `{check, items | components, result | checks, numbers?}`, each
    /// pinned to the versions in `states` (what the check ran on). An entry with `checks` (a
    /// `pcb.checks` reply) takes its result and numbers from it.
    fn add_evidence(&mut self, list: &[Value], states: &BTreeMap<String, ItemState>, components: &BTreeMap<String, String>) -> Result<Value, String> {
        let mut made = Vec::new();
        let mut skipped = Vec::new();
        'entries: for (n, e) in list.iter().enumerate() {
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
            // A component no item stands for has nothing to record against: the entry is
            // skipped, the others of the batch go on.
            for c in e.get("components").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                match components.get(c) {
                    Some(id) => items.push(id.clone()),
                    None => {
                        skipped.push(n);
                        continue 'entries;
                    }
                }
            }
            let mut inputs = Vec::new();
            for id in &items {
                let st = states.get(id).ok_or_else(|| format!("item {id:?} has no version yet"))?;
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
        Ok(json!({"added": shas.len(), "evidence": shas, "skipped": skipped}))
    }

    pub fn call(&mut self, op: &str, p: &Value, cad: Option<&mut Session>) -> Result<Value, String> {
        match op {
            "compat.items" => {
                let history = path(p, "history")?;
                let project = p.get("project").and_then(Value::as_str).map(PathBuf::from);
                let (_, tl) = self.timeline(&history)?;
                let working = match &project {
                    Some(pr) => Some(self.work(pr, cad)?),
                    None => self.current.clone(),
                };
                let head = head_entries(&history)?;
                let all = self.all_evidence(head.as_ref());
                let view = working.as_ref().map(|w| View::from_entries(w, &all));
                Ok(query::items(&tl, view.as_ref()))
            }
            "compat.broken" => {
                // The requirements Accept can fix per item, from the last extraction (no extraction).
                let history = path(p, "history")?;
                Ok(json!(query::broken_requirements(&self.working_view(&history)?)))
            }
            "compat.discover" => {
                let project = path(p, "project")?;
                self.bind(&project);
                let files = zipio::read_entries(&project)?;
                let known = self.base(seed(&files)?).items;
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
                let project = path(p, "project")?;
                self.bind(&project);
                let files = zipio::read_entries(&project)?;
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
                // A broken edge that accepting cannot fix is refused with what to do instead: a
                // failed check, a provider that is gone, or a requirement measured on the item
                // itself (a part to part joint), which never reads what was accepted.
                let view = View::from_entries(cur, &self.pending_evidence);
                let cause = viaform_compat::edges::edges_of(&view).into_iter().find(|e| e.requirer_item == id && e.interface == name).and_then(|e| e.cause);
                match cause {
                    Some("evidence") => return Err(format!("{id} {name}: the last check of these versions failed; fix it and run the check again")),
                    Some("missing") => return Err(format!("{id} {name}: {from} no longer offers {want}")),
                    Some(_) if req.origin == Origin::Extracted => {
                        return Err(format!("{id} {name} is measured on the {} itself: change it to match", viaform_compat::compare::kind_word(item.kind)))
                    }
                    _ => {}
                }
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
                let working = self.work(&project, cad)?;
                Ok(json!({"breaks": self.breaks(&history, &working)?}))
            }
            "compat.stage" => {
                // `source` is the project the save came from (absent for a new or plain design).
                // The stage starts from its compat entries, or from the staging file's when a
                // caller staged into the project itself, never from another project's state.
                let staging = path(p, "staging")?;
                let history = path(p, "history")?;
                let source = p.get("source").and_then(Value::as_str).map(PathBuf::from);
                // Backstop for a window that moved to another file without a reset: the state
                // follows `source`, and a save with no source (a plain design) takes no edit of
                // the project the state belonged to.
                match source.as_deref() {
                    Some(src) => self.bind(src),
                    None if self.project.as_deref().is_some_and(|p| p != staging) => *self = Compat::default(),
                    None => {}
                }
                let files = zipio::read_entries(&staging)?;
                let start = if has_compat(&files) {
                    seed(&files)?
                } else if let Some(src) = source.as_deref().filter(|s| s.exists()) {
                    seed(&zipio::read_entries(src)?)?
                } else {
                    Entries::default()
                };
                // Every item the file held must come through unless a pending edit removed it.
                let expected: Vec<String> = start.items.keys().filter(|id| !matches!(self.pending_items.get(*id), Some(None))).cloned().collect();
                let working = self.work_from(&files, start, cad);
                if let Some(lost) = expected.iter().find(|id| !working.items.contains_key(*id)) {
                    return Err(format!("the compat stage lost item {lost}: the save keeps the project's entries"));
                }
                let breaks = self.breaks(&history, &working)?;
                let keep = referenced(&working);
                let mut out = Snapshot::new();
                keep.write_files(&mut out);
                zipio::write_entries(&staging, &out, &OWNED)?;
                let states: Vec<&ItemState> = keep.states.values().collect();
                let reply = json!({"breaks": breaks, "states": states});
                // The pending edits stay until `compat.saved`: the save may still be cancelled.
                // A pending item takes what this stage accepted for it, with the contracts of
                // those accepts, so a later stage does not go back to the item as it was before
                // its first stage, nor point at a contract no file holds.
                for (id, item) in self.pending_items.iter_mut() {
                    if let (Some(i), Some(staged)) = (item.as_mut(), keep.items.get(id)) {
                        *i = staged.clone();
                        for sha in staged.accepted.values() {
                            if let Some(c) = keep.contracts.get(sha) {
                                self.pending_contracts.insert(sha.clone(), c.clone());
                            }
                        }
                    }
                }
                self.staged_evidence = self.pending_evidence.iter().map(Evidence::sha).collect();
                self.current = Some(keep);
                Ok(reply)
            }
            "compat.saved" => {
                // A save reached `project`. With `staged`, the file holds the pending edits now;
                // without (the stage failed or did not run), they wait for the next save.
                let project = path(p, "project")?;
                if p.get("staged").and_then(Value::as_bool).unwrap_or(false) {
                    self.pending_items.clear();
                    self.pending_files.clear();
                    let staged = std::mem::take(&mut self.staged_evidence);
                    self.pending_evidence.retain(|e| !staged.contains(&e.sha()));
                    self.pending_contracts.clear();
                }
                // Save As moves the state with the window: nothing is reset.
                self.project = Some(project);
                Ok(json!({"saved": true}))
            }
            "compat.reset" => {
                *self = Compat::default();
                Ok(json!({"reset": true}))
            }
            "compat.uses" => {
                // The board pinouts a firmware item can use, and the ones it uses.
                let id = text(p, "item")?;
                let cur = self.current.as_ref().ok_or("run compat.items with the project first")?;
                let item = self.pending_items.get(id).cloned().flatten().or_else(|| cur.items.get(id).cloned()).ok_or_else(|| format!("item {id:?} is not known"))?;
                let choices: Vec<Value> = cur
                    .items
                    .values()
                    .filter(|i| i.kind == ItemKind::Board)
                    .flat_map(|b| {
                        cur.states.get(&b.id).into_iter().flat_map(|s| s.interfaces.iter()).filter(|i| i.role == Role::Provides && i.name.starts_with("pinout.")).map(|i| json!({"item": b.id, "interface": i.name}))
                    })
                    .collect();
                Ok(json!({"uses": item.uses, "choices": choices}))
            }
            "compat.uses.set" => {
                // Replaces what an item uses (`[{item, interface}]`); the rest of the item stays.
                let id = text(p, "item")?;
                let uses: Vec<viaform_compat::model::Use> = serde_json::from_value(p.get("uses").cloned().unwrap_or(Value::Null)).map_err(|e| format!("uses: {e}"))?;
                let cur = self.current.as_ref();
                let mut item = self.pending_items.get(id).cloned().flatten().or_else(|| cur.and_then(|c| c.items.get(id).cloned())).ok_or_else(|| format!("item {id:?} is not known"))?;
                if item.kind != ItemKind::Firmware {
                    return Err(format!("item {id:?} is not a firmware item, so it uses no board"));
                }
                for u in &uses {
                    let board = self.pending_items.get(&u.item).cloned().unwrap_or_else(|| cur.and_then(|c| c.items.get(&u.item).cloned()));
                    let Some(board) = board else { return Err(format!("item {:?} is not known", u.item)) };
                    if board.kind != ItemKind::Board {
                        return Err(format!("item {:?} is not a board: firmware uses a board pinout", u.item));
                    }
                    // The board must offer the interface the firmware would require of it.
                    let provides = cur.and_then(|c| c.states.get(&u.item)).is_some_and(|s| s.interfaces.iter().any(|i| i.role == Role::Provides && i.name == u.interface));
                    if !provides {
                        return Err(format!("board {:?} offers no {:?}: pick one of its pinouts", u.item, u.interface));
                    }
                }
                item.uses = uses;
                self.pending_items.insert(id.to_string(), Some(item));
                Ok(json!({"item": id}))
            }
            "compat.record" => {
                let project = path(p, "project")?;
                let history = path(p, "history")?;
                let message = text(p, "message")?;
                let author = p.get("author").and_then(Value::as_str).unwrap_or("");
                let commit = record::record(&project, &history, message, author)?;
                Ok(json!({"commit": commit}))
            }
            "compat.history.adopt" => {
                // Save As: the source's history for the destination (see `record::adopt_history`).
                let a = record::adopt_history(&path(p, "from")?, &path(p, "to")?, p.get("replace").and_then(Value::as_bool).unwrap_or(false))?;
                Ok(json!({"copied": a.copied, "backup": a.backup}))
            }
            "compat.history.settle" => {
                let adopted = record::Adopted { copied: p.get("copied").and_then(Value::as_bool).unwrap_or(false), backup: p.get("backup").and_then(Value::as_str).map(PathBuf::from) };
                record::settle_history(&path(p, "to")?, &adopted, p.get("ok").and_then(Value::as_bool).unwrap_or(false))?;
                Ok(json!({"settled": true}))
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
                let views = commit_views(store, all, &history);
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
                let views = commit_views(store, all, &history);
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
                // Pinned to what the check ran on. With `project` and `versions: "file"` (a check
                // of the saved file, Make), the versions the file records; with `project` alone
                // (a check of the live design), a fresh extraction of the project with the open
                // design; without a project, the last extraction.
                let list = p.get("evidence").and_then(Value::as_array).ok_or("evidence is required")?;
                let project = p.get("project").and_then(Value::as_str).map(PathBuf::from);
                match (&project, p.get("versions").and_then(Value::as_str)) {
                    (Some(pr), Some("file")) => {
                        self.bind(pr);
                        let files = zipio::read_entries(pr)?;
                        let saved = seed(&files)?;
                        let components = extract::component_owners_of(&files, &saved.items);
                        self.add_evidence(list, &saved.states, &components)
                    }
                    (Some(_), Some(other)) if other != "live" => Err(format!("versions must be \"live\" or \"file\", not {other:?}")),
                    (Some(pr), _) => {
                        let working = self.work(pr, cad)?;
                        let components = self.components.clone();
                        self.add_evidence(list, &working.states, &components)
                    }
                    (None, _) => {
                        let cur = self.current.as_ref().ok_or("run compat.impact or compat.stage first")?;
                        let (states, components) = (cur.states.clone(), self.components.clone());
                        self.add_evidence(list, &states, &components)
                    }
                }
            }
            "compat.verify" => {
                let project = path(p, "project")?;
                let history = path(p, "history")?;
                let mut cad = cad;
                self.work(&project, cad.as_deref_mut())?;
                let files = zipio::read_entries(&project)?;
                let bytes = files.get("assembly.json").ok_or("the project has no assembly")?;
                let doc = Assembly::from_json(&serde_json::from_slice(bytes).map_err(|e| format!("assembly.json: {e}"))?)?;
                let mut asm = Asm::new(doc)?;
                let params = json!({"include_adjacent": true});
                let reply = match cad {
                    Some(cad) => asm.call_with_cad("interference", &params, cad)?,
                    None => asm.call("interference", &params)?,
                };
                // A pair with a component no item stands for is skipped by `add_evidence`.
                let list: Vec<Value> = reply["evidence"].as_array().cloned().unwrap_or_default();
                let (states, components) = (self.current.as_ref().map(|c| c.states.clone()).unwrap_or_default(), self.components.clone());
                let added = self.add_evidence(&list, &states, &components)?;
                let view = self.working_view(&history)?;
                Ok(json!({"edges": viaform_compat::edges::edges_of(&view), "added": added["added"], "evidence": added["evidence"]}))
            }
            other => Err(format!("unknown compat op {other:?}")),
        }
    }
}

/// Builds the view of a commit from its id, with every evidence record known project wide.
/// Each commit's entries come from `<history parent>/compat-cache/views` when present.
fn commit_views(store: Option<Store>, all: Vec<Evidence>, history: &Path) -> impl Fn(&str) -> View {
    let cache = history.parent().map(|d| d.join("compat-cache"));
    move |id: &str| {
        let Some(store) = &store else { return View::default() };
        match id.parse::<ObjectId>().ok().and_then(|oid| load_view_entries(store, &oid, cache.as_deref()).ok()) {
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
