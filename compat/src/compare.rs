//! Typed comparators: does what one item provides satisfy what another requires.

use crate::model::{Contract, Hole, Interface, Item, ItemKind, ItemState, Role};
use std::collections::BTreeMap;

/// The outcome of comparing one provided contract with one required contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Compatible,
    Incompatible(String),
    Unknown(String),
}

/// The words used in reasons: the interface name, and who provides and who requires.
#[derive(Clone, Copy, Debug)]
pub struct Sides<'a> {
    pub iface: &'a str,
    /// A kind word: board, firmware, cable, part, assembly.
    pub provider: &'a str,
    pub requirer: &'a str,
}

const EPS: f64 = 1e-9;
const AXIS_TOL_DEG: f64 = 0.5;

/// A number with at most 3 decimals and no trailing zeros.
fn num(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_string() } else { s.to_string() }
}

fn type_name(c: &Contract) -> &'static str {
    match c {
        Contract::HolePattern { .. } => "hole_pattern",
        Contract::ShaftBore { .. } => "shaft_bore",
        Contract::Envelope { .. } => "envelope",
        Contract::BoardOutline { .. } => "board_outline",
        Contract::Connector { .. } => "connector",
        Contract::Pinout { .. } => "pinout",
        Contract::Protocol { .. } => "protocol",
        Contract::Count { .. } => "count",
    }
}

fn bad(s: String) -> Verdict {
    Verdict::Incompatible(s)
}

/// Compare what is provided with what is required.
pub fn compare(s: &Sides, provided: &Contract, required: &Contract) -> Verdict {
    if provided.sha() == required.sha() {
        return Verdict::Compatible;
    }
    if std::mem::discriminant(provided) != std::mem::discriminant(required) {
        return bad(format!(
            "{}: {} expects a {}, {} gives a {}",
            s.iface, s.requirer, type_name(required), s.provider, type_name(provided)
        ));
    }
    match (provided, required) {
        (Contract::HolePattern { holes: ph, .. }, Contract::HolePattern { holes: rh, tol_mm }) => {
            hole_pattern(s, ph, rh, tol_mm.unwrap_or(0.1))
        }
        (
            Contract::BoardOutline { polygon: pp, thickness_mm: pt, .. },
            Contract::BoardOutline { polygon: rp, thickness_mm: rt, tol_mm },
        ) => board_outline(s, (pp, *pt), (rp, *rt), tol_mm.unwrap_or(0.1)),
        (
            Contract::ShaftBore { at: pa, axis: px, d_mm: pd, fit: pf, .. },
            Contract::ShaftBore { at: ra, axis: rx, d_mm: rd, fit: rf, tol_mm },
        ) => shaft_bore(s, (pa, px, pd, pf), (ra, rx, rd, rf), tol_mm.unwrap_or(0.05)),
        (
            Contract::Envelope { min: pmin, max: pmax, .. },
            Contract::Envelope { min: rmin, max: rmax, clearance_mm },
        ) => envelope(s, (pmin, pmax), (rmin, rmax), clearance_mm.unwrap_or(0.0)),
        (
            Contract::Connector { footprint: pf, at: pa, pins: pp, .. },
            Contract::Connector { footprint: rf, at: ra, pins: rp, tol_mm, .. },
        ) => {
            if pf != rf {
                return bad(format!("{}: {} has footprint {}, {} expects {}", s.iface, s.provider, pf, s.requirer, rf));
            }
            if let Some(tol) = tol_mm {
                let d = ((pa[0] - ra[0]).powi(2) + (pa[1] - ra[1]).powi(2)).sqrt();
                if d > tol + EPS {
                    return bad(format!(
                        "{}: connector is {} mm from where {} expects it, at most {} mm allowed",
                        s.iface, num(d), s.requirer, num(*tol)
                    ));
                }
            }
            pinout(s, pp, rp)
        }
        (Contract::Pinout { pins: pp, .. }, Contract::Pinout { pins: rp, .. }) => pinout(s, pp, rp),
        (
            Contract::Protocol { name: pn, version: pv, max_payload, .. },
            Contract::Protocol { name: rn, version: rv, accepts, payload_needed, .. },
        ) => {
            if pn != rn {
                return bad(format!("{}: {} speaks {}, {} expects {}", s.iface, s.provider, pn, s.requirer, rn));
            }
            let [lo, hi] = accepts.unwrap_or([*rv, *rv]);
            if *pv < lo || *pv > hi {
                let range = if lo == hi { lo.to_string() } else { format!("{lo} to {hi}") };
                return bad(format!(
                    "{}: {} speaks {} v{}, {} accepts v{}",
                    s.iface, s.provider, pn, pv, s.requirer, range
                ));
            }
            if let (Some(have), Some(need)) = (max_payload, payload_needed) {
                if have < need {
                    return bad(format!(
                        "{}: {} carries at most {} bytes, {} needs {}",
                        s.iface, s.provider, have, s.requirer, need
                    ));
                }
            }
            Verdict::Compatible
        }
        (Contract::Count { n, .. }, Contract::Count { n: want, at_least, .. }) => match at_least {
            Some(min) if n >= min => Verdict::Compatible,
            Some(min) => bad(format!("{}: {} has {}, {} needs at least {}", s.iface, s.provider, n, s.requirer, min)),
            None if n == want => Verdict::Compatible,
            None => bad(format!("{}: {} has {}, {} expects {}", s.iface, s.provider, n, s.requirer, want)),
        },
        _ => Verdict::Unknown(format!("{}: no comparator for {}", s.iface, type_name(required))),
    }
}

