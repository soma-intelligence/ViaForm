//! Small dense linear algebra: a row-major matrix with LU solve, 3-vectors, 3x3 matrices,
//! quaternions and the eigenvalues of a symmetric 3x3 tensor. The systems here stay small
//! (a reference FEM mesh, a mechanism's constraint system), so dense storage is enough.

/// Dense row-major matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct Mat {
    pub n: usize,
    pub m: usize,
    pub a: Vec<f64>,
}

impl Mat {
    pub fn zeros(n: usize, m: usize) -> Self {
        Mat { n, m, a: vec![0.0; n * m] }
    }

    #[inline]
    pub fn get(&self, i: usize, j: usize) -> f64 {
        self.a[i * self.m + j]
    }

    #[inline]
    pub fn set(&mut self, i: usize, j: usize, v: f64) {
        self.a[i * self.m + j] = v;
    }

    #[inline]
    pub fn add(&mut self, i: usize, j: usize, v: f64) {
        self.a[i * self.m + j] += v;
    }

    pub fn mul_vec(&self, x: &[f64]) -> Vec<f64> {
        (0..self.n).map(|i| (0..self.m).map(|j| self.get(i, j) * x[j]).sum()).collect()
    }
}

/// LU factors with partial pivoting of a square matrix.
#[derive(Clone, Debug)]
pub struct Lu {
    n: usize,
    lu: Vec<f64>,
    piv: Vec<usize>,
}

impl Lu {
    /// Factor `A`; fails on a (numerically) singular matrix.
    pub fn new(a: &Mat) -> Result<Lu, String> {
        let n = a.n;
        if a.m != n {
            return Err(format!("LU: matrix {}x{} is not square", a.n, a.m));
        }
        let mut lu = a.a.clone();
        let mut piv: Vec<usize> = (0..n).collect();
        let scale = lu.iter().fold(0.0f64, |s, v| s.max(v.abs())).max(1e-300);
        for k in 0..n {
            let mut p = k;
            let mut best = lu[k * n + k].abs();
            for i in k + 1..n {
                let v = lu[i * n + k].abs();
                if v > best {
                    best = v;
                    p = i;
                }
            }
            if best <= 1e-14 * scale {
                return Err(format!("singular system (pivot {k} of {n})"));
            }
            if p != k {
                for j in 0..n {
                    lu.swap(k * n + j, p * n + j);
                }
                piv.swap(k, p);
            }
            let d = lu[k * n + k];
            for i in k + 1..n {
                let f = lu[i * n + k] / d;
                lu[i * n + k] = f;
                if f == 0.0 {
                    continue;
                }
                for j in k + 1..n {
                    lu[i * n + j] -= f * lu[k * n + j];
                }
            }
        }
        Ok(Lu { n, lu, piv })
    }

    pub fn solve(&self, b: &[f64]) -> Vec<f64> {
        let n = self.n;
        let mut x: Vec<f64> = self.piv.iter().map(|&p| b[p]).collect();
        for i in 0..n {
            let mut s = x[i];
            for j in 0..i {
                s -= self.lu[i * n + j] * x[j];
            }
            x[i] = s;
        }
        for i in (0..n).rev() {
            let mut s = x[i];
            for j in i + 1..n {
                s -= self.lu[i * n + j] * x[j];
            }
            x[i] = s / self.lu[i * n + i];
        }
        x
    }
}

/// Solve `A x = b` by LU with partial pivoting.
pub fn solve(a: &Mat, b: &[f64]) -> Result<Vec<f64>, String> {
    if b.len() != a.n {
        return Err(format!("solve: matrix {}x{} and right side {}", a.n, a.m, b.len()));
    }
    Ok(Lu::new(a)?.solve(b))
}

/// Minimum-norm-like solution of a symmetric positive semi-definite system `A x = b` that may
/// be singular (redundant constraints): Tikhonov shift `ε = 1e-11 max(diag)` and iterative
/// refinement. Returns `x` and the relative residual `|A x - b| / max(|b|, tiny)`.
pub fn solve_psd(a: &Mat, b: &[f64]) -> Result<(Vec<f64>, f64), String> {
    let n = a.n;
    let dmax = (0..n).map(|i| a.get(i, i).abs()).fold(0.0, f64::max).max(1e-300);
    let mut s = a.clone();
    for i in 0..n {
        s.add(i, i, 1e-11 * dmax);
    }
    let lu = Lu::new(&s)?;
    let mut x = lu.solve(b);
    for _ in 0..4 {
        let ax = a.mul_vec(&x);
        let r: Vec<f64> = (0..n).map(|i| b[i] - ax[i]).collect();
        let dx = lu.solve(&r);
        for i in 0..n {
            x[i] += dx[i];
        }
    }
    let ax = a.mul_vec(&x);
    let r: Vec<f64> = (0..n).map(|i| b[i] - ax[i]).collect();
    Ok((x, norm(&r) / norm(b).max(1e-300)))
}

