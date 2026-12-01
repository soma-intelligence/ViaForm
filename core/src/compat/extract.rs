//! Finds the items of a project and reads every item's interfaces from its source.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;
use solidcraft_engine::Session;
use viaform_compat::canon::{fingerprint, sha_hex};
use viaform_compat::fw::{firmware_interfaces, read_firmware};
use viaform_compat::manual::{cable_interfaces, manual_interfaces, CableDoc};
use viaform_compat::model::{slug, Interface, Item, ItemKind, ItemState, Origin, Role};
use viaform_compat::{Contract, Entries};
use viaform_history::Snapshot;

use crate::asm::compat::{assembly_interfaces, facts, facts_from_assembly, part_interfaces, CadFacts};
use crate::asm::Assembly;

const BOARD: &str = "board.vfpcb";
const ASSEMBLY: &str = "assembly.json";

fn read_assembly(files: &Snapshot) -> Option<Result<Assembly, String>> {
    let bytes = files.get(ASSEMBLY)?;
    Some(serde_json::from_slice(bytes).map_err(|e| format!("{ASSEMBLY}: {e}")).and_then(|v| Assembly::from_json(&v)))
}

fn blank(id: &str, kind: ItemKind, name: &str, sources: Vec<String>) -> Item {
    Item {
        id: id.to_string(),
        kind,
        name: name.to_string(),
        sources,
        uses: vec![],
        origin: None,
        accepted: BTreeMap::new(),
        manual: vec![],
    }
}

/// A free id near `base`: `base`, then `base-2`, `base-3`.
fn unique(base: &str, taken: &mut BTreeSet<String>) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while taken.contains(&id) {
        let suffix = format!("-{n}");
        let keep: String = base.chars().take(80 - suffix.len()).collect();
        id = format!("{keep}{suffix}");
        n += 1;
    }
    taken.insert(id.clone());
    id
}

/// The items a project holds that `known` does not: its board, its assembly, one part per
/// design body (or per component with no body but a proxy) and one bought item per part
/// reference. Ids are slugs, made unique by `-2`, `-3` in input order.
pub fn discover(files: &Snapshot, known: &BTreeMap<String, Item>) -> Vec<Item> {
    let mut taken: BTreeSet<String> = known.keys().cloned().collect();
    let mut have: BTreeSet<String> = known.values().flat_map(|i| i.sources.iter().cloned()).collect();
    let has_kind = |k: ItemKind| known.values().any(|i| i.kind == k);
    let asm = read_assembly(files).and_then(Result::ok);
    let asm_name = asm.as_ref().map(|a| if a.name.trim().is_empty() { "assembly".to_string() } else { a.name.clone() });
    let mut out = Vec::new();

    if files.get(BOARD).is_some_and(|b| !b.is_empty()) && !has_kind(ItemKind::Board) {
        let name = std::str::from_utf8(&files[BOARD])
            .ok()
            .and_then(|t| viaform_pcb::from_vfpcb(t).ok())
            .map(|p| p.name)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "board".to_string());
        let mut base = slug(&name);
        let asm_slug = asm_name.as_deref().map(slug);
        if taken.contains(&base) || asm_slug.as_deref() == Some(base.as_str()) {
            base = slug(&format!("{base}-board"));
        }
        let id = unique(&base, &mut taken);
        out.push(blank(&id, ItemKind::Board, &name, vec![]));
    }
    if let (Some(a), Some(name)) = (&asm, &asm_name) {
        if !has_kind(ItemKind::Assembly) {
            let id = unique(&slug(name), &mut taken);
            out.push(blank(&id, ItemKind::Assembly, name, vec![]));
        }
        for c in &a.components {
            if c.bodies.is_empty() {
                let source = format!("component:{}", c.id);
                if c.proxy.is_some() && have.insert(source.clone()) {
                    let name = if c.name.is_empty() { c.id.clone() } else { c.name.clone() };
                    let id = unique(&slug(&source), &mut taken);
                    out.push(blank(&id, ItemKind::Part, &name, vec![source]));
                }
            }
            for b in &c.bodies {
                let source = format!("body:{b}");
                if have.insert(source.clone()) {
                    let id = unique(&slug(b), &mut taken);
                    out.push(blank(&id, ItemKind::Part, b, vec![source]));
                }
            }
        }
        for c in &a.components {
            for p in &c.parts {
                if have.insert(p.part.clone()) {
                    let name = p.part.rsplit('/').next().unwrap_or(&p.part).to_string();
                    let id = unique(&slug(&p.part), &mut taken);
                    out.push(blank(&id, ItemKind::Bought, &name, vec![p.part.clone()]));
                }
            }
        }
    }
    out
}

