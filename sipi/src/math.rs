//! Small numeric toolkit: a complex number, dense complex matrices, a radix-2 FFT and
//! interpolation helpers. Kept in the crate so it has no numeric dependency.

use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub};

/// Speed of light in vacuum, m/s.
pub const C0: f64 = 299_792_458.0;
/// Vacuum permeability, H/m.
pub const MU0: f64 = 1.256_637_062_12e-6;
/// Vacuum permittivity, F/m.
pub const EPS0: f64 = 8.854_187_812_8e-12;

/// A complex number in rectangular form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct C64 {
    pub re: f64,
    pub im: f64,
}

impl C64 {
    pub const ZERO: C64 = C64 { re: 0.0, im: 0.0 };
    pub const ONE: C64 = C64 { re: 1.0, im: 0.0 };
    pub const J: C64 = C64 { re: 0.0, im: 1.0 };

    pub const fn new(re: f64, im: f64) -> Self {
        C64 { re, im }
    }
    pub const fn real(re: f64) -> Self {
        C64 { re, im: 0.0 }
    }
    /// `r * e^{j theta}`.
    pub fn polar(r: f64, theta: f64) -> Self {
        C64::new(r * theta.cos(), r * theta.sin())
    }
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    pub fn norm_sqr(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    pub fn conj(self) -> Self {
        C64::new(self.re, -self.im)
    }
    pub fn scale(self, k: f64) -> Self {
        C64::new(self.re * k, self.im * k)
    }
    pub fn inv(self) -> Self {
        let d = self.norm_sqr();
        C64::new(self.re / d, -self.im / d)
    }
    /// Principal square root (non-negative real part).
    pub fn sqrt(self) -> Self {
        let r = self.abs();
        if r == 0.0 {
            return C64::ZERO;
        }
        let re = ((r + self.re) * 0.5).sqrt();
        let im = ((r - self.re) * 0.5).sqrt();
        C64::new(re, if self.im < 0.0 { -im } else { im })
    }
    pub fn exp(self) -> Self {
        C64::polar(self.re.exp(), self.im)
    }
    pub fn ln(self) -> Self {
        C64::new(self.abs().ln(), self.arg())
    }
    pub fn cosh(self) -> Self {
        C64::new(self.re.cosh() * self.im.cos(), self.re.sinh() * self.im.sin())
    }
    pub fn sinh(self) -> Self {
        C64::new(self.re.sinh() * self.im.cos(), self.re.cosh() * self.im.sin())
    }
    pub fn is_finite(self) -> bool {
        self.re.is_finite() && self.im.is_finite()
    }
}

impl Add for C64 {
    type Output = C64;
    fn add(self, o: C64) -> C64 {
        C64::new(self.re + o.re, self.im + o.im)
    }
}
impl AddAssign for C64 {
    fn add_assign(&mut self, o: C64) {
        self.re += o.re;
        self.im += o.im;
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
impl Mul<f64> for C64 {
    type Output = C64;
    fn mul(self, k: f64) -> C64 {
        self.scale(k)
    }
}
impl Div for C64 {
    type Output = C64;
    fn div(self, o: C64) -> C64 {
        let d = o.norm_sqr();
        C64::new(
            (self.re * o.re + self.im * o.im) / d,
            (self.im * o.re - self.re * o.im) / d,
        )
    }
}
impl Div<f64> for C64 {
    type Output = C64;
    fn div(self, k: f64) -> C64 {
        C64::new(self.re / k, self.im / k)
    }
}
impl Neg for C64 {
    type Output = C64;
    fn neg(self) -> C64 {
        C64::new(-self.re, -self.im)
    }
}

/// A dense square or rectangular complex matrix, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct CMat {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<C64>,
}

impl CMat {
    pub fn zeros(rows: usize, cols: usize) -> Self {
        CMat { rows, cols, data: vec![C64::ZERO; rows * cols] }
    }
    pub fn identity(n: usize) -> Self {
        let mut m = CMat::zeros(n, n);
        for i in 0..n {
            m.set(i, i, C64::ONE);
        }
        m
    }
    pub fn from_rows(rows: &[Vec<C64>]) -> Self {
        let r = rows.len();
        let c = rows.first().map_or(0, Vec::len);
        let mut m = CMat::zeros(r, c);
        for (i, row) in rows.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                m.set(i, j, *v);
            }
        }
        m
    }
    pub fn get(&self, i: usize, j: usize) -> C64 {
        self.data[i * self.cols + j]
    }
    pub fn set(&mut self, i: usize, j: usize, v: C64) {
        self.data[i * self.cols + j] = v;
    }
    pub fn add(&self, o: &CMat) -> CMat {
        CMat {
            rows: self.rows,
            cols: self.cols,
            data: self.data.iter().zip(&o.data).map(|(a, b)| *a + *b).collect(),
        }
    }
    pub fn sub(&self, o: &CMat) -> CMat {
        CMat {
            rows: self.rows,
            cols: self.cols,
            data: self.data.iter().zip(&o.data).map(|(a, b)| *a - *b).collect(),
        }
    }
    pub fn scale(&self, k: C64) -> CMat {
        CMat { rows: self.rows, cols: self.cols, data: self.data.iter().map(|a| *a * k).collect() }
    }
    pub fn mul(&self, o: &CMat) -> CMat {
        let mut m = CMat::zeros(self.rows, o.cols);
        for i in 0..self.rows {
            for k in 0..self.cols {
                let a = self.get(i, k);
                if a == C64::ZERO {
                    continue;
                }
                for j in 0..o.cols {
                    let idx = i * o.cols + j;
                    m.data[idx] += a * o.get(k, j);
                }
            }
        }
        m
    }
    /// Conjugate transpose.
    pub fn adjoint(&self) -> CMat {
        let mut m = CMat::zeros(self.cols, self.rows);
        for i in 0..self.rows {
            for j in 0..self.cols {
                m.set(j, i, self.get(i, j).conj());
            }
        }
        m
    }
    pub fn transpose(&self) -> CMat {
        let mut m = CMat::zeros(self.cols, self.rows);
        for i in 0..self.rows {
            for j in 0..self.cols {
                m.set(j, i, self.get(i, j));
            }
        }
        m
    }
    /// Inverse by Gauss-Jordan elimination with partial pivoting; `None` when singular.
    pub fn inverse(&self) -> Option<CMat> {
        let n = self.rows;
        if n != self.cols {
            return None;
        }
        let mut a = self.clone();
        let mut inv = CMat::identity(n);
        let scale = self.data.iter().map(|v| v.abs()).fold(0.0, f64::max).max(1e-300);
        for col in 0..n {
            let (piv, best) = (col..n)
                .map(|r| (r, a.get(r, col).abs()))
                .fold((col, -1.0), |acc, x| if x.1 > acc.1 { x } else { acc });
            if best <= scale * 1e-14 {
                return None;
            }
            if piv != col {
                for j in 0..n {
                    a.data.swap(piv * n + j, col * n + j);
                    inv.data.swap(piv * n + j, col * n + j);
                }
            }
            let d = a.get(col, col).inv();
            for j in 0..n {
                a.set(col, j, a.get(col, j) * d);
                inv.set(col, j, inv.get(col, j) * d);
            }
            for r in 0..n {
                if r == col {
                    continue;
                }
                let f = a.get(r, col);
                if f == C64::ZERO {
                    continue;
                }
                for j in 0..n {
                    a.set(r, j, a.get(r, j) - f * a.get(col, j));
                    inv.set(r, j, inv.get(r, j) - f * inv.get(col, j));
                }
            }
        }
        Some(inv)
    }
    /// Largest singular value, from the largest eigenvalue of `A^H A` (Hermitian) by
    /// power iteration.
    pub fn max_singular_value(&self) -> f64 {
        let h = self.adjoint().mul(self);
        let n = h.rows;
        if n == 0 {
            return 0.0;
        }
        // Gershgorin-free start: a vector touching every direction.
        let mut v: Vec<C64> = (0..n).map(|i| C64::new(1.0 + i as f64 * 0.37, 0.11 * i as f64)).collect();
        let mut lambda = 0.0;
        for _ in 0..500 {
            let mut w = vec![C64::ZERO; n];
            for (i, wi) in w.iter_mut().enumerate() {
                for (j, vj) in v.iter().enumerate() {
                    *wi += h.get(i, j) * *vj;
                }
            }
            let norm = w.iter().map(|x| x.norm_sqr()).sum::<f64>().sqrt();
            if norm == 0.0 {
                return 0.0;
            }
            let next = norm / v.iter().map(|x| x.norm_sqr()).sum::<f64>().sqrt();
            v = w.into_iter().map(|x| x / norm).collect();
            if (next - lambda).abs() <= 1e-15 * next.max(1e-300) {
                lambda = next;
                break;
            }
            lambda = next;
        }
        lambda.sqrt()
    }
    /// Sub-block `[r0, r0+nr) x [c0, c0+nc)`.
    pub fn block(&self, r0: usize, c0: usize, nr: usize, nc: usize) -> CMat {
        let mut m = CMat::zeros(nr, nc);
        for i in 0..nr {
            for j in 0..nc {
                m.set(i, j, self.get(r0 + i, c0 + j));
            }
        }
        m
    }
    /// Writes `b` at `(r0, c0)`.
    pub fn put(&mut self, r0: usize, c0: usize, b: &CMat) {
        for i in 0..b.rows {
            for j in 0..b.cols {
                self.set(r0 + i, c0 + j, b.get(i, j));
            }
        }
    }
    /// Largest element-wise absolute difference.
    pub fn max_abs_diff(&self, o: &CMat) -> f64 {
        self.data.iter().zip(&o.data).map(|(a, b)| (*a - *b).abs()).fold(0.0, f64::max)
    }
}

