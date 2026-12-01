//! Lines: chains of straight segments of one net, layer and width joined end to end. A line
//! ends at a pad, a via, a junction of three or more segments or a free end; those ends are
//! its anchors and the shove engine never moves them.

use crate::geom::{Bbox, Nm, Pt, simplify};
use crate::model::{Item, ItemId, NetId, Segment};
use crate::shape::{Shape, distance};
use crate::view::View;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub segs: Vec<ItemId>,
    pub pts: Vec<Pt>,
    pub net: NetId,
    pub layer: u8,
    pub width: Nm,
}

fn segments_at(v: &View, p: Pt, net: NetId, layer: u8, width: Nm) -> (Vec<(ItemId, Pt)>, bool) {
    let bb = Bbox { min: p, max: p }.grow(1);
    let mut segs = Vec::new();
    let mut anchor = false;
    for id in v.query(1 << layer, bb, None) {
        let Some(it) = v.item(id) else { continue };
        match it {
            Item::Segment(s) if s.net == net && s.layer == layer => {
                if s.a == p || s.b == p {
                    if s.width != width || s.locked {
                        anchor = true;
                    }
                    segs.push((id, if s.a == p { s.b } else { s.a }));
                }
            }
            Item::Arc(a) if a.net == net && a.layer == layer && (a.start == p || a.end == p) => anchor = true,
            Item::Via(x) if x.net == net && x.at == p => anchor = true,
            Item::Pad(pad)
                if pad.net == net
                    && pad.layers & (1 << layer) != 0
                    && distance(&Shape::Cap { a: p, b: p, r: 0.0 }, &it.shape()) <= 0.0 =>
            {
                anchor = true
            }
            _ => {}
        }
    }
    (segs, anchor)
}

/// The line through segment `seg`.
pub fn line_of(v: &View, seg: ItemId) -> Option<Line> {
    let Some(Item::Segment(s0)) = v.item(seg) else { return None };
    let (net, layer, width) = (s0.net, s0.layer, s0.width);
    let mut segs = vec![seg];
    let mut pts = vec![s0.a, s0.b];
    for forward in [true, false] {
        loop {
            let end = if forward { *pts.last().unwrap() } else { pts[0] };
            let (at, anchor) = segments_at(v, end, net, layer, width);
            // Exactly two segments meet at a plain joint: ours and one more.
            if anchor || at.len() != 2 {
                break;
            }
            let others: Vec<(ItemId, Pt)> = at.into_iter().filter(|(id, _)| !segs.contains(id)).collect();
            if others.len() != 1 {
                break;
            }
            let (id, far) = others[0];
            if forward {
                segs.push(id);
                pts.push(far);
            } else {
                segs.insert(0, id);
                pts.insert(0, far);
            }
        }
    }
    Some(Line { segs, pts, net, layer, width })
}

/// Consecutive duplicates removed (collinear points kept: they may be segment joints).
pub fn dedup(pts: &[Pt]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// Replace a line's segments by a new polyline. Segments the new polyline shares with the old
/// one at both ends are left untouched; the changed middle reuses the old ids in order and
/// adds or removes the rest. Returns the ids of the line's segments after the change.
pub fn replace_line(v: &mut View, line: &Line, pts: &[Pt]) -> Vec<ItemId> {
    replace_line_diff(v, line, pts).0
}

/// [`replace_line`], also returning the ids of the segments that changed.
pub fn replace_line_diff(v: &mut View, line: &Line, pts: &[Pt]) -> (Vec<ItemId>, Vec<ItemId>) {
    let pts = dedup(pts);
    let old = &line.pts;
    let (no, nn) = (old.len(), pts.len());
    let mut pre = old.iter().zip(&pts).take_while(|(a, b)| a == b).count();
    let mut suf = old.iter().rev().zip(pts.iter().rev()).take_while(|(a, b)| a == b).count();
    // Shared segments: `pre - 1` at the start, `suf - 1` at the end, without overlap.
    let max_shared = (no - 1).min(nn.saturating_sub(1));
    if pre.saturating_sub(1) + suf.saturating_sub(1) > max_shared {
        suf = (max_shared + 1).saturating_sub(pre.saturating_sub(1)).max(1);
        pre = pre.min(max_shared + 1);
    }
    let (sp, ss) = (pre.saturating_sub(1), suf.saturating_sub(1));
    let old_mid: Vec<ItemId> = line.segs[sp..line.segs.len() - ss].to_vec();
    let new_mid_pts = &pts[sp..nn - ss];
    let mut ids: Vec<ItemId> = line.segs[..sp].to_vec();
    let mut changed = Vec::new();
    let mut k = 0;
    for w in new_mid_pts.windows(2) {
        let it = Item::Segment(Segment { net: line.net, layer: line.layer, a: w[0], b: w[1], width: line.width, locked: false });
        let id = if k < old_mid.len() {
            v.replace(old_mid[k], it);
            old_mid[k]
        } else {
            v.add(it)
        };
        ids.push(id);
        changed.push(id);
        k += 1;
    }
    for &o in old_mid.iter().skip(k) {
        v.remove(o);
    }
    ids.extend_from_slice(&line.segs[line.segs.len() - ss..]);
    (ids, changed)
}

/// Add a polyline as new segments.
pub fn add_polyline(v: &mut View, pts: &[Pt], net: NetId, layer: u8, width: Nm) -> Vec<ItemId> {
    simplify(pts)
        .windows(2)
        .map(|w| v.add(Item::Segment(Segment { net, layer, a: w[0], b: w[1], width, locked: false })))
        .collect()
}