struct Out {
    hash: String,
    ifaces: Vec<(Interface, Contract)>,
    extractor: String,
    error: Option<String>,
}

impl Out {
    fn ok(hash: String, ifaces: Vec<(Interface, Contract)>, extractor: &str) -> Out {
        Out { hash, ifaces, extractor: extractor.to_string(), error: None }
    }
    fn failed(hash: String, extractor: &str, error: String) -> Out {
        Out { hash, ifaces: vec![], extractor: extractor.to_string(), error: Some(error) }
    }
}

/// What the extractors share: the board, the assembly and the design facts, read once.
struct Ctx<'a> {
    files: &'a Snapshot,
    board: Option<Result<Vec<(String, Contract)>, String>>,
    board_id: Option<String>,
    asm: Option<Result<Assembly, String>>,
    asm_facts: Option<CadFacts>,
    cad_facts: Option<Result<CadFacts, String>>,
    /// Facts key to the item that holds it.
    owners: BTreeMap<String, String>,
    /// Assembly component id to the item that stands for it.
    comp_owner: BTreeMap<String, String>,
}

impl Ctx<'_> {
    fn owner(&self, f: &CadFacts, key: &str) -> Option<String> {
        if f.pcb_components.iter().any(|k| k == key) {
            return self.board_id.clone();
        }
        self.owners.get(key).cloned()
    }
}

/// Facts key (a body name, or `component:<id>`) to the item that holds it.
fn owners_of(items: &BTreeMap<String, Item>) -> BTreeMap<String, String> {
    let mut owners = BTreeMap::new();
    for i in items.values() {
        for s in &i.sources {
            owners.entry(s.strip_prefix("body:").unwrap_or(s).to_string()).or_insert_with(|| i.id.clone());
        }
    }
    owners
}

/// Assembly component id to the item that stands for it: the board for a component that
/// carries one, else the item made from `component:<id>`, else the item of its first body
/// that has one.
pub fn component_owners(a: &Assembly, items: &BTreeMap<String, Item>) -> BTreeMap<String, String> {
    let owners = owners_of(items);
    let board_id = items.values().find(|i| i.kind == ItemKind::Board).map(|i| i.id.clone());
    let mut out = BTreeMap::new();
    for c in &a.components {
        let owner = if c.pcb.is_some() {
            board_id.clone()
        } else {
            owners.get(&format!("component:{}", c.id)).cloned().or_else(|| c.bodies.iter().find_map(|b| owners.get(b).cloned()))
        };
        if let Some(o) = owner {
            out.insert(c.id.clone(), o);
        }
    }
    out
}

/// The component owners of the assembly held in `files`; empty when there is none.
pub fn component_owners_of(files: &Snapshot, items: &BTreeMap<String, Item>) -> BTreeMap<String, String> {
    match read_assembly(files) {
        Some(Ok(a)) => component_owners(&a, items),
        _ => BTreeMap::new(),
    }
}

fn lookup_in<'a>(item: &'a Item, contracts: &'a BTreeMap<String, Contract>) -> impl Fn(&str) -> Option<Contract> + 'a {
    move |name: &str| item.accepted.get(name).and_then(|s| contracts.get(s)).cloned()
}

