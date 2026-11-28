//! Part and assembly interfaces for the compatibility graph, read from a design's bodies and
//! joints (or from an assembly's proxy boxes when it has no design bodies).
//!
//! A printed part is one design body (`body:<Body Name>`) or, in an assembly without design
//! bodies, one component (`component:<id>`). The facts are read once ([`facts`],
//! [`facts_from_assembly`]) and every item is then extracted from them without the design
//! ([`part_interfaces`], [`assembly_interfaces`]). Lengths are in mm.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use solidcraft_engine::Session;
use viaform_compat::model::{Interface, Item, Origin, Outcome, Role};
use viaform_compat::Contract;

use super::Assembly;

/// The box and volume of one body at the home pose.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BodyFacts {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub volume_mm3: f64,
}

/// One joint: the keys of what it joins (a body name, `component:<id>`, or a board component
/// name listed in `pcb_components`), its point and axis at the home pose, and what the design
/// says about its fit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JointFacts {
    pub name: String,
    pub a: Vec<String>,
    pub b: Vec<String>,
    pub origin: [f64; 3],
    pub axis: [f64; 3],
    #[serde(default)]
    pub d_mm: Option<f64>,
    #[serde(default)]
    pub fit: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CadFacts {
    pub bodies: BTreeMap<String, BodyFacts>,
    pub joints: Vec<JointFacts>,
    pub pcb_components: Vec<String>,
}

fn exec(cad: &mut Session, id: &str, p: &Value) -> Result<Value, String> {
    cad.execute(id, p).map_err(|e| format!("{id}: {e}"))
}

fn v3(v: &Value) -> Option<[f64; 3]> {
    super::mass::v3(v)
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if n < 1e-12 { [0.0, 0.0, 1.0] } else { [a[0] / n, a[1] / n, a[2] / n] }
}

/// An ISO fit token in a joint name: a letter and a tolerance grade 5 to 11 (`H7`, `h6`),
/// as a whole word.
fn fit_token(name: &str) -> Option<String> {
    name.split(|c: char| !c.is_ascii_alphanumeric()).find_map(|w| {
        let mut chars = w.chars();
        let letter = chars.next()?;
        let grade: u32 = chars.as_str().parse().ok()?;
        ("CDEFGHJKMNPRScdefghjkmnprs".contains(letter) && (5..=11).contains(&grade) && chars.as_str().chars().all(|c| c.is_ascii_digit()))
            .then(|| w.to_string())
    })
}

/// The diameter of the round hole or boss a circle snap sits on: the design's round edge or
/// face nearest the snap's rim, with its centre on the snap's point and its axis along the
/// joint's z. The snap's own point is the circle's centre, which is no pick, so points at a
/// few radii from it along the frame's x are tried until one finds the round item.
fn circle_diameter(cad: &mut Session, bodies: &[String], origin: [f64; 3], x: [f64; 3], z: [f64; 3]) -> Option<f64> {
    for body in bodies {
        for r in [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 0.5, 64.0] {
            let point = [origin[0] + x[0] * r, origin[1] + x[1] * r, origin[2] + x[2] * r];
            for kind in ["edge", "face"] {
                let Ok(m) = cad.execute("inspect.measure", &json!({"items": [{"type": kind, "body": body, "point": point}]})) else { continue };
                let (Some(d), Some(c), Some(a)) = (m["diameter"].as_f64(), v3(&m["center"]), v3(&m["items"][0]["axis"])) else { continue };
                let off = [c[0] - origin[0], c[1] - origin[1], c[2] - origin[2]];
                let along = off[0] * z[0] + off[1] * z[1] + off[2] * z[2];
                let across = ((off[0] - along * z[0]).powi(2) + (off[1] - along * z[1]).powi(2) + (off[2] - along * z[2]).powi(2)).sqrt();
                let a = unit(a);
                let parallel = (a[0] * z[0] + a[1] * z[1] + a[2] * z[2]).abs() > 0.999;
                if across < 0.05 && parallel {
                    return Some(d);
                }
            }
        }
    }
    None
}

