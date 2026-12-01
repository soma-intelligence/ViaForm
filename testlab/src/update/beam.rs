//! Analytical beam: a prismatic bar of rectangular section, the first real use of the test loop
//! (rulers, bars, printed test coupons) and the reference the voxel solver is checked against.
//!
//! * Bending in the thickness and in the width direction, Euler-Bernoulli or Timoshenko (shear
//!   and rotary inertia, Cowper shear coefficient `10 (1 + nu) / (12 + 11 nu)`).
//! * Saint-Venant torsion (warping neglected), torsion constant from the series solution.
//! * Supports: free-free (bar on foam or hung on threads), clamped-free (cantilever), simply
//!   supported (pinned at both ends).
//! * Point loads with the deflection read at a point (cantilever and simply supported).
//!
//! Euler-Bernoulli frequencies come from the classical `beta L` roots. Timoshenko frequencies are
//! the exact roots of the 4x4 boundary determinant of the Timoshenko equations, found by scanning
//! below the Euler-Bernoulli values and bisecting.
//!
//! Parameters: `e_gpa` (Young's modulus along the bar) and `g_gpa` (shear modulus; when left
//! out it follows `E / (2 (1 + nu))`). The mass comes from the weighed mass, or a density.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{ForwardModel, ModelMode, ParamInfo, Response};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theory {
    EulerBernoulli,
    #[default]
    Timoshenko,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeamSupport {
    /// Free-free.
    Free,
    /// Clamped at `x = 0`, free at `x = L` (cantilever).
    Clamped,
    /// Pinned at both ends.
    SimplySupported,
}

impl BeamSupport {
    fn name(self) -> &'static str {
        match self {
            BeamSupport::Free => "free-free",
            BeamSupport::Clamped => "clamped-free",
            BeamSupport::SimplySupported => "simply supported",
        }
    }
}

/// A point load across the thickness, `load_n` at `at_mm` from the clamp (cantilever) or the
/// left support; the deflection is read at `read_mm` (default: under the load).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeamLoad {
    pub id: String,
    pub load_n: f64,
    pub at_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_mm: Option<f64>,
}

fn default_nu() -> f64 {
    0.33
}

fn three() -> usize {
    3
}

/// The beam model, as given in a `test.calibrate` request (`"type": "beam"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeamModel {
    #[serde(default)]
    pub theory: Theory,
    pub support: BeamSupport,
    pub length_mm: f64,
    pub width_mm: f64,
    pub thickness_mm: f64,
    /// Weighed mass. Takes precedence over `density_kg_m3`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_g: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
    #[serde(default = "default_nu")]
    pub nu: f64,
    /// Bending modes across the thickness to compute.
    #[serde(default = "three")]
    pub flex_thickness: usize,
    /// Bending modes across the width.
    #[serde(default)]
    pub flex_width: usize,
    #[serde(default)]
    pub torsion: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loads: Vec<BeamLoad>,
}

/// Section and material, SI units.
#[derive(Debug, Clone, Copy)]
pub struct Section {
    pub e: f64,
    pub g: f64,
    pub kappa: f64,
    pub rho: f64,
    pub area: f64,
    pub inertia: f64,
    pub length: f64,
}

impl BeamModel {
    pub fn check(&self) -> Result<(), String> {
        for (n, v) in [
            ("length_mm", self.length_mm),
            ("width_mm", self.width_mm),
            ("thickness_mm", self.thickness_mm),
        ] {
            if !(v > 0.0 && v.is_finite()) {
                return Err(format!("beam {n} must be positive"));
            }
        }
        if !(self.nu > -1.0 && self.nu < 0.5) {
            return Err("beam nu must lie in (-1, 0.5)".into());
        }
        match (self.mass_g, self.density_kg_m3) {
            (Some(m), _) if m > 0.0 => {}
            (None, Some(d)) if d > 0.0 => {}
            _ => return Err("beam needs a positive mass_g (weighed) or density_kg_m3".into()),
        }
        if self.flex_thickness + self.flex_width + self.torsion == 0 && self.loads.is_empty() {
            return Err("beam computes nothing: ask for modes or loads".into());
        }
        if !self.loads.is_empty() && self.support == BeamSupport::Free {
            return Err(
                "a free-free beam has no static deflection: use clamped or simply_supported".into(),
            );
        }
        for l in &self.loads {
            let span = 0.0..=self.length_mm;
            if !span.contains(&l.at_mm) || !span.contains(&l.read_mm.unwrap_or(l.at_mm)) {
                return Err(format!("load `{}` lies outside the beam", l.id));
            }
        }
        Ok(())
    }