fn hole_pattern(s: &Sides, provided: &[Hole], required: &[Hole], tol: f64) -> Verdict {
    if provided.len() != required.len() {
        return bad(format!(
            "{}: {} has {} holes, {} expects {}",
            s.iface, s.provider, provided.len(), s.requirer, required.len()
        ));
    }
    let mut used = vec![false; provided.len()];
    for r in required {
        let best = provided
            .iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .map(|(i, p)| (i, ((p.at[0] - r.at[0]).powi(2) + (p.at[1] - r.at[1]).powi(2)).sqrt()))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, dist)) = best else { break };
        used[i] = true;
        if dist > tol + EPS {
            return bad(format!(
                "{} hole ({}, {}): nearest {} hole is {} mm away, at most {} mm allowed",
                s.iface, num(r.at[0]), num(r.at[1]), s.provider, num(dist), num(tol)
            ));
        }
        let dd = (provided[i].d_mm - r.d_mm).abs();
        if dd > tol + EPS {
            return bad(format!(
                "{} hole ({}, {}): {} has diameter {} mm, {} expects {} mm, at most {} mm allowed",
                s.iface, num(r.at[0]), num(r.at[1]), s.provider, num(provided[i].d_mm), s.requirer, num(r.d_mm), num(tol)
            ));
        }
    }
    Verdict::Compatible
}

/// Distance from a point to the closest edge of a closed polygon.
fn dist_to_edges(p: [f64; 2], poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let t = if len2 < EPS { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) };
        let (cx, cy) = (a[0] + t * dx, a[1] + t * dy);
        best = best.min(((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt());
    }
    best
}

fn board_outline(s: &Sides, p: (&[[f64; 2]], f64), r: (&[[f64; 2]], f64), tol: f64) -> Verdict {
    if (p.1 - r.1).abs() > tol + EPS {
        return bad(format!(
            "{}: {} is {} mm thick, {} expects {} mm, at most {} mm allowed",
            s.iface, s.provider, num(p.1), s.requirer, num(r.1), num(tol)
        ));
    }
    if p.0.is_empty() || r.0.is_empty() {
        return if p.0.len() == r.0.len() { Verdict::Compatible } else { bad(format!("{}: one outline is empty", s.iface)) };
    }
    for (from, to, who) in [(p.0, r.0, s.provider), (r.0, p.0, s.requirer)] {
        for v in from {
            let d = dist_to_edges(*v, to);
            if d > tol + EPS {
                return bad(format!(
                    "{}: {} corner ({}, {}) is {} mm from the other outline, at most {} mm allowed",
                    s.iface, who, num(v[0]), num(v[1]), num(d), num(tol)
                ));
            }
        }
    }
    Verdict::Compatible
}

