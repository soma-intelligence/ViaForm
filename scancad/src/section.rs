//! `scan.section_sketch`: cut the mesh by a plane, chain the cut into polylines, then fit lines,
//! arcs and circles so the result is a sketch the engine can constrain and extrude.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::geom::{P2, V3, dist_point_segment2, fit_circle, polygon_area};
use crate::mesh::Mesh;

/// A sketch plane: `u`, `v` span it, `normal = u x v`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlaneFrame {
    pub origin: V3,
    pub normal: V3,
    pub u: V3,
    pub v: V3,
}

impl PlaneFrame {
    /// Named planes: `XY` (normal +Z, u X, v Y), `YZ` (normal +X, u Y, v Z), `XZ` (normal +Y,
    /// u Z, v X), moved along the normal by `offset`.
    pub fn named(name: &str, offset: f64) -> Option<PlaneFrame> {
        let (n, u, v) = match name.trim().to_ascii_uppercase().as_str() {
            "XY" => (V3::Z, V3::X, V3::Y),
            "YZ" => (V3::X, V3::Y, V3::Z),
            "XZ" => (V3::Y, V3::Z, V3::X),
            _ => return None,
        };
        Some(PlaneFrame { origin: n * offset, normal: n, u, v })
    }

    /// Plane through `origin` with `normal`; `u` follows the rule of ScanKit `anyPerpendicular`.
    pub fn from_normal(origin: V3, normal: V3) -> PlaneFrame {
        let n = normal.normalized();
        let u = n.any_perpendicular();
        PlaneFrame { origin, normal: n, u, v: n.cross(u) }
    }

    pub fn to2(&self, p: V3) -> P2 {
        let w = p - self.origin;
        [w.dot(self.u), w.dot(self.v)]
    }

    pub fn to3(&self, q: P2) -> V3 {
        self.origin + self.u * q[0] + self.v * q[1]
    }

    pub fn offset(&self, d: f64) -> PlaneFrame {
        PlaneFrame { origin: self.origin + self.normal * d, ..*self }
    }
}

/// A sketch curve in plane coordinates (mm).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Curve {
    Line { start: P2, end: P2 },
    /// Arc from `start` to `end` around `center`, counter clockwise when `ccw`.
    Arc { center: P2, radius: f64, start: P2, end: P2, ccw: bool },
    Circle { center: P2, radius: f64 },
}

impl Curve {
    pub fn start(&self) -> P2 {
        match self {
            Curve::Line { start, .. } | Curve::Arc { start, .. } => *start,
            Curve::Circle { center, radius } => [center[0] + radius, center[1]],
        }
    }
    pub fn end(&self) -> P2 {
        match self {
            Curve::Line { end, .. } | Curve::Arc { end, .. } => *end,
            Curve::Circle { center, radius } => [center[0] + radius, center[1]],
        }
    }

    /// Distance from a point to the curve.
    pub fn distance(&self, q: P2) -> f64 {
        match self {
            Curve::Line { start, end } => dist_point_segment2(q, *start, *end),
            Curve::Circle { center, radius } => (d2(q, *center) - radius).abs(),
            Curve::Arc { center, radius, start, end, ccw } => {
                if on_arc(q, *center, *start, *end, *ccw) {
                    (d2(q, *center) - radius).abs()
                } else {
                    d2(q, *start).min(d2(q, *end))
                }
            }
        }
    }