fn extract_item(item: &Item, cx: &Ctx, contracts: &BTreeMap<String, Contract>) -> Out {
    let accepted = lookup_in(item, contracts);
    let mut out = match item.kind {
        ItemKind::Board => {
            let bytes = cx.files.get(BOARD).cloned().unwrap_or_default();
            let hash = sha_hex(&bytes);
            match &cx.board {
                Some(Ok(list)) => {
                    let ifaces = list
                        .iter()
                        .map(|(name, c)| {
                            let i = Interface {
                                item: item.id.clone(),
                                name: name.clone(),
                                role: Role::Provides,
                                contract: c.sha(),
                                from: None,
                                want: None,
                                origin: Origin::Extracted,
                            };
                            (i, c.clone())
                        })
                        .collect();
                    Out::ok(hash, ifaces, "board/1")
                }
                Some(Err(e)) => Out::failed(hash, "board/1", e.clone()),
                None => Out::failed(hash, "board/1", "the project has no board".into()),
            }
        }
        ItemKind::Assembly => {
            let hash = sha_hex(cx.files.get(ASSEMBLY).map(Vec::as_slice).unwrap_or_default());
            match &cx.asm {
                Some(Ok(a)) => {
                    let owner = |k: &str| k.strip_prefix("component:").and_then(|id| cx.comp_owner.get(id)).cloned();
                    Out::ok(hash, assembly_interfaces(item, a, &owner, &accepted), "assembly/1")
                }
                Some(Err(e)) => Out::failed(hash, "assembly/1", e.clone()),
                None => Out::failed(hash, "assembly/1", "the project has no assembly".into()),
            }
        }
        ItemKind::Part => {
            let hash = fingerprint(&json!({"sources": item.sources}));
            let needs_design = item.sources.iter().any(|s| s.starts_with("body:"));
            if item.sources.is_empty() {
                Out::failed(hash, "part/1", "the item has no body or component".into())
            } else if let Some(Err(e)) = &cx.asm {
                Out::failed(hash, "part/1", e.clone())
            } else if cx.asm.is_none() {
                Out::failed(hash, "part/1", "the project has no assembly".into())
            } else {
                let facts: Result<&CadFacts, String> = match &cx.cad_facts {
                    Some(Ok(f)) => Ok(f),
                    Some(Err(e)) if needs_design => Err(e.clone()),
                    None if needs_design => Err("the design is not open".into()),
                    _ => cx.asm_facts.as_ref().ok_or_else(|| "the project has no assembly".to_string()),
                };
                match facts {
                    Ok(f) => {
                        let owner = |k: &str| cx.owner(f, k);
                        let (h, ifaces) = part_interfaces(item, f, &owner, &accepted);
                        Out::ok(h, ifaces, "part/1")
                    }
                    Err(e) => Out::failed(hash, "part/1", e),
                }
            }
        }
        ItemKind::Firmware => extract_firmware(item, cx.files, &accepted),
        ItemKind::Cable => {
            let path = format!("cables/{}.json", item.id);
            match cx.files.get(&path) {
                None => Out::failed(sha_hex(b""), "cable/1", format!("{path} is missing")),
                Some(bytes) => {
                    let hash = sha_hex(bytes);
                    match serde_json::from_slice::<CableDoc>(bytes) {
                        Err(e) => Out::failed(hash, "cable/1", format!("{path}: {e}")),
                        Ok(doc) => {
                            // A repeated connector keeps one accepted contract per end, named
                            // `end.<i>.connector.<c>`; the first one found answers for the
                            // connector's own name.
                            let by_end = |name: &str| {
                                accepted(name).or_else(|| {
                                    let tail = format!(".{name}");
                                    item.accepted
                                        .iter()
                                        .find(|(k, _)| k.starts_with("end.") && k.ends_with(&tail))
                                        .and_then(|(_, sha)| contracts.get(sha))
                                        .cloned()
                                })
                            };
                            Out::ok(hash, cable_interfaces(item, &doc, &by_end), "cable/1")
                        }
                    }
                }
            }
        }
        ItemKind::Bought => {
            let hash = fingerprint(&serde_json::to_value(item).unwrap_or(serde_json::Value::Null));
            Out::ok(hash, vec![], "bought/1")
        }
    };
    if out.error.is_none() {
        out.ifaces.extend(manual_interfaces(item));
    }
    out
}

