//! Points, profiles (polygons with holes) and polygon offsets.
//!
//! A region is a list of closed loops, outer loops counter-clockwise and holes clockwise, so the
//! region always lies on the left of a loop. Loops do not repeat their first point.

use crate::{invalid, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::{Add, Mul, Neg, Sub};

/// A point or vector in the XY plane, mm. Serialized as `[x, y]`.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(from = "[f64; 2]", into = "[f64; 2]")]
pub struct P2 {
    pub x: f64,
    pub y: f64,
}

impl From<[f64; 2]> for P2 {
    fn from(a: [f64; 2]) -> Self {
        P2 { x: a[0], y: a[1] }
    }
}

impl From<P2> for [f64; 2] {
    fn from(p: P2) -> Self {
        [p.x, p.y]
    }
}

impl P2 {
    pub const fn new(x: f64, y: f64) -> Self {
        P2 { x, y }
    }
    pub fn dot(self, o: P2) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: P2) -> f64 {
        self.x * o.y - self.y * o.x
    }
    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    pub fn dist(self, o: P2) -> f64 {
        (self - o).len()
    }
    /// Unit vector (zero stays zero).
    pub fn norm(self) -> P2 {
        let l = self.len();
        if l > 0.0 {
            self * (1.0 / l)
        } else {
            self
        }
    }
    /// The vector turned a quarter turn to the left.
    pub fn perp(self) -> P2 {
        P2::new(-self.y, self.x)
    }
    pub fn rotate(self, a: f64) -> P2 {
        let (s, c) = a.sin_cos();
        P2::new(c * self.x - s * self.y, s * self.x + c * self.y)
    }
    pub fn lerp(self, o: P2, t: f64) -> P2 {
        self + (o - self) * t
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl Add for P2 {
    type Output = P2;
    fn add(self, o: P2) -> P2 {
        P2::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for P2 {
    type Output = P2;
    fn sub(self, o: P2) -> P2 {
        P2::new(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f64> for P2 {
    type Output = P2;
    fn mul(self, k: f64) -> P2 {
        P2::new(self.x * k, self.y * k)
    }
}
impl Neg for P2 {
    type Output = P2;
    fn neg(self) -> P2 {
        P2::new(-self.x, -self.y)
    }
}

/// A point in space, mm. Serialized as `[x, y, z]`.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(from = "[f64; 3]", into = "[f64; 3]")]
pub struct P3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl From<[f64; 3]> for P3 {
    fn from(a: [f64; 3]) -> Self {
        P3 {
            x: a[0],
            y: a[1],
            z: a[2],
        }
    }
}

impl From<P3> for [f64; 3] {
    fn from(p: P3) -> Self {
        [p.x, p.y, p.z]
    }
}

impl P3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        P3 { x, y, z }
    }
    pub fn at(p: P2, z: f64) -> Self {
        P3::new(p.x, p.y, z)
    }
    pub fn xy(self) -> P2 {
        P2::new(self.x, self.y)
    }
    pub fn dist(self, o: P3) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2) + (self.z - o.z).powi(2)).sqrt()
    }
    pub fn lerp(self, o: P3, t: f64) -> P3 {
        P3::new(
            self.x + (o.x - self.x) * t,
            self.y + (o.y - self.y) * t,
            self.z + (o.z - self.z) * t,
        )
    }
    pub fn cross(self, o: P3) -> P3 {
        P3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn len(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

impl Sub for P3 {
    type Output = P3;
    fn sub(self, o: P3) -> P3 {
        P3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

/// A closed loop of points (the last point joins the first).
pub type Loop = Vec<P2>;

/// A 2D profile: one outer boundary and its holes, mm. Orientation does not matter on input.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Profile {
    pub outer: Loop,
    #[serde(default)]
    pub holes: Vec<Loop>,
}

impl Profile {
    pub fn new(outer: Loop) -> Self {
        Profile {
            outer,
            holes: Vec::new(),
        }
    }

    pub fn with_hole(mut self, hole: Loop) -> Self {
        self.holes.push(hole);
        self
    }

    /// Axis-aligned rectangle.
    pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Profile::new(rect_loop(x0, y0, x1, y1))
    }

    /// Checks the loops: at least three distinct points, finite, not flat.
    pub fn validate(&self) -> Result<()> {
        for (k, l) in std::iter::once(&self.outer).chain(&self.holes).enumerate() {
            let c = clean(l);
            if c.len() < 3 || c.iter().any(|p| !p.is_finite()) {
                return invalid(format!(
                    "profile loop {k} needs at least three distinct finite points"
                ));
            }
            if signed_area(&c).abs() < 1e-9 {
                return invalid(format!("profile loop {k} has no area"));
            }
        }
        Ok(())
    }

    /// The loops as a region: outer counter-clockwise, holes clockwise.
    pub fn loops(&self) -> Vec<Loop> {
        let mut out = Vec::with_capacity(1 + self.holes.len());
        let mut o = clean(&self.outer);
        if signed_area(&o) < 0.0 {
            o.reverse();
        }
        out.push(o);
        for h in &self.holes {
            let mut h = clean(h);
            if signed_area(&h) > 0.0 {
                h.reverse();
            }
            out.push(h);
        }
        out.retain(|l| l.len() >= 3);
        out
    }
}

/// Axis-aligned rectangle loop, counter-clockwise.
pub fn rect_loop(x0: f64, y0: f64, x1: f64, y1: f64) -> Loop {
    vec![
        P2::new(x0, y0),
        P2::new(x1, y0),
        P2::new(x1, y1),
        P2::new(x0, y1),
    ]
}

/// Circle loop with `n` points, counter-clockwise.
pub fn circle_loop(c: P2, r: f64, n: usize) -> Loop {
    let n = n.max(3);
    (0..n)
        .map(|i| c + P2::new(r, 0.0).rotate(std::f64::consts::TAU * i as f64 / n as f64))
        .collect()
}

/// Rounded rectangle loop, counter-clockwise, `seg` points per corner.
pub fn rounded_rect_loop(x0: f64, y0: f64, x1: f64, y1: f64, r: f64, seg: usize) -> Loop {
    let seg = seg.max(1);
    let corners = [
        (x1 - r, y0 + r, -90.0f64),
        (x1 - r, y1 - r, 0.0),
        (x0 + r, y1 - r, 90.0),
        (x0 + r, y0 + r, 180.0),
    ];
    let mut out = Vec::new();
    for (cx, cy, a0) in corners {
        for i in 0..=seg {
            let a = (a0 + 90.0 * i as f64 / seg as f64).to_radians();
            out.push(P2::new(cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    clean(&out)
}

/// Drops repeated points (and a closing point equal to the first).
pub fn clean(l: &[P2]) -> Loop {
    let mut out: Loop = Vec::with_capacity(l.len());
    for &p in l {
        if out.last().is_none_or(|q: &P2| q.dist(p) > 1e-9) {
            out.push(p);
        }
    }
    while out.len() > 1 && out[0].dist(*out.last().unwrap()) <= 1e-9 {
        out.pop();
    }
    out
}

/// Signed area (positive counter-clockwise).
pub fn signed_area(l: &[P2]) -> f64 {
    let n = l.len();
    (0..n).map(|i| l[i].cross(l[(i + 1) % n])).sum::<f64>() * 0.5
}

/// Perimeter of a closed loop.
pub fn loop_length(l: &[P2]) -> f64 {
    let n = l.len();
    (0..n).map(|i| l[i].dist(l[(i + 1) % n])).sum()
}

/// Winding number of the loops around `p`.
pub fn winding(loops: &[Loop], p: P2) -> i32 {
    let mut w = 0;
    for l in loops {
        let n = l.len();
        for i in 0..n {
            let a = l[i];
            let b = l[(i + 1) % n];
            let side = (b - a).cross(p - a);
            if a.y <= p.y {
                if b.y > p.y && side > 0.0 {
                    w += 1;
                }
            } else if b.y <= p.y && side < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

/// Whether `p` is inside the region.
pub fn inside(loops: &[Loop], p: P2) -> bool {
    winding(loops, p) != 0
}

/// Distance from `p` to the segment `a b`.
pub fn seg_dist(p: P2, a: P2, b: P2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.dist(a + ab * t)
}

/// Distance from `p` to the region's boundary.
pub fn boundary_dist(loops: &[Loop], p: P2) -> f64 {
    let mut d = f64::INFINITY;
    for l in loops {
        let n = l.len();
        for i in 0..n {
            d = d.min(seg_dist(p, l[i], l[(i + 1) % n]));
        }
    }
    d
}

/// Bounding box of the loops.
pub fn bbox(loops: &[Loop]) -> (P2, P2) {
    let mut lo = P2::new(f64::INFINITY, f64::INFINITY);
    let mut hi = P2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in loops.iter().flatten() {
        lo = P2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = P2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    (lo, hi)
}

/// Proper intersection of segments `a b` and `c d` (endpoints touching excluded).
fn proper_cross(a: P2, b: P2, c: P2, d: P2) -> bool {
    let d1 = (b - a).cross(c - a);
    let d2 = (b - a).cross(d - a);
    let d3 = (d - c).cross(a - c);
    let d4 = (d - c).cross(b - c);
    let e = 1e-12 * (1.0 + (b - a).len() * (d - c).len());
    ((d1 > e && d2 < -e) || (d1 < -e && d2 > e)) && ((d3 > e && d4 < -e) || (d3 < -e && d4 > e))
}

/// Whether a closed loop crosses itself (non-adjacent edges crossing).
pub fn self_intersects(l: &[P2]) -> bool {
    let n = l.len();
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if proper_cross(l[i], l[(i + 1) % n], l[j], l[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}

/// Whether two closed loops cross each other.
pub fn loops_cross(a: &[P2], b: &[P2]) -> bool {
    let (na, nb) = (a.len(), b.len());
    (0..na).any(|i| (0..nb).any(|j| proper_cross(a[i], a[(i + 1) % na], b[j], b[(j + 1) % nb])))
}

#[derive(Clone, Copy)]
struct Raw {
    a: P2,
    b: P2,
    /// Centre of the arc this chord belongs to (none for an edge offset).
    arc: Option<P2>,
}

/// Offsets a region by `d` mm: `d > 0` grows it, `d < 0` shrinks it. Round joins are
/// polygons within `tol` of the true arcs. The result is a region (outer loops
/// counter-clockwise, holes clockwise), possibly empty or split in several parts.
///
/// Every point of the result's boundary is at distance `|d|` from the input boundary (arcs
/// excepted, within `tol`). The method: offset each edge and add arcs around the vertices on
/// the outer side of a turn, split all those pieces where they cross, keep the pieces whose
/// middle is exactly `|d|` away from the input on the right side, and chain them into loops.
pub fn offset(loops: &[Loop], d: f64, tol: f64) -> Vec<Loop> {
    let loops: Vec<Loop> = loops
        .iter()
        .map(|l| clean(l))
        .filter(|l| l.len() >= 3)
        .collect();
    if d == 0.0 || loops.is_empty() {
        return loops;
    }
    let ad = d.abs();
    let k = -d; // shift along the left normal
    let tol = tol.clamp(1e-5, ad * 0.25);
    let (lo, hi) = bbox(&loops);
    let scale = (hi - lo).len() + ad;
    let eps = 1e-9 * scale.max(1.0);

    let mut raw: Vec<Raw> = Vec::new();
    for l in &loops {
        let n = l.len();
        for i in 0..n {
            let a = l[i];
            let b = l[(i + 1) % n];
            let nl = (b - a).norm().perp();
            raw.push(Raw {
                a: a + nl * k,
                b: b + nl * k,
                arc: None,
            });
        }
        for i in 0..n {
            let v = l[i];
            let t1 = (v - l[(i + n - 1) % n]).norm();
            let t2 = (l[(i + 1) % n] - v).norm();
            let theta = t1.cross(t2).atan2(t1.dot(t2));
            if (k > 0.0 && theta < -1e-12) || (k < 0.0 && theta > 1e-12) {
                let step = 2.0 * (1.0 - tol / ad).clamp(-1.0, 1.0).acos();
                let steps = ((theta.abs() / step.max(1e-6)).ceil() as usize).clamp(1, 4096);
                let u = t1.perp() * k;
                let mut prev = v + u;
                for j in 1..=steps {
                    let p = if j == steps {
                        v + t2.perp() * k
                    } else {
                        v + u.rotate(theta * j as f64 / steps as f64)
                    };
                    raw.push(Raw {
                        a: prev,
                        b: p,
                        arc: Some(v),
                    });
                    prev = p;
                }
            }
        }
    }
    raw.retain(|s| s.a.dist(s.b) > eps);

    // Split every piece where it meets another.
    let m = raw.len();
    let boxes: Vec<(P2, P2)> = raw
        .iter()
        .map(|s| {
            (
                P2::new(s.a.x.min(s.b.x) - eps, s.a.y.min(s.b.y) - eps),
                P2::new(s.a.x.max(s.b.x) + eps, s.a.y.max(s.b.y) + eps),
            )
        })
        .collect();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&i, &j| boxes[i].0.x.total_cmp(&boxes[j].0.x));
    let mut cuts: Vec<Vec<(f64, P2)>> = vec![Vec::new(); m];
    for (oi, &i) in order.iter().enumerate() {
        for &j in &order[oi + 1..] {
            if boxes[j].0.x > boxes[i].1.x {
                break;
            }
            if boxes[j].0.y > boxes[i].1.y || boxes[j].1.y < boxes[i].0.y {
                continue;
            }
            for (t, u, p) in seg_hits(raw[i].a, raw[i].b, raw[j].a, raw[j].b) {
                cuts[i].push((t, p));
                cuts[j].push((u, p));
            }
        }
    }

    let keep = |mid: P2| -> bool {
        let ins = inside(&loops, mid);
        if (k > 0.0) != ins {
            return false;
        }
        boundary_dist(&loops, mid) >= ad - 1e-7 * ad.max(1.0)
    };
    let mut pieces: Vec<(P2, P2)> = Vec::new();
    for (i, s) in raw.iter().enumerate() {
        let mut c = std::mem::take(&mut cuts[i]);
        c.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut pts = vec![s.a];
        for (t, p) in c {
            if t > 1e-12 && t < 1.0 - 1e-12 && pts.last().unwrap().dist(p) > eps {
                pts.push(p);
            }
        }
        if pts.last().unwrap().dist(s.b) > eps {
            pts.push(s.b);
        } else {
            *pts.last_mut().unwrap() = s.b;
        }
        for w in pts.windows(2) {
            let mut mid = w[0].lerp(w[1], 0.5);
            if let Some(c) = s.arc {
                mid = c + (mid - c).norm() * ad;
            }
            if keep(mid) {
                pieces.push((w[0], w[1]));
            }
        }
    }
    chain(pieces, eps.max(1e-9) * 100.0)
}

/// Crossings of segments `a b` and `c d`: (parameter on a b, parameter on c d, point).
fn seg_hits(a: P2, b: P2, c: P2, d: P2) -> Vec<(f64, f64, P2)> {
    let r = b - a;
    let s = d - c;
    let den = r.cross(s);
    let q = c - a;
    let rl = r.len();
    let sl = s.len();
    if den.abs() > 1e-12 * rl * sl {
        let t = q.cross(s) / den;
        let u = q.cross(r) / den;
        let e = 1e-10;
        if t >= -e && t <= 1.0 + e && u >= -e && u <= 1.0 + e {
            let t = t.clamp(0.0, 1.0);
            return vec![(t, u.clamp(0.0, 1.0), a + r * t)];
        }
        return Vec::new();
    }
    // Parallel: only collinear overlaps matter.
    if q.cross(r).abs() > 1e-9 * rl.max(1e-12) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let rr = r.dot(r);
    let ss = s.dot(s);
    if rr <= 0.0 || ss <= 0.0 {
        return out;
    }
    for (p, u) in [(c, 0.0), (d, 1.0)] {
        let t = (p - a).dot(r) / rr;
        if t > 0.0 && t < 1.0 {
            out.push((t, u, p));
        }
    }
    for (p, t) in [(a, 0.0), (b, 1.0)] {
        let u = (p - c).dot(s) / ss;
        if u > 0.0 && u < 1.0 {
            out.push((t, u, p));
        }
    }
    out
}

/// Chains directed pieces into closed loops (pieces left open are dropped).
fn chain(pieces: Vec<(P2, P2)>, tol: f64) -> Vec<Loop> {
    // Drop duplicated pieces and pairs running back over each other.
    let q = |p: P2| ((p.x / tol).round() as i64, (p.y / tol).round() as i64);
    type Key = ((i64, i64), (i64, i64));
    let mut seen: HashMap<Key, usize> = HashMap::new();
    let mut alive = vec![true; pieces.len()];
    for (i, &(a, b)) in pieces.iter().enumerate() {
        let key = (q(a), q(b));
        if seen.contains_key(&key) {
            alive[i] = false;
            continue;
        }
        if let Some(&j) = seen.get(&(q(b), q(a))) {
            if alive[j] {
                alive[j] = false;
                alive[i] = false;
                continue;
            }
        }
        seen.insert(key, i);
    }
    let cell = tol * 4.0;
    let key = |p: P2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut starts: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, &(a, _)) in pieces.iter().enumerate() {
        if alive[i] {
            starts.entry(key(a)).or_default().push(i);
        }
    }
    let mut used = alive.iter().map(|a| !a).collect::<Vec<_>>();
    let mut out = Vec::new();
    for s in 0..pieces.len() {
        if used[s] {
            continue;
        }
        used[s] = true;
        let mut lp = vec![pieces[s].0];
        let mut cur = s;
        let closed = loop {
            let end = pieces[cur].1;
            if end.dist(lp[0]) <= tol && lp.len() >= 2 {
                break true;
            }
            let (kx, ky) = key(end);
            let dir = (pieces[cur].1 - pieces[cur].0).norm();
            let mut best: Option<(usize, f64)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(list) = starts.get(&(kx + dx, ky + dy)) {
                        for &c in list {
                            if used[c] || pieces[c].0.dist(end) > tol {
                                continue;
                            }
                            let nd = (pieces[c].1 - pieces[c].0).norm();
                            let turn = dir.cross(nd).atan2(dir.dot(nd));
                            if best.is_none_or(|(_, t)| turn < t) {
                                best = Some((c, turn));
                            }
                        }
                    }
                }
            }
            match best {
                Some((c, _)) => {
                    used[c] = true;
                    lp.push(pieces[c].0);
                    cur = c;
                }
                None => break false,
            }
            if lp.len() > pieces.len() + 1 {
                break false;
            }
        };
        if closed {
            let l = simplify_collinear(&lp, tol);
            if l.len() >= 3 && signed_area(&l).abs() > tol * tol {
                out.push(l);
            }
        }
    }
    out
}

/// Removes points lying on the line through their neighbours (within `tol`).
pub fn simplify_collinear(l: &[P2], tol: f64) -> Loop {
    let mut pts = clean(l);
    loop {
        let n = pts.len();
        if n <= 3 {
            return pts;
        }
        let mut out = Vec::with_capacity(n);
        let mut skip_next = false;
        for i in 0..n {
            let a = pts[(i + n - 1) % n];
            let b = pts[i];
            let c = pts[(i + 1) % n];
            let flat = seg_dist(b, a, c) <= tol * 1e-3 && (b - a).dot(c - b) > 0.0;
            if flat && !skip_next && n - (i + 1 - out.len()) > 3 {
                skip_next = true;
            } else {
                out.push(b);
                skip_next = false;
            }
        }
        if out.len() == n {
            return out;
        }
        pts = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_offsets() {
        let sq = Profile::rect(0.0, 0.0, 10.0, 10.0).loops();
        let s = offset(&sq, -2.0, 0.01);
        assert_eq!(s.len(), 1);
        assert!(
            (signed_area(&s[0]) - 36.0).abs() < 1e-9,
            "{}",
            signed_area(&s[0])
        );
        let g = offset(&sq, 2.0, 0.001);
        assert_eq!(g.len(), 1);
        let want = 196.0 - (4.0 - std::f64::consts::PI) * 4.0;
        assert!(
            (signed_area(&g[0]) - want).abs() < 0.05,
            "{}",
            signed_area(&g[0])
        );
        assert!(offset(&sq, -5.0, 0.01).is_empty());
    }
}