    /// Polyline approximation with chord error under `tol`.
    pub fn polyline(&self, tol: f64) -> Vec<P2> {
        match self {
            Curve::Line { start, end } => vec![*start, *end],
            Curve::Circle { center, radius } => {
                let n = segments_for(*radius, 2.0 * std::f64::consts::PI, tol);
                (0..n)
                    .map(|k| {
                        let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
                        [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
                    })
                    .collect()
            }
            Curve::Arc { center, radius, start, end, ccw } => {
                let a0 = (start[1] - center[1]).atan2(start[0] - center[0]);
                let sweep = sweep_of(*center, *start, *end, *ccw);
                let n = segments_for(*radius, sweep.abs(), tol);
                let mut out: Vec<P2> = (0..n)
                    .map(|k| {
                        let a = a0 + sweep * k as f64 / n as f64;
                        [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
                    })
                    .collect();
                out.push(*end);
                out
            }
        }
    }
}

fn segments_for(r: f64, sweep: f64, tol: f64) -> usize {
    let step = if r > tol { 2.0 * (1.0 - tol / r).clamp(-1.0, 1.0).acos() } else { 0.5 };
    ((sweep / step.max(1e-3)).ceil() as usize).clamp(8, 720)
}

fn d2(a: P2, b: P2) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn angle(c: P2, p: P2) -> f64 {
    (p[1] - c[1]).atan2(p[0] - c[0])
}

/// Signed sweep from start to end (positive counter clockwise).
fn sweep_of(c: P2, s: P2, e: P2, ccw: bool) -> f64 {
    let tau = 2.0 * std::f64::consts::PI;
    let mut d = (angle(c, e) - angle(c, s)).rem_euclid(tau);
    if !ccw {
        d -= tau;
    }
    if d.abs() < 1e-12 {
        d = if ccw { tau } else { -tau };
    }
    d
}

fn on_arc(q: P2, c: P2, s: P2, e: P2, ccw: bool) -> bool {
    let tau = 2.0 * std::f64::consts::PI;
    let total = sweep_of(c, s, e, ccw);
    let mut dq = (angle(c, q) - angle(c, s)).rem_euclid(tau);
    if !ccw {
        dq -= tau;
    }
    if ccw { dq <= total } else { dq >= total }
}

/// One chained cut and its fitted curves.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Profile {
    /// The chain came back to its start and the curves close end to start.
    pub closed: bool,
    /// Signed area of the cut polyline (positive counter clockwise in the plane), mm².
    pub area_mm2: f64,
    pub points: usize,
    pub curves: Vec<Curve>,
    pub rms_mm: f64,
    pub max_mm: f64,
    #[serde(skip)]
    pub polyline: Vec<P2>,
}

/// Result of a section.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Section {
    pub plane: PlaneFrame,
    pub tolerance_mm: f64,
    pub profiles: Vec<Profile>,
    pub closed: bool,
    pub rms_mm: f64,
    pub max_mm: f64,
}