fn shaft_bore(
    s: &Sides,
    p: (&[f64; 3], &[f64; 3], &Option<f64>, &Option<String>),
    r: (&[f64; 3], &[f64; 3], &Option<f64>, &Option<String>),
    tol: f64,
) -> Verdict {
    let norm = |v: &[f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let (np, nr) = (norm(p.1), norm(r.1));
    if np < EPS || nr < EPS {
        return Verdict::Unknown(format!("{}: an axis has no direction", s.iface));
    }
    let dot = (p.1[0] * r.1[0] + p.1[1] * r.1[1] + p.1[2] * r.1[2]).abs() / (np * nr);
    let angle = dot.min(1.0).acos().to_degrees();
    if angle > AXIS_TOL_DEG {
        return bad(format!(
            "{}: axes differ by {} degrees, at most {} allowed",
            s.iface, num((angle * 100.0).round() / 100.0), num(AXIS_TOL_DEG)
        ));
    }
    let d = ((p.0[0] - r.0[0]).powi(2) + (p.0[1] - r.0[1]).powi(2) + (p.0[2] - r.0[2]).powi(2)).sqrt();
    if d > tol + EPS {
        return bad(format!("{}: position is {} mm off, at most {} mm allowed", s.iface, num(d), num(tol)));
    }
    if let (Some(a), Some(b)) = (p.2, r.2) {
        if (a - b).abs() > tol + EPS {
            return bad(format!(
                "{}: {} has diameter {} mm, {} expects {} mm, at most {} mm allowed",
                s.iface, s.provider, num(*a), s.requirer, num(*b), num(tol)
            ));
        }
    }
    if let (Some(a), Some(b)) = (p.3, r.3) {
        if a != b {
            return bad(format!("{}: {} has fit {}, {} expects {}", s.iface, s.provider, a, s.requirer, b));
        }
    }
    Verdict::Compatible
}

/// The provided box must sit inside the required box. The clearance is the total shrink per
/// axis: the required box loses `c / 2` on each side, so the provided box must be at least
/// `c` smaller than the room on every axis (not `c` on each side).
fn envelope(s: &Sides, p: (&[f64; 3], &[f64; 3]), r: (&[f64; 3], &[f64; 3]), clearance: f64) -> Verdict {
    let half = clearance / 2.0;
    for (axis, name) in ["x", "y", "z"].iter().enumerate() {
        let lo = r.0[axis] + half;
        let hi = r.1[axis] - half;
        if p.0[axis] < lo - EPS || p.1[axis] > hi + EPS {
            return bad(format!(
                "{}: {} spans {} to {} mm on {}, {} leaves {} to {} mm with {} mm clearance",
                s.iface, s.provider, num(p.0[axis]), num(p.1[axis]), name, s.requirer, num(lo), num(hi), num(clearance)
            ));
        }
    }
    Verdict::Compatible
}

fn pinout(s: &Sides, provided: &BTreeMap<String, String>, required: &BTreeMap<String, String>) -> Verdict {
    for (pin, want) in required {
        match provided.get(pin) {
            None => return bad(format!("{} pin {}: {} has no such pin", s.iface, pin, s.provider)),
            Some(have) if have != want => {
                return bad(format!(
                    "{} pin {}: {} has {}, {} expects {}",
                    s.iface, pin, s.provider, have, s.requirer, want
                ))
            }
            _ => {}
        }
    }
    Verdict::Compatible
}

/// The word reasons use for an item kind.
pub fn kind_word(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Part => "part",
        ItemKind::Board => "board",
        ItemKind::Firmware => "firmware",
        ItemKind::Assembly => "assembly",
        ItemKind::Cable => "cable",
        ItemKind::Bought => "part",
    }
}

