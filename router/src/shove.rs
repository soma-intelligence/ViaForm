//! Push and shove.
//!
//! The pushed items are lines (chains of segments, see [`crate::line`]) and vias. Every item
//! that moves gets a rank: the head of the route is rank 0, then each moved line or via takes
//! the next rank. An item only yields to items of a lower rank. A work queue holds the items
//! that just moved; each one pushes the movable items it collides with:
//!
//! * a line is rerouted around the convex hull of everything it must yield to (the colliding
//!   items of lower rank and the fixed copper it touches), grown by clearance plus half its
//!   width plus a small margin. The hull is made of circumscribed octagons, so the detour hugs
//!   the pusher with 45 degree corners. The part of the line between where it enters and where
//!   it leaves the hull is replaced by the shorter way round the hull boundary that avoids fixed
//!   copper. The line's anchors (pads, vias, junctions, free ends) never move: if one lies inside
//!   the hull the shove is refused;
//! * a via moves straight away from its pushers by the missing clearance, and the line ends
//!   attached to it follow with a 45 degree dogleg.
//!
//! The chain stops when the queue is empty. It fails (and the caller drops the whole step) when
//! a fixed item (pad, keep-out, arc, locked copper, outline) would have to move, when an anchor
//! is caught, or when the iteration limit is reached. Last, every changed item is checked
//! against the full clearance rules.

use crate::geom::{Nm, Posture, Pt, V, convex_hull, dogleg, inside_convex, clip_convex, lerp, point_seg, polyline_length, simplify};
use crate::line::{Line, dedup, line_of, replace_line, replace_line_diff};
use crate::model::{EDGE, Item, ItemId, Via};
use crate::shape::{Shape, distance};
use crate::smooth::smooth_with;
use crate::view::{Probe, View};
use crate::walk::{MARGIN, Track};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ShoveError {
    /// A fixed item (or the outline, item 0) is in the way.
    Fixed { item: ItemId, kind: String },
    /// A line would have to move one of its anchored ends.
    Anchored { item: ItemId },
    IterationLimit { limit: usize },
    /// The only way round would take a track round the start of the route.
    Wrap { item: ItemId },
    /// The chain ended with a clearance violation left.
    Unresolved { a: ItemId, b: ItemId },
}