/// Reads the facts from the open design, at its home pose (the user's pose is never touched).
/// `d_mm` is the diameter `inspect.measure` gives for the round hole or pin a circle snap sits
/// on; `fit` comes from a fit token (`H7`, `h6`) in the joint's name.
pub fn facts(cad: &mut Session, asm: &Assembly) -> Result<CadFacts, String> {
    let pcb_components: Vec<String> = asm.components.iter().filter_map(|c| c.pcb.as_ref()).map(|p| p.component.clone()).collect();
    super::cad::at_home(cad, |cad| {
        let list = exec(cad, "component.list", &json!({}))?;
        let mut component_bodies: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for c in list["components"].as_array().into_iter().flatten() {
            let bodies = c["bodies"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_owned)).collect();
            if let Some(n) = c["name"].as_str() {
                component_bodies.insert(n.to_owned(), bodies);
            }
        }
        let all: Vec<String> = component_bodies.values().flatten().cloned().collect();
        let mut out = CadFacts { pcb_components: pcb_components.clone(), ..CadFacts::default() };
        if !all.is_empty() {
            let measured = exec(cad, "inspect.measure", &json!({"bodies": all}))?;
            for b in measured["bodies"].as_array().into_iter().flatten() {
                let Some(name) = b["name"].as_str() else { continue };
                let (Some(min), Some(max)) = (v3(&b["bbox"]["min"]), v3(&b["bbox"]["max"])) else { continue };
                out.bodies.insert(name.to_owned(), BodyFacts { min, max, volume_mm3: b["volume_mm3"].as_f64().unwrap_or(0.0) });
            }
        }
        let inspected = exec(cad, "joint.inspect", &json!({}))?;
        for j in inspected["joints"].as_array().into_iter().flatten() {
            if j["suppressed"].as_bool() == Some(true) {
                continue;
            }
            let name = j["name"].as_str().unwrap_or("").to_owned();
            // One key per side: the body whose box holds the side's snap point (the nearest box
            // centre when several do), the board component's name, or the component's own key
            // when no body holds it.
            let keys = |side: &Value, joint_origin: [f64; 3]| -> Vec<String> {
                let comp = side["component_name"].as_str().unwrap_or("");
                if pcb_components.iter().any(|p| p == comp) {
                    return vec![comp.to_owned()];
                }
                let at = v3(&side["frame"]["origin"]).unwrap_or(joint_origin);
                let held = component_bodies.get(comp).into_iter().flatten().filter_map(|n| out.bodies.get(n).map(|b| (n, b))).filter(|(_, b)| {
                    (0..3).all(|i| at[i] >= b.min[i] - 0.01 && at[i] <= b.max[i] + 0.01)
                });
                let dist = |b: &BodyFacts| (0..3).map(|i| ((b.min[i] + b.max[i]) / 2.0 - at[i]).powi(2)).sum::<f64>();
                match held.min_by(|x, y| dist(x.1).total_cmp(&dist(y.1))) {
                    Some((n, _)) => vec![n.clone()],
                    None => vec![format!("component:{}", side["occurrence_name"].as_str().unwrap_or(comp))],
                }
            };
            let frame = if j["b"]["frame"].is_object() { &j["b"]["frame"] } else { &j["a"]["frame"] };
            let origin = v3(&frame["origin"]).unwrap_or([0.0; 3]);
            let axis = unit(v3(&frame["z"]).unwrap_or([0.0, 0.0, 1.0]));
            let xdir = v3(&frame["x"]).unwrap_or([1.0, 0.0, 0.0]);
            let mut d_mm = None;
            for side in ["a", "b"] {
                if d_mm.is_none() && j[side]["snap"]["type"] == "circle_center" {
                    let comp = j[side]["component_name"].as_str().unwrap_or("");
                    let bodies = component_bodies.get(comp).cloned().unwrap_or_default();
                    d_mm = circle_diameter(cad, &bodies, origin, xdir, axis);
                }
            }
            let fit = fit_token(&name);
            out.joints.push(JointFacts { name, a: keys(&j["a"], origin), b: keys(&j["b"], origin), origin, axis, d_mm, fit });
        }
        Ok(out)
    })
}

