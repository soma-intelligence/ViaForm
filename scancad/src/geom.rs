//! Small linear algebra: 3D vectors, symmetric eigen decomposition, dense solve, 2D hull,
//! similarity transforms and a seeded random generator (results must be reproducible so region
//! ids stay stable for the same scan).

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub};

use serde::{Deserialize, Serialize};

/// A 3D vector or point, in millimetres unless said otherwise. Serialised as `[x, y, z]`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(from = "[f64; 3]", into = "[f64; 3]")]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl From<[f64; 3]> for V3 {
    fn from(a: [f64; 3]) -> Self {
        V3::new(a[0], a[1], a[2])
    }
}

impl From<V3> for [f64; 3] {
    fn from(v: V3) -> Self {
        [v.x, v.y, v.z]
    }
}

impl V3 {
    pub const ZERO: V3 = V3 { x: 0.0, y: 0.0, z: 0.0 };
    pub const X: V3 = V3 { x: 1.0, y: 0.0, z: 0.0 };
    pub const Y: V3 = V3 { x: 0.0, y: 1.0, z: 0.0 };
    pub const Z: V3 = V3 { x: 0.0, y: 0.0, z: 1.0 };

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        V3 { x, y, z }
    }
    pub fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        V3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn norm2(self) -> f64 {
        self.dot(self)
    }
    /// Unit vector, or zero for a (near) zero vector.
    pub fn normalized(self) -> V3 {
        let l = self.norm();
        if l > 1e-300 { self / l } else { V3::ZERO }
    }
    pub fn dist(self, o: V3) -> f64 {
        (self - o).norm()
    }
    pub fn min(self, o: V3) -> V3 {
        V3::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: V3) -> V3 {
        V3::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
    pub fn get(self, i: usize) -> f64 {
        match i {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }
    /// A unit vector perpendicular to `self` (same rule as ScanKit `anyPerpendicular`).
    pub fn any_perpendicular(self) -> V3 {
        let t = if self.y.abs() < 0.9 { V3::Y } else { V3::X };
        t.cross(self).normalized()
    }
    /// Angle to another direction in degrees, ignoring orientation (0 to 90).
    pub fn line_angle_deg(self, o: V3) -> f64 {
        let c = (self.normalized().dot(o.normalized())).abs().min(1.0);
        c.acos().to_degrees()
    }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        V3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for V3 {
    fn add_assign(&mut self, o: V3) {
        *self = *self + o;
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        V3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f64> for V3 {
    type Output = V3;
    fn mul(self, s: f64) -> V3 {
        V3::new(self.x * s, self.y * s, self.z * s)
    }
}
impl Div<f64> for V3 {
    type Output = V3;
    fn div(self, s: f64) -> V3 {
        V3::new(self.x / s, self.y / s, self.z / s)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        V3::new(-self.x, -self.y, -self.z)
    }
}

/// 2D point in a sketch plane.
pub type P2 = [f64; 2];

/// Symmetric 3x3 matrix stored row-major.
pub type M3 = [[f64; 3]; 3];

/// Outer product accumulation `m += s * v vᵀ`.
pub fn add_outer(m: &mut M3, v: V3, s: f64) {
    let a = [v.x, v.y, v.z];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] += s * a[i] * a[j];
        }
    }
}

/// Symmetric 3x3 eigen decomposition by Jacobi rotations. Eigenvalues in decreasing order, with
/// their unit eigenvectors (port of ScanKit `PrimitiveFitter.eigen`).
pub fn eigen3(m: &M3) -> ([f64; 3], [V3; 3]) {
    let mut a = *m;
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..50 {
        let (mut p, mut q) = (0, 1);
        let mut off = a[0][1].abs();
        if a[0][2].abs() > off {
            p = 0;
            q = 2;
            off = a[0][2].abs();
        }
        if a[1][2].abs() > off {
            p = 1;
            q = 2;
            off = a[1][2].abs();
        }
        let scale = a[0][0].abs() + a[1][1].abs() + a[2][2].abs();
        if off <= 1e-15 * scale.max(1e-300) {
            break;
        }
        let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
        let t = if theta == 0.0 { 1.0 } else { t };
        let c = 1.0 / (t * t + 1.0).sqrt();
        let s = t * c;
        for row in a.iter_mut() {
            let (akp, akq) = (row[p], row[q]);
            row[p] = c * akp - s * akq;
            row[q] = s * akp + c * akq;
        }
        let (rp, rq) = (a[p], a[q]);
        for k in 0..3 {
            a[p][k] = c * rp[k] - s * rq[k];
            a[q][k] = s * rp[k] + c * rq[k];
        }
        for row in v.iter_mut() {
            let (vkp, vkq) = (row[p], row[q]);
            row[p] = c * vkp - s * vkq;
            row[q] = s * vkp + c * vkq;
        }
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|&i, &j| a[j][j].partial_cmp(&a[i][i]).unwrap_or(std::cmp::Ordering::Equal));
    let col = |i: usize| V3::new(v[0][i], v[1][i], v[2][i]).normalized();
    (
        [a[order[0]][order[0]], a[order[1]][order[1]], a[order[2]][order[2]]],
        [col(order[0]), col(order[1]), col(order[2])],
    )
}

/// Centroid and principal axes (largest variance first) with the variances.
pub fn pca(pts: &[V3]) -> (V3, [V3; 3], [f64; 3]) {
    let n = pts.len().max(1) as f64;
    let c = pts.iter().fold(V3::ZERO, |a, &p| a + p) / n;
    let mut m = [[0.0; 3]; 3];
    for &p in pts {
        add_outer(&mut m, p - c, 1.0);
    }
    let (vals, vecs) = eigen3(&m);
    (c, vecs, [vals[0] / n, vals[1] / n, vals[2] / n])
}

/// Dense Gaussian elimination with partial pivoting, `a` row-major `n x n`.
pub fn solve(a: &[f64], b: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut m = a.to_vec();
    let mut x = b.to_vec();
    for col in 0..n {
        let mut piv = col;
        for r in col + 1..n {
            if m[r * n + col].abs() > m[piv * n + col].abs() {
                piv = r;
            }
        }
        if m[piv * n + col].abs() < 1e-14 {
            return None;
        }
        if piv != col {
            for c in 0..n {
                m.swap(col * n + c, piv * n + c);
            }
            x.swap(col, piv);
        }
        for r in col + 1..n {
            let f = m[r * n + col] / m[col * n + col];
            for c in col..n {
                m[r * n + c] -= f * m[col * n + c];
            }
            x[r] -= f * x[col];
        }
    }
    for r in (0..n).rev() {
        let mut s = x[r];
        for c in r + 1..n {
            s -= m[r * n + c] * x[c];
        }
        x[r] = s / m[r * n + r];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Algebraic sphere fit `|p|² = 2c·p + k` (ScanKit `fitSphere`).
pub fn fit_sphere(pts: &[V3]) -> Option<(V3, f64)> {
    if pts.len() < 4 {
        return None;
    }
    let mean = pts.iter().fold(V3::ZERO, |a, &p| a + p) / pts.len() as f64;
    let mut a = [0.0; 16];
    let mut b = [0.0; 4];
    for &p0 in pts {
        let p = p0 - mean;
        let row = [p.x, p.y, p.z, 1.0];
        let y = p.norm2();
        for i in 0..4 {
            b[i] += row[i] * y;
            for j in 0..4 {
                a[i * 4 + j] += row[i] * row[j];
            }
        }
    }
    let x = solve(&a, &b, 4)?;
    let c = V3::new(x[0] / 2.0, x[1] / 2.0, x[2] / 2.0);
    let r2 = x[3] + c.norm2();
    (r2 > 0.0).then(|| (c + mean, r2.sqrt()))
}

/// Algebraic circle fit (Kasa) in 2D. Returns centre and radius.
pub fn fit_circle(pts: &[P2]) -> Option<(P2, f64)> {
    if pts.len() < 3 {
        return None;
    }
    let n = pts.len() as f64;
    let mx = pts.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = pts.iter().map(|p| p[1]).sum::<f64>() / n;
    let mut a = [0.0; 9];
    let mut b = [0.0; 3];
    for p0 in pts {
        let p = [p0[0] - mx, p0[1] - my];
        let row = [p[0], p[1], 1.0];
        let y = p[0] * p[0] + p[1] * p[1];
        for i in 0..3 {
            b[i] += row[i] * y;
            for j in 0..3 {
                a[i * 3 + j] += row[i] * row[j];
            }
        }
    }
    let x = solve(&a, &b, 3)?;
    let c = [x[0] / 2.0, x[1] / 2.0];
    let r2 = x[2] + c[0] * c[0] + c[1] * c[1];
    (r2 > 0.0).then(|| ([c[0] + mx, c[1] + my], r2.sqrt()))
}

/// Andrew's monotone chain, counter clockwise.
pub fn convex_hull(pts: &[P2]) -> Vec<P2> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| {
        a[0].partial_cmp(&b[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal))
    });
    if p.len() <= 2 {
        return p;
    }
    let cross = |o: P2, a: P2, b: P2| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<P2> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<P2> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Signed area of a polygon (positive when counter clockwise).
pub fn polygon_area(p: &[P2]) -> f64 {
    if p.len() < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..p.len() {
        let j = (i + 1) % p.len();
        a += p[i][0] * p[j][1] - p[j][0] * p[i][1];
    }
    a / 2.0
}

/// Even-odd point in polygon test.
pub fn point_in_polygon(q: P2, poly: &[P2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > q[1]) != (b[1] > q[1]) {
            let x = (b[0] - a[0]) * (q[1] - a[1]) / (b[1] - a[1]) + a[0];
            if q[0] < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Distance from `q` to the segment `a b` in 2D.
pub fn dist_point_segment2(q: P2, a: P2, b: P2) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (px, py) = (a[0] + t * dx - q[0], a[1] + t * dy - q[1]);
    (px * px + py * py).sqrt()
}

/// Distance from `q` to a closed polygon boundary.
pub fn dist_to_polygon_boundary(q: P2, poly: &[P2]) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| dist_point_segment2(q, poly[i], poly[(i + 1) % n]))
        .fold(f64::INFINITY, f64::min)
}

/// A similarity transform `p' = s R p + t`, stored as a row-major 4x4 matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Xform {
    pub m: [f64; 16],
}