pub fn norm(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

// MARK: 3-vectors and 3x3 matrices

pub type V3 = [f64; 3];
pub type M3 = [[f64; 3]; 3];

#[inline]
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
#[inline]
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> Option<V3> {
    let l = len(a);
    (l > 1e-300).then(|| scale(a, 1.0 / l))
}
pub fn mat_vec(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}
pub fn mat_t_vec(m: &M3, v: V3) -> V3 {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
    ]
}
pub fn mat_mul(a: &M3, b: &M3) -> M3 {
    let mut c = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            c[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    c
}
pub fn transpose(a: &M3) -> M3 {
    let mut t = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            t[i][j] = a[j][i];
        }
    }
    t
}

/// Two unit vectors perpendicular to `a` and to each other, `(u, v, a)` right handed.
pub fn perp_pair(a: V3) -> (V3, V3) {
    let t = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = unit(cross(a, t)).unwrap_or([0.0, 1.0, 0.0]);
    let v = cross(a, u);
    (u, v)
}

// MARK: Quaternions `[w, x, y, z]`

pub type Quat = [f64; 4];

pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

pub fn quat_normalize(q: Quat) -> Quat {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l < 1e-300 { [1.0, 0.0, 0.0, 0.0] } else { [q[0] / l, q[1] / l, q[2] / l, q[3] / l] }
}

/// Rotation of `angle` rad about the unit `axis`.
pub fn quat_axis_angle(axis: V3, angle: f64) -> Quat {
    let a = unit(axis).unwrap_or([0.0, 0.0, 1.0]);
    let (s, c) = (0.5 * angle).sin_cos();
    [c, a[0] * s, a[1] * s, a[2] * s]
}

/// Rotation matrix of a unit quaternion.
pub fn quat_to_mat(q: Quat) -> M3 {
    let [w, x, y, z] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

// MARK: Symmetric tensors in Voigt order `xx yy zz xy yz zx`

/// The full 3x3 tensor of a Voigt stress.
pub fn voigt_to_mat(s: &[f64; 6]) -> M3 {
    [[s[0], s[3], s[5]], [s[3], s[1], s[4]], [s[5], s[4], s[2]]]
}

/// Principal values of a symmetric tensor, largest first (closed form, trigonometric).
pub fn principal(s: &[f64; 6]) -> [f64; 3] {
    let p1 = s[3] * s[3] + s[4] * s[4] + s[5] * s[5];
    let q = (s[0] + s[1] + s[2]) / 3.0;
    let p2 = (s[0] - q).powi(2) + (s[1] - q).powi(2) + (s[2] - q).powi(2) + 2.0 * p1;
    let p = (p2 / 6.0).sqrt();
    if p < 1e-300 {
        return [q, q, q];
    }
    let b = [(s[0] - q) / p, (s[1] - q) / p, (s[2] - q) / p, s[3] / p, s[4] / p, s[5] / p];
    // det(B) / 2
    let det = b[0] * (b[1] * b[2] - b[4] * b[4]) - b[3] * (b[3] * b[2] - b[4] * b[5]) + b[5] * (b[3] * b[4] - b[1] * b[5]);
    let r = (0.5 * det).clamp(-1.0, 1.0);
    let phi = r.acos() / 3.0;
    let e1 = q + 2.0 * p * phi.cos();
    let e3 = q + 2.0 * p * (phi + 2.0 * std::f64::consts::PI / 3.0).cos();
    let e2 = 3.0 * q - e1 - e3;
    [e1, e2, e3]
}

/// Von Mises equivalent of a Voigt stress.
pub fn von_mises(s: &[f64; 6]) -> f64 {
    let n = (s[0] - s[1]).powi(2) + (s[1] - s[2]).powi(2) + (s[2] - s[0]).powi(2);
    (0.5 * n + 3.0 * (s[3] * s[3] + s[4] * s[4] + s[5] * s[5])).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lu_solves() {
        let mut a = Mat::zeros(3, 3);
        let v = [[0.0, 2.0, 1.0], [1.0, 1.0, 0.0], [3.0, 0.0, 1.0]];
        for i in 0..3 {
            for j in 0..3 {
                a.set(i, j, v[i][j]);
            }
        }
        let x = solve(&a, &[5.0, 3.0, 6.0]).unwrap();
        let r = a.mul_vec(&x);
        assert!((r[0] - 5.0).abs() < 1e-12 && (r[1] - 3.0).abs() < 1e-12 && (r[2] - 6.0).abs() < 1e-12);
    }

    #[test]
    fn principal_values() {
        let s = [50.0, -20.0, 10.0, 30.0, 0.0, 0.0];
        let p = principal(&s);
        let c = 15.0;
        let r = (35.0f64 * 35.0 + 900.0).sqrt();
        assert!((p[0] - (c + r)).abs() < 1e-9);
        assert!((p[1] - 10.0).abs() < 1e-9);
        assert!((p[2] - (c - r)).abs() < 1e-9);
    }

    #[test]
    fn quaternion_rotates() {
        let q = quat_axis_angle([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2);
        let r = quat_to_mat(q);
        let v = mat_vec(&r, [1.0, 0.0, 0.0]);
        assert!((v[1] - 1.0).abs() < 1e-12 && v[0].abs() < 1e-12);
    }
}
