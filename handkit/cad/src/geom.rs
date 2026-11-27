//! Small vector maths and rigid poses (mm, radians).

pub type V3 = [f64; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    let n = norm(a);
    if n > 0.0 { scale(a, 1.0 / n) } else { a }
}
pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
pub fn lerp3(a: V3, b: V3, t: f64) -> V3 {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}
pub fn clamp01(t: f64) -> f64 {
    t.clamp(0.0, 1.0)
}
pub fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

/// A rigid placement: rotation (columns are the local axes in the parent) and translation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub r: [[f64; 3]; 3],
    pub t: V3,
}

impl Pose {
    pub const ID: Pose = Pose { r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] };

    /// Local axes `x`, `y`, `z` (unit, orthogonal) at `t`.
    pub fn from_axes(x: V3, y: V3, z: V3, t: V3) -> Pose {
        Pose { r: [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]], t }
    }
    /// Rotation by `angle` (radians) about the unit `axis` through the origin.
    pub fn rot(axis: V3, angle: f64) -> Pose {
        let [x, y, z] = unit(axis);
        let (s, c) = angle.sin_cos();
        let k = 1.0 - c;
        Pose {
            r: [[c + x * x * k, x * y * k - z * s, x * z * k + y * s], [y * x * k + z * s, c + y * y * k, y * z * k - x * s], [z * x * k - y * s, z * y * k + x * s, c + z * z * k]],
            t: [0.0; 3],
        }
    }
    pub fn trans(t: V3) -> Pose {
        Pose { t, ..Pose::ID }
    }
    pub fn point(&self, p: V3) -> V3 {
        add(self.vector(p), self.t)
    }
    pub fn vector(&self, v: V3) -> V3 {
        [0, 1, 2].map(|i| self.r[i][0] * v[0] + self.r[i][1] * v[1] + self.r[i][2] * v[2])
    }
    pub fn then(&self, child: &Pose) -> Pose {
        let mut r = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                r[i][j] = (0..3).map(|k| self.r[i][k] * child.r[k][j]).sum();
            }
        }
        Pose { r, t: self.point(child.t) }
    }
    pub fn inverse(&self) -> Pose {
        let r = [0, 1, 2].map(|i| [0, 1, 2].map(|j| self.r[j][i]));
        let q = Pose { r, t: [0.0; 3] };
        Pose { r, t: scale(q.vector(self.t), -1.0) }
    }
    /// Row-major 3 x 4.
    pub fn matrix(&self) -> [f64; 12] {
        let r = &self.r;
        [r[0][0], r[0][1], r[0][2], self.t[0], r[1][0], r[1][1], r[1][2], self.t[1], r[2][0], r[2][1], r[2][2], self.t[2]]
    }
    /// Column-major 4 x 4 (glTF).
    pub fn gl(&self) -> [f64; 16] {
        let r = &self.r;
        [r[0][0], r[1][0], r[2][0], 0.0, r[0][1], r[1][1], r[2][1], 0.0, r[0][2], r[1][2], r[2][2], 0.0, self.t[0], self.t[1], self.t[2], 1.0]
    }
    /// A turn by `angle` about the line through `c` along `axis`.
    pub fn about(c: V3, axis: V3, angle: f64) -> Pose {
        Pose::trans(c).then(&Pose::rot(axis, angle)).then(&Pose::trans(scale(c, -1.0)))
    }
    pub fn axis(&self, i: usize) -> V3 {
        [self.r[0][i], self.r[1][i], self.r[2][i]]
    }
}

/// Any unit vector square to `a`.
pub fn perpendicular(a: V3) -> V3 {
    let h = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    unit(cross(a, h))
}

/// Axis-aligned box.
#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: V3,
    pub max: V3,
}

impl Aabb {
    pub fn new(min: V3, max: V3) -> Self {
        Aabb { min, max }
    }
    pub fn empty() -> Self {
        Aabb { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] }
    }
    pub fn grow(&mut self, p: V3) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(p[i]);
            self.max[i] = self.max[i].max(p[i]);
        }
    }
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb { min: [0, 1, 2].map(|i| self.min[i].min(o.min[i])), max: [0, 1, 2].map(|i| self.max[i].max(o.max[i])) }
    }
    pub fn pad(&self, m: f64) -> Aabb {
        Aabb { min: self.min.map(|v| v - m), max: self.max.map(|v| v + m) }
    }
    pub fn size(&self) -> V3 {
        sub(self.max, self.min)
    }
    pub fn centre(&self) -> V3 {
        scale(add(self.min, self.max), 0.5)
    }
    /// Distance from `p` to the box (0 inside).
    pub fn distance(&self, p: V3) -> f64 {
        let d = [0, 1, 2].map(|i| (self.min[i] - p[i]).max(p[i] - self.max[i]).max(0.0));
        norm(d)
    }
    /// The box of this box's corners under `pose`.
    pub fn transformed(&self, pose: &Pose) -> Aabb {
        let mut b = Aabb::empty();
        for k in 0..8 {
            let c = [if k & 1 == 0 { self.min[0] } else { self.max[0] }, if k & 2 == 0 { self.min[1] } else { self.max[1] }, if k & 4 == 0 { self.min[2] } else { self.max[2] }];
            b.grow(pose.point(c));
        }
        b
    }
}
