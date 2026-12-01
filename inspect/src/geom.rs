//! Small dense geometry: 3-vectors, 3x3 matrices, rigid transforms, symmetric eigen decomposition
//! and a dense linear solver. Millimetres, design frame (Z up).

pub type V3 = [f64; 3];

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
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
#[inline]
pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
#[inline]
pub fn dist(a: V3, b: V3) -> f64 {
    norm(sub(a, b))
}
#[inline]
pub fn dist2(a: V3, b: V3) -> f64 {
    let d = sub(a, b);
    dot(d, d)
}
/// Unit vector, or `None` for a (near) zero vector.
pub fn normalize(a: V3) -> Option<V3> {
    let n = norm(a);
    (n > 1e-300 && n.is_finite()).then(|| scale(a, 1.0 / n))
}

/// Two unit vectors completing `a` (unit) into a right-handed frame.
pub fn basis(a: V3) -> (V3, V3) {
    let helper = if a[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = normalize(cross(a, helper)).unwrap_or([0.0, 1.0, 0.0]);
    let v = cross(a, u);
    (u, v)
}

pub fn centroid(points: &[V3]) -> V3 {
    if points.is_empty() {
        return [0.0; 3];
    }
    let mut c = [0.0; 3];
    for p in points {
        c = add(c, *p);
    }
    scale(c, 1.0 / points.len() as f64)
}

/// Row-major 3x3 matrix.
pub type M3 = [[f64; 3]; 3];

pub const IDENTITY3: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn mat_vec(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

pub fn mat_mul(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, x) in row.iter_mut().enumerate() {
            *x = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

pub fn transpose(m: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, x) in row.iter_mut().enumerate() {
            *x = m[j][i];
        }
    }
    r
}

/// Rotation of angle `|w|` about `w` (Rodrigues).
pub fn rotation_from_vector(w: V3) -> M3 {
    let theta = norm(w);
    if theta < 1e-15 {
        return IDENTITY3;
    }
    let k = scale(w, 1.0 / theta);
    let (s, c) = theta.sin_cos();
    let kx = [[0.0, -k[2], k[1]], [k[2], 0.0, -k[0]], [-k[1], k[0], 0.0]];
    let kk = mat_mul(&kx, &kx);
    let mut r = IDENTITY3;
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] += s * kx[i][j] + (1.0 - c) * kk[i][j];
        }
    }
    r
}

/// Rigid transform `x -> R x + t`. Never scales.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rigid {
    pub r: M3,
    pub t: V3,
}

impl Default for Rigid {
    fn default() -> Self {
        Rigid::IDENTITY
    }
}

impl Rigid {
    pub const IDENTITY: Rigid = Rigid {
        r: IDENTITY3,
        t: [0.0; 3],
    };

    pub fn translation(t: V3) -> Self {
        Rigid { r: IDENTITY3, t }
    }

    pub fn apply(&self, p: V3) -> V3 {
        add(mat_vec(&self.r, p), self.t)
    }

    pub fn rotate(&self, v: V3) -> V3 {
        mat_vec(&self.r, v)
    }

    /// `self` after `first`: `x -> self(first(x))`.
    pub fn compose(&self, first: &Rigid) -> Rigid {
        Rigid {
            r: mat_mul(&self.r, &first.r),
            t: add(mat_vec(&self.r, first.t), self.t),
        }
    }

    pub fn inverse(&self) -> Rigid {
        let rt = transpose(&self.r);
        Rigid {
            r: rt,
            t: scale(mat_vec(&rt, self.t), -1.0),
        }
    }

    /// Row-major 4x4 homogeneous matrix (translation in mm), the `viaform.measure/1` layout.
    pub fn to_matrix(&self) -> [f64; 16] {
        let r = &self.r;
        [
            r[0][0], r[0][1], r[0][2], self.t[0], r[1][0], r[1][1], r[1][2], self.t[1], r[2][0],
            r[2][1], r[2][2], self.t[2], 0.0, 0.0, 0.0, 1.0,
        ]
    }

