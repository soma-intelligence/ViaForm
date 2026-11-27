//! Small 2D and 3D helpers: points in board millimetres, rigid poses (rotation plus
//! translation), polygon tests.

use serde::{Deserialize, Serialize};

pub type P2 = [f64; 2];
pub type V3 = [f64; 3];

pub fn sub2(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn dot2(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
pub fn cross2(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
pub fn norm2(a: P2) -> f64 {
    dot2(a, a).sqrt()
}

pub fn add3(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub3(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale3(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot3(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross3(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Area-weighted centroid of a simple polygon (vertex mean when the area is zero).
pub fn centroid(poly: &[P2]) -> P2 {
    let n = poly.len();
    if n == 0 {
        return [0.0, 0.0];
    }
    let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        let c = cross2(p, q);
        a += c;
        cx += (p[0] + q[0]) * c;
        cy += (p[1] + q[1]) * c;
    }
    if a.abs() < 1e-12 {
        let k = 1.0 / n as f64;
        return [
            poly.iter().map(|p| p[0]).sum::<f64>() * k,
            poly.iter().map(|p| p[1]).sum::<f64>() * k,
        ];
    }
    [cx / (3.0 * a), cy / (3.0 * a)]
}

/// Point in polygon (even-odd rule); points on an edge count as inside.
pub fn inside(poly: &[P2], p: P2) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        if dist_point_segment(p, poly[i], poly[(i + 1) % n]) < 1e-9 {
            return true;
        }
    }
    let mut c = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
            if p[0] < x {
                c = !c;
            }
        }
        j = i;
    }
    c
}

pub fn dist_point_segment(p: P2, a: P2, b: P2) -> f64 {
    let ab = sub2(b, a);
    let l2 = dot2(ab, ab);
    let t = if l2 > 0.0 { (dot2(sub2(p, a), ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    norm2(sub2(p, [a[0] + ab[0] * t, a[1] + ab[1] * t]))
}

/// A rigid transform `p -> r p + t`; `r` is row-major.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub r: [[f64; 3]; 3],
    pub t: V3,
}

impl Pose {
    pub const IDENTITY: Pose = Pose {
        r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0, 0.0, 0.0],
    };

    /// Rotation by `angle` (radians, right hand) about the unit axis `a` through the origin
    /// (Rodrigues).
    pub fn rotation(a: V3, angle: f64) -> Pose {
        let (s, c) = angle.sin_cos();
        let k = 1.0 - c;
        let [x, y, z] = a;
        Pose {
            r: [
                [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
                [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
                [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
            ],
            t: [0.0, 0.0, 0.0],
        }
    }

    pub fn rotate(&self, v: V3) -> V3 {
        [dot3(self.r[0], v), dot3(self.r[1], v), dot3(self.r[2], v)]
    }

    pub fn apply(&self, p: V3) -> V3 {
        add3(self.rotate(p), self.t)
    }

    /// `self ∘ other`: apply `other` first.
    pub fn then_after(&self, other: &Pose) -> Pose {
        let mut r = [[0.0; 3]; 3];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x = (0..3).map(|k| self.r[i][k] * other.r[k][j]).sum();
            }
        }
        Pose { r, t: self.apply(other.t) }
    }

    /// 3 rows of 4 (rotation then translation), the layout `occurrence.move` takes.
    pub fn rows(&self) -> [[f64; 4]; 3] {
        let mut m = [[0.0; 4]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            row[..3].copy_from_slice(&self.r[i]);
            row[3] = self.t[i];
        }
        m
    }

    /// Rotation as (unit axis, angle in degrees); axis +z for no rotation.
    pub fn axis_angle(&self) -> (V3, f64) {
        let r = &self.r;
        let tr = r[0][0] + r[1][1] + r[2][2];
        let c = ((tr - 1.0) / 2.0).clamp(-1.0, 1.0);
        let ang = c.acos();
        if ang < 1e-9 {
            return ([0.0, 0.0, 1.0], 0.0);
        }
        let mut ax = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
        let n = dot3(ax, ax).sqrt();
        if n < 1e-9 {
            // 180 degrees: axis from the diagonal.
            let d = [r[0][0], r[1][1], r[2][2]];
            let i = (0..3).max_by(|&a, &b| d[a].total_cmp(&d[b])).unwrap_or(0);
            let mut v = [0.0; 3];
            v[i] = ((d[i] + 1.0) / 2.0).max(0.0).sqrt();
            for j in 0..3 {
                if j != i {
                    v[j] = (r[i][j] + r[j][i]) / (4.0 * v[i]);
                }
            }
            ax = v;
        } else {
            ax = scale3(ax, 1.0 / n);
        }
        (ax, ang.to_degrees())
    }
}

/// Rounds to 1e-9 so serialized poses read cleanly (no `-0.0`, no `6.1e-17`).
pub fn tidy(x: f64) -> f64 {
    let y = (x * 1e9).round() / 1e9;
    if y == 0.0 { 0.0 } else { y }
}

pub fn tidy3(v: V3) -> V3 {
    [tidy(v[0]), tidy(v[1]), tidy(v[2])]
}
