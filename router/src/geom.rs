//! Plane geometry on integer nanometre coordinates, as in `viaform-pcb`.
//!
//! Stored coordinates are `i64` nanometres. Floating point appears only inside distance
//! computations (plain IEEE f64, no fused operations), whose results are compared against
//! integer rules, so the same input always gives the same answer. At the JSON boundary points
//! and lengths are millimetres (`{"x": mm, "y": mm}`).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A length in nanometres.
pub type Nm = i64;

pub const NM_PER_MM: f64 = 1e6;

/// Millimetres to nanometres, rounded to the nearest nanometre.
pub fn mm(v: f64) -> Nm {
    (v * NM_PER_MM).round() as Nm
}

/// Nanometres to millimetres.
pub fn to_mm(v: Nm) -> f64 {
    v as f64 / NM_PER_MM
}

/// Serde adapter: an `i64` nanometre field written and read as millimetres.
pub mod mm_serde {
    use super::{mm, to_mm};
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &i64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f64(to_mm(*v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        Ok(mm(f64::deserialize(d)?))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
pub struct Pt {
    pub x: Nm,
    pub y: Nm,
}

impl Serialize for Pt {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Pt", 2)?;
        st.serialize_field("x", &to_mm(self.x))?;
        st.serialize_field("y", &to_mm(self.y))?;
        st.end()
    }
}

impl<'de> Deserialize<'de> for Pt {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            x: f64,
            y: f64,
        }
        let r = Raw::deserialize(d)?;
        Ok(Pt::mm(r.x, r.y))
    }
}

impl Pt {
    pub const fn new(x: Nm, y: Nm) -> Self {
        Pt { x, y }
    }
    pub fn mm(x: f64, y: f64) -> Self {
        Pt::new(mm(x), mm(y))
    }
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
    pub fn v(self) -> V {
        V::new(self.x as f64, self.y as f64)
    }
    pub fn dist(self, o: Pt) -> f64 {
        self.v().dist(o.v())
    }
}

/// A floating point vector in nanometres.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct V {
    pub x: f64,
    pub y: f64,
}

impl V {
    pub const fn new(x: f64, y: f64) -> Self {
        V { x, y }
    }
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, o: V) -> V {
        V::new(self.x + o.x, self.y + o.y)
    }
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, o: V) -> V {
        V::new(self.x - o.x, self.y - o.y)
    }
    pub fn scale(self, k: f64) -> V {
        V::new(self.x * k, self.y * k)
    }
    pub fn dot(self, o: V) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: V) -> f64 {
        self.x * o.y - self.y * o.x
    }
    pub fn norm(self) -> f64 {
        self.x.hypot(self.y)
    }
    pub fn dist(self, o: V) -> f64 {
        self.sub(o).norm()
    }
    pub fn unit(self) -> V {
        let n = self.norm();
        if n > 0.0 { self.scale(1.0 / n) } else { V::default() }
    }
    /// Rotated +90 degrees.
    pub fn perp(self) -> V {
        V::new(-self.y, self.x)
    }
    pub fn round(self) -> Pt {
        Pt::new(self.x.round() as Nm, self.y.round() as Nm)
    }
}

/// Axis-aligned box, inclusive.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bbox {
    pub min: Pt,
    pub max: Pt,
}

impl Bbox {
    pub fn of_points(pts: &[Pt]) -> Bbox {
        let mut b = Bbox { min: pts[0], max: pts[0] };
        for p in &pts[1..] {
            b = b.with(*p);
        }
        b
    }
    pub fn with(self, p: Pt) -> Bbox {
        Bbox {
            min: Pt::new(self.min.x.min(p.x), self.min.y.min(p.y)),
            max: Pt::new(self.max.x.max(p.x), self.max.y.max(p.y)),
        }
    }
    pub fn union(self, o: Bbox) -> Bbox {
        self.with(o.min).with(o.max)
    }
    pub fn grow(self, d: Nm) -> Bbox {
        Bbox {
            min: Pt::new(self.min.x - d, self.min.y - d),
            max: Pt::new(self.max.x + d, self.max.y + d),
        }
    }
    pub fn overlaps(&self, o: &Bbox) -> bool {
        self.min.x <= o.max.x && o.min.x <= self.max.x && self.min.y <= o.max.y && o.min.y <= self.max.y
    }
    pub fn contains(&self, p: Pt) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
}

/// Exact orientation of `c` relative to the directed line `a -> b`.
pub fn orient(a: Pt, b: Pt, c: Pt) -> i128 {
    let (abx, aby) = ((b.x - a.x) as i128, (b.y - a.y) as i128);
    let (acx, acy) = ((c.x - a.x) as i128, (c.y - a.y) as i128);
    abx * acy - aby * acx
}