/// The facts of an assembly with no design bodies: keys `component:<id>`, boxes from the
/// proxies, joints from the assembly's own joints.
pub fn facts_from_assembly(asm: &Assembly) -> CadFacts {
    let mut out = CadFacts::default();
    for c in &asm.components {
        let key = format!("component:{}", c.id);
        if let Some(p) = &c.proxy {
            let volume_mm3 = (0..3).map(|i| (p.max_mm[i] - p.min_mm[i]).max(0.0)).product();
            out.bodies.insert(key.clone(), BodyFacts { min: p.min_mm, max: p.max_mm, volume_mm3 });
        }
        if c.pcb.is_some() {
            out.pcb_components.push(key);
        }
    }
    for j in &asm.joints {
        out.joints.push(JointFacts {
            name: j.id.clone(),
            a: vec![format!("component:{}", j.parent)],
            b: vec![format!("component:{}", j.child)],
            origin: j.origin,
            axis: unit(j.axis),
            d_mm: None,
            fit: fit_token(&j.id),
        });
    }
    out
}

/// The facts keys an item is made from: `body:<name>` is the body's name, `component:<id>`
/// stays as it is.
fn keys_of(item: &Item) -> Vec<String> {
    item.sources.iter().map(|s| s.strip_prefix("body:").unwrap_or(s).to_owned()).collect()
}

fn interface(item: &Item, name: &str, role: Role, c: &Contract, from: Option<String>, want: Option<&str>, origin: Origin) -> Interface {
    Interface { item: item.id.clone(), name: name.to_owned(), role, contract: c.sha(), from, want: want.map(str::to_owned), origin }
}

/// The source hash and interfaces of one part item. The source hash is the SHA-256 of the
/// canonical JSON of the item's bodies and the joints that touch them, so another body of the
/// design never moves it. The item provides its `envelope` and, for each joint it sits on side
/// `a` of, `joint.<name>`; side `b` requires `joint.<name>` from the owner of side `a` (tol
/// 0.05 mm). A joint to a board component requires the board's `outline` and `holes`, with the
/// contracts the user accepted. `owner` maps a facts key to the item that holds it; a joint
/// whose other side has no owner is left out.
pub fn part_interfaces(
    item: &Item,
    facts: &CadFacts,
    owner: &dyn Fn(&str) -> Option<String>,
    accepted: &dyn Fn(&str) -> Option<Contract>,
) -> (String, Vec<(Interface, Contract)>) {
    let keys = keys_of(item);
    let mine: BTreeMap<&String, &BodyFacts> = keys.iter().filter_map(|k| facts.bodies.get(k).map(|b| (k, b))).collect();
    let touching: Vec<&JointFacts> = facts.joints.iter().filter(|j| j.a.iter().chain(&j.b).any(|k| keys.contains(k))).collect();
    let hash = viaform_compat::canon::fingerprint(&json!({"bodies": mine, "joints": touching}));

    let mut out: Vec<(Interface, Contract)> = Vec::new();
    if !mine.is_empty() {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for b in mine.values() {
            for i in 0..3 {
                min[i] = min[i].min(b.min[i]);
                max[i] = max[i].max(b.max[i]);
            }
        }
        let c = Contract::Envelope { min, max, clearance_mm: None };
        out.push((interface(item, "envelope", Role::Provides, &c, None, None, Origin::Extracted), c));
    }
    let mut board_done = false;
    for j in touching {
        let on_a = j.a.iter().any(|k| keys.contains(k));
        let on_b = j.b.iter().any(|k| keys.contains(k));
        if on_a && on_b {
            continue;
        }
        let other = if on_a { &j.b } else { &j.a };
        let name = format!("joint.{}", j.name);
        let to_board = other.iter().any(|k| facts.pcb_components.contains(k));
        if on_a && !to_board {
            let c = Contract::ShaftBore { at: j.origin, axis: j.axis, d_mm: j.d_mm, fit: j.fit.clone(), tol_mm: None };
            out.push((interface(item, &name, Role::Provides, &c, None, None, Origin::Extracted), c));
        }
        if let Some(board) = other.iter().find(|k| facts.pcb_components.contains(k)) {
            if board_done {
                continue;
            }
            let Some(from) = owner(board) else { continue };
            board_done = true;
            for want in ["outline", "holes"] {
                let (c, origin) = match accepted(want) {
                    Some(c) => (c, Origin::Accepted),
                    None if want == "outline" => (Contract::BoardOutline { polygon: vec![], thickness_mm: 0.0, tol_mm: None }, Origin::Extracted),
                    None => (Contract::HolePattern { holes: vec![], tol_mm: None }, Origin::Extracted),
                };
                out.push((interface(item, want, Role::Requires, &c, Some(from.clone()), None, origin), c));
            }
        } else if on_b {
            let Some(from) = other.first().and_then(|k| owner(k)) else { continue };
            let c = Contract::ShaftBore { at: j.origin, axis: j.axis, d_mm: j.d_mm, fit: j.fit.clone(), tol_mm: Some(0.05) };
            out.push((interface(item, &name, Role::Requires, &c, Some(from), None, Origin::Extracted), c));
        }
    }
    (hash, out)
}

