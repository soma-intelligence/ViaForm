//! Scattering parameters: storage, conversions (S, Z, Y, ABCD, T), cascade, mixed mode,
//! interpolation and the passivity and reciprocity checks.
//!
//! All ports share one real reference impedance `z0`. Matrices are indexed from zero:
//! `s[i][j]` is the wave out of port `i + 1` for a unit wave into port `j + 1` (Touchstone `S(i+1)(j+1)`).

use crate::math::{C64, CMat};
use serde::{Deserialize, Serialize};

/// A frequency sweep of N-port scattering matrices.
#[derive(Clone, Debug, PartialEq)]
pub struct SParams {
    /// Reference impedance of every port, ohms.
    pub z0: f64,
    pub ports: usize,
    /// Frequencies in hertz, ascending.
    pub freqs: Vec<f64>,
    /// One `ports x ports` matrix per frequency.
    pub data: Vec<CMat>,
}

/// JSON form: complex values as `[re, im]`, matrices row-major.
#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SParamsJson {
    pub z0: f64,
    pub ports: usize,
    pub freqs: Vec<f64>,
    /// `s[k]` is the row-major matrix at `freqs[k]`, each entry `[re, im]`.
    pub s: Vec<Vec<[f64; 2]>>,
}

/// The worst point of a check over the sweep.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SweepCheck {
    pub ok: bool,
    /// The largest value found (singular value for passivity, `|S - S^T|` for reciprocity).
    pub worst: f64,
    /// Frequency of the worst value, Hz.
    pub worst_freq: f64,
    pub tolerance: f64,
}

impl SParams {
    pub fn new(z0: f64, ports: usize) -> Self {
        SParams { z0, ports, freqs: Vec::new(), data: Vec::new() }
    }

    pub fn push(&mut self, f: f64, m: CMat) {
        debug_assert_eq!(m.rows, self.ports);
        self.freqs.push(f);
        self.data.push(m);
    }

    pub fn len(&self) -> usize {
        self.freqs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.freqs.is_empty()
    }

    /// `S(i, j)` (zero-based) over the sweep.
    pub fn trace(&self, i: usize, j: usize) -> Vec<C64> {
        self.data.iter().map(|m| m.get(i, j)).collect()
    }

    pub fn to_json(&self) -> SParamsJson {
        SParamsJson {
            z0: self.z0,
            ports: self.ports,
            freqs: self.freqs.clone(),
            s: self.data.iter().map(|m| m.data.iter().map(|c| [c.re, c.im]).collect()).collect(),
        }
    }

    pub fn from_json(j: &SParamsJson) -> Result<Self, String> {
        if j.s.len() != j.freqs.len() {
            return Err(format!("{} matrices for {} frequencies", j.s.len(), j.freqs.len()));
        }
        let n = j.ports;
        let mut sp = SParams::new(j.z0, n);
        for (f, m) in j.freqs.iter().zip(&j.s) {
            if m.len() != n * n {
                return Err(format!("matrix at {f} Hz has {} entries, expected {}", m.len(), n * n));
            }
            sp.push(*f, CMat { rows: n, cols: n, data: m.iter().map(|v| C64::new(v[0], v[1])).collect() });
        }
        Ok(sp)
    }

    /// Matrix at `f`, linearly interpolated in real and imaginary parts. Below the first
    /// point it blends toward a real DC value (the real part of the first point); above
    /// the last point it holds the last matrix.
    pub fn at(&self, f: f64) -> CMat {
        let n = self.freqs.len();
        if n == 0 {
            return CMat::zeros(self.ports, self.ports);
        }
        if f >= self.freqs[n - 1] {
            return self.data[n - 1].clone();
        }
        if f <= self.freqs[0] {
            let f0 = self.freqs[0];
            let first = &self.data[0];
            if f0 <= 0.0 {
                return first.clone();
            }
            let t = (f / f0).clamp(0.0, 1.0);
            let dc = CMat {
                rows: first.rows,
                cols: first.cols,
                data: first.data.iter().map(|c| C64::real(c.re)).collect(),
            };
            return lerp(&dc, first, t);
        }
        let i = self.freqs.partition_point(|&v| v <= f).saturating_sub(1);
        let (f0, f1) = (self.freqs[i], self.freqs[i + 1]);
        lerp(&self.data[i], &self.data[i + 1], (f - f0) / (f1 - f0))
    }

    /// Passivity: the largest singular value of S stays at or below `1 + tol` at every point.
    pub fn passivity(&self, tol: f64) -> SweepCheck {
        let mut worst = 0.0;
        let mut wf = 0.0;
        for (f, m) in self.freqs.iter().zip(&self.data) {
            let s = m.max_singular_value();
            if s > worst {
                worst = s;
                wf = *f;
            }
        }
        SweepCheck { ok: worst <= 1.0 + tol, worst, worst_freq: wf, tolerance: tol }
    }