/// Check one requirement against the item it points at. `provider_label` names the provider
/// version in reasons (such as `cap v5`); `contract` finds a contract by sha;
/// `requirer_kind` is the requirer's kind word (board, firmware, cable, part, assembly).
pub fn match_required(
    req: &Interface,
    requirer_kind: &str,
    provider: Option<(&Item, &ItemState)>,
    provider_label: &str,
    contract: &dyn Fn(&str) -> Option<Contract>,
) -> Verdict {
    let from = req.from.as_deref().unwrap_or("?");
    let Some((item, state)) = provider else {
        return bad(format!("item {from} was removed"));
    };
    if let Some(e) = &state.error {
        return Verdict::Unknown(e.clone());
    }
    let want = req.want.as_deref().unwrap_or(&req.name);
    let Some(prov) = state.interfaces.iter().find(|i| i.role == Role::Provides && i.name == want) else {
        return bad(format!("{provider_label} has no {want}"));
    };
    let find = |sha: &str| contract(sha).ok_or_else(|| format!("contract {} not found", sha.chars().take(12).collect::<String>()));
    let (pc, rc) = match (find(&prov.contract), find(&req.contract)) {
        (Ok(p), Ok(r)) => (p, r),
        (Err(e), _) | (_, Err(e)) => return Verdict::Unknown(e),
    };
    let sides = Sides { iface: &req.name, provider: kind_word(item.kind), requirer: requirer_kind };
    compare(&sides, &pc, &rc)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Sides = Sides { iface: "mount", provider: "board", requirer: "part" };

    fn holes(first: [f64; 2]) -> Contract {
        let h = |x: f64, y: f64| Hole { at: [x, y], d_mm: 3.2 };
        Contract::HolePattern {
            holes: vec![h(first[0], first[1]), h(23.0, 7.0), h(7.0, 23.0), h(23.0, 23.0)],
            tol_mm: None,
        }
    }

    #[test]
    fn hole_pattern_accepts_005_and_refuses_02() {
        let req = holes([7.0, 7.0]);
        assert_eq!(compare(&S, &holes([7.05, 7.0]), &req), Verdict::Compatible);
        match compare(&S, &holes([7.2, 7.0]), &req) {
            Verdict::Incompatible(r) => assert!(r.contains("0.2"), "{r}"),
            v => panic!("{v:?}"),
        }
    }

    fn pins(p: &[(&str, &str)]) -> BTreeMap<String, String> {
        p.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn pinout_reason_names_the_pin_and_both_nets() {
        let s = Sides { iface: "J1", provider: "board", requirer: "firmware" };
        let pr = Contract::Pinout { part: "x".into(), pins: pins(&[("4", "GND")]) };
        let rq = Contract::Pinout { part: "x".into(), pins: pins(&[("4", "TX")]) };
        let v = compare(&s, &pr, &rq);
        assert_eq!(v, Verdict::Incompatible("J1 pin 4: board has GND, firmware expects TX".into()));
        let rq = Contract::Pinout { part: "x".into(), pins: pins(&[("9", "TX")]) };
        assert_eq!(compare(&s, &pr, &rq), Verdict::Incompatible("J1 pin 9: board has no such pin".into()));
    }

    #[test]
    fn pinout_ignores_pins_the_requirer_does_not_use() {
        let pr = Contract::Pinout { part: "x".into(), pins: pins(&[("1", "VCC"), ("4", "GND")]) };
        let rq = Contract::Pinout { part: "x".into(), pins: pins(&[("4", "GND")]) };
        assert_eq!(compare(&S, &pr, &rq), Verdict::Compatible);
    }

    fn proto(version: u32, max: Option<u32>, accepts: Option<[u32; 2]>, need: Option<u32>) -> Contract {
        Contract::Protocol { name: "feetech".into(), version, max_payload: max, accepts, payload_needed: need }
    }

    #[test]
    fn protocol_range_and_payload() {
        let req = proto(5, None, Some([4, 5]), Some(168));
        assert_eq!(compare(&S, &proto(5, Some(192), None, None), &req), Verdict::Compatible);
        assert!(matches!(compare(&S, &proto(5, Some(128), None, None), &req), Verdict::Incompatible(_)));
        assert!(matches!(compare(&S, &proto(6, Some(192), None, None), &req), Verdict::Incompatible(_)));
        let exact = proto(5, None, None, None);
        assert!(matches!(compare(&S, &proto(4, None, None, None), &exact), Verdict::Incompatible(_)));
    }

    fn env(min: [f64; 3], max: [f64; 3], c: Option<f64>) -> Contract {
        Contract::Envelope { min, max, clearance_mm: c }
    }

    #[test]
    fn envelope_needs_the_stated_clearance() {
        let provided = env([0.5, 0.5, 0.25], [30.5, 30.5, 12.75], None);
        let ok = env([0.0, 0.0, 0.0], [31.0, 31.0, 13.0], Some(0.4));
        let tight = env([0.0, 0.0, 0.0], [31.0, 31.0, 13.0], Some(0.6));
        assert_eq!(compare(&S, &provided, &ok), Verdict::Compatible);
        assert!(matches!(compare(&S, &provided, &tight), Verdict::Incompatible(_)));
    }

    #[test]
    fn count_at_least() {
        let c = |n, a| Contract::Count { what: "m3".into(), n, at_least: a };
        assert_eq!(compare(&S, &c(6, None), &c(4, Some(4))), Verdict::Compatible);
        assert!(matches!(compare(&S, &c(3, None), &c(4, Some(4))), Verdict::Incompatible(_)));
        assert_eq!(compare(&S, &c(4, None), &c(4, None)), Verdict::Compatible);
        assert!(matches!(compare(&S, &c(5, None), &c(4, None)), Verdict::Incompatible(_)));
    }

    #[test]
    fn different_types_are_incompatible() {
        let c = Contract::Count { what: "m3".into(), n: 4, at_least: None };
        let v = compare(&S, &c, &holes([7.0, 7.0]));
        assert_eq!(v, Verdict::Incompatible("mount: part expects a hole_pattern, board gives a count".into()));
    }

    #[test]
    fn outline_and_shaft() {
        let sq = |s: f64| Contract::BoardOutline {
            polygon: vec![[0.0, 0.0], [s, 0.0], [s, s], [0.0, s]],
            thickness_mm: 1.6,
            tol_mm: None,
        };
        assert_eq!(compare(&S, &sq(30.05), &sq(30.0)), Verdict::Compatible);
        assert!(matches!(compare(&S, &sq(30.5), &sq(30.0)), Verdict::Incompatible(_)));
        let sh = |x: f64, ax: [f64; 3]| Contract::ShaftBore { at: [x, 0.0, 0.0], axis: ax, d_mm: Some(4.0), fit: None, tol_mm: None };
        assert_eq!(compare(&S, &sh(0.03, [0.0, 0.0, 1.0]), &sh(0.0, [0.0, 0.0, 1.0])), Verdict::Compatible);
        assert!(matches!(compare(&S, &sh(0.2, [0.0, 0.0, 1.0]), &sh(0.0, [0.0, 0.0, 1.0])), Verdict::Incompatible(_)));
        assert!(matches!(compare(&S, &sh(0.0, [0.1, 0.0, 1.0]), &sh(0.0, [0.0, 0.0, 1.0])), Verdict::Incompatible(_)));
    }

    #[test]
    fn connector_checks_position_only_when_asked() {
        let cn = |x: f64, tol: Option<f64>, net: &str| Contract::Connector {
            reference: "J1".into(),
            footprint: "JST".into(),
            at: [x, 0.0],
            rot_deg: 0.0,
            pins: pins(&[("1", net)]),
            tol_mm: tol,
        };
        assert_eq!(compare(&S, &cn(5.0, None, "A"), &cn(0.0, None, "A")), Verdict::Compatible);
        assert!(matches!(compare(&S, &cn(5.0, None, "A"), &cn(0.0, Some(0.2), "A")), Verdict::Incompatible(_)));
        assert!(matches!(compare(&S, &cn(0.0, None, "B"), &cn(0.0, None, "A")), Verdict::Incompatible(_)));
    }

    fn item(id: &str, kind: ItemKind) -> Item {
        Item { id: id.into(), kind, name: id.into(), sources: vec![], uses: vec![], origin: None, accepted: BTreeMap::new(), manual: vec![] }
    }

    fn iface(item: &str, name: &str, role: Role, c: &Contract) -> Interface {
        Interface { item: item.into(), name: name.into(), role, contract: c.sha(), from: None, want: None, origin: crate::model::Origin::Extracted }
    }

    fn state(item: &str, ifaces: Vec<Interface>, error: Option<&str>) -> ItemState {
        ItemState { item: item.into(), source_hash: "h".into(), interfaces: ifaces, error: error.map(String::from), extractor: "t".into() }
    }

    fn req_iface(want: Option<&str>) -> Interface {
        let c = holes([7.0, 7.0]);
        let mut i = iface("fw", "mount", Role::Requires, &c);
        i.from = Some("handkit.elbow-cap".into());
        i.want = want.map(String::from);
        i
    }

    #[test]
    fn missing_provider_interface_says_which() {
        let it = item("handkit.elbow-cap", ItemKind::Part);
        let st = state("handkit.elbow-cap", vec![], None);
        let lookup = |_: &str| None;
        let v = match_required(&req_iface(Some("slot.driver")), "part", Some((&it, &st)), "cap v5", &lookup);
        assert_eq!(v, Verdict::Incompatible("cap v5 has no slot.driver".into()));
    }

    #[test]
    fn removed_item_is_incompatible() {
        let lookup = |_: &str| None;
        let v = match_required(&req_iface(None), "part", None, "cap v5", &lookup);
        assert_eq!(v, Verdict::Incompatible("item handkit.elbow-cap was removed".into()));
    }

    #[test]
    fn extractor_error_is_unknown() {
        let it = item("handkit.elbow-cap", ItemKind::Part);
        let st = state("handkit.elbow-cap", vec![], Some("body not found"));
        let lookup = |_: &str| None;
        let v = match_required(&req_iface(None), "part", Some((&it, &st)), "cap v5", &lookup);
        assert_eq!(v, Verdict::Unknown("body not found".into()));
    }

    #[test]
    fn match_required_compares_the_contracts() {
        let it = item("handkit.elbow-cap", ItemKind::Part);
        let good = holes([7.05, 7.0]);
        let st = state("handkit.elbow-cap", vec![iface("handkit.elbow-cap", "mount", Role::Provides, &good)], None);
        let want = holes([7.0, 7.0]);
        let (g, w) = (good.clone(), want.clone());
        let lookup = move |sha: &str| if sha == g.sha() { Some(g.clone()) } else if sha == w.sha() { Some(w.clone()) } else { None };
        let v = match_required(&req_iface(None), "part", Some((&it, &st)), "cap v5", &lookup);
        assert_eq!(v, Verdict::Compatible);
        let none = |_: &str| None;
        let v = match_required(&req_iface(None), "part", Some((&it, &st)), "cap v5", &none);
        assert_eq!(v, Verdict::Unknown(format!("contract {} not found", &good.sha()[..12])));
    }

    #[test]
    fn match_required_names_both_kinds_in_a_pin_reason() {
        let have = Contract::Pinout { part: "x".into(), pins: pins(&[("4", "GND")]) };
        let want = Contract::Pinout { part: "x".into(), pins: pins(&[("4", "TX")]) };
        let it = item("main", ItemKind::Board);
        let st = state("main", vec![iface("main", "J1", Role::Provides, &have)], None);
        let mut req = iface("fw", "J1", Role::Requires, &want);
        req.from = Some("main".into());
        let (h, w) = (have.clone(), want.clone());
        let lookup = move |sha: &str| if sha == h.sha() { Some(h.clone()) } else if sha == w.sha() { Some(w.clone()) } else { None };
        let v = match_required(&req, "firmware", Some((&it, &st)), "board v2", &lookup);
        assert_eq!(v, Verdict::Incompatible("J1 pin 4: board has GND, firmware expects TX".into()));
    }
}