    /// Density from the weighed mass (or the given density).
    pub fn density(&self) -> f64 {
        match self.mass_g {
            Some(m) if m > 0.0 => {
                m * 1e-3 / (self.length_mm * self.width_mm * self.thickness_mm * 1e-9)
            }
            _ => self.density_kg_m3.unwrap_or(0.0),
        }
    }

    /// Cowper's shear coefficient of a rectangle.
    pub fn kappa(&self) -> f64 {
        10.0 * (1.0 + self.nu) / (12.0 + 11.0 * self.nu)
    }

    fn shear_modulus(&self, e_gpa: f64, g_gpa: f64) -> f64 {
        if g_gpa.is_finite() && g_gpa > 0.0 {
            g_gpa * 1e9
        } else {
            e_gpa * 1e9 / (2.0 * (1.0 + self.nu))
        }
    }

    /// Section bending across the thickness (`width = false`) or the width.
    pub fn section(&self, e_gpa: f64, g_gpa: f64, across_width: bool) -> Section {
        let (b, t) = (self.width_mm * 1e-3, self.thickness_mm * 1e-3);
        let inertia = if across_width {
            t * b.powi(3) / 12.0
        } else {
            b * t.powi(3) / 12.0
        };
        Section {
            e: e_gpa * 1e9,
            g: self.shear_modulus(e_gpa, g_gpa),
            kappa: self.kappa(),
            rho: self.density(),
            area: b * t,
            inertia,
            length: self.length_mm * 1e-3,
        }
    }

    fn flex(&self, s: &Section, n: usize) -> Result<Vec<f64>, String> {
        match self.theory {
            Theory::EulerBernoulli => Ok(euler_bernoulli_hz(self.support, s, n)),
            Theory::Timoshenko => timoshenko_hz(self.support, s, n),
        }
    }

    /// Torsional frequencies.
    pub fn torsion_hz(&self, g: f64, n: usize) -> Vec<f64> {
        let (b, t) = (self.width_mm * 1e-3, self.thickness_mm * 1e-3);
        let (a, c) = if b >= t { (b, t) } else { (t, b) };
        let mut sum = 0.0;
        for k in (1..40).step_by(2) {
            let kf = k as f64;
            sum += (kf * std::f64::consts::PI * a / (2.0 * c)).tanh() / kf.powi(5);
        }
        let kt = a * c.powi(3) / 3.0 * (1.0 - 192.0 / std::f64::consts::PI.powi(5) * (c / a) * sum);
        let ip = b * t * (b * b + t * t) / 12.0;
        let ct = (g * kt / (self.density() * ip)).sqrt();
        let l = self.length_mm * 1e-3;
        (1..=n)
            .map(|k| match self.support {
                BeamSupport::Clamped => (2 * k - 1) as f64 * ct / (4.0 * l),
                _ => k as f64 * ct / (2.0 * l),
            })
            .collect()
    }

    /// Deflection under a load, mm (positive along the load).
    pub fn deflection_mm(&self, s: &Section, load: &BeamLoad) -> f64 {
        let p = load.load_n;
        let l = s.length;
        let a = load.at_mm * 1e-3;
        let x = load.read_mm.unwrap_or(load.at_mm) * 1e-3;
        let ei = s.e * s.inertia;
        let kga = s.kappa * s.g * s.area;
        let shear = self.theory == Theory::Timoshenko;
        let d = match self.support {
            BeamSupport::Clamped => {
                let bend = if x <= a {
                    p * x * x * (3.0 * a - x) / (6.0 * ei)
                } else {
                    p * a * a * (3.0 * x - a) / (6.0 * ei)
                };
                bend + if shear { p * x.min(a) / kga } else { 0.0 }
            }
            BeamSupport::SimplySupported => {
                let b = l - a;
                let bend = if x <= a {
                    p * b * x * (l * l - b * b - x * x) / (6.0 * ei * l)
                } else {
                    let xr = l - x;
                    p * a * xr * (l * l - a * a - xr * xr) / (6.0 * ei * l)
                };
                let sh = if x <= a {
                    p * b * x / (kga * l)
                } else {
                    p * a * (l - x) / (kga * l)
                };
                bend + if shear { sh } else { 0.0 }
            }
            BeamSupport::Free => f64::NAN,
        };
        d * 1e3
    }
}