    /// Read a row-major 4x4 matrix; refuses anything that is not a proper rotation.
    pub fn from_matrix(m: &[f64]) -> Option<Rigid> {
        if m.len() != 16 || m.iter().any(|x| !x.is_finite()) {
            return None;
        }
        let r = [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]];
        let rtr = mat_mul(&transpose(&r), &r);
        let ortho = (0..3).all(|i| (0..3).all(|j| (rtr[i][j] - IDENTITY3[i][j]).abs() < 1e-6));
        if !ortho || det3(&r) <= 0.0 {
            return None;
        }
        Some(Rigid {
            r,
            t: [m[3], m[7], m[11]],
        })
    }

    /// Rotation angle in degrees.
    pub fn angle_deg(&self) -> f64 {
        let tr = self.r[0][0] + self.r[1][1] + self.r[2][2];
        ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// Bring the rotation back onto SO(3) after accumulated updates (Gram-Schmidt on columns).
    pub fn orthonormalized(&self) -> Rigid {
        let c0 = [self.r[0][0], self.r[1][0], self.r[2][0]];
        let c1 = [self.r[0][1], self.r[1][1], self.r[2][1]];
        let x = normalize(c0).unwrap_or([1.0, 0.0, 0.0]);
        let y = normalize(sub(c1, scale(x, dot(x, c1)))).unwrap_or(basis(x).0);
        let z = cross(x, y);
        Rigid {
            r: [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]],
            t: self.t,
        }
    }
}

pub fn det3(m: &M3) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Eigen decomposition of a symmetric 3x3 matrix (cyclic Jacobi). Eigenvalues ascending, with
/// unit eigenvectors.
pub fn sym_eigen(m: &M3) -> ([f64; 3], [V3; 3]) {
    let mut a = *m;
    let mut v = IDENTITY3;
    for _ in 0..64 {
        let off = a[0][1].abs() + a[0][2].abs() + a[1][2].abs();
        if off < 1e-300 {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-300 {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let akp = a[k][p];
                let akq = a[k][q];
                a[k][p] = c * akp - s * akq;
                a[k][q] = s * akp + c * akq;
            }
            for k in 0..3 {
                let apk = a[p][k];
                let aqk = a[q][k];
                a[p][k] = c * apk - s * aqk;
                a[q][k] = s * apk + c * aqk;
            }
            for row in v.iter_mut() {
                let vkp = row[p];
                let vkq = row[q];
                row[p] = c * vkp - s * vkq;
                row[q] = s * vkp + c * vkq;
            }
        }
    }
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]));
    let vals = [a[idx[0]][idx[0]], a[idx[1]][idx[1]], a[idx[2]][idx[2]]];
    let vecs = idx.map(|i| [v[0][i], v[1][i], v[2][i]]);
    (vals, vecs)
}

/// Covariance (scatter divided by n) of points about their centroid.
pub fn covariance(points: &[V3]) -> (V3, M3) {
    let c = centroid(points);
    let mut m = [[0.0; 3]; 3];
    for p in points {
        let d = sub(*p, c);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += d[i] * d[j];
            }
        }
    }
    let n = points.len().max(1) as f64;
    for row in m.iter_mut() {
        for x in row.iter_mut() {
            *x /= n;
        }
    }
    (c, m)
}

