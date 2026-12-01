#![allow(dead_code)]

use viaform_router::drc::check_board;
use viaform_router::geom::Pt;
use viaform_router::line::line_of;
use viaform_router::model::{Board, Item, ItemId, NetId};
use viaform_router::router::{Mode, Router, StartParams};
use viaform_router::view::View;

pub fn assert_clean(b: &Board, what: &str) {
    let v = check_board(b);
    assert!(v.is_empty(), "{what}: clearance violations {v:?}");
}

pub fn start(r: &mut Router, at: Pt, mode: Mode) {
    r.start(StartParams::new(at, 0, mode)).expect("start");
}

/// Points of every line of a net, sorted by first segment id.
pub fn lines(b: &Board, net: NetId) -> Vec<Vec<Pt>> {
    let v = View::new(b);
    let mut seen: Vec<ItemId> = Vec::new();
    let mut out = Vec::new();
    for (id, it) in b.items() {
        if let Item::Segment(s) = it
            && s.net == net
            && !seen.contains(id)
        {
            let l = line_of(&v, *id).unwrap();
            seen.extend(l.segs.iter().copied());
            out.push(l.pts);
        }
    }
    out
}

pub fn segment_count(b: &Board) -> usize {
    b.items().values().filter(|i| matches!(i, Item::Segment(_))).count()
}