impl ForwardModel for BeamModel {
    fn describe(&self) -> String {
        let theory = match self.theory {
            Theory::EulerBernoulli => "euler-bernoulli",
            Theory::Timoshenko => "timoshenko",
        };
        format!(
            "beam {theory} {} {}x{}x{} mm",
            self.support.name(),
            self.length_mm,
            self.width_mm,
            self.thickness_mm
        )
    }

    fn parameters(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo {
                name: "e_gpa".into(),
                unit: "GPa".into(),
                default: 10.0,
                positive: true,
                description: "Young's modulus along the bar".into(),
            },
            ParamInfo {
                name: "g_gpa".into(),
                unit: "GPa".into(),
                default: f64::NAN,
                positive: true,
                description: "shear modulus (default: E / (2 (1 + nu)))".into(),
            },
        ]
    }

    fn evaluate(&self, params: &BTreeMap<String, f64>) -> Result<Response, String> {
        self.check()?;
        let e = *params.get("e_gpa").ok_or("missing e_gpa")?;
        let g = params.get("g_gpa").copied().unwrap_or(f64::NAN);
        if !(e > 0.0 && e.is_finite()) {
            return Err("e_gpa must be positive".into());
        }
        let st = self.section(e, g, false);
        let mut modes = Vec::new();
        for (k, f) in self.flex(&st, self.flex_thickness)?.into_iter().enumerate() {
            modes.push(ModelMode {
                label: format!("flex_t{}", k + 1),
                f_hz: f,
            });
        }
        if self.flex_width > 0 {
            let sw = self.section(e, g, true);
            for (k, f) in self.flex(&sw, self.flex_width)?.into_iter().enumerate() {
                modes.push(ModelMode {
                    label: format!("flex_w{}", k + 1),
                    f_hz: f,
                });
            }
        }
        for (k, f) in self.torsion_hz(st.g, self.torsion).into_iter().enumerate() {
            modes.push(ModelMode {
                label: format!("torsion{}", k + 1),
                f_hz: f,
            });
        }
        modes.sort_by(|a, b| a.f_hz.total_cmp(&b.f_hz));
        let deflections = self
            .loads
            .iter()
            .map(|l| (l.id.clone(), self.deflection_mm(&st, l)))
            .collect();
        Ok(Response { modes, deflections })
    }

    fn derived(&self, params: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
        let mut p = params.clone();
        if let Some(&e) = params.get("e_gpa") {
            let g = params.get("g_gpa").copied().unwrap_or(f64::NAN);
            p.insert("g_gpa".into(), self.shear_modulus(e, g) * 1e-9);
        }
        p
    }
}

/// `beta_n L` of the n-th bending mode (n from 1).
pub fn beta_l(support: BeamSupport, n: usize) -> f64 {
    let pi = std::f64::consts::PI;
    let nf = n as f64;
    let (mut x, sign) = match support {
        BeamSupport::SimplySupported => return nf * pi,
        // cos x cosh x = 1, written cos x - 1 / cosh x = 0 to stay finite.
        BeamSupport::Free => ((nf + 0.5) * pi, -1.0),
        // cos x cosh x = -1.
        BeamSupport::Clamped => ((nf - 0.5) * pi, 1.0),
    };
    for _ in 0..50 {
        let g = x.cos() + sign / x.cosh();
        let dg = -x.sin() - sign * x.sinh() / x.cosh().powi(2);
        let step = g / dg;
        x -= step;
        if step.abs() < 1e-15 * x {
            break;
        }
    }
    x
}

