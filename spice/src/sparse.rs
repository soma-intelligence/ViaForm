//! Sparse LU factorisation with threshold partial pivoting, real or complex.
//!
//! Right-looking elimination in natural column order. At each column the pivot row is
//! chosen among rows whose entry is at least `PIVOT_THRESHOLD` times the largest one in that
//! column, preferring the shortest row (a Markowitz-style tie-break that limits fill-in).
//! Row pivoting handles the zero diagonals of modified nodal analysis (voltage sources).

use std::collections::BTreeSet;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

const PIVOT_THRESHOLD: f64 = 1e-3;

pub trait Scalar:
    Copy
    + Default
    + PartialEq
    + std::fmt::Debug
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
    + AddAssign
    + SubAssign
{
    fn mag(self) -> f64;
    fn real(x: f64) -> Self;
}

impl Scalar for f64 {
    fn mag(self) -> f64 {
        self.abs()
    }
    fn real(x: f64) -> Self {
        x
    }
}

/// Complex number for AC and noise analyses.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct C64 {
    pub re: f64,
    pub im: f64,
}

impl C64 {
    pub fn new(re: f64, im: f64) -> Self {
        C64 { re, im }
    }
    pub fn polar(mag: f64, deg: f64) -> Self {
        let a = deg.to_radians();
        C64 { re: mag * a.cos(), im: mag * a.sin() }
    }
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    pub fn norm_sqr(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
    /// Phase in degrees.
    pub fn arg_deg(self) -> f64 {
        self.im.atan2(self.re).to_degrees()
    }
}

impl Add for C64 {
    type Output = C64;
    fn add(self, o: C64) -> C64 {
        C64::new(self.re + o.re, self.im + o.im)
    }
}
impl Sub for C64 {
    type Output = C64;
    fn sub(self, o: C64) -> C64 {
        C64::new(self.re - o.re, self.im - o.im)
    }
}
impl Mul for C64 {
    type Output = C64;
    fn mul(self, o: C64) -> C64 {
        C64::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}
impl Div for C64 {
    type Output = C64;
    fn div(self, o: C64) -> C64 {
        // Smith's algorithm, robust against overflow.
        if o.re.abs() >= o.im.abs() {
            let r = o.im / o.re;
            let d = o.re + o.im * r;
            C64::new((self.re + self.im * r) / d, (self.im - self.re * r) / d)
        } else {
            let r = o.re / o.im;
            let d = o.re * r + o.im;
            C64::new((self.re * r + self.im) / d, (self.im * r - self.re) / d)
        }
    }
}
impl Neg for C64 {
    type Output = C64;
    fn neg(self) -> C64 {
        C64::new(-self.re, -self.im)
    }
}
impl AddAssign for C64 {
    fn add_assign(&mut self, o: C64) {
        self.re += o.re;
        self.im += o.im;
    }
}
impl SubAssign for C64 {
    fn sub_assign(&mut self, o: C64) {
        self.re -= o.re;
        self.im -= o.im;
    }
}
impl Scalar for C64 {
    fn mag(self) -> f64 {
        self.abs()
    }
    fn real(x: f64) -> Self {
        C64::new(x, 0.0)
    }
}

/// Square matrix assembled entry by entry (duplicates add up).
#[derive(Debug, Clone)]
pub struct Matrix<T> {
    pub n: usize,
    rows: Vec<Vec<(usize, T)>>,
}

impl<T: Scalar> Matrix<T> {
    pub fn new(n: usize) -> Self {
        Matrix { n, rows: vec![Vec::new(); n] }
    }

    pub fn clear(&mut self) {
        for r in &mut self.rows {
            r.clear();
        }
    }

    pub fn add(&mut self, r: usize, c: usize, v: T) {
        let row = &mut self.rows[r];
        if let Some(e) = row.iter_mut().find(|e| e.0 == c) {
            e.1 += v;
        } else {
            row.push((c, v));
        }
    }

    pub fn get(&self, r: usize, c: usize) -> T {
        self.rows[r].iter().find(|e| e.0 == c).map_or(T::default(), |e| e.1)
    }

    pub fn transpose(&self) -> Matrix<T> {
        let mut t = Matrix::new(self.n);
        for (r, row) in self.rows.iter().enumerate() {
            for &(c, v) in row {
                t.add(c, r, v);
            }
        }
        t
    }