/// Solve the dense system `a x = b` (Gaussian elimination, partial pivoting). `None` when
/// singular.
pub fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    let scale_ref = a
        .iter()
        .flat_map(|r| r.iter())
        .fold(0.0f64, |m, x| m.max(x.abs()))
        .max(1e-300);
    for col in 0..n {
        let piv = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-13 * scale_ref {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for row in col + 1..n {
            let f = a[row][col] / a[col][col];
            if f == 0.0 {
                continue;
            }
            for k in col..n {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|k| a[i][k] * x[k]).sum();
        x[i] = (b[i] - s) / a[i][i];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Linear least squares `min |A x - y|` through the normal equations. Returns the solution and
/// the inverse of `AᵀA` (for parameter variances).
pub fn least_squares(rows: &[Vec<f64>], y: &[f64]) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    let n = rows.first()?.len();
    let mut ata = vec![vec![0.0; n]; n];
    let mut aty = vec![0.0; n];
    for (r, &yi) in rows.iter().zip(y) {
        for i in 0..n {
            aty[i] += r[i] * yi;
            for j in 0..n {
                ata[i][j] += r[i] * r[j];
            }
        }
    }
    let x = solve(ata.clone(), aty)?;
    let mut inv = vec![vec![0.0; n]; n];
    for j in 0..n {
        let mut e = vec![0.0; n];
        e[j] = 1.0;
        let col = solve(ata.clone(), e)?;
        for i in 0..n {
            inv[i][j] = col[i];
        }
    }
    Some((x, inv))
}

/// Nelder-Mead minimisation from `x0` with initial step `step`.
pub fn nelder_mead(f: &dyn Fn(&[f64]) -> f64, x0: &[f64], step: f64, iters: usize) -> Vec<f64> {
    let n = x0.len();
    let mut simplex: Vec<Vec<f64>> = vec![x0.to_vec()];
    for i in 0..n {
        let mut x = x0.to_vec();
        x[i] += step;
        simplex.push(x);
    }
    let mut vals: Vec<f64> = simplex.iter().map(|x| f(x)).collect();
    for _ in 0..iters {
        let mut order: Vec<usize> = (0..=n).collect();
        order.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
        simplex = order.iter().map(|&i| simplex[i].clone()).collect();
        vals = order.iter().map(|&i| vals[i]).collect();
        if (vals[n] - vals[0]).abs() <= 1e-14 * (1.0 + vals[0].abs()) {
            break;
        }
        let centroid: Vec<f64> = (0..n)
            .map(|j| simplex[..n].iter().map(|x| x[j]).sum::<f64>() / n as f64)
            .collect();
        let along = |t: f64| -> Vec<f64> {
            (0..n)
                .map(|j| centroid[j] + t * (simplex[n][j] - centroid[j]))
                .collect()
        };
        let xr = along(-1.0);
        let fr = f(&xr);
        if fr < vals[0] {
            let xe = along(-2.0);
            let fe = f(&xe);
            if fe < fr {
                simplex[n] = xe;
                vals[n] = fe;
            } else {
                simplex[n] = xr;
                vals[n] = fr;
            }
        } else if fr < vals[n - 1] {
            simplex[n] = xr;
            vals[n] = fr;
        } else {
            let xc = if fr < vals[n] { along(-0.5) } else { along(0.5) };
            let fc = f(&xc);
            if fc < vals[n].min(fr) {
                simplex[n] = xc;
                vals[n] = fc;
            } else {
                for i in 1..=n {
                    simplex[i] = (0..n)
                        .map(|j| simplex[0][j] + 0.5 * (simplex[i][j] - simplex[0][j]))
                        .collect();
                    vals[i] = f(&simplex[i]);
                }
            }
        }
    }
    let best = (0..=n).min_by(|&a, &b| vals[a].total_cmp(&vals[b])).unwrap_or(0);
    simplex[best].clone()
}

/// Quantile (0 to 1) of a list, linear interpolation. `NaN` for an empty list.
pub fn quantile(values: &[f64], q: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let pos = q.clamp(0.0, 1.0) * (v.len() - 1) as f64;
    let i = pos.floor() as usize;
    let f = pos - i as f64;
    if i + 1 < v.len() {
        v[i] * (1.0 - f) + v[i + 1] * f
    } else {
        v[i]
    }
}

/// Deterministic pseudo-random numbers (splitmix64), for sampling and RANSAC.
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
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
    /// Standard normal (Box-Muller).
    pub fn normal(&mut self) -> f64 {
        let u1 = self.uniform().max(1e-300);
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigen_of_diagonal_and_rotated() {
        let (vals, vecs) = sym_eigen(&[[3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 2.0]]);
        assert_eq!(vals, [1.0, 2.0, 3.0]);
        assert!((vecs[0][1].abs() - 1.0).abs() < 1e-12);
        let r = rotation_from_vector([0.3, -0.2, 0.5]);
        let d = [[1.0, 0.0, 0.0], [0.0, 4.0, 0.0], [0.0, 0.0, 9.0]];
        let m = mat_mul(&mat_mul(&r, &d), &transpose(&r));
        let (vals, _) = sym_eigen(&m);
        assert!((vals[0] - 1.0).abs() < 1e-9 && (vals[2] - 9.0).abs() < 1e-9);
    }

    #[test]
    fn rigid_roundtrip() {
        let t = Rigid {
            r: rotation_from_vector([0.1, 0.2, -0.3]),
            t: [1.0, -2.0, 3.0],
        };
        let p = [4.0, 5.0, 6.0];
        let back = t.inverse().apply(t.apply(p));
        assert!(dist(back, p) < 1e-12);
        let m = t.to_matrix();
        assert!(Rigid::from_matrix(&m).is_some());
        let mut scaled = m;
        scaled[0] *= 1.01;
        assert!(Rigid::from_matrix(&scaled).is_none());
    }

    #[test]
    fn solver_and_nelder_mead() {
        let x = solve(vec![vec![2.0, 1.0], vec![1.0, 3.0]], vec![3.0, 5.0]).unwrap();
        assert!((x[0] - 0.8).abs() < 1e-12 && (x[1] - 1.4).abs() < 1e-12);
        let f = |x: &[f64]| (x[0] - 1.0).powi(2) + 10.0 * (x[1] + 2.0).powi(2);
        let m = nelder_mead(&f, &[0.0, 0.0], 0.5, 500);
        assert!((m[0] - 1.0).abs() < 1e-5 && (m[1] + 2.0).abs() < 1e-5);
    }
}