    /// Reciprocity: `S = S^T` within `tol` at every point.
    pub fn reciprocity(&self, tol: f64) -> SweepCheck {
        let mut worst = 0.0;
        let mut wf = 0.0;
        for (f, m) in self.freqs.iter().zip(&self.data) {
            let d = m.max_abs_diff(&m.transpose());
            if d > worst {
                worst = d;
                wf = *f;
            }
        }
        SweepCheck { ok: worst <= tol, worst, worst_freq: wf, tolerance: tol }
    }

    /// Same network seen with another reference impedance.
    pub fn renormalize(&self, z0: f64) -> Result<SParams, String> {
        let mut out = SParams::new(z0, self.ports);
        for (f, m) in self.freqs.iter().zip(&self.data) {
            let z = s_to_z(m, self.z0).ok_or_else(|| format!("S has no Z form at {f} Hz"))?;
            out.push(*f, z_to_s(&z, z0).ok_or_else(|| format!("singular Z at {f} Hz"))?);
        }
        Ok(out)
    }
}

fn lerp(a: &CMat, b: &CMat, t: f64) -> CMat {
    CMat {
        rows: a.rows,
        cols: a.cols,
        data: a.data.iter().zip(&b.data).map(|(x, y)| *x + (*y - *x) * t).collect(),
    }
}

/// `Z = z0 (I + S)(I - S)^-1`; `None` when `I - S` is singular (an open circuit).
pub fn s_to_z(s: &CMat, z0: f64) -> Option<CMat> {
    let i = CMat::identity(s.rows);
    Some(i.add(s).mul(&i.sub(s).inverse()?).scale(C64::real(z0)))
}

/// `S = (Z - z0 I)(Z + z0 I)^-1`.
pub fn z_to_s(z: &CMat, z0: f64) -> Option<CMat> {
    let i = CMat::identity(z.rows).scale(C64::real(z0));
    Some(z.sub(&i).mul(&z.add(&i).inverse()?))
}

/// `Y = Z^-1` from S.
pub fn s_to_y(s: &CMat, z0: f64) -> Option<CMat> {
    let i = CMat::identity(s.rows);
    Some(i.sub(s).mul(&i.add(s).inverse()?).scale(C64::real(1.0 / z0)))
}

/// `S` from `Y`.
pub fn y_to_s(y: &CMat, z0: f64) -> Option<CMat> {
    let i = CMat::identity(y.rows);
    let yz = y.scale(C64::real(z0));
    Some(i.sub(&yz).mul(&i.add(&yz).inverse()?))
}

/// Two-port ABCD `[[A, B], [C, D]]` to S.
pub fn abcd_to_s(abcd: &CMat, z0: f64) -> CMat {
    let (a, b, c, d) = (abcd.get(0, 0), abcd.get(0, 1), abcd.get(1, 0), abcd.get(1, 1));
    let bz = b / z0;
    let cz = c * z0;
    let den = a + bz + cz + d;
    CMat::from_rows(&[
        vec![(a + bz - cz - d) / den, (a * d - b * c).scale(2.0) / den],
        vec![C64::real(2.0) / den, (-a + bz - cz + d) / den],
    ])
}

/// Two-port S to ABCD; `None` when `S21 = 0` (no transmission).
pub fn s_to_abcd(s: &CMat, z0: f64) -> Option<CMat> {
    let (s11, s12, s21, s22) = (s.get(0, 0), s.get(0, 1), s.get(1, 0), s.get(1, 1));
    if s21.abs() == 0.0 {
        return None;
    }
    let one = C64::ONE;
    let p = s12 * s21;
    let den = s21.scale(2.0);
    Some(CMat::from_rows(&[
        vec![((one + s11) * (one - s22) + p) / den, ((one + s11) * (one + s22) - p) * z0 / den],
        vec![((one - s11) * (one - s22) - p) / (den * z0), ((one - s11) * (one + s22) + p) / den],
    ]))
}

/// Two-port S to scattering transfer parameters, `[a1; b1] = T [b2; a2]`.
pub fn s_to_t(s: &CMat) -> Option<CMat> {
    let (s11, s12, s21, s22) = (s.get(0, 0), s.get(0, 1), s.get(1, 0), s.get(1, 1));
    if s21.abs() == 0.0 {
        return None;
    }
    let det = s11 * s22 - s12 * s21;
    Some(CMat::from_rows(&[vec![s21.inv(), -s22 / s21], vec![s11 / s21, -det / s21]]))
}

/// T back to S.
pub fn t_to_s(t: &CMat) -> Option<CMat> {
    let (t11, t12, t21, t22) = (t.get(0, 0), t.get(0, 1), t.get(1, 0), t.get(1, 1));
    if t11.abs() == 0.0 {
        return None;
    }
    let det = t11 * t22 - t12 * t21;
    Some(CMat::from_rows(&[vec![t21 / t11, det / t11], vec![t11.inv(), -t12 / t11]]))
}