fn on_seg(a: Pt, b: Pt, p: Pt) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Whether two closed integer segments share a point (exact).
pub fn segments_intersect(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let (d1, d2) = (orient(c, d, a), orient(c, d, b));
    let (d3, d4) = (orient(a, b, c), orient(a, b, d));
    if ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0)) {
        return true;
    }
    (d1 == 0 && on_seg(c, d, a))
        || (d2 == 0 && on_seg(c, d, b))
        || (d3 == 0 && on_seg(a, b, c))
        || (d4 == 0 && on_seg(a, b, d))
}

/// Distance from `p` to the segment `a b`, and the parameter of the closest point.
pub fn point_seg(p: V, a: V, b: V) -> (f64, f64) {
    let ab = b.sub(a);
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 { (p.sub(a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p.dist(a.add(ab.scale(t))), t)
}

/// Distance between two integer segments (0 when they touch).
pub fn seg_seg(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    if segments_intersect(a, b, c, d) {
        return 0.0;
    }
    let (a, b, c, d) = (a.v(), b.v(), c.v(), d.v());
    point_seg(a, c, d)
        .0
        .min(point_seg(b, c, d).0)
        .min(point_seg(c, a, b).0)
        .min(point_seg(d, a, b).0)
}

/// Whether `p` lies inside the polygon (even-odd rule; boundary counts as inside).
pub fn in_polygon(p: Pt, poly: &[Pt]) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if orient(a, b, p) == 0 && on_seg(a, b, p) {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) {
            // x of the edge at p.y, compared exactly: p.x < a.x + (p.y-a.y)(b.x-a.x)/(b.y-a.y)
            let lhs = (p.x - a.x) as i128 * (b.y - a.y) as i128;
            let rhs = (p.y - a.y) as i128 * (b.x - a.x) as i128;
            let left = if b.y > a.y { lhs < rhs } else { lhs > rhs };
            if left {
                inside = !inside;
            }
        }
    }
    inside
}

pub fn polyline_length(pts: &[Pt]) -> f64 {
    pts.windows(2).map(|w| w[0].dist(w[1])).sum()
}

/// Remove repeated points and interior points on a straight run.
pub fn simplify(pts: &[Pt]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last() == Some(&p) {
            continue;
        }
        while out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            // b is redundant when a, b, p are collinear and b lies between a and p.
            let ab = b.sub(a);
            let bp = p.sub(b);
            let dot = ab.x as i128 * bp.x as i128 + ab.y as i128 * bp.y as i128;
            if orient(a, b, p) == 0 && dot >= 0 {
                out.pop();
            } else {
                break;
            }
        }
        out.push(p);
    }
    out
}

/// Which leg of a two-segment 45 degree connection comes first.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Posture {
    #[default]
    StraightFirst,
    DiagonalFirst,
}

impl Posture {
    pub fn other(self) -> Posture {
        match self {
            Posture::StraightFirst => Posture::DiagonalFirst,
            Posture::DiagonalFirst => Posture::StraightFirst,
        }
    }
}

/// The 45 degree "dogleg" from `a` to `b`: one axis-aligned leg and one diagonal leg.
pub fn dogleg(a: Pt, b: Pt, posture: Posture) -> Vec<Pt> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let ad = dx.abs().min(dy.abs());
    let diag = Pt::new(dx.signum() * ad, dy.signum() * ad);
    let straight = Pt::new(dx - diag.x, dy - diag.y);
    let mid = match posture {
        Posture::StraightFirst => a.add(straight),
        Posture::DiagonalFirst => a.add(diag),
    };
    simplify(&[a, mid, b])
}

/// Length of a dogleg (the octile distance).
pub fn octile(a: Pt, b: Pt) -> f64 {
    let (dx, dy) = ((b.x - a.x).abs() as f64, (b.y - a.y).abs() as f64);
    let (lo, hi) = (dx.min(dy), dx.max(dy));
    hi - lo + lo * std::f64::consts::SQRT_2
}

/// Cosine of 22.5 degrees.
pub const COS_22_5: f64 = 0.923_879_532_511_286_7;

/// The octagon circumscribing the circle (`c`, `rad`): flat sides at distance `rad` along the
/// axes and the diagonals, vertices rounded away from the centre.
pub fn octagon(c: V, rad: f64) -> [Pt; 8] {
    let rho = rad / COS_22_5;
    let mut out = [Pt::default(); 8];
    for (k, o) in out.iter_mut().enumerate() {
        let ang = (22.5 + 45.0 * k as f64).to_radians();
        let (x, y) = (c.x + rho * ang.cos(), c.y + rho * ang.sin());
        let xr = if x >= c.x { x.ceil() } else { x.floor() };
        let yr = if y >= c.y { y.ceil() } else { y.floor() };
        *o = Pt::new(xr as Nm, yr as Nm);
    }
    out
}