/// What an assembly item provides (`count.joints`) and requires (the `envelope` of every
/// component, from the item that owns the component; the accepted envelope, or the component's
/// proxy box when none was accepted). The requirement for component `<id>` is named
/// `envelope.<id>` and wants the provider's `envelope`.
pub fn assembly_interfaces(
    item: &Item,
    asm: &Assembly,
    owner: &dyn Fn(&str) -> Option<String>,
    accepted: &dyn Fn(&str) -> Option<Contract>,
) -> Vec<(Interface, Contract)> {
    let mut out = Vec::new();
    let c = Contract::Count { what: "joints".into(), n: asm.joints.len() as u32, at_least: None };
    out.push((interface(item, "count.joints", Role::Provides, &c, None, None, Origin::Extracted), c));
    for comp in &asm.components {
        let Some(from) = owner(&format!("component:{}", comp.id)) else { continue };
        let name = format!("envelope.{}", comp.id);
        let (c, origin) = match accepted(&name) {
            Some(c) => (c, Origin::Accepted),
            None => {
                let (min, max) = comp.proxy.as_ref().map_or(([0.0; 3], [0.0; 3]), |p| (p.min_mm, p.max_mm));
                (Contract::Envelope { min, max, clearance_mm: None }, Origin::Extracted)
            }
        };
        out.push((interface(item, &name, Role::Requires, &c, Some(from), Some("envelope"), origin), c));
    }
    out
}