    /// y = A x.
    pub fn mul_vec(&self, x: &[T]) -> Vec<T> {
        self.rows
            .iter()
            .map(|row| {
                let mut s = T::default();
                for &(c, v) in row {
                    s += v * x[c];
                }
                s
            })
            .collect()
    }
}

/// LU factors: `order[k]` is the pivot row of step k, `u[k]` its row (diagonal first),
/// `l[k]` the multipliers applied to the other rows.
#[derive(Debug, Clone)]
pub struct Lu<T> {
    n: usize,
    order: Vec<usize>,
    u: Vec<Vec<(usize, T)>>,
    l: Vec<Vec<(usize, T)>>,
}

impl<T: Scalar> Lu<T> {
    /// Factors `m`. Err(column) when no usable pivot exists in that column.
    pub fn factor(m: &Matrix<T>) -> Result<Lu<T>, usize> {
        let n = m.n;
        let mut rows: Vec<Vec<(usize, T)>> = m.rows.clone();
        for r in &mut rows {
            r.sort_by_key(|e| e.0);
        }
        let mut col_rows: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for (r, row) in rows.iter().enumerate() {
            for &(c, _) in row {
                col_rows[c].insert(r);
            }
        }
        let mut done = vec![false; n];
        let mut order = Vec::with_capacity(n);
        let mut u = Vec::with_capacity(n);
        let mut l = Vec::with_capacity(n);
        let mut scratch: Vec<(usize, T)> = Vec::new();
        for k in 0..n {
            let cands: Vec<usize> = col_rows[k].iter().copied().filter(|&r| !done[r]).collect();
            let val = |rows: &Vec<Vec<(usize, T)>>, r: usize| -> T {
                rows[r].iter().find(|e| e.0 == k).map_or(T::default(), |e| e.1)
            };
            let mut max = 0.0f64;
            for &r in &cands {
                let a = val(&rows, r).mag();
                if !a.is_finite() {
                    return Err(k);
                }
                max = max.max(a);
            }
            if max <= 1e-300 {
                return Err(k);
            }
            let mut best: Option<(usize, usize, f64)> = None;
            for &r in &cands {
                let a = val(&rows, r).mag();
                if a >= PIVOT_THRESHOLD * max {
                    let len = rows[r].len();
                    let better = match best {
                        None => true,
                        Some((_, bl, ba)) => len < bl || (len == bl && a > ba),
                    };
                    if better {
                        best = Some((r, len, a));
                    }
                }
            }
            let p = best.map_or(cands[0], |b| b.0);
            done[p] = true;
            let prow = std::mem::take(&mut rows[p]);
            let piv = prow.iter().find(|e| e.0 == k).map_or(T::default(), |e| e.1);
            let mut lk = Vec::new();
            for &r in &cands {
                if r == p {
                    continue;
                }
                let a = val(&rows, r);
                if a == T::default() {
                    continue;
                }
                let f = a / piv;
                // rows[r] -= f * prow, dropping column k.
                scratch.clear();
                let row = &rows[r];
                let (mut i, mut j) = (0, 0);
                while i < row.len() || j < prow.len() {
                    let ci = row.get(i).map_or(usize::MAX, |e| e.0);
                    let cj = prow.get(j).map_or(usize::MAX, |e| e.0);
                    if ci < cj {
                        if ci != k {
                            scratch.push(row[i]);
                        }
                        i += 1;
                    } else if cj < ci {
                        if cj != k {
                            scratch.push((cj, -(f * prow[j].1)));
                            col_rows[cj].insert(r);
                        }
                        j += 1;
                    } else {
                        if ci != k {
                            scratch.push((ci, row[i].1 - f * prow[j].1));
                        }
                        i += 1;
                        j += 1;
                    }
                }
                std::mem::swap(&mut rows[r], &mut scratch);
                lk.push((r, f));
            }
            // Pivot row in U, diagonal first.
            let mut urow = Vec::with_capacity(prow.len());
            urow.push((k, piv));
            urow.extend(prow.into_iter().filter(|e| e.0 > k));
            order.push(p);
            u.push(urow);
            l.push(lk);
        }
        Ok(Lu { n, order, u, l })
    }

    pub fn solve(&self, b: &[T]) -> Vec<T> {
        let mut y = b.to_vec();
        for k in 0..self.n {
            let p = self.order[k];
            let bp = y[p];
            if bp == T::default() {
                continue;
            }
            for &(r, f) in &self.l[k] {
                y[r] -= f * bp;
            }
        }
        let mut x = vec![T::default(); self.n];
        for k in (0..self.n).rev() {
            let row = &self.u[k];
            let mut s = y[self.order[k]];
            for &(c, v) in &row[1..] {
                s -= v * x[c];
            }
            x[k] = s / row[0].1;
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_with_zero_diagonal() {
        // MNA of a 1 V source across 1 ohm: [g 1; 1 0] [v; i] = [0; 1].
        let mut m = Matrix::new(2);
        m.add(0, 0, 1.0);
        m.add(0, 1, 1.0);
        m.add(1, 0, 1.0);
        let lu = Lu::factor(&m).unwrap();
        let x = lu.solve(&[0.0, 1.0]);
        assert!((x[0] - 1.0).abs() < 1e-15 && (x[1] + 1.0).abs() < 1e-15);
    }

    #[test]
    fn random_dense_and_complex() {
        // Deterministic pseudo-random 12x12 system, sparse-ish.
        let n = 12;
        let mut s = 12345u64;
        let mut rnd = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((s >> 33) as f64 / (1u64 << 31) as f64) - 0.5
        };
        let mut m = Matrix::new(n);
        let mut mc = Matrix::new(n);
        for r in 0..n {
            for c in 0..n {
                if (r * 7 + c * 3) % 4 == 0 || r == (c + 1) % n {
                    let v = rnd();
                    m.add(r, c, v);
                    mc.add(r, c, C64::new(v, rnd()));
                }
            }
        }
        let xt: Vec<f64> = (0..n).map(|i| i as f64 - 3.0).collect();
        let b = m.mul_vec(&xt);
        let x = Lu::factor(&m).unwrap().solve(&b);
        for i in 0..n {
            assert!((x[i] - xt[i]).abs() < 1e-9, "{i}: {} vs {}", x[i], xt[i]);
        }
        let xc: Vec<C64> = (0..n).map(|i| C64::new(i as f64, 1.0 - i as f64)).collect();
        let bc = mc.mul_vec(&xc);
        let sol = Lu::factor(&mc).unwrap().solve(&bc);
        for i in 0..n {
            assert!((sol[i] - xc[i]).abs() < 1e-9);
        }
        // Transpose solve.
        let t = m.transpose();
        let bt = t.mul_vec(&xt);
        let xt2 = Lu::factor(&t).unwrap().solve(&bt);
        assert!((xt2[5] - xt[5]).abs() < 1e-9);
    }

    #[test]
    fn singular_reports_column() {
        let mut m = Matrix::new(3);
        m.add(0, 0, 1.0);
        m.add(2, 2, 1.0);
        assert_eq!(Lu::factor(&m).unwrap_err(), 1);
    }
}