/// Block ABCD of a `2N`-port (`N` near ports, then `N` far ports) to S, with the port order
/// `[near 1..N, far 1..N]`. `[V1; I1] = [[A, B], [C, D]] [V2; -I2]`, currents into the ports.
pub fn block_abcd_to_s(a: &CMat, b: &CMat, c: &CMat, d: &CMat, z0: f64) -> Option<CMat> {
    let n = a.rows;
    let bn = b.scale(C64::real(1.0 / z0));
    let cn = c.scale(C64::real(z0));
    let i = CMat::identity(n);
    let neg_i = i.scale(C64::real(-1.0));
    // [I, -(A+B')] [b1]   [-I, A-B'] [a1]
    // [-I, -(C'+D)] [b2] = [-I, C'-D] [a2]
    let mut m = CMat::zeros(2 * n, 2 * n);
    m.put(0, 0, &i);
    m.put(0, n, &a.add(&bn).scale(C64::real(-1.0)));
    m.put(n, 0, &neg_i);
    m.put(n, n, &cn.add(d).scale(C64::real(-1.0)));
    let mut r = CMat::zeros(2 * n, 2 * n);
    r.put(0, 0, &neg_i);
    r.put(0, n, &a.sub(&bn));
    r.put(n, 0, &neg_i);
    r.put(n, n, &cn.sub(d));
    Some(m.inverse()?.mul(&r))
}

/// Cascades two-port sweeps (port 2 of each into port 1 of the next) through T parameters.
/// Every network must share the frequency grid and reference impedance.
pub fn cascade(nets: &[SParams]) -> Result<SParams, String> {
    let first = nets.first().ok_or("cascade needs at least one network")?;
    for (k, n) in nets.iter().enumerate() {
        if n.ports != 2 {
            return Err(format!("network {k} has {} ports; cascade takes two-ports", n.ports));
        }
        if n.freqs.len() != first.freqs.len()
            || n.freqs.iter().zip(&first.freqs).any(|(a, b)| (a - b).abs() > 1e-9 * b.abs().max(1.0))
        {
            return Err(format!("network {k} is on another frequency grid"));
        }
        if (n.z0 - first.z0).abs() > 1e-12 {
            return Err(format!("network {k} has reference {} ohm, not {}", n.z0, first.z0));
        }
    }
    let mut out = SParams::new(first.z0, 2);
    for (idx, f) in first.freqs.iter().enumerate() {
        let mut t = CMat::identity(2);
        for n in nets {
            let tk = s_to_t(&n.data[idx]).ok_or_else(|| format!("S21 = 0 at {f} Hz"))?;
            t = t.mul(&tk);
        }
        out.push(*f, t_to_s(&t).ok_or_else(|| format!("no transmission at {f} Hz"))?);
    }
    Ok(out)
}

/// Mixed-mode matrix of a 4-port with ports `1 = A near, 2 = A far, 3 = B near, 4 = B far`.
/// Output order `[d1, d2, c1, c2]`: `Sdd` is the top-left 2x2 block, `Scc` the bottom-right.
pub fn mixed_mode(s: &CMat) -> CMat {
    let h = 0.5_f64.sqrt();
    // rows: d1 = (1 - 3), d2 = (2 - 4), c1 = (1 + 3), c2 = (2 + 4)
    let mut m = CMat::zeros(4, 4);
    for (r, (p, q, sg)) in [(0, 2, -1.0), (1, 3, -1.0), (0, 2, 1.0), (1, 3, 1.0)].iter().enumerate() {
        m.set(r, *p, C64::real(h));
        m.set(r, *q, C64::real(h * sg));
    }
    m.mul(s).mul(&m.transpose())
}

/// Magnitude in decibels, `20 log10 |x|`.
pub fn db(x: C64) -> f64 {
    20.0 * x.abs().max(1e-300).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_s() -> CMat {
        CMat::from_rows(&[
            vec![C64::new(0.1, -0.2), C64::new(0.7, 0.3)],
            vec![C64::new(0.7, 0.3), C64::new(-0.05, 0.15)],
        ])
    }

    #[test]
    fn abcd_roundtrip_and_block_form_agree() {
        let s = sample_s();
        let abcd = s_to_abcd(&s, 50.0).unwrap();
        assert!(abcd_to_s(&abcd, 50.0).max_abs_diff(&s) < 1e-12);
        let one = |v: C64| CMat::from_rows(&[vec![v]]);
        let sb = block_abcd_to_s(
            &one(abcd.get(0, 0)),
            &one(abcd.get(0, 1)),
            &one(abcd.get(1, 0)),
            &one(abcd.get(1, 1)),
            50.0,
        )
        .unwrap();
        assert!(sb.max_abs_diff(&s) < 1e-12);
    }

    #[test]
    fn z_and_t_roundtrips() {
        let s = sample_s();
        let z = s_to_z(&s, 50.0).unwrap();
        assert!(z_to_s(&z, 50.0).unwrap().max_abs_diff(&s) < 1e-12);
        let y = s_to_y(&s, 50.0).unwrap();
        assert!(y.mul(&z).max_abs_diff(&CMat::identity(2)) < 1e-10);
        assert!(y_to_s(&y, 50.0).unwrap().max_abs_diff(&s) < 1e-12);
        let t = s_to_t(&s).unwrap();
        assert!(t_to_s(&t).unwrap().max_abs_diff(&s) < 1e-12);
    }
}