/// Euler-Bernoulli bending frequencies, Hz.
pub fn euler_bernoulli_hz(support: BeamSupport, s: &Section, n: usize) -> Vec<f64> {
    let c = (s.e * s.inertia / (s.rho * s.area)).sqrt();
    (1..=n)
        .map(|k| {
            let bl = beta_l(support, k);
            bl * bl / (s.length * s.length) * c / std::f64::consts::TAU
        })
        .collect()
}

/// Boundary determinant of the Timoshenko beam at circular frequency `w`. `None` above the
/// second-spectrum cutoff `sqrt(kappa G A / (rho I))`.
fn timoshenko_det(support: BeamSupport, s: &Section, w: f64) -> Option<f64> {
    let kga = s.kappa * s.g * s.area;
    let ei = s.e * s.inertia;
    let w2 = w * w;
    if s.rho * s.inertia * w2 >= kga {
        return None;
    }
    // lambda^4 + b1 lambda^2 + b0 = 0 with lambda^2 = s.
    let b1 = w2 * s.rho * (1.0 / s.e + 1.0 / (s.kappa * s.g));
    let b0 = (s.rho * s.area * w2 / ei) * (s.rho * s.inertia * w2 / kga - 1.0);
    let disc = b1 * b1 - 4.0 * b0;
    let q = -0.5 * (b1 + disc.sqrt());
    let s2 = q; // negative root
    let s1 = b0 / q; // positive root
    let a = s1.sqrt();
    let b = (-s2).sqrt();
    let c = s.rho * w2 / (s.kappa * s.g);
    let l = s.length;
    // Basis j: (w, theta, w', theta') at x.
    let basis = |x: f64| -> [[f64; 4]; 4] {
        let e1 = (-a * x).exp();
        let e2 = (a * (x - l)).exp();
        let (cs, sn) = ((b * x).cos(), (b * x).sin());
        let ka = (a * a + c) / a;
        let kb = (c - b * b) / b;
        [
            [e1, -ka * e1, -a * e1, (a * a + c) * e1],
            [e2, ka * e2, a * e2, (a * a + c) * e2],
            [cs, kb * sn, -b * sn, (c - b * b) * cs],
            [sn, -kb * cs, b * cs, (c - b * b) * sn],
        ]
    };
    let rows_at = |x: f64| -> [[f64; 4]; 2] {
        let bs = basis(x);
        let mut r = [[0.0; 4]; 2];
        for j in 0..4 {
            let [wv, th, dw, dth] = bs[j];
            let (r0, r1) = match support {
                BeamSupport::Free => (dth, dw - th),
                BeamSupport::Clamped => (wv, th),
                BeamSupport::SimplySupported => (wv, dth),
            };
            r[0][j] = r0;
            r[1][j] = r1;
        }
        r
    };
    let left = rows_at(0.0);
    let right = match support {
        // The cantilever is free at x = L.
        BeamSupport::Clamped => {
            let bs = basis(l);
            let mut r = [[0.0; 4]; 2];
            for j in 0..4 {
                let [_, th, dw, dth] = bs[j];
                r[0][j] = dth;
                r[1][j] = dw - th;
            }
            r
        }
        _ => rows_at(l),
    };
    let mut m = [0.0; 16];
    for (i, row) in left.iter().chain(right.iter()).enumerate() {
        let scale = row.iter().fold(0.0, |s: f64, v| s.max(v.abs())).max(1e-300);
        for j in 0..4 {
            m[i * 4 + j] = row[j] / scale;
        }
    }
    Some(crate::linalg::det(&m, 4))
}