impl Default for Xform {
    fn default() -> Self {
        Xform::IDENTITY
    }
}

impl Xform {
    pub const IDENTITY: Xform = Xform {
        m: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
    };

    /// Rows of the rotation are the new axes expressed in old coordinates; `origin` (old
    /// coordinates) maps to zero.
    pub fn from_frame(x: V3, y: V3, z: V3, origin: V3) -> Xform {
        let t = [-x.dot(origin), -y.dot(origin), -z.dot(origin)];
        Xform {
            m: [
                x.x, x.y, x.z, t[0], y.x, y.y, y.z, t[1], z.x, z.y, z.z, t[2], 0.0, 0.0, 0.0, 1.0,
            ],
        }
    }

    pub fn scale(s: f64) -> Xform {
        let mut m = Xform::IDENTITY.m;
        m[0] = s;
        m[5] = s;
        m[10] = s;
        Xform { m }
    }

    pub fn point(&self, p: V3) -> V3 {
        let m = &self.m;
        V3::new(
            m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3],
            m[4] * p.x + m[5] * p.y + m[6] * p.z + m[7],
            m[8] * p.x + m[9] * p.y + m[10] * p.z + m[11],
        )
    }

    /// Direction (no translation), renormalised so a scale does not change unit vectors.
    pub fn dir(&self, d: V3) -> V3 {
        let m = &self.m;
        V3::new(
            m[0] * d.x + m[1] * d.y + m[2] * d.z,
            m[4] * d.x + m[5] * d.y + m[6] * d.z,
            m[8] * d.x + m[9] * d.y + m[10] * d.z,
        )
        .normalized()
    }

    /// Uniform scale factor of the linear part.
    pub fn scale_factor(&self) -> f64 {
        let m = &self.m;
        let c0 = V3::new(m[0], m[4], m[8]);
        let c1 = V3::new(m[1], m[5], m[9]);
        let c2 = V3::new(m[2], m[6], m[10]);
        let det = c0.dot(c1.cross(c2));
        det.abs().cbrt()
    }

    /// `self ∘ first`: apply `first`, then `self`.
    pub fn after(&self, first: &Xform) -> Xform {
        let (a, b) = (&self.m, &first.m);
        let mut m = [0.0; 16];
        for i in 0..4 {
            for j in 0..4 {
                m[i * 4 + j] = (0..4).map(|k| a[i * 4 + k] * b[k * 4 + j]).sum();
            }
        }
        Xform { m }
    }

    /// The same transform without its scale (rotation and translation divided by `s`).
    pub fn rigid_part(&self) -> Xform {
        let s = self.scale_factor();
        let mut m = self.m;
        for i in 0..3 {
            for j in 0..4 {
                m[i * 4 + j] /= s;
            }
        }
        Xform { m }
    }
}