/// The evidence an `interference` reply with `include_adjacent` gives: one `asm.interference`
/// entry for every pair of components a joint ties together, `fail` when the pair is in the
/// reply's `pairs`. `numbers.overlap_mm3` is the shared volume (0 for a pass).
pub fn interference_evidence(asm: &Assembly, reply: &Value) -> Value {
    let hits = reply["pairs"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for j in &asm.joints {
        let (a, b) = if j.parent <= j.child { (&j.parent, &j.child) } else { (&j.child, &j.parent) };
        if a == b || asm.component(a).is_none() || asm.component(b).is_none() || !seen.insert((a.clone(), b.clone())) {
            continue;
        }
        let hit = hits.iter().find(|h| {
            let (x, y) = (h["a"].as_str().unwrap_or(""), h["b"].as_str().unwrap_or(""));
            (x == a && y == b) || (x == b && y == a)
        });
        let (result, overlap) = match hit {
            Some(h) => ("fail", h["volume_mm3"].as_f64().unwrap_or(0.0)),
            None => ("pass", 0.0),
        };
        out.push(json!({"check": "asm.interference", "components": [a, b], "result": result, "numbers": {"overlap_mm3": overlap}}));
    }
    Value::Array(out)
}

/// The outcome and numbers of a `pcb.checks` reply: `fail` when any ERC or DRC finding is an
/// error. Numbers: `erc_errors`, `drc_errors` and `warnings` (every finding that is not an error).
pub fn pcb_evidence(checks: &Value) -> (Outcome, BTreeMap<String, f64>) {
    let list = |k: &str| -> Vec<Value> {
        match &checks[k] {
            Value::Array(a) => a.clone(),
            Value::Object(o) => o.get("findings").and_then(Value::as_array).cloned().unwrap_or_default(),
            _ => vec![],
        }
    };
    let errors = |v: &[Value]| v.iter().filter(|f| f["severity"] == "error").count();
    let (erc, drc) = (list("erc"), list("drc"));
    let (e, d) = (errors(&erc), errors(&drc));
    let warnings = erc.len() + drc.len() - e - d;
    let numbers = BTreeMap::from([("erc_errors".to_string(), e as f64), ("drc_errors".to_string(), d as f64), ("warnings".to_string(), warnings as f64)]);
    (if e + d > 0 { Outcome::Fail } else { Outcome::Pass }, numbers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm::{Component, Joint, JointType, Proxy};
    use crate::Workspace;
    use serde_json::json;
    use std::collections::BTreeMap;
    use viaform_compat::compare::{match_required, Verdict};
    use viaform_compat::model::{Item, ItemKind, ItemState, Role};
    use viaform_pcb::compat::board_interfaces;
    use viaform_pcb::geom::mm;
    use viaform_pcb::from_vfpcb;

    #[test]
    fn board_checks_fail_on_any_error_and_count_warnings() {
        let clean = json!({"erc": [{"severity": "warning"}], "drc": [], "airwires": []});
        let (o, n) = pcb_evidence(&clean);
        assert_eq!(o, Outcome::Pass);
        assert_eq!(n["warnings"], 1.0);
        let bad = json!({"erc": [], "drc": [{"severity": "error"}, {"severity": "warning"}]});
        let (o, n) = pcb_evidence(&bad);
        assert_eq!((o, n["drc_errors"], n["erc_errors"], n["warnings"]), (Outcome::Fail, 1.0, 0.0, 1.0));
    }

    #[test]
    fn interference_evidence_covers_each_jointed_pair_once() {
        let comp = |id: &str| Component { id: id.into(), name: id.into(), ..Component::default() };
        let joint = |id: &str, p: &str, c: &str| Joint { id: id.into(), parent: p.into(), child: c.into(), axis: [0.0, 0.0, 1.0], ..Joint::default() };
        let asm = Assembly { name: "t".into(), components: vec![comp("a"), comp("b"), comp("c")], joints: vec![joint("J1", "a", "b"), joint("J2", "b", "a"), joint("J3", "b", "c"), joint("J4", "c", "ghost")], ..Assembly::default() };
        let reply = json!({"pairs": [{"a": "c", "b": "b", "volume_mm3": 12.5}]});
        let ev = interference_evidence(&asm, &reply);
        let ev = ev.as_array().unwrap();
        assert_eq!(ev.len(), 2, "{ev:?}");
        assert_eq!(ev[0]["result"], "pass");
        assert_eq!(ev[1]["result"], "fail");
        assert_eq!(ev[1]["numbers"]["overlap_mm3"], 12.5);
    }

    const CAP: &str = include_str!("../../tests/fixtures/compat/elbow_cap.facts.json");
    const BOARD: &str = include_str!("../../../pcb/tests/fixtures/compat/handkit-md-logic.vfpcb");

    fn cap_facts() -> CadFacts {
        serde_json::from_str(CAP).unwrap()
    }

    fn item(id: &str, kind: ItemKind, sources: &[&str]) -> Item {
        Item {
            id: id.into(),
            kind,
            name: id.into(),
            sources: sources.iter().map(|s| s.to_string()).collect(),
            uses: vec![],
            origin: None,
            accepted: BTreeMap::new(),
            manual: vec![],
        }
    }

    fn board_owner(key: &str) -> Option<String> {
        (key == "PCB Board").then(|| "handkit.hk-md-l".to_string())
    }

    fn board_contracts(p: &viaform_pcb::Project) -> BTreeMap<String, Contract> {
        board_interfaces(p).into_iter().collect()
    }

    fn board_state(p: &viaform_pcb::Project, store: &mut BTreeMap<String, Contract>) -> (Item, ItemState) {
        let mut interfaces = vec![];
        for (name, c) in board_interfaces(p) {
            store.insert(c.sha(), c.clone());
            interfaces.push(Interface {
                item: "handkit.hk-md-l".into(),
                name,
                role: Role::Provides,
                contract: c.sha(),
                from: None,
                want: None,
                origin: Origin::Extracted,
            });
        }
        let it = item("handkit.hk-md-l", ItemKind::Board, &[]);
        (it, ItemState { item: "handkit.hk-md-l".into(), source_hash: "00".repeat(32), interfaces, error: None, extractor: "test".into() })
    }

    #[test]
    fn elbow_cap_requires_the_board_outline_and_holes() {
        let board = from_vfpcb(BOARD).unwrap();
        let acc = board_contracts(&board);
        let cap = item("handkit.elbow-cap", ItemKind::Part, &["body:elbow_cap"]);
        let (hash, list) = part_interfaces(&cap, &cap_facts(), &board_owner, &|n| acc.get(n).cloned());
        assert_eq!(hash.len(), 64);
        let find = |n: &str, r: Role| list.iter().find(|(i, _)| i.name == n && i.role == r).map(|(i, c)| (i.clone(), c.clone()));
        let (env, c) = find("envelope", Role::Provides).expect("envelope");
        assert!(env.from.is_none());
        match c {
            Contract::Envelope { min, max, .. } => assert_eq!((min, max), ([-47.5, -37.5, -80.0], [47.5, 37.5, 20.0])),
            c => panic!("{c:?}"),
        }
        for n in ["outline", "holes"] {
            let (i, c) = find(n, Role::Requires).unwrap_or_else(|| panic!("no {n}"));
            assert_eq!(i.from.as_deref(), Some("handkit.hk-md-l"));
            assert_eq!(i.origin, Origin::Accepted);
            assert_eq!(c, acc[n]);
        }
        // A joint to a board gives no shaft bore either way.
        assert!(find("joint.Slot1", Role::Provides).is_none());
    }

    #[test]
    fn the_cap_matches_the_hk_md_board_and_refuses_a_02_mm_hole_move() {
        let board = from_vfpcb(BOARD).unwrap();
        let acc = board_contracts(&board);
        let cap = item("handkit.elbow-cap", ItemKind::Part, &["body:elbow_cap"]);
        let (_, list) = part_interfaces(&cap, &cap_facts(), &board_owner, &|n| acc.get(n).cloned());
        let mut store = BTreeMap::new();
        for (_, c) in &list {
            store.insert(c.sha(), c.clone());
        }
        let find = |sha: &str| store.get(sha).cloned();
        let check = |p: &viaform_pcb::Project| {
            let mut s = store.clone();
            let (it, st) = board_state(p, &mut s);
            let look = |sha: &str| s.get(sha).cloned().or_else(|| find(sha));
            list.iter()
                .filter(|(i, _)| i.role == Role::Requires && i.from.is_some())
                .map(|(i, _)| match_required(i, "part", Some((&it, &st)), "board v1", &look))
                .collect::<Vec<_>>()
        };
        let same = check(&board);
        assert_eq!(same.len(), 2);
        assert!(same.iter().all(|v| *v == Verdict::Compatible), "{same:?}");

        let mut moved = board.clone();
        moved.board.cutouts[0].center.x += mm(0.2);
        let v = check(&moved);
        assert!(v.iter().any(|v| matches!(v, Verdict::Incompatible(_))), "{v:?}");

        let mut near = board.clone();
        near.board.cutouts[0].center.x += mm(0.05);
        let v = check(&near);
        assert!(v.iter().all(|v| *v == Verdict::Compatible), "{v:?}");
    }

    #[test]
    fn same_facts_same_source_hash_and_an_unrelated_body_does_not_move_it() {
        let cap = item("handkit.elbow-cap", ItemKind::Part, &["body:elbow_cap"]);
        let none = |_: &str| None;
        let h = |f: &CadFacts| part_interfaces(&cap, f, &board_owner, &none).0;
        let base = cap_facts();
        assert_eq!(h(&base), h(&cap_facts()));
        let mut other = cap_facts();
        other.bodies.insert("spool".into(), BodyFacts { min: [0.0; 3], max: [1.0; 3], volume_mm3: 1.0 });
        assert_eq!(h(&base), h(&other));
        let mut moved = cap_facts();
        moved.joints[0].origin[0] += 0.01;
        assert_ne!(h(&base), h(&moved));
        let mut bigger = cap_facts();
        bigger.bodies.get_mut("elbow_cap").unwrap().max[2] = 21.0;
        assert_ne!(h(&base), h(&bigger));
    }

    fn proxy_asm() -> Assembly {
        let comp = |id: &str, x: f64| Component {
            id: id.into(),
            proxy: Some(Proxy { min_mm: [x, 0.0, 0.0], max_mm: [x + 10.0, 10.0, 10.0], mass_kg: None }),
            ..Component::default()
        };
        Assembly {
            components: vec![comp("a", 0.0), comp("b", 10.0)],
            joints: vec![Joint { id: "Rev1".into(), kind: JointType::Revolute, parent: "a".into(), child: "b".into(), origin: [10.0, 5.0, 5.0], ..Joint::default() }],
            ..Assembly::default()
        }
    }

    #[test]
    fn proxy_assembly_gives_component_items() {
        let asm = proxy_asm();
        let f = facts_from_assembly(&asm);
        assert_eq!(f.bodies.keys().cloned().collect::<Vec<_>>(), ["component:a", "component:b"]);
        assert_eq!(f.joints[0].a, ["component:a"]);
        assert_eq!(f.joints[0].b, ["component:b"]);
        let owner = |k: &str| k.strip_prefix("component:").map(|c| format!("arm.{c}"));
        let none = |_: &str| None;
        let a = item("arm.a", ItemKind::Part, &["component:a"]);
        let b = item("arm.b", ItemKind::Part, &["component:b"]);
        let (_, la) = part_interfaces(&a, &f, &owner, &none);
        let (_, lb) = part_interfaces(&b, &f, &owner, &none);
        assert!(la.iter().any(|(i, _)| i.name == "joint.Rev1" && i.role == Role::Provides));
        let req = lb.iter().find(|(i, _)| i.name == "joint.Rev1" && i.role == Role::Requires).expect("b requires");
        assert_eq!(req.0.from.as_deref(), Some("arm.a"));
        assert!(matches!(&req.1, Contract::ShaftBore { tol_mm: Some(t), .. } if (*t - 0.05).abs() < 1e-12));
        assert_eq!(match_required(&req.0, "part", Some((&a, &state_of(&a, &la))), "a v1", &|sha| la.iter().chain(lb.iter()).find(|(_, c)| c.sha() == sha).map(|(_, c)| c.clone())), Verdict::Compatible);

        let asm_item = item("arm", ItemKind::Assembly, &[]);
        let l = assembly_interfaces(&asm_item, &asm, &owner, &none);
        assert!(l.iter().any(|(i, c)| i.name == "count.joints" && i.role == Role::Provides && matches!(c, Contract::Count { n: 1, .. })));
        let envs: Vec<_> = l.iter().filter(|(i, _)| i.role == Role::Requires).collect();
        assert_eq!(envs.len(), 2);
        let froms: Vec<_> = envs.iter().map(|(i, _)| i.from.clone().unwrap()).collect();
        assert_eq!(froms, ["arm.a", "arm.b"]);
        assert!(envs.iter().all(|(i, c)| i.want.as_deref() == Some("envelope") && matches!(c, Contract::Envelope { .. })));
    }

    fn state_of(it: &Item, list: &[(Interface, Contract)]) -> ItemState {
        ItemState {
            item: it.id.clone(),
            source_hash: "00".repeat(32),
            interfaces: list.iter().filter(|(i, _)| i.role == Role::Provides).map(|(i, _)| i.clone()).collect(),
            error: None,
            extractor: "test".into(),
        }
    }

    #[test]
    fn fit_comes_from_a_name_token() {
        let mut asm = proxy_asm();
        asm.joints[0].id = "Shaft_H7".into();
        assert_eq!(facts_from_assembly(&asm).joints[0].fit.as_deref(), Some("H7"));
        asm.joints[0].id = "pin h6 left".into();
        assert_eq!(facts_from_assembly(&asm).joints[0].fit.as_deref(), Some("h6"));
        asm.joints[0].id = "Rev1".into();
        assert_eq!(facts_from_assembly(&asm).joints[0].fit, None);
    }

    #[test]
    fn facts_from_a_design_read_the_hole_diameter() {
        let mut ws = Workspace::new(false);
        let mut run = |id: &str, p: serde_json::Value| ws.cad.execute(id, &p).map_err(|e| e.to_string()).unwrap_or_else(|e| panic!("{id}: {e}"));
        run("component.create", json!({"name": "Plate"}));
        run("solid.box", json!({"length": 40, "width": 30, "height": 10, "corner": [-20, -15, 0], "body_name": "PlateBody"}));
        run("solid.cylinder", json!({"base": [0, 0, -1], "axis": [0, 0, 1], "radius": 3, "height": 12, "operation": "cut"}));
        run("component.activate", json!({"component": "root"}));
        run("component.create", json!({"name": "Pin", "grounded": false}));
        run("solid.cylinder", json!({"base": [0, 0, 10], "axis": [0, 0, 1], "radius": 2.9, "height": 10, "operation": "new", "body_name": "PinBody"}));
        run("component.activate", json!({"component": "root"}));
        run(
            "joint.create",
            json!({"type": "revolute", "a": {"occurrence": "Plate", "circle": [0, 0, 10]}, "b": {"occurrence": "Pin", "circle": [0, 0, 10]}, "name": "Rev1_H7", "quiet": true}),
        );
        let f = facts(&mut ws.cad, &Assembly::default()).unwrap();
        assert_eq!(f.joints.len(), 1, "{f:?}");
        let j = &f.joints[0];
        assert_eq!((j.a.clone(), j.b.clone()), (vec!["PlateBody".to_string()], vec!["PinBody".to_string()]));
        assert!((j.d_mm.expect("d_mm") - 6.0).abs() < 0.01, "{j:?}");
        assert_eq!(j.fit.as_deref(), Some("H7"));
        assert!((j.origin[2] - 10.0).abs() < 1e-6 && (j.axis[2].abs() - 1.0).abs() < 1e-6, "{j:?}");
        let plate = &f.bodies["PlateBody"];
        assert_eq!((plate.min, plate.max), ([-20.0, -15.0, 0.0], [20.0, 15.0, 10.0]));
        assert!(plate.volume_mm3 > 11000.0 && plate.volume_mm3 < 12000.0);
    }

    #[test]
    fn a_joint_side_names_only_the_body_that_holds_it() {
        let mut ws = Workspace::new(false);
        let mut run = |id: &str, p: serde_json::Value| ws.cad.execute(id, &p).map_err(|e| e.to_string()).unwrap_or_else(|e| panic!("{id}: {e}"));
        run("component.create", json!({"name": "Plate"}));
        run("solid.box", json!({"length": 10, "width": 10, "height": 10, "corner": [100, 100, 0], "body_name": "BaseBody"}));
        run("solid.box", json!({"length": 40, "width": 30, "height": 10, "corner": [-20, -15, 0], "body_name": "LugBody", "operation": "new"}));
        run("solid.cylinder", json!({"base": [0, 0, -1], "axis": [0, 0, 1], "radius": 3, "height": 12, "operation": "cut"}));
        run("component.activate", json!({"component": "root"}));
        run("component.create", json!({"name": "Pin", "grounded": false}));
        run("solid.cylinder", json!({"base": [0, 0, 10], "axis": [0, 0, 1], "radius": 2.9, "height": 10, "operation": "new", "body_name": "PinBody"}));
        run("component.activate", json!({"component": "root"}));
        run(
            "joint.create",
            json!({"type": "revolute", "a": {"occurrence": "Plate", "circle": [0, 0, 10]}, "b": {"occurrence": "Pin", "circle": [0, 0, 10]}, "name": "Rev1", "quiet": true}),
        );
        let f = facts(&mut ws.cad, &Assembly::default()).unwrap();
        assert!(f.bodies.contains_key("BaseBody") && f.bodies.contains_key("LugBody"), "{f:?}");
        assert_eq!(f.joints[0].a, ["LugBody"]);
        assert_eq!(f.joints[0].b, ["PinBody"]);
        let owner = |k: &str| Some(format!("owner.{}", k.to_lowercase()));
        let none = |_: &str| None;
        let pin = item("owner.pinbody", ItemKind::Part, &["body:PinBody"]);
        let (_, lp) = part_interfaces(&pin, &f, &owner, &none);
        let req = lp.iter().find(|(i, _)| i.role == Role::Requires).expect("pin requires");
        assert_eq!(req.0.from.as_deref(), Some("owner.lugbody"));
        let base = item("owner.basebody", ItemKind::Part, &["body:BaseBody"]);
        let (_, lb) = part_interfaces(&base, &f, &owner, &none);
        assert!(lb.iter().all(|(i, _)| !i.name.starts_with("joint.")), "the other body has no joint");
    }
}