/// Convex hull, counterclockwise (x right, y up), without collinear points.
pub fn convex_hull(mut pts: Vec<Pt>) -> Vec<Pt> {
    pts.sort();
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut lower: Vec<Pt> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && orient(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Pt> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && orient(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Strictly inside a counterclockwise convex polygon.
pub fn inside_convex(p: Pt, hull: &[Pt]) -> bool {
    let n = hull.len();
    n >= 3 && (0..n).all(|i| orient(hull[i], hull[(i + 1) % n], p) > 0)
}

/// Part of the segment `a b` inside a counterclockwise convex polygon, as parameters.
pub fn clip_convex(a: Pt, b: Pt, hull: &[Pt]) -> Option<(f64, f64)> {
    let n = hull.len();
    if n < 3 {
        return None;
    }
    let (av, bv) = (a.v(), b.v());
    let d = bv.sub(av);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for i in 0..n {
        let p = hull[i].v();
        let e = hull[(i + 1) % n].v().sub(p);
        let num = e.cross(av.sub(p));
        let den = e.cross(d);
        if den == 0.0 {
            if num <= 0.0 {
                return None;
            }
            continue;
        }
        let t = -num / den;
        if den > 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 >= t1 {
            return None;
        }
    }
    Some((t0, t1))
}

/// Point at parameter `t` on `a b`, rounded.
pub fn lerp(a: Pt, b: Pt, t: f64) -> Pt {
    a.v().add(b.v().sub(a.v()).scale(t)).round()
}

/// Point at arc length `s` along a polyline. Axis-aligned and diagonal legs stay exact (the
/// point is a whole number of unit steps from the leg start).
pub fn at_length(pts: &[Pt], s: f64) -> (Pt, usize) {
    let mut acc = 0.0;
    for k in 0..pts.len().saturating_sub(1) {
        let (a, b) = (pts[k], pts[k + 1]);
        let l = a.dist(b);
        if acc + l >= s {
            let local = (s - acc).max(0.0);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let p = if dx == 0 || dy == 0 || dx.abs() == dy.abs() {
                let step = Pt::new(dx.signum(), dy.signum());
                let unit = (step.x as f64).hypot(step.y as f64);
                let n = ((local / unit).round() as i64).min(dx.abs().max(dy.abs()));
                Pt::new(a.x + step.x * n, a.y + step.y * n)
            } else {
                lerp(a, b, local / l)
            };
            return (p, k);
        }
        acc += l;
    }
    (*pts.last().unwrap(), pts.len().saturating_sub(2))
}

/// The polyline cut at arc length `s`.
pub fn truncate(pts: &[Pt], s: f64) -> Vec<Pt> {
    if pts.len() < 2 {
        return pts.to_vec();
    }
    let (p, k) = at_length(pts, s);
    let mut out = pts[..=k].to_vec();
    out.push(p);
    simplify(&out)
}

/// Offset of a polyline by `d` to its left (+90 degrees), with mitred joins.
pub fn offset(pts: &[Pt], d: f64) -> Vec<Pt> {
    let pts = simplify(pts);
    let n = pts.len();
    if n < 2 {
        return pts;
    }
    let normal = |k: usize| pts[k + 1].v().sub(pts[k].v()).unit().perp();
    let mut out = Vec::with_capacity(n);
    for (i, p) in pts.iter().enumerate() {
        let off = if i == 0 {
            normal(0).scale(d)
        } else if i == n - 1 {
            normal(n - 2).scale(d)
        } else {
            let (n1, n2) = (normal(i - 1), normal(i));
            let k = 1.0 + n1.dot(n2);
            if k < 1e-9 { n1.scale(d) } else { n1.add(n2).scale(d / k) }
        };
        out.push(p.v().add(off).round());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dogleg_is_45_degrees() {
        let p = dogleg(Pt::new(0, 0), Pt::new(10, 4), Posture::StraightFirst);
        assert_eq!(p, vec![Pt::new(0, 0), Pt::new(6, 0), Pt::new(10, 4)]);
        let p = dogleg(Pt::new(0, 0), Pt::new(10, 4), Posture::DiagonalFirst);
        assert_eq!(p, vec![Pt::new(0, 0), Pt::new(4, 4), Pt::new(10, 4)]);
        assert!((octile(Pt::new(0, 0), Pt::new(10, 4)) - (6.0 + 4.0 * 2f64.sqrt())).abs() < 1e-9);
    }

    #[test]
    fn hull_and_clip() {
        let h = convex_hull(octagon(V::new(0.0, 0.0), 100.0).to_vec());
        assert_eq!(h.len(), 8);
        assert!(inside_convex(Pt::new(0, 0), &h));
        let (t0, t1) = clip_convex(Pt::new(-200, 0), Pt::new(200, 0), &h).unwrap();
        assert!((t0 - 0.25).abs() < 0.01 && (t1 - 0.75).abs() < 0.01);
    }

    #[test]
    fn offset_square_corner() {
        let o = offset(&[Pt::new(0, 0), Pt::new(100, 0), Pt::new(100, 100)], 10.0);
        assert_eq!(o, vec![Pt::new(0, 10), Pt::new(90, 10), Pt::new(90, 100)]);
    }
}