/// SplitMix64: tiny, seeded, reproducible.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `[0, 1)`.
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
    /// Standard normal (Box-Muller).
    pub fn gauss(&mut self) -> f64 {
        let u1 = self.f64().max(1e-300);
        let u2 = self.f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
    pub fn unit_vector(&mut self) -> V3 {
        loop {
            let v = V3::new(self.range(-1.0, 1.0), self.range(-1.0, 1.0), self.range(-1.0, 1.0));
            let l = v.norm();
            if l > 1e-3 && l <= 1.0 {
                return v / l;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigen_of_diagonal_is_sorted() {
        let (vals, vecs) = eigen3(&[[1.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 2.0]]);
        assert!((vals[0] - 3.0).abs() < 1e-12 && (vals[2] - 1.0).abs() < 1e-12);
        assert!(vecs[0].y.abs() > 0.999 && vecs[2].x.abs() > 0.999);
    }

    #[test]
    fn frame_xform_maps_origin_to_zero() {
        let t = Xform::from_frame(V3::Y, V3::Z, V3::X, V3::new(1.0, 2.0, 3.0));
        let p = t.point(V3::new(1.0, 2.0, 3.0));
        assert!(p.norm() < 1e-12);
        let q = t.point(V3::new(1.0, 3.0, 3.0));
        assert!((q.x - 1.0).abs() < 1e-12);
    }

    #[test]
    fn circle_fit_is_exact_on_circle() {
        let pts: Vec<P2> = (0..20)
            .map(|i| {
                let a = i as f64 * 0.3;
                [2.0 + 5.0 * a.cos(), -1.0 + 5.0 * a.sin()]
            })
            .collect();
        let (c, r) = fit_circle(&pts).unwrap();
        assert!((r - 5.0).abs() < 1e-9 && (c[0] - 2.0).abs() < 1e-9);
    }
}