/// In-place radix-2 FFT. `inverse` applies the `1/N` factor. Length must be a power of two.
pub fn fft(buf: &mut [C64], inverse: bool) {
    let n = buf.len();
    assert!(n.is_power_of_two(), "fft length must be a power of two");
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            buf.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2;
    while len <= n {
        let ang = sign * 2.0 * std::f64::consts::PI / len as f64;
        let wl = C64::polar(1.0, ang);
        for start in (0..n).step_by(len) {
            let mut w = C64::ONE;
            for k in 0..len / 2 {
                let u = buf[start + k];
                let v = buf[start + k + len / 2] * w;
                buf[start + k] = u + v;
                buf[start + k + len / 2] = u - v;
                w = w * wl;
            }
        }
        len <<= 1;
    }
    if inverse {
        let k = 1.0 / n as f64;
        for x in buf.iter_mut() {
            *x = x.scale(k);
        }
    }
}

/// Linear interpolation of `ys(xs)` at `x`; clamps outside the range. `xs` ascending.
pub fn interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    if x <= xs[0] {
        return ys[0];
    }
    let last = xs.len() - 1;
    if x >= xs[last] {
        return ys[last];
    }
    let i = xs.partition_point(|&v| v <= x).saturating_sub(1);
    let (x0, x1) = (xs[i], xs[i + 1]);
    let t = if x1 > x0 { (x - x0) / (x1 - x0) } else { 0.0 };
    ys[i] + t * (ys[i + 1] - ys[i])
}