/// Cut and chain: polylines in plane coordinates, with a closed flag.
pub fn cut(mesh: &Mesh, plane: &PlaneFrame) -> Vec<(Vec<P2>, bool)> {
    let n = plane.normal.normalized();
    let scale = mesh.bounds().diagonal().max(1e-9) * 1e-9;
    let d: Vec<f64> = mesh
        .positions
        .iter()
        .map(|&p| {
            let x = (p - plane.origin).dot(n);
            if x.abs() < scale { scale } else { x }
        })
        .collect();
    // Segments keyed by the mesh edges they cross, so neighbours share endpoints exactly.
    let mut point_of: HashMap<(u32, u32), P2> = HashMap::new();
    let mut segs: Vec<[(u32, u32); 2]> = Vec::new();
    for t in &mesh.triangles {
        let mut ends = Vec::with_capacity(2);
        for k in 0..3 {
            let (i, j) = (t[k], t[(k + 1) % 3]);
            let (di, dj) = (d[i as usize], d[j as usize]);
            if (di < 0.0) != (dj < 0.0) {
                let key = (i.min(j), i.max(j));
                point_of.entry(key).or_insert_with(|| {
                    let (a, b) = (mesh.positions[key.0 as usize], mesh.positions[key.1 as usize]);
                    let (da, db) = (d[key.0 as usize], d[key.1 as usize]);
                    plane.to2(a + (b - a) * (da / (da - db)))
                });
                ends.push(key);
            }
        }
        if ends.len() == 2 && ends[0] != ends[1] {
            segs.push([ends[0], ends[1]]);
        }
    }
    let mut adj: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (s, e) in segs.iter().enumerate() {
        adj.entry(e[0]).or_default().push(s);
        adj.entry(e[1]).or_default().push(s);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    // Start open chains at dangling ends first, then closed loops.
    let mut starts: Vec<usize> = (0..segs.len())
        .filter(|&s| segs[s].iter().any(|k| adj[k].len() == 1))
        .collect();
    starts.extend(0..segs.len());
    for s0 in starts {
        if used[s0] {
            continue;
        }
        used[s0] = true;
        let [a, b] = segs[s0];
        let (first, mut cur) = (a, b);
        let mut keys = vec![first, cur];
        loop {
            let next = adj[&cur].iter().copied().find(|&s| !used[s]);
            let Some(s) = next else { break };
            used[s] = true;
            let [p, q] = segs[s];
            cur = if p == cur { q } else { p };
            if cur == first {
                keys.push(cur);
                break;
            }
            keys.push(cur);
        }
        let closed = keys.len() > 3 && keys.first() == keys.last();
        if closed {
            keys.pop();
        }
        let pts: Vec<P2> = keys.iter().map(|k| point_of[k]).collect();
        out.push((pts, closed));
    }
    out
}

/// Section with fitted curves. `tol` is the largest distance allowed between a cut point and
/// its curve.
pub fn section(mesh: &Mesh, plane: &PlaneFrame, tol: f64) -> Section {
    let mut profiles = Vec::new();
    for (pts, closed) in cut(mesh, plane) {
        let pts = dedup(&pts, tol * 0.05);
        if pts.len() < 2 {
            continue;
        }
        let curves = fit_curves(&pts, closed, tol);
        let dists: Vec<f64> = pts
            .iter()
            .map(|&q| curves.iter().map(|c| c.distance(q)).fold(f64::INFINITY, f64::min))
            .collect();
        let rms = (dists.iter().map(|d| d * d).sum::<f64>() / dists.len().max(1) as f64).sqrt();
        let max = dists.iter().copied().fold(0.0, f64::max);
        let joined = !curves.is_empty()
            && match curves.as_slice() {
                [Curve::Circle { .. }] => true,
                cs => cs.windows(2).all(|w| w[0].end() == w[1].start()) && cs[cs.len() - 1].end() == cs[0].start(),
            };
        profiles.push(Profile {
            closed: closed && joined,
            area_mm2: if closed { polygon_area(&pts) } else { 0.0 },
            points: pts.len(),
            curves,
            rms_mm: rms,
            max_mm: max,
            polyline: pts,
        });
    }
    let all: Vec<(f64, usize)> = profiles.iter().map(|p| (p.rms_mm, p.points)).collect();
    let n: usize = all.iter().map(|a| a.1).sum();
    let rms = if n > 0 { (all.iter().map(|(r, k)| r * r * *k as f64).sum::<f64>() / n as f64).sqrt() } else { 0.0 };
    Section {
        plane: *plane,
        tolerance_mm: tol,
        closed: !profiles.is_empty() && profiles.iter().all(|p| p.closed),
        max_mm: profiles.iter().map(|p| p.max_mm).fold(0.0, f64::max),
        rms_mm: rms,
        profiles,
    }
}

fn dedup(pts: &[P2], eps: f64) -> Vec<P2> {
    let mut out: Vec<P2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_none_or(|q| d2(*q, p) > eps) {
            out.push(p);
        }
    }
    out
}

/// Line fit: max distance of `pts` to the chord.
fn line_ok(pts: &[P2], tol: f64) -> bool {
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    if d2(a, b) < tol {
        return pts.len() <= 2;
    }
    pts.iter().all(|&q| dist_point_segment2(q, a, b) < tol)
}

