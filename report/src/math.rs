//! Small f64 vector and matrix types. Units are whatever the caller uses; the report works in
//! millimetres internally.

use std::ops::{Add, AddAssign, Div, Index, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const fn v3(x: f64, y: f64, z: f64) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub const ZERO: V3 = v3(0.0, 0.0, 0.0);
    pub const X: V3 = v3(1.0, 0.0, 0.0);
    pub const Y: V3 = v3(0.0, 1.0, 0.0);
    pub const Z: V3 = v3(0.0, 0.0, 1.0);
    pub fn from_f32(a: [f32; 3]) -> V3 {
        v3(a[0] as f64, a[1] as f64, a[2] as f64)
    }
    pub fn from_slice(a: &[f64]) -> V3 {
        v3(a[0], a[1], a[2])
    }
    pub fn to_f32(self) -> [f32; 3] {
        [self.x as f32, self.y as f32, self.z as f32]
    }
    pub fn arr(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
    pub fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn len2(self) -> f64 {
        self.dot(self)
    }
    pub fn norm(self) -> V3 {
        let l = self.len();
        if l > 1e-300 { self / l } else { V3::ZERO }
    }
    pub fn min(self, o: V3) -> V3 {
        v3(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: V3) -> V3 {
        v3(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn lerp(self, o: V3, t: f64) -> V3 {
        self + (o - self) * t
    }
    pub fn abs(self) -> V3 {
        v3(self.x.abs(), self.y.abs(), self.z.abs())
    }
    pub fn max_elem(self) -> f64 {
        self.x.max(self.y).max(self.z)
    }
    /// Any unit vector perpendicular to self.
    pub fn any_perp(self) -> V3 {
        let a = if self.x.abs() < 0.9 { V3::X } else { V3::Y };
        self.cross(a).norm()
    }
}

impl Index<usize> for V3 {
    type Output = f64;
    fn index(&self, i: usize) -> &f64 {
        match i {
            0 => &self.x,
            1 => &self.y,
            _ => &self.z,
        }
    }
}
impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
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
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f64> for V3 {
    type Output = V3;
    fn mul(self, s: f64) -> V3 {
        v3(self.x * s, self.y * s, self.z * s)
    }
}
impl Div<f64> for V3 {
    type Output = V3;
    fn div(self, s: f64) -> V3 {
        v3(self.x / s, self.y / s, self.z / s)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        v3(-self.x, -self.y, -self.z)
    }
}

/// Row-major 4 x 4 affine matrix acting on column vectors: p' = M p.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct M4(pub [[f64; 4]; 4]);

impl Default for M4 {
    fn default() -> Self {
        M4::IDENTITY
    }
}

impl M4 {
    pub const IDENTITY: M4 = M4([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);

    pub fn translation(t: V3) -> M4 {
        let mut m = M4::IDENTITY;
        m.0[0][3] = t.x;
        m.0[1][3] = t.y;
        m.0[2][3] = t.z;
        m
    }
    pub fn scale(s: f64) -> M4 {
        let mut m = M4::IDENTITY;
        for i in 0..3 {
            m.0[i][i] = s;
        }
        m
    }
    /// Rotation by angle (radians) about a unit axis through the origin.
    pub fn rotation(axis: V3, ang: f64) -> M4 {
        let a = axis.norm();
        let (s, c) = ang.sin_cos();
        let t = 1.0 - c;
        let (x, y, z) = (a.x, a.y, a.z);
        M4([
            [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
            [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
            [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }
    /// From a rotation (3 x 3, row-major) and a translation.
    pub fn from_rt(r: [[f64; 3]; 3], t: V3) -> M4 {
        M4([
            [r[0][0], r[0][1], r[0][2], t.x],
            [r[1][0], r[1][1], r[1][2], t.y],
            [r[2][0], r[2][1], r[2][2], t.z],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }
    /// From 12 numbers, row-major 3 x 4.
    pub fn from_3x4(a: &[f64]) -> M4 {
        M4([
            [a[0], a[1], a[2], a[3]],
            [a[4], a[5], a[6], a[7]],
            [a[8], a[9], a[10], a[11]],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }
    /// From 16 numbers in glTF column-major order.
    pub fn from_col_major(a: &[f64]) -> M4 {
        let mut m = M4::IDENTITY;
        for c in 0..4 {
            for r in 0..4 {
                m.0[r][c] = a[c * 4 + r];
            }
        }
        m
    }
    /// From a unit quaternion (w, x, y, z) and a translation.
    pub fn from_quat(w: f64, x: f64, y: f64, z: f64, t: V3) -> M4 {
        let n = (w * w + x * x + y * y + z * z).sqrt().max(1e-300);
        let (w, x, y, z) = (w / n, x / n, y / n, z / n);
        M4::from_rt(
            [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
                [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
                [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
            ],
            t,
        )
    }
    /// Basis from columns.
    pub fn from_cols(x: V3, y: V3, z: V3, t: V3) -> M4 {
        M4([[x.x, y.x, z.x, t.x], [x.y, y.y, z.y, t.y], [x.z, y.z, z.z, t.z], [0.0, 0.0, 0.0, 1.0]])
    }
    pub fn col(&self, c: usize) -> V3 {
        v3(self.0[0][c], self.0[1][c], self.0[2][c])
    }
    pub fn trans(&self) -> V3 {
        self.col(3)
    }
    pub fn pt(&self, p: V3) -> V3 {
        let m = &self.0;
        v3(
            m[0][0] * p.x + m[0][1] * p.y + m[0][2] * p.z + m[0][3],
            m[1][0] * p.x + m[1][1] * p.y + m[1][2] * p.z + m[1][3],
            m[2][0] * p.x + m[2][1] * p.y + m[2][2] * p.z + m[2][3],
        )
    }
    pub fn dir(&self, p: V3) -> V3 {
        let m = &self.0;
        v3(
            m[0][0] * p.x + m[0][1] * p.y + m[0][2] * p.z,
            m[1][0] * p.x + m[1][1] * p.y + m[1][2] * p.z,
            m[2][0] * p.x + m[2][1] * p.y + m[2][2] * p.z,
        )
    }
    pub fn mul(&self, o: &M4) -> M4 {
        let mut r = [[0.0; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                r[i][j] = (0..4).map(|k| self.0[i][k] * o.0[k][j]).sum();
            }
        }
        M4(r)
    }
    /// General affine inverse (3 x 3 block inverted, works with scale).
    pub fn inverse(&self) -> M4 {
        let m = &self.0;
        let a = [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]];
        let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
        let id = 1.0 / det;
        let inv = [
            [
                (a[1][1] * a[2][2] - a[1][2] * a[2][1]) * id,
                (a[0][2] * a[2][1] - a[0][1] * a[2][2]) * id,
                (a[0][1] * a[1][2] - a[0][2] * a[1][1]) * id,
            ],
            [
                (a[1][2] * a[2][0] - a[1][0] * a[2][2]) * id,
                (a[0][0] * a[2][2] - a[0][2] * a[2][0]) * id,
                (a[0][2] * a[1][0] - a[0][0] * a[1][2]) * id,
            ],
            [
                (a[1][0] * a[2][1] - a[1][1] * a[2][0]) * id,
                (a[0][1] * a[2][0] - a[0][0] * a[2][1]) * id,
                (a[0][0] * a[1][1] - a[0][1] * a[1][0]) * id,
            ],
        ];
        let t = v3(m[0][3], m[1][3], m[2][3]);
        let ti = v3(
            -(inv[0][0] * t.x + inv[0][1] * t.y + inv[0][2] * t.z),
            -(inv[1][0] * t.x + inv[1][1] * t.y + inv[1][2] * t.z),
            -(inv[2][0] * t.x + inv[2][1] * t.y + inv[2][2] * t.z),
        );
        M4::from_rt(inv, ti)
    }
    /// Row-major 3 x 4 numbers (for JSON).
    pub fn to_3x4(&self) -> Vec<f64> {
        let mut v = Vec::with_capacity(12);
        for r in 0..3 {
            for c in 0..4 {
                v.push(self.0[r][c]);
            }
        }
        v
    }
}

/// Axis-aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub lo: V3,
    pub hi: V3,
}

impl Default for Aabb {
    fn default() -> Self {
        Aabb::EMPTY
    }
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb { lo: v3(f64::INFINITY, f64::INFINITY, f64::INFINITY), hi: v3(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY) };
    pub fn add(&mut self, p: V3) {
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb { lo: self.lo.min(o.lo), hi: self.hi.max(o.hi) }
    }
    pub fn is_empty(&self) -> bool {
        self.lo.x > self.hi.x
    }
    pub fn size(&self) -> V3 {
        if self.is_empty() { V3::ZERO } else { self.hi - self.lo }
    }
    pub fn centre(&self) -> V3 {
        (self.lo + self.hi) * 0.5
    }
    pub fn overlaps(&self, o: &Aabb, tol: f64) -> bool {
        self.lo.x - tol <= o.hi.x
            && o.lo.x - tol <= self.hi.x
            && self.lo.y - tol <= o.hi.y
            && o.lo.y - tol <= self.hi.y
            && self.lo.z - tol <= o.hi.z
            && o.lo.z - tol <= self.hi.z
    }
    pub fn corners(&self) -> [V3; 8] {
        let (a, b) = (self.lo, self.hi);
        [
            v3(a.x, a.y, a.z),
            v3(b.x, a.y, a.z),
            v3(a.x, b.y, a.z),
            v3(b.x, b.y, a.z),
            v3(a.x, a.y, b.z),
            v3(b.x, a.y, b.z),
            v3(a.x, b.y, b.z),
            v3(b.x, b.y, b.z),
        ]
    }
    pub fn transformed(&self, m: &M4) -> Aabb {
        let mut r = Aabb::EMPTY;
        for c in self.corners() {
            r.add(m.pt(c));
        }
        r
    }
    pub fn inflate(&self, d: f64) -> Aabb {
        Aabb { lo: self.lo - v3(d, d, d), hi: self.hi + v3(d, d, d) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_roundtrip() {
        let m = M4::translation(v3(1.0, 2.0, 3.0)).mul(&M4::rotation(v3(1.0, 1.0, 0.0), 0.7)).mul(&M4::scale(2.0));
        let p = v3(0.3, -4.0, 7.0);
        let q = m.inverse().pt(m.pt(p));
        assert!((q - p).len() < 1e-12);
    }
    #[test]
    fn quat_matches_axis_angle() {
        let a = 0.9f64;
        let q = M4::from_quat((a / 2.0).cos(), 0.0, 0.0, (a / 2.0).sin(), V3::ZERO);
        let r = M4::rotation(V3::Z, a);
        assert!((q.pt(V3::X) - r.pt(V3::X)).len() < 1e-12);
    }
}