fn extract_firmware(item: &Item, files: &Snapshot, accepted: &dyn Fn(&str) -> Option<Contract>) -> Out {
    let prefix = format!("firmware/{}/", item.id);
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut hashes: BTreeMap<String, String> = BTreeMap::new();
    for (path, bytes) in files.iter().filter(|(p, _)| p.starts_with(&prefix)) {
        let rel = &path[prefix.len()..];
        if !(rel.ends_with(".rs") || rel.ends_with(".toml")) {
            continue;
        }
        if let Ok(t) = std::str::from_utf8(bytes) {
            texts.insert(rel.to_string(), t.to_string());
            hashes.insert(rel.to_string(), sha_hex(bytes));
        }
    }
    let hash = fingerprint(&json!(hashes));
    if texts.is_empty() {
        return Out::failed(sha_hex(b""), "firmware/1", "no firmware source imported".into());
    }
    let facts = match read_firmware(&texts) {
        Ok(f) => f,
        Err(e) => return Out::failed(hash, "firmware/1", e),
    };
    // Several binaries in one folder (hk_md and hk_hub) are read together: where two bind the
    // same pin the first file in path order wins. The item keeps going and says so.
    let bins: Vec<&str> = texts
        .keys()
        .filter(|p| (p.starts_with("src/bin/") && p.ends_with(".rs")) || p.as_str() == "src/main.rs")
        .map(String::as_str)
        .collect();
    let extractor = if bins.len() > 1 {
        format!("firmware/1; {} binaries share one pin map, first file wins: {}", bins.len(), bins.join(", "))
    } else {
        "firmware/1".to_string()
    };
    Out::ok(hash, firmware_interfaces(item, &facts, accepted), &extractor)
}

fn state_of(item: &Item, o: Out, contracts: &mut BTreeMap<String, Contract>) -> ItemState {
    let mut interfaces = Vec::new();
    for (i, c) in o.ifaces {
        contracts.insert(c.sha(), c);
        interfaces.push(i);
    }
    ItemState { item: item.id.clone(), source_hash: o.hash, interfaces, error: o.error, extractor: o.extractor }
}

/// One state per item of `prior`, read from `files` (the project's entries) and the firmware
/// and cable files of `prior`. A failing extractor gives that item an `error` and no
/// interfaces; the others go on. A requirement with no accepted contract gets the provider's
/// current one accepted, stored in the item and in `contracts`.
/// The CAD facts of the last extraction, kept for as long as the design and the assembly are
/// the same: measuring the bodies takes the CAD session for the whole run, and a check that
/// records evidence extracts the project first. The key is the open design (`uid`), its
/// revision (every document change moves it) and the bytes of `assembly.json`; it is taken
/// after the measure, which leaves the design as it found it.
#[derive(Default)]
pub struct FactsCache {
    key: Option<(u64, u64, String)>,
    value: Option<Result<CadFacts, String>>,
    /// How many times the design was measured (the tests watch that an unchanged design is not).
    pub runs: usize,
}

impl FactsCache {
    fn facts(&mut self, cad: &mut Session, asm: &Assembly, asm_bytes: Option<&Vec<u8>>) -> Result<CadFacts, String> {
        let digest = asm_bytes.map(|b| sha_hex(b)).unwrap_or_default();
        if let (Some((uid, rev, d)), Some(v)) = (&self.key, &self.value) {
            if (*uid, *rev, d.as_str()) == (cad.uid, cad.revision, digest.as_str()) {
                return v.clone();
            }
        }
        self.runs += 1;
        let v = facts(cad, asm);
        self.key = Some((cad.uid, cad.revision, digest));
        self.value = Some(v.clone());
        v
    }
}