impl std::fmt::Display for ShoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShoveError::Fixed { item, kind } => write!(f, "fixed {kind} {item} is in the way"),
            ShoveError::Anchored { item } => write!(f, "track {item} is anchored and cannot move"),
            ShoveError::IterationLimit { limit } => write!(f, "shove chain longer than {limit} steps"),
            ShoveError::Wrap { item } => write!(f, "track {item} would have to swing round the route start"),
            ShoveError::Unresolved { a, b } => write!(f, "items {a} and {b} still collide"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ShoveCfg {
    pub max_iterations: usize,
    pub smooth: bool,
}

impl Default for ShoveCfg {
    fn default() -> Self {
        ShoveCfg { max_iterations: 400, smooth: true }
    }
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ShoveStats {
    /// Push operations (a line or via may be pushed more than once in a chain).
    pub iterations: usize,
    /// Distinct lines that moved.
    pub lines_moved: usize,
    pub vias_moved: usize,
}

struct Ctx {
    roots: Vec<Pt>,
    runs: BTreeMap<u32, Vec<ItemId>>,
    memo: std::collections::HashMap<(Pt, Pt), Vec<ItemId>, std::hash::BuildHasherDefault<crate::model::CellHasher>>,
    moved_lines: BTreeSet<ItemId>,
    rank: BTreeMap<ItemId, u32>,
    next_rank: u32,
    queue: VecDeque<ItemId>,
    stats: ShoveStats,
}

fn fixed_kind(it: &Item) -> String {
    match it {
        Item::Segment(_) => "locked segment".into(),
        Item::Via(_) => "locked via".into(),
        other => other.kind().into(),
    }
}

/// Convex hull of a hull and more items grown for a line of `t`.
fn hull_add<'i>(mut pts: Vec<Pt>, v: &View, t: &Track, ids: impl Iterator<Item = &'i ItemId>) -> Vec<Pt> {
    for id in ids {
        if let Some(it) = v.item(*id) {
            let need = if it.is_copper() { v.base.required(t.net, it.net()) } else { 0 };
            pts.extend(it.shape().inflated_points((need + t.width / 2 + MARGIN) as f64));
        }
    }
    convex_hull(pts)
}

fn edge_index(p: Pt, hull: &[Pt]) -> usize {
    let n = hull.len();
    (0..n)
        .min_by(|&i, &j| {
            let di = point_seg(p.v(), hull[i].v(), hull[(i + 1) % n].v()).0;
            let dj = point_seg(p.v(), hull[j].v(), hull[(j + 1) % n].v()).0;
            di.total_cmp(&dj).then(i.cmp(&j))
        })
        .unwrap_or(0)
}

/// The polyline rerouted around a convex hull: counterclockwise along the hull, then
/// clockwise. A single unchanged copy when it does not enter the hull.
pub fn walk_around_hull(pts: &[Pt], hull: &[Pt]) -> Vec<Vec<Pt>> {
    let n = hull.len();
    let mut first: Option<(usize, f64)> = None;
    let mut last: Option<(usize, f64)> = None;
    for k in 0..pts.len().saturating_sub(1) {
        if let Some((t0, t1)) = clip_convex(pts[k], pts[k + 1], hull)
            && t1 - t0 > 1e-12
        {
            if first.is_none() {
                first = Some((k, t0));
            }
            last = Some((k, t1));
        }
    }
    let (Some((k_in, t_in)), Some((k_out, t_out))) = (first, last) else {
        return vec![pts.to_vec()];
    };
    let e = lerp(pts[k_in], pts[k_in + 1], t_in);
    let x = lerp(pts[k_out], pts[k_out + 1], t_out);
    let (ei, eo) = (edge_index(e, hull), edge_index(x, hull));
    let along = |p: Pt, i: usize| point_seg(p.v(), hull[i].v(), hull[(i + 1) % n].v()).1;
    let mut ccw = Vec::new();
    let mut cw = Vec::new();
    if ei == eo && along(e, ei) <= along(x, ei) {
        cw.extend((0..n).map(|k| hull[(ei + n - k) % n]));
    } else if ei == eo {
        ccw.extend((1..=n).map(|k| hull[(ei + k) % n]));
    } else {
        let mut i = (ei + 1) % n;
        loop {
            ccw.push(hull[i]);
            if i == eo {
                break;
            }
            i = (i + 1) % n;
        }
        let mut i = ei;
        loop {
            cw.push(hull[i]);
            if i == (eo + 1) % n {
                break;
            }
            i = (i + n - 1) % n;
        }
    }
    // Only the detour is simplified: the untouched ends keep their joints.
    let build = |verts: &[Pt]| {
        let mut mid = vec![pts[k_in], e];
        mid.extend_from_slice(verts);
        mid.push(x);
        mid.push(pts[k_out + 1]);
        let mid = simplify(&mid);
        let mut out = pts[..k_in].to_vec();
        out.extend(mid);
        out.extend_from_slice(&pts[k_out + 2..]);
        dedup(&out)
    };
    vec![build(&ccw), build(&cw)]
}

/// The run of `new` that differs from `old`, with the shared point on each side.
fn changed_window<'p>(old: &[Pt], new: &'p [Pt]) -> &'p [Pt] {
    let n = new.len();
    let pre = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suf = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    let lo = pre.saturating_sub(1).min(n.saturating_sub(1));
    let hi = n.saturating_sub(suf.saturating_sub(1)).max(lo + 1).min(n);
    &new[lo..hi]
}

impl Ctx {
    fn rank_of(&self, id: ItemId) -> Option<u32> {
        self.rank.get(&id).copied()
    }