/// Timoshenko bending frequencies, Hz: roots of the boundary determinant below the
/// Euler-Bernoulli values.
pub fn timoshenko_hz(support: BeamSupport, s: &Section, n: usize) -> Result<Vec<f64>, String> {
    if n == 0 {
        return Ok(Vec::new());
    }
    let tau = std::f64::consts::TAU;
    let eb = euler_bernoulli_hz(support, s, n);
    let mut w = 0.05 * eb[0] * tau;
    let w_end = 1.01 * eb[n - 1] * tau;
    let ratio = 1.002;
    let mut d_prev = timoshenko_det(support, s, w).ok_or("Timoshenko: first mode beyond cutoff")?;
    let mut roots = Vec::with_capacity(n);
    while roots.len() < n {
        let w_next = w * ratio;
        if w_next > 4.0 * w_end {
            return Err(format!(
                "Timoshenko: found {} of {n} bending modes below the cutoff",
                roots.len()
            ));
        }
        let Some(d) = timoshenko_det(support, s, w_next) else {
            return Err(format!(
                "Timoshenko: bending mode {} lies beyond the shear cutoff (beam too thick for this theory)",
                roots.len() + 1
            ));
        };
        if d == 0.0 || d.signum() != d_prev.signum() {
            let (mut lo, mut hi, mut dlo) = (w, w_next, d_prev);
            for _ in 0..100 {
                let mid = 0.5 * (lo + hi);
                if mid <= lo || mid >= hi {
                    break;
                }
                let dm = timoshenko_det(support, s, mid).unwrap_or(0.0);
                if dm.signum() == dlo.signum() && dm != 0.0 {
                    lo = mid;
                    dlo = dm;
                } else {
                    hi = mid;
                }
            }
            roots.push(0.5 * (lo + hi) / tau);
        }
        d_prev = d;
        w = w_next;
    }
    Ok(roots)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steel_bar(support: BeamSupport, t_mm: f64) -> BeamModel {
        BeamModel {
            theory: Theory::Timoshenko,
            support,
            length_mm: 200.0,
            width_mm: 20.0,
            thickness_mm: t_mm,
            mass_g: None,
            density_kg_m3: Some(7850.0),
            nu: 0.3,
            flex_thickness: 4,
            flex_width: 0,
            torsion: 0,
            loads: Vec::new(),
        }
    }

    #[test]
    fn beta_roots() {
        let ff = [4.730_040_745, 7.853_204_624, 10.995_607_84, 14.137_165_49];
        let cf = [1.875_104_069, 4.694_091_133, 7.854_757_438, 10.995_540_73];
        for k in 0..4 {
            assert!((beta_l(BeamSupport::Free, k + 1) - ff[k]).abs() < 1e-8);
            assert!((beta_l(BeamSupport::Clamped, k + 1) - cf[k]).abs() < 1e-8);
        }
    }

    #[test]
    fn timoshenko_tends_to_euler_bernoulli_when_slender() {
        for sup in [
            BeamSupport::Free,
            BeamSupport::Clamped,
            BeamSupport::SimplySupported,
        ] {
            let m = steel_bar(sup, 0.2);
            let s = m.section(200.0, f64::NAN, false);
            let t = timoshenko_hz(sup, &s, 4).unwrap();
            let e = euler_bernoulli_hz(sup, &s, 4);
            for k in 0..4 {
                assert!(
                    (t[k] - e[k]).abs() / e[k] < 1e-4,
                    "{sup:?} {k}: {} {}",
                    t[k],
                    e[k]
                );
                assert!(t[k] < e[k]);
            }
        }
    }

    #[test]
    fn simply_supported_matches_closed_form() {
        let m = steel_bar(BeamSupport::SimplySupported, 20.0);
        let s = m.section(200.0, f64::NAN, false);
        let t = timoshenko_hz(BeamSupport::SimplySupported, &s, 4).unwrap();
        for (k, f) in t.iter().enumerate() {
            // w = W sin(kx), theta = T cos(kx): a 2x2 determinant, quadratic in w^2.
            let q = (k + 1) as f64 * std::f64::consts::PI / s.length;
            let kga = s.kappa * s.g * s.area;
            let ei = s.e * s.inertia;
            let (ra, ri) = (s.rho * s.area, s.rho * s.inertia);
            // (kga q^2 - ra w2)(ei q^2 + kga - ri w2) - kga^2 q^2 = 0
            let a2 = ra * ri;
            let a1 = -(ra * (ei * q * q + kga) + ri * kga * q * q);
            let a0 = kga * ei * q.powi(4);
            let w2 = (-a1 - (a1 * a1 - 4.0 * a2 * a0).sqrt()) / (2.0 * a2);
            let fx = w2.sqrt() / std::f64::consts::TAU;
            assert!((f - fx).abs() / fx < 1e-9, "{k}: {f} vs {fx}");
        }
    }
}