/// Circle fit on a run: centre, radius, if every point is within `tol` and the run turns one way.
fn arc_ok(pts: &[P2], tol: f64, max_r: f64) -> Option<(P2, f64)> {
    if pts.len() < 5 {
        return None;
    }
    let (c, r) = fit_circle(pts)?;
    if r > max_r || r < tol {
        return None;
    }
    if pts.iter().any(|&q| (d2(q, c) - r).abs() > tol) {
        return None;
    }
    // Monotone angle (no back and forth) and sweep under a full turn.
    let mut total = 0.0;
    let mut sign = 0.0;
    for w in pts.windows(2) {
        let mut da = angle(c, w[1]) - angle(c, w[0]);
        if da > std::f64::consts::PI {
            da -= 2.0 * std::f64::consts::PI;
        }
        if da < -std::f64::consts::PI {
            da += 2.0 * std::f64::consts::PI;
        }
        if sign == 0.0 && da.abs() > 1e-12 {
            sign = da.signum();
        }
        if da * sign < -1e-9 {
            return None;
        }
        total += da;
    }
    (total.abs() < 2.0 * std::f64::consts::PI - 1e-6).then_some((c, r))
}

/// An arc must bend: its sagitta must exceed the tolerance, or it is a line.
fn arc_bends(pts: &[P2], c: P2, r: f64, tol: f64) -> bool {
    let chord = d2(pts[0], pts[pts.len() - 1]);
    let sagitta = r - (r * r - (chord / 2.0).powi(2)).max(0.0).sqrt();
    let half_turn = (angle(c, pts[pts.len() / 2]) - angle(c, pts[0])).abs() > std::f64::consts::FRAC_PI_2;
    sagitta > tol * 1.5 || half_turn
}

/// Largest `j` in `i+1..=max` with `ok(i..=j)`, by doubling then bisection.
fn grow(i: usize, max: usize, min_len: usize, ok: &dyn Fn(usize, usize) -> bool) -> usize {
    if i + min_len > max || !ok(i, i + min_len) {
        return i + 1;
    }
    let mut good = i + min_len;
    let mut step = (min_len * 2).max(2);
    let mut bad = None;
    while good < max {
        let j = (i + step).min(max);
        if ok(i, j) {
            good = j;
            step *= 2;
        } else {
            bad = Some(j);
            break;
        }
    }
    if let Some(mut hi) = bad {
        while hi - good > 1 {
            let mid = (good + hi) / 2;
            if ok(i, mid) {
                good = mid;
            } else {
                hi = mid;
            }
        }
    }
    good
}

enum Piece {
    Line(usize, usize),
    Arc(usize, usize),
}

