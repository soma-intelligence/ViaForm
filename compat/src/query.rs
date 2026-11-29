//! The graph queries the engine answers.

use crate::edges::{edges_of, Edge, EdgeState, View};
use crate::graph::Timeline;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// An edge that is broken now and was not broken before.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Break {
    pub requirer: String,
    pub provider: String,
    pub interface: String,
    pub reason: String,
}

/// Higher is worse.
fn rank(s: EdgeState) -> u8 {
    match s {
        EdgeState::Verified => 0,
        EdgeState::Compatible => 1,
        EdgeState::Unknown => 2,
        EdgeState::Broken => 3,
    }
}

fn head_commit(t: &Timeline) -> Option<&crate::graph::CommitView> {
    t.commits.last()
}

/// Every item the project holds now, with its versions: the working copy's items, or HEAD's
/// without one. An item removed from the project is not listed (its versions stay in the
/// timeline). With the working copy, `dirty` and `worst` are filled from it; without it,
/// nothing is dirty and `worst` is `unknown` (no edges were computed).
pub fn items(t: &Timeline, working: Option<&View>) -> Value {
    let ids: BTreeSet<&String> = match working {
        Some(w) => w.items.keys().collect(),
        None => head_commit(t).map(|h| h.items.keys().collect()).unwrap_or_default(),
    };
    let edges = working.map(edges_of).unwrap_or_default();
    let broken = broken_requirements_in(&edges);
    let head = head_commit(t);
    let list: Vec<Value> = ids
        .into_iter()
        .map(|id| {
            let versions = t.versions.get(id).map(Vec::as_slice).unwrap_or(&[]);
            let current = head.and_then(|h| h.items.get(id));
            let cur = current.and_then(|c| versions.iter().find(|v| &v.vref == c));
            let dirty = match (working, cur) {
                (Some(w), Some(c)) => w.states.get(id).map(|s| s.source_hash != c.source_hash).unwrap_or(true),
                (Some(w), None) => w.states.contains_key(id),
                (None, _) => false,
            };
            let worst = match working {
                Some(_) => edges
                    .iter()
                    .filter(|e| &e.requirer_item == id)
                    .map(|e| e.state)
                    .max_by_key(|s| rank(*s))
                    .unwrap_or(EdgeState::Compatible),
                None => EdgeState::Unknown,
            };
            let (kind, name) = match (t.meta.get(id), working.and_then(|w| w.items.get(id))) {
                (_, Some(i)) => (json!(i.kind), i.name.clone()),
                (Some(m), None) => (json!(m.kind), m.name.clone()),
                (None, None) => (Value::Null, id.clone()),
            };
            json!({
                "id": id,
                "kind": kind,
                "name": name,
                "current": current,
                "label": cur.map(|c| c.label.clone()).unwrap_or_else(|| "new".to_string()),
                "number": cur.map(|c| c.number).unwrap_or(0),
                "dirty": dirty,
                "worst": worst,
                "broken_requirements": broken.get(id).cloned().unwrap_or_default(),
                "versions": versions.iter().map(|v| json!({
                    "vref": v.vref, "label": v.label, "number": v.number,
                    "commit": v.first_commit, "date": v.date, "tags": v.tags,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Value::Array(list)
}

/// The requirements Accept can fix, per requirer item: the broken edges flagged `acceptable`,
/// in edge order (what a depth 1 graph of the item lists).
fn broken_requirements_in(edges: &[crate::edges::Edge]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in edges.iter().filter(|e| e.state == EdgeState::Broken && e.acceptable) {
        out.entry(e.requirer_item.clone()).or_default().push(e.interface.clone());
    }
    out
}

/// `broken_requirements_in` over a view (the `compat.broken` op).
pub fn broken_requirements(v: &View) -> BTreeMap<String, Vec<String>> {
    broken_requirements_in(&edges_of(v))
}

/// Who requires `vref` of `item`, and which tagged configurations hold that version.
/// `views` builds the view of a commit from its id.
pub fn where_used(t: &Timeline, views: &dyn Fn(&str) -> View, item: &str, vref: &str) -> Value {
    // (requirer item, interface) -> requirer vrefs
    let mut used: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut holding: Vec<&str> = Vec::new();
    for c in t.commits.iter().filter(|c| c.items.get(item).map(String::as_str) == Some(vref)) {
        holding.push(&c.id);
        for e in edges_of(&views(&c.id)) {
            if e.provider.as_deref() == Some(vref) {
                used.entry((e.requirer_item, e.interface)).or_default().insert(e.requirer);
            }
        }
    }
    let used_by: Vec<Value> = used
        .iter()
        .map(|((it, iface), vrefs)| json!({"item": it, "vrefs": vrefs, "interface": iface}))
        .collect();
    // A tag on a requirer counts when its tagged commit holds this version of `item`.
    let requirers: BTreeSet<&String> = used.keys().map(|(r, _)| r).collect();
    let configurations: Vec<Value> = t
        .tagged
        .iter()
        .filter(|g| requirers.contains(&g.item))
        .filter(|g| t.commits.iter().any(|c| c.id == g.commit && c.items.get(item).map(String::as_str) == Some(vref)))
        .map(|g| json!({"root": g.item, "tag": g.label, "commit": g.commit}))
        .collect();
    json!({"used_by": used_by, "configurations": configurations})
}

/// Edges broken in `working` that were not broken at `head`, sorted. `item` keeps the edges
/// the item requires or provides.
pub fn impact(head: &View, working: &View, item: Option<&str>) -> Vec<Break> {
    type Key = (String, String, String);
    let key = |e: &Edge| -> Key {
        (e.requirer_item.clone(), e.provider_item.clone().unwrap_or_default(), e.interface.clone())
    };
    let before: BTreeSet<Key> = edges_of(head).iter().filter(|e| e.state == EdgeState::Broken).map(key).collect();
    let mut out: Vec<Break> = edges_of(working)
        .into_iter()
        .filter(|e| e.state == EdgeState::Broken && !before.contains(&key(e)))
        .filter(|e| item.is_none_or(|i| e.requirer_item == i || e.provider_item.as_deref() == Some(i)))
        .map(|e| Break {
            provider: e.provider_item.clone().unwrap_or_default(),
            requirer: e.requirer_item,
            interface: e.interface,
            reason: e.reason.unwrap_or_default(),
        })
        .collect();
    out.sort_by(|a, b| (&a.requirer, &a.provider, &a.interface).cmp(&(&b.requirer, &b.provider, &b.interface)));
    out
}

/// The items reached from `root` through `from` links, root first.
fn reached(v: &View, root: &str) -> Vec<String> {
    let mut seen = vec![root.to_string()];
    let mut i = 0;
    while i < seen.len() {
        if let Some(s) = v.states.get(&seen[i]) {
            for r in s.interfaces.iter().filter(|x| x.role == crate::model::Role::Requires) {
                if let Some(f) = &r.from {
                    if v.states.contains_key(f) && !seen.contains(f) {
                        seen.push(f.clone());
                    }
                }
            }
        }
        i += 1;
    }
    seen
}

fn config_edges(v: &View, root: &str) -> Option<(Vec<String>, Vec<Edge>)> {
    if !v.states.contains_key(root) {
        return None;
    }
    let set = reached(v, root);
    let edges = edges_of(v).into_iter().filter(|e| set.contains(&e.requirer_item)).collect();
    Some((set, edges))
}

/// Whether a configuration is whole: every requirement reached from `root` matches.
pub fn config(v: &View, root: &str) -> Value {
    match config_edges(v, root) {
        Some((_, edges)) => {
            let whole = edges.iter().all(|e| matches!(e.state, EdgeState::Verified | EdgeState::Compatible));
            json!({"root": root, "whole": whole, "interfaces": edges})
        }
        None => json!({"root": root, "whole": false, "interfaces": []}),
    }
}

/// The newest commit whose configuration of `root` has every edge verified.
pub fn latest_good(t: &Timeline, views: &dyn Fn(&str) -> View, root: &str) -> Option<Value> {
    for c in t.commits.iter().rev() {
        let v = views(&c.id);
        let Some((set, edges)) = config_edges(&v, root) else { continue };
        if edges.iter().all(|e| e.state == EdgeState::Verified) {
            let versions: BTreeMap<String, String> = set.iter().filter_map(|i| v.vref(i).map(|r| (i.clone(), r))).collect();
            return Some(json!({"commit": c.id, "versions": versions}));
        }
    }
    None
}

/// Nodes (item versions) and edges within `depth` steps of `root`, both ways.
pub fn graph(v: &View, root: &str, depth: usize) -> Value {
    let all = edges_of(v);
    let mut dist: BTreeMap<String, usize> = BTreeMap::new();
    if v.states.contains_key(root) {
        dist.insert(root.to_string(), 0);
    }
    let mut queue: VecDeque<String> = dist.keys().cloned().collect();
    while let Some(cur) = queue.pop_front() {
        let d = dist[&cur];
        if d >= depth {
            continue;
        }
        for e in &all {
            let next = if e.requirer_item == cur {
                e.provider_item.as_ref()
            } else if e.provider_item.as_deref() == Some(cur.as_str()) {
                Some(&e.requirer_item)
            } else {
                None
            };
            if let Some(n) = next {
                if v.states.contains_key(n) && !dist.contains_key(n) {
                    dist.insert(n.clone(), d + 1);
                    queue.push_back(n.clone());
                }
            }
        }
    }
    let nodes: Vec<Value> = dist
        .keys()
        .filter_map(|id| {
            let it = v.items.get(id)?;
            Some(json!({"id": v.vref(id), "item": id, "kind": it.kind, "label": it.name}))
        })
        .collect();
    let edges: Vec<&Edge> = all
        .iter()
        .filter(|e| dist.contains_key(&e.requirer_item) && e.provider_item.as_ref().is_none_or(|p| dist.contains_key(p) || !v.states.contains_key(p)))
        .collect();
    json!({"nodes": nodes, "edges": edges})
}