/// Sample of a uniformly sampled signal at fractional index `pos`, holding the end values.
pub fn sample_at(v: &[f64], pos: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    if pos <= 0.0 {
        return v[0];
    }
    let i = pos.floor() as usize;
    if i + 1 >= v.len() {
        return v[v.len() - 1];
    }
    let t = pos - i as f64;
    v[i] + t * (v[i + 1] - v[i])
}

/// `n` log-spaced points from `f0` to `f1` inclusive.
pub fn logspace(f0: f64, f1: f64, n: usize) -> Vec<f64> {
    if n <= 1 {
        return vec![f0];
    }
    let (a, b) = (f0.ln(), f1.ln());
    (0..n).map(|i| (a + (b - a) * i as f64 / (n - 1) as f64).exp()).collect()
}

/// `n` linearly spaced points from `f0` to `f1` inclusive.
pub fn linspace(f0: f64, f1: f64, n: usize) -> Vec<f64> {
    if n <= 1 {
        return vec![f0];
    }
    (0..n).map(|i| f0 + (f1 - f0) * i as f64 / (n - 1) as f64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complex_sqrt_and_hyperbolics() {
        let z = C64::new(-4.0, 0.0).sqrt();
        assert!((z - C64::new(0.0, 2.0)).abs() < 1e-12);
        let a = C64::new(0.3, 1.1);
        let id = a.cosh() * a.cosh() - a.sinh() * a.sinh();
        assert!((id - C64::ONE).abs() < 1e-12);
    }

    #[test]
    fn inverse_roundtrip() {
        let m = CMat::from_rows(&[
            vec![C64::new(2.0, 1.0), C64::new(0.5, 0.0)],
            vec![C64::new(-1.0, 0.2), C64::new(3.0, -1.0)],
        ]);
        let p = m.mul(&m.inverse().unwrap());
        assert!(p.max_abs_diff(&CMat::identity(2)) < 1e-12);
    }

    #[test]
    fn fft_roundtrip_and_tone() {
        let n = 64;
        let mut x: Vec<C64> = (0..n).map(|i| C64::real((2.0 * std::f64::consts::PI * 5.0 * i as f64 / n as f64).cos())).collect();
        let orig = x.clone();
        fft(&mut x, false);
        assert!((x[5].abs() - n as f64 / 2.0).abs() < 1e-9);
        fft(&mut x, true);
        for (a, b) in x.iter().zip(&orig) {
            assert!((*a - *b).abs() < 1e-12);
        }
    }

    #[test]
    fn singular_value_of_unitary_is_one() {
        let s = 0.5_f64.sqrt();
        let m = CMat::from_rows(&[vec![C64::real(s), C64::new(0.0, s)], vec![C64::new(0.0, s), C64::real(s)]]);
        assert!((m.max_singular_value() - 1.0).abs() < 1e-9);
    }
}