    /// Blockers plus the changed runs of the lines they belong to.
    fn expand(&self, b: BTreeSet<ItemId>) -> BTreeSet<ItemId> {
        let mut out = b.clone();
        for id in &b {
            if let Some(run) = self.rank_of(*id).and_then(|r| self.runs.get(&r)) {
                out.extend(run.iter().copied());
            }
        }
        out
    }

    /// Moved items of a lower rank that collide with a line.
    fn ranked_blockers(&self, v: &View, t: &Track, line: &Line, r_line: u32) -> BTreeSet<ItemId> {
        let bb = crate::geom::Bbox::of_points(&line.pts).grow(t.width / 2 + v.base.max_clearance() + 1);
        let all = v.base.all_layers();
        let mut out = BTreeSet::new();
        for (&id, &r) in &self.rank {
            // Unchanged copper was legal against the line before this step.
            if r >= r_line || line.segs.contains(&id) || !matches!(v.changes.get(&id), Some(Some(_))) {
                continue;
            }
            let Some(it) = v.item(id) else { continue };
            if it.layers(all) & (1 << t.layer) == 0 || !it.shape().bbox().overlaps(&bb) {
                continue;
            }
            let hit = line.pts.windows(2).any(|w| {
                let p = Probe { shape: Shape::Cap { a: w[0], b: w[1], r: t.width as f64 / 2.0 }, net: t.net, layers: 1 << t.layer };
                v.conflict(&p, id, it)
            });
            if hit {
                out.insert(id);
            }
        }
        out
    }

    /// Items `pts` (a polyline of track `t`) must yield to: lower rank or fixed.
    /// Results are memoised per segment for the line being shoved (`memo`, cleared per line).
    fn blockers(&mut self, v: &View, t: &Track, pts: &[Pt], own: &BTreeSet<ItemId>, r_line: u32) -> BTreeSet<ItemId> {
        let mut out = BTreeSet::new();
        for w in pts.windows(2) {
            if let Some(hit) = self.memo.get(&(w[0], w[1])) {
                out.extend(hit.iter().copied());
                continue;
            }
            let p = Probe { shape: Shape::Cap { a: w[0], b: w[1], r: t.width as f64 / 2.0 }, net: t.net, layers: 1 << t.layer };
            let hit: Vec<ItemId> = v
                .colliders(&p, &|id| own.contains(&id))
                .into_iter()
                .filter(|&c| {
                    c == EDGE || self.rank_of(c).is_some_and(|r| r < r_line) || v.item(c).is_some_and(|it| !it.movable())
                })
                .collect();
            out.extend(hit.iter().copied());
            self.memo.insert((w[0], w[1]), hit);
        }
        out
    }

