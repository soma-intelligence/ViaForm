//! Walkaround: the shortest 45 degree path around obstacles.
//!
//! Each nearby obstacle is grown by the clearance plus half the track width and wrapped in the
//! convex hull of circumscribed octagons (flat sides on the axes and diagonals). The hull
//! vertices, the start and the goal are graph nodes; two nodes are joined when one of the two
//! 45 degree doglegs between them is clear (checked exactly against the copper, not against
//! the hulls). A* with the octile distance as cost and heuristic then gives the shortest
//! octilinear path through those nodes. The search area starts around the start and goal and
//! doubles when no path is found. When the goal itself is blocked, the path ends at the
//! reachable node closest to it.

use crate::geom::{Bbox, Nm, Posture, Pt, convex_hull, dogleg, mm, octile, simplify};
use crate::model::{Item, ItemId, NetId};
use crate::shape::Shape;
use crate::view::View;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Extra distance (nm) hulls keep from the rule, so paths along hull edges stay legal.
pub const MARGIN: Nm = 500;

/// The track being routed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub net: NetId,
    pub layer: u8,
    pub width: Nm,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    pub path: Vec<Pt>,
    pub reached: bool,
}

/// Hull points of an item grown for a track of `t`.
pub fn grown_points(v: &View, t: &Track, it: &Item) -> Vec<Pt> {
    let need = if it.is_copper() { v.base.required(t.net, it.net()) } else { 0 };
    it.shape().inflated_points((need + t.width / 2 + MARGIN) as f64)
}

fn dogleg_clear(v: &View, t: &Track, a: Pt, b: Pt, skip: &dyn Fn(ItemId) -> bool) -> Option<Posture> {
    for p in [Posture::DiagonalFirst, Posture::StraightFirst] {
        let pts = dogleg(a, b, p);
        let ok = pts.windows(2).all(|w| {
            let pr = crate::view::Probe {
                shape: Shape::Cap { a: w[0], b: w[1], r: t.width as f64 / 2.0 },
                net: t.net,
                layers: 1 << t.layer,
            };
            !v.collides(&pr, skip)
        });
        if ok {
            return Some(p);
        }
        if pts.len() == 2 {
            break; // straight or diagonal: both postures are the same path
        }
    }
    None
}

fn nodes_for(v: &View, t: &Track, start: Pt, goal: Pt, region: Bbox, skip: &dyn Fn(ItemId) -> bool) -> Vec<Pt> {
    let mut nodes = vec![start, goal];
    for id in v.query(1 << t.layer, region, None) {
        if skip(id) {
            continue;
        }
        let Some(it) = v.item(id) else { continue };
        if it.is_copper() && it.net() == t.net && t.net != 0 {
            continue;
        }
        nodes.extend(convex_hull(grown_points(v, t, it)));
    }
    if let Some(outline) = &v.base.outline {
        let grow = (v.base.rules.edge_clearance + t.width / 2 + MARGIN) as f64;
        for i in 0..outline.len() {
            let e = Shape::Cap { a: outline[i], b: outline[(i + 1) % outline.len()], r: 0.0 };
            if e.bbox().overlaps(&region) {
                nodes.extend(convex_hull(e.inflated_points(grow)));
            }
        }
    }
    let (head, rest) = nodes.split_at(2);
    let mut rest = rest.to_vec();
    rest.retain(|p| region.contains(*p) && *p != start && *p != goal);
    rest.sort();
    rest.dedup();
    let mut out = head.to_vec();
    out.extend(rest);
    out
}

fn search(v: &View, t: &Track, nodes: &[Pt], skip: &dyn Fn(ItemId) -> bool) -> (Vec<Pt>, bool) {
    let n = nodes.len();
    let goal = nodes[1];
    let mut g = vec![f64::INFINITY; n];
    let mut parent = vec![usize::MAX; n];
    let mut posture = vec![Posture::StraightFirst; n];
    let mut closed = vec![false; n];
    let key = |f: f64| (f * 16.0).round() as i64;
    let mut heap = BinaryHeap::new();
    g[0] = 0.0;
    heap.push(Reverse((key(octile(nodes[0], goal)), 0usize)));
    let mut reached = false;
    while let Some(Reverse((_, u))) = heap.pop() {
        if closed[u] {
            continue;
        }
        closed[u] = true;
        if u == 1 {
            reached = true;
            break;
        }
        for w in 1..n {
            if closed[w] {
                continue;
            }
            let c = g[u] + octile(nodes[u], nodes[w]);
            if c >= g[w] - 1e-6 {
                continue;
            }
            if let Some(p) = dogleg_clear(v, t, nodes[u], nodes[w], skip) {
                g[w] = c;
                parent[w] = u;
                posture[w] = p;
                heap.push(Reverse((key(c + octile(nodes[w], goal)), w)));
            }
        }
    }
    let end = if reached {
        1
    } else {
        (0..n)
            .filter(|&i| closed[i])
            .min_by(|&a, &b| {
                nodes[a].dist(goal).total_cmp(&nodes[b].dist(goal)).then(g[a].total_cmp(&g[b])).then(a.cmp(&b))
            })
            .unwrap_or(0)
    };
    let mut chain = vec![end];
    while chain[chain.len() - 1] != 0 {
        chain.push(parent[chain[chain.len() - 1]]);
    }
    chain.reverse();
    let mut path = vec![nodes[0]];
    for w in chain.windows(2) {
        path.extend(dogleg(nodes[w[0]], nodes[w[1]], posture[w[1]]).into_iter().skip(1));
    }
    (simplify(&path), reached)
}

/// Shortest 45 degree path from `start` to `goal` for track `t`, ignoring items `skip` names.
pub fn walkaround(v: &View, t: &Track, start: Pt, goal: Pt, skip: &dyn Fn(ItemId) -> bool) -> Walk {
    if start == goal {
        return Walk { path: vec![start], reached: true };
    }
    let mut grow = mm(2.0) + t.width + v.base.max_clearance();
    let mut last = Walk { path: vec![start], reached: false };
    let at_goal = crate::view::Probe { shape: Shape::Cap { a: goal, b: goal, r: t.width as f64 / 2.0 }, net: t.net, layers: 1 << t.layer };
    let rounds = if v.collides(&at_goal, skip) { 1 } else { 5 };
    for _ in 0..rounds {
        let region = Bbox::of_points(&[start, goal]).grow(grow);
        let nodes = nodes_for(v, t, start, goal, region, skip);
        let (path, reached) = search(v, t, &nodes, skip);
        if reached {
            return Walk { path, reached };
        }
        last = Walk { path, reached };
        grow *= 2;
    }
    last
}