pub fn extract_all(files: &Snapshot, prior: &Entries, cad: Option<&mut Session>, cache: &mut FactsCache) -> Entries {
    // Firmware and cable files come from `prior` alone: a copy left in the project zip may
    // hold a file the user has since removed from the source folder.
    let mut all = files.clone();
    all.retain(|p, _| !(p.starts_with("firmware/") || p.starts_with("cables/")));
    for (p, b) in &prior.files {
        all.insert(p.clone(), b.clone());
    }
    let mut items = prior.items.clone();
    let mut contracts = prior.contracts.clone();

    let board = items.values().any(|i| i.kind == ItemKind::Board).then(|| {
        let text = all.get(BOARD).filter(|b| !b.is_empty()).ok_or_else(|| "the project has no board".to_string())?;
        let text = std::str::from_utf8(text).map_err(|e| format!("{BOARD}: {e}"))?;
        let p = viaform_pcb::from_vfpcb(text).map_err(|e| format!("{BOARD}: {e}"))?;
        Ok(viaform_pcb::compat::board_interfaces(&p))
    });
    let board_id = items.values().find(|i| i.kind == ItemKind::Board).map(|i| i.id.clone());
    let asm = read_assembly(&all);
    let (mut asm_facts, mut cad_facts) = (None, None);
    let owners = owners_of(&items);
    let mut comp_owner = BTreeMap::new();
    if let Some(Ok(a)) = &asm {
        asm_facts = Some(facts_from_assembly(a));
        if items.values().any(|i| i.kind == ItemKind::Part) {
            if let Some(c) = cad {
                cad_facts = Some(cache.facts(c, a, all.get(ASSEMBLY)));
            }
        }
        comp_owner = component_owners(a, &items);
    }
    let cx = Ctx { files: &all, board, board_id, asm, asm_facts, cad_facts, owners, comp_owner };

    let mut states: BTreeMap<String, ItemState> = BTreeMap::new();
    for item in items.values() {
        let o = extract_item(item, &cx, &contracts);
        states.insert(item.id.clone(), state_of(item, o, &mut contracts));
    }

    // Accept the provider's current contract for every requirement that has none yet.
    let mut accepts: Vec<(String, String, String)> = Vec::new();
    for (id, st) in &states {
        for r in st.interfaces.iter().filter(|i| i.role == Role::Requires) {
            let Some(from) = &r.from else { continue };
            if items[id].accepted.contains_key(&r.name) {
                continue;
            }
            let want = r.want.as_deref().unwrap_or(&r.name);
            let provided = states
                .get(from)
                .filter(|p| p.error.is_none())
                .and_then(|p| p.interfaces.iter().find(|i| i.role == Role::Provides && i.name == want));
            if let Some(p) = provided {
                accepts.push((id.clone(), r.name.clone(), p.contract.clone()));
            }
        }
    }
    let mut changed = BTreeSet::new();
    for (id, name, sha) in accepts {
        if let Some(it) = items.get_mut(&id) {
            it.accepted.insert(name, sha);
            changed.insert(id);
        }
    }
    for id in &changed {
        let o = extract_item(&items[id], &cx, &contracts);
        let st = state_of(&items[id], o, &mut contracts);
        states.insert(id.clone(), st);
    }

    let mut out = Entries { items, states, contracts, evidence: prior.evidence.clone(), files: Snapshot::new() };
    for (path, bytes) in all {
        let owned = out.items.keys().any(|id| path.starts_with(&format!("firmware/{id}/")) || path == format!("cables/{id}.json"));
        if owned {
            out.files.insert(path, bytes);
        }
    }
    out
}