    /// Reroute a line around everything it must yield to, trying both ways round the hull
    /// and keeping the shorter one that works.
    fn shove_line(&mut self, v: &View, line: &Line, r_line: u32) -> Result<Vec<Pt>, ShoveError> {
        let t = Track { net: line.net, layer: line.layer, width: line.width };
        let own: BTreeSet<ItemId> = line.segs.iter().copied().collect();
        self.memo.clear();
        // The first round is the same for both ways round: compute it once. The line was
        // legal before this step, so only moved items (lower ranks) can block it now.
        let b0 = self.ranked_blockers(v, &t, line, r_line);
        if b0.contains(&EDGE) {
            return Err(ShoveError::Fixed { item: EDGE, kind: "board outline".into() });
        }
        if b0.is_empty() {
            return Ok(line.pts.clone());
        }
        // A moved line that blocks usually blocks with its whole detour: take the changed run
        // of every blocking line at once (fewer rounds). The head (rank 0) is taken as found.
        let mut runs: BTreeMap<u32, Vec<ItemId>> = BTreeMap::new();
        for (&id, &r) in &self.rank {
            if r > 0 && r < r_line && matches!(v.changes.get(&id), Some(Some(_))) {
                runs.entry(r).or_default().push(id);
            }
        }
        self.runs = runs;
        let b0 = self.expand(b0);
        let hull0 = hull_add(Vec::new(), v, &t, b0.iter());
        let mut best: Option<Vec<Pt>> = None;
        let mut first_err = None;
        for side in 0..2 {
            match self.shove_line_side(v, line, &t, &own, r_line, side, b0.clone(), hull0.clone()) {
                Ok(p) => {
                    if best.as_ref().is_none_or(|b| polyline_length(&p) < polyline_length(b) - 0.5) {
                        best = Some(p);
                    }
                }
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        best.ok_or_else(|| first_err.expect("an error when no side works"))
    }

    /// One way round (0: counterclockwise along the hull, 1: clockwise). The hull grows with
    /// each item the detour meets until the line is clear of everything it yields to.
    #[allow(clippy::too_many_arguments)]
    fn shove_line_side(
        &mut self,
        v: &View,
        line: &Line,
        t: &Track,
        own: &BTreeSet<ItemId>,
        r_line: u32,
        side: usize,
        mut hull_set: BTreeSet<ItemId>,
        mut hull: Vec<Pt>,
    ) -> Result<Vec<Pt>, ShoveError> {
        let (s, e) = (line.pts[0], *line.pts.last().unwrap());
        for _round in 0..8 {
            if inside_convex(s, &hull) || inside_convex(e, &hull) {
                // Report the fixed item when one caused it, else the anchored line.
                if let Some(f) = hull_set.iter().find(|id| v.item(**id).is_some_and(|it| !it.movable())) {
                    let kind = fixed_kind(v.item(*f).unwrap());
                    return Err(ShoveError::Fixed { item: *f, kind });
                }
                return Err(ShoveError::Anchored { item: line.segs[0] });
            }
            let mut cands = walk_around_hull(&line.pts, &hull);
            let current = if cands.len() == 2 { cands.swap_remove(side) } else { cands.swap_remove(0) };
            // Topology: a pushed track never swings round the start of the route.
            let mut ring = line.pts.clone();
            ring.extend(current.iter().rev());
            if self.roots.iter().any(|r| crate::geom::in_polygon(*r, &ring)) {
                return Err(ShoveError::Wrap { item: line.segs[0] });
            }
            // Only the detour can meet anything new: the untouched ends are original copper
            // whose blockers are already in the hull.
            let b = self.blockers(v, t, changed_window(&line.pts, &current), own, r_line);
            if b.contains(&EDGE) {
                return Err(ShoveError::Fixed { item: EDGE, kind: "board outline".into() });
            }
            let fresh: BTreeSet<ItemId> = b.difference(&hull_set).copied().collect();
            if fresh.is_empty() {
                return Ok(current);
            }
            let fresh: Vec<ItemId> = self.expand(fresh).difference(&hull_set).copied().collect();
            hull = hull_add(hull, v, t, fresh.iter());
            hull_set.extend(fresh);
        }
        Err(ShoveError::IterationLimit { limit: 8 })
    }

    fn push_via(&mut self, v: &mut View, id: ItemId, r_via: u32) -> Result<(), ShoveError> {
        let Some(Item::Via(via)) = v.item(id).cloned() else { return Ok(()) };
        let mut pos = via.at;
        for _ in 0..8 {
            let probe = Probe { shape: Shape::Cap { a: pos, b: pos, r: via.diameter as f64 / 2.0 }, net: via.net, layers: v.base.all_layers() };
            let cols = v.colliders(&probe, &|o| o == id);
            let mut worst: Option<(f64, V)> = None;
            for c in cols {
                if c == EDGE {
                    return Err(ShoveError::Fixed { item: EDGE, kind: "board outline".into() });
                }
                let it = v.item(c).expect("collider");
                let yield_to = self.rank_of(c).is_some_and(|r| r < r_via) || !it.movable();
                if !yield_to {
                    continue;
                }
                let need = if it.is_copper() { v.base.required(via.net, it.net()) } else { 0 } as f64;
                let deficit = need - distance(&probe.shape, &it.shape()) + MARGIN as f64;
                let mut dir = pos.v().sub(it.shape().nearest_skeleton(pos.v()));
                if dir.norm() < 1.0 {
                    dir = V::new(1.0, 0.0);
                }
                if worst.as_ref().is_none_or(|(d, _)| deficit > *d) {
                    worst = Some((deficit, dir.unit()));
                }
            }
            let Some((deficit, dir)) = worst else {
                break;
            };
            let step = dir.scale(deficit);
            pos = Pt::new(
                pos.x + if step.x >= 0.0 { step.x.ceil() } else { step.x.floor() } as Nm,
                pos.y + if step.y >= 0.0 { step.y.ceil() } else { step.y.floor() } as Nm,
            );
        }
        // Still blocked after the moves: give up on this via.
        let probe = Probe { shape: Shape::Cap { a: pos, b: pos, r: via.diameter as f64 / 2.0 }, net: via.net, layers: v.base.all_layers() };
        if let Some(c) = v.colliders(&probe, &|o| o == id).into_iter().find(|c| {
            *c == EDGE || v.item(*c).is_some_and(|it| !it.movable()) || self.rank_of(*c).is_some_and(|r| r < r_via)
        }) {
            let kind = if c == EDGE { "board outline".into() } else { fixed_kind(v.item(c).unwrap()) };
            return Err(ShoveError::Fixed { item: c, kind });
        }
        let old = via.at;
        // Lines ending at the via follow it.
        let all = v.base.all_layers();
        let mut attached: Vec<ItemId> = v
            .query(all, crate::geom::Bbox { min: old, max: old }.grow(1), None)
            .into_iter()
            .filter(|s| matches!(v.item(*s), Some(Item::Segment(sg)) if sg.net == via.net && (sg.a == old || sg.b == old)))
            .collect();
        attached.sort_unstable();
        v.replace(id, Item::Via(Via { at: pos, ..via.clone() }));
        self.rank.insert(id, r_via);
        self.queue.push_back(id);
        self.stats.vias_moved += 1;
        let mut done: BTreeSet<ItemId> = BTreeSet::new();
        for s in attached {
            if done.contains(&s) || v.item(s).is_none() {
                continue;
            }
            let Some(line) = line_of(v, s) else { continue };
            done.extend(line.segs.iter().copied());
            let mut pts = line.pts.clone();
            if pts[0] == old {
                pts.reverse();
            }
            if *pts.last().unwrap() != old {
                continue;
            }
            let keep = &pts[..pts.len() - 1];
            let from = keep[keep.len() - 1];
            let mut np = keep.to_vec();
            np.extend(dogleg(from, pos, Posture::DiagonalFirst).into_iter().skip(1));
            let line = Line { pts: line.pts.clone(), ..line };
            let ids = replace_line(v, &line, &np);
            for i in ids {
                self.rank.insert(i, r_via);
                self.queue.push_back(i);
            }
        }
        Ok(())
    }
}

/// Push everything the `head` items collide with. `roots` are the start points of the route:
/// no pushed track may swing round them. On error the view is left half-shoved and must be
/// dropped by the caller.
pub fn shove(v: &mut View, head: &[ItemId], roots: &[Pt], cfg: &ShoveCfg) -> Result<ShoveStats, ShoveError> {
    let mut cx = Ctx { roots: roots.to_vec(), runs: BTreeMap::new(), memo: Default::default(), moved_lines: BTreeSet::new(), rank: BTreeMap::new(), next_rank: 1, queue: VecDeque::new(), stats: ShoveStats::default() };
    for &h in head {
        cx.rank.insert(h, 0);
        cx.queue.push_back(h);
    }
    while let Some(p) = cx.queue.pop_front() {
        let Some(rp) = cx.rank_of(p) else { continue };
        if v.item(p).is_none() {
            continue;
        }
        for o in v.item_colliders(p) {
            // Earlier steps may have moved or removed it (or the pusher).
            let Some(it) = v.item(o).cloned() else {
                if o == EDGE {
                    return Err(ShoveError::Fixed { item: EDGE, kind: "board outline".into() });
                }
                continue;
            };
            let Some(pi) = v.item(p) else { break };
            let probe = v.probe_of(pi);
            if !v.conflict(&probe, o, &it) {
                continue;
            }
            if cx.rank_of(o).is_some_and(|ro| ro <= rp) {
                continue;
            }
            cx.stats.iterations += 1;
            if cx.stats.iterations > cfg.max_iterations {
                return Err(ShoveError::IterationLimit { limit: cfg.max_iterations });
            }
            if !it.movable() {
                return Err(ShoveError::Fixed { item: o, kind: fixed_kind(&it) });
            }
            match it {
                Item::Via(_) => {
                    let r = cx.rank_of(o).unwrap_or_else(|| {
                        cx.next_rank += 1;
                        cx.next_rank - 1
                    });
                    cx.push_via(v, o, r)?;
                }
                Item::Segment(_) => {
                    let Some(line) = line_of(v, o) else { continue };
                    let r = line.segs.iter().filter_map(|s| cx.rank_of(*s)).min().unwrap_or_else(|| {
                        cx.next_rank += 1;
                        cx.next_rank - 1
                    });
                    let pts = cx.shove_line(v, &line, r)?;
                    if pts == line.pts {
                        continue;
                    }
                    let (ids, changed) = replace_line_diff(v, &line, &pts);
                    cx.moved_lines.insert(line.segs[0]);
                    cx.stats.lines_moved = cx.moved_lines.len();
                    for i in ids {
                        cx.rank.insert(i, r);
                    }
                    // Only moved segments can push anything new.
                    cx.queue.extend(changed);
                }
                _ => unreachable!("movable items are segments and vias"),
            }
        }
    }
    if cfg.smooth {
        smooth_moved(v, &cx.rank);
    }
    for id in v.changed_ids() {
        if let Some(b) = v.item_colliders(id).first() {
            return Err(ShoveError::Unresolved { a: id, b: *b });
        }
    }
    Ok(cx.stats)
}

/// Smooth every moved line (rank 1 and up). Only the part of a line that the
/// shove changed is smoothed: the unchanged ends keep their course.
fn smooth_moved(v: &mut View, rank: &BTreeMap<ItemId, u32>) {
    let base = View::new(v.base);
    let mut order: Vec<(u32, ItemId)> = rank.iter().filter(|(_, r)| **r > 0).map(|(id, r)| (*r, *id)).collect();
    // Outermost (last moved) first: its corners free the room the inner ones need.
    order.sort_unstable_by(|a, b| b.cmp(a));
    let mut done: BTreeSet<ItemId> = BTreeSet::new();
    for (_, id) in order {
        if done.contains(&id) || !matches!(v.item(id), Some(Item::Segment(_))) {
            continue;
        }
        let Some(line) = line_of(v, id) else { continue };
        done.extend(line.segs.iter().copied());
        let Some(mut orig) = line_of(&base, line.segs[0]).map(|l| l.pts) else { continue };
        if orig[0] != line.pts[0] {
            orig.reverse();
        }
        let n = line.pts.len();
        let pre = line.pts.iter().zip(&orig).take_while(|(a, b)| a == b).count();
        let suf = line.pts.iter().rev().zip(orig.iter().rev()).take_while(|(a, b)| a == b).count();
        // The changed run plus the unchanged point on each side (kept in place).
        let (lo, hi) = (pre.saturating_sub(1), (n - 1).saturating_sub(suf.saturating_sub(1)).min(n - 1));
        if lo + 1 >= hi {
            continue;
        }
        let t = Track { net: line.net, layer: line.layer, width: line.width };
        let mid = smooth_with(v, &t, &line.pts[lo..=hi], true);
        let mut pts = line.pts[..lo].to_vec();
        pts.extend(mid);
        pts.extend_from_slice(&line.pts[hi + 1..]);
        let pts = dedup(&pts);
        if pts != line.pts {
            let ids = replace_line(v, &line, &pts);
            done.extend(ids);
        }
    }
}

