//! Board interfaces for the compatibility graph.
//!
//! A board provides its outline, its mounting holes, one connector contract per `J`, `P` or `CN`
//! reference and one pinout per `U` part with at least eight pins. Lengths are in mm, angles in
//! degrees; the contracts are canonicalised and fingerprinted by `viaform-compat`.

use crate::geom::to_mm;
use crate::model::{Component, Project};
use crate::netlist;
use std::collections::BTreeMap;
use viaform_compat::model::Hole;
use viaform_compat::Contract;

/// A `J`, `P` or `CN` reference followed by a digit.
fn is_connector_ref(r: &str) -> bool {
    let rest = r.strip_prefix("CN").or_else(|| r.strip_prefix('J')).or_else(|| r.strip_prefix('P'));
    rest.map_or(false, |t| t.starts_with(|c: char| c.is_ascii_digit()))
}

/// Pin number to net name for one component; pins without a net are left out.
fn pin_nets(p: &Project, nets: &netlist::Netlist, c: &Component) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(s) = p.symbol_of(c) {
        for pin in &s.pins {
            let key = crate::model::PinRef { component: c.id, pin: pin.number.clone() };
            if let Some(id) = nets.pin_net.get(&key) {
                if let Some(n) = p.nets.iter().find(|n| n.id == *id) {
                    out.insert(pin.number.clone(), n.name.clone());
                }
            }
        }
    }
    out
}

/// Everything the board offers, sorted by interface name.
pub fn board_interfaces(p: &Project) -> Vec<(String, Contract)> {
    let mut work = p.clone();
    let nets = netlist::extract(&mut work);
    let p = &work;
    let mut out: Vec<(String, Contract)> = vec![];

    out.push((
        "outline".into(),
        Contract::BoardOutline {
            polygon: p.board.outline.iter().map(|q| [to_mm(q.x), to_mm(q.y)]).collect(),
            thickness_mm: to_mm(p.board.thickness),
            tol_mm: None,
        },
    ));
    out.push((
        "holes".into(),
        Contract::HolePattern {
            holes: p
                .board
                .cutouts
                .iter()
                .map(|c| Hole { at: [to_mm(c.center.x), to_mm(c.center.y)], d_mm: 2.0 * to_mm(c.radius) })
                .collect(),
            tol_mm: None,
        },
    ));

    for c in &p.components {
        if is_connector_ref(&c.reference) {
            let fp = p.board.footprints.iter().find(|f| f.component == c.id);
            let (footprint, at, rot_deg) = match fp {
                Some(f) => (f.name.clone(), [to_mm(f.position.x), to_mm(f.position.y)], f.rotation as f64 / 1000.0),
                None => (c.footprint.clone().unwrap_or_default(), [0.0, 0.0], 0.0),
            };
            out.push((
                format!("connector.{}", c.reference),
                Contract::Connector {
                    reference: c.reference.clone(),
                    footprint,
                    at,
                    rot_deg,
                    pins: pin_nets(p, &nets, c),
                    tol_mm: None,
                },
            ));
        } else if c.reference.starts_with('U') {
            let Some(s) = p.symbol_of(c) else { continue };
            if s.pins.len() < 8 {
                continue;
            }
            let mut count: BTreeMap<&str, usize> = BTreeMap::new();
            for q in &s.pins {
                *count.entry(q.name.as_str()).or_default() += 1;
            }
            let by_number = pin_nets(p, &nets, c);
            let mut pins = BTreeMap::new();
            for pin in &s.pins {
                if let Some(net) = by_number.get(&pin.number) {
                    let key = if count[pin.name.as_str()] == 1 { pin.name.clone() } else { pin.number.clone() };
                    pins.insert(key, net.clone());
                }
            }
            out.push((format!("pinout.{}", c.reference), Contract::Pinout { part: s.name.clone(), pins }));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