/// Lines, arcs and circles through a polyline.
pub fn fit_curves(pts_in: &[P2], closed: bool, tol: f64) -> Vec<Curve> {
    let diag = {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in pts_in {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        d2(lo, hi)
    };
    let max_r = diag * 50.0 + 1.0;
    if closed && pts_in.len() >= 8
        && let Some((c, r)) = fit_circle(pts_in)
            && pts_in.iter().all(|&q| (d2(q, c) - r).abs() < tol)
            && r < max_r
        {
            return vec![Curve::Circle { center: c, radius: r }];
        }
    // Closed loops start at the sharpest corner, so no piece wraps around the seam.
    let mut pts: Vec<P2> = pts_in.to_vec();
    if closed {
        let n = pts.len();
        let turn = |i: usize| {
            let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
            (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]).abs()
        };
        let k = (0..n).max_by(|&a, &b| turn(a).partial_cmp(&turn(b)).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
        pts.rotate_left(k);
        pts.push(pts[0]);
    }
    let last = pts.len() - 1;
    let lok = |i: usize, j: usize| line_ok(&pts[i..=j], tol);
    let aok = |i: usize, j: usize| arc_ok(&pts[i..=j], tol, max_r).is_some();
    let mut pieces = Vec::new();
    let mut i = 0;
    while i < last {
        let jl = grow(i, last, 1, &lok);
        let ja = if last - i >= 4 { grow(i, last, 4, &aok) } else { i };
        let arc_valid = ja > i + 3
            && arc_ok(&pts[i..=ja], tol, max_r).is_some_and(|(c, r)| arc_bends(&pts[i..=ja], c, r, tol));
        if arc_valid && (ja - i) as f64 > (jl - i) as f64 * 1.15 {
            pieces.push(Piece::Arc(i, ja));
            i = ja;
        } else {
            pieces.push(Piece::Line(i, jl));
            i = jl;
        }
    }
    // Merge collinear neighbouring lines.
    let mut merged: Vec<Piece> = Vec::new();
    for p in pieces {
        if let (Some(Piece::Line(a, _)), Piece::Line(_, d)) = (merged.last(), &p)
            && lok(*a, *d)
        {
            let a = *a;
            let d = *d;
            merged.pop();
            merged.push(Piece::Line(a, d));
            continue;
        }
        if let (Some(Piece::Arc(a, _)), Piece::Arc(_, d)) = (merged.last(), &p)
            && aok(*a, *d)
        {
            let a = *a;
            let d = *d;
            merged.pop();
            merged.push(Piece::Arc(a, d));
            continue;
        }
        merged.push(p);
    }
    build(&pts, &merged, closed, tol, max_r)
}

/// Least squares line through points: point and unit direction.
fn line_fit(pts: &[P2]) -> (P2, P2) {
    let n = pts.len() as f64;
    let mx = pts.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = pts.iter().map(|p| p[1]).sum::<f64>() / n;
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for p in pts {
        let (dx, dy) = (p[0] - mx, p[1] - my);
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
    }
    let a = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    ([mx, my], [a.cos(), a.sin()])
}

fn intersect(p: (P2, P2), q: (P2, P2)) -> Option<P2> {
    let (a, d) = p;
    let (b, e) = q;
    let den = d[0] * e[1] - d[1] * e[0];
    if den.abs() < 0.02 {
        return None; // nearly parallel (about 1 degree)
    }
    let t = ((b[0] - a[0]) * e[1] - (b[1] - a[1]) * e[0]) / den;
    Some([a[0] + d[0] * t, a[1] + d[1] * t])
}

/// Turn pieces into curves sharing exact end points: line-line corners at the intersection of
/// the fitted lines, other joints at the cut point; arcs keep their centre on the bisector of
/// their end points, so they pass through both exactly.
fn build(pts: &[P2], pieces: &[Piece], closed: bool, tol: f64, max_r: f64) -> Vec<Curve> {
    let m = pieces.len();
    if m == 0 {
        return Vec::new();
    }
    let range = |p: &Piece| match p {
        Piece::Line(a, b) | Piece::Arc(a, b) => (*a, *b),
    };
    let lines: Vec<Option<(P2, P2)>> = pieces
        .iter()
        .map(|p| match p {
            Piece::Line(a, b) => Some(line_fit(&pts[*a..=*b])),
            Piece::Arc(..) => None,
        })
        .collect();
    // Joint k is between piece k-1 and piece k (joint 0 at the start).
    let mut joints: Vec<P2> = (0..=m)
        .map(|k| if k < m { pts[range(&pieces[k]).0] } else { pts[range(&pieces[m - 1]).1] })
        .collect();
    #[allow(clippy::needless_range_loop)]
    // Interior joints, and the seam of a closed loop (joint 0, copied to joint m below).
    for k in 0..m {
        let (prev, next) = if k == 0 {
            if !closed || m < 2 {
                continue;
            }
            (m - 1, 0)
        } else {
            (k - 1, k)
        };
        if let (Some(a), Some(b)) = (lines[prev], lines[next])
            && let Some(c) = intersect(a, b)
            && d2(c, joints[k]) < 10.0 * tol.max(1e-6)
        {
            joints[k] = c;
        }
    }
    if closed {
        joints[m] = joints[0];
    } else {
        // Open ends: project on their own line.
        if let Some(l) = lines[0] {
            joints[0] = project(joints[0], l);
        }
        if let Some(l) = lines[m - 1] {
            joints[m] = project(joints[m], l);
        }
    }
    let mut out = Vec::with_capacity(m);
    for (k, p) in pieces.iter().enumerate() {
        let (s, e) = (joints[k], joints[k + 1]);
        match p {
            Piece::Line(..) => out.push(Curve::Line { start: s, end: e }),
            Piece::Arc(a, b) => {
                let run = &pts[*a..=*b];
                let (c0, _) = arc_ok(run, tol, max_r).or_else(|| fit_circle(run)).unwrap_or((s, d2(s, e) / 2.0));
                // Centre on the bisector of s e, nearest the fitted centre.
                let mid = [(s[0] + e[0]) / 2.0, (s[1] + e[1]) / 2.0];
                let dir = [-(e[1] - s[1]), e[0] - s[0]];
                let l = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(1e-12);
                let dir = [dir[0] / l, dir[1] / l];
                let t = (c0[0] - mid[0]) * dir[0] + (c0[1] - mid[1]) * dir[1];
                let c = [mid[0] + dir[0] * t, mid[1] + dir[1] * t];
                let r = d2(c, s);
                // Orientation: the way that passes through the middle cut point.
                let q = run[run.len() / 2];
                let ccw = arc_direction(c, s, e, q).unwrap_or(true);
                out.push(Curve::Arc { center: c, radius: r, start: s, end: e, ccw });
            }
        }
    }
    out
}

/// Direction for which the arc from `s` to `e` around `c` passes through `q`.
fn arc_direction(c: P2, s: P2, e: P2, q: P2) -> Option<bool> {
    if on_arc(q, c, s, e, true) {
        Some(true)
    } else if on_arc(q, c, s, e, false) {
        Some(false)
    } else {
        None
    }
}

fn project(q: P2, l: (P2, P2)) -> P2 {
    let (a, d) = l;
    let t = (q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1];
    [a[0] + d[0] * t, a[1] + d[1] * t]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_with_rounded_corner_gives_lines_and_arc() {
        let mut pts = Vec::new();
        for i in 0..50 {
            pts.push([i as f64 * 0.8, 0.0]);
        }
        for i in 0..40 {
            pts.push([40.0, i as f64 * 0.75]);
        }
        // Quarter arc radius 10 from (40,30) to (30,40), centre (30,30).
        for i in 0..30 {
            let a = std::f64::consts::FRAC_PI_2 * i as f64 / 30.0;
            pts.push([30.0 + 10.0 * a.cos(), 30.0 + 10.0 * a.sin()]);
        }
        for i in 0..40 {
            pts.push([30.0 - i as f64 * 0.75, 40.0]);
        }
        for i in 0..50 {
            pts.push([0.0, 40.0 - i as f64 * 0.8]);
        }
        let curves = fit_curves(&pts, true, 0.05);
        let arcs: Vec<_> = curves.iter().filter(|c| matches!(c, Curve::Arc { .. })).collect();
        let lines = curves.iter().filter(|c| matches!(c, Curve::Line { .. })).count();
        assert_eq!(arcs.len(), 1, "{curves:?}");
        assert_eq!(lines, 4, "{curves:?}");
        if let Curve::Arc { radius, ccw, .. } = arcs[0] {
            assert!((radius - 10.0).abs() < 0.05);
            assert!(*ccw);
        }
        for w in curves.windows(2) {
            assert_eq!(w[0].end(), w[1].start());
        }
        assert_eq!(curves.last().unwrap().end(), curves[0].start());
    }
}
