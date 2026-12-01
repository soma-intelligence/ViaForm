//! Internal clearance check: every copper item against its neighbours, keep-outs and the
//! outline. The router runs it on what it changed before accepting a step; tests run it on
//! the whole board after every operation.

use crate::geom::to_mm;
use crate::model::{Board, EDGE, ItemId};
use crate::shape::distance;
use crate::view::View;
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Violation {
    pub a: ItemId,
    /// Other item, or 0 for the board outline.
    pub b: ItemId,
    /// Edge-to-edge distance found (mm, negative when overlapping).
    pub gap_mm: f64,
    pub required_mm: f64,
}

fn check_ids(v: &View, ids: &[ItemId], pairs_once: bool) -> Vec<Violation> {
    let mut out = Vec::new();
    for &id in ids {
        let Some(it) = v.item(id) else { continue };
        if !it.is_copper() {
            continue;
        }
        let p = v.probe_of(it);
        for o in v.colliders(&p, &|o| o == id) {
            if pairs_once && o != EDGE && o < id && v.item(o).is_some_and(|x| x.is_copper()) {
                continue;
            }
            let (gap, need) = if o == EDGE {
                (f64::NAN, v.base.rules.edge_clearance)
            } else {
                let other = v.item(o).expect("collider exists");
                let need = if other.is_copper() { v.base.required(it.net(), other.net()) } else { 0 };
                (distance(&p.shape, &other.shape()), need)
            };
            out.push(Violation { a: id, b: o, gap_mm: gap / 1e6, required_mm: to_mm(need) });
        }
    }
    out
}

/// Every violation on the board (each pair once).
pub fn check_board(b: &Board) -> Vec<Violation> {
    let v = View::new(b);
    let ids: Vec<ItemId> = b.items().keys().copied().collect();
    check_ids(&v, &ids, true)
}

/// Violations that involve the given items of a view.
pub fn check_items(v: &View, ids: &[ItemId]) -> Vec<Violation> {
    check_ids(v, ids, false)
}
