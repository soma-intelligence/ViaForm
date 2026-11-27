//! J2 (von Mises) plasticity with linear isotropic hardening, small strains. Return mapping
//! (radial return, exact for linear hardening) and its consistent tangent (Simo and Hughes,
//! Computational Inelasticity, 1998, section 3.3). Uniaxial, 3D, and plane stress (the 3D
//! update with `σzz = 0` enforced by a local Newton on `εzz`).
//!
//! Voigt order `xx yy zz xy yz zx`, engineering shear strains. MPa.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct J2Material {
    /// Young's modulus, MPa.
    pub e: f64,
    pub nu: f64,
    /// Initial yield stress, MPa.
    pub sy: f64,
    /// Isotropic plastic modulus `H = dσy/dεp`, MPa (0: perfectly plastic).
    #[serde(default)]
    pub h: f64,
}

impl J2Material {
    /// Bilinear material from the tangent modulus `et` of the uniaxial curve past yield.
    pub fn bilinear(e: f64, nu: f64, sy: f64, et: f64) -> Self {
        J2Material { e, nu, sy, h: e * et / (e - et) }
    }

    /// Uniaxial tangent modulus past yield, `E H / (E + H)`.
    pub fn et(&self) -> f64 {
        self.e * self.h / (self.e + self.h)
    }

    pub fn shear(&self) -> f64 {
        self.e / (2.0 * (1.0 + self.nu))
    }

    pub fn bulk(&self) -> f64 {
        self.e / (3.0 * (1.0 - 2.0 * self.nu))
    }

    pub fn check(&self) -> Result<(), String> {
        if !(self.e > 0.0 && self.sy > 0.0 && self.h >= 0.0 && self.nu > -1.0 && self.nu < 0.5) {
            return Err(format!("J2 material: need e > 0, sy > 0, h >= 0, -1 < nu < 0.5 (got {self:?})"));
        }
        Ok(())
    }

    /// Elastic isotropic stiffness, 3D Voigt.
    pub fn elastic(&self) -> [[f64; 6]; 6] {
        let (k, g) = (self.bulk(), self.shear());
        let mut c = [[0.0; 6]; 6];
        for i in 0..3 {
            for j in 0..3 {
                c[i][j] = k - 2.0 * g / 3.0 + if i == j { 2.0 * g } else { 0.0 };
            }
            c[i + 3][i + 3] = g;
        }
        c
    }
}

/// History at one integration point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointState {
    /// Plastic strain (Voigt, engineering shears). For a bar only `[0]` is used.
    pub eps_p: [f64; 6],
    /// Equivalent plastic strain.
    pub alpha: f64,
    /// Out-of-plane strain of a plane stress point (converged).
    pub eps_zz: f64,
}

/// Uniaxial update: `(stress, tangent, new state)` for the total strain `eps`.
pub fn uniaxial(m: &J2Material, eps: f64, st: &PointState) -> (f64, f64, PointState) {
    let trial = m.e * (eps - st.eps_p[0]);
    let f = trial.abs() - (m.sy + m.h * st.alpha);
    if f <= 0.0 {
        return (trial, m.e, *st);
    }
    let dg = f / (m.e + m.h);
    let sign = trial.signum();
    let mut out = *st;
    out.eps_p[0] += dg * sign;
    out.alpha += dg;
    (trial - m.e * dg * sign, m.et(), out)
}

/// 3D radial return: `(stress, consistent tangent, new state)`.
pub fn return_3d(m: &J2Material, eps: &[f64; 6], st: &PointState) -> ([f64; 6], [[f64; 6]; 6], PointState) {
    let c = m.elastic();
    let ee: [f64; 6] = std::array::from_fn(|i| eps[i] - st.eps_p[i]);
    let mut sig = [0.0; 6];
    for i in 0..6 {
        sig[i] = (0..6).map(|j| c[i][j] * ee[j]).sum();
    }
    let p = (sig[0] + sig[1] + sig[2]) / 3.0;
    let s = [sig[0] - p, sig[1] - p, sig[2] - p, sig[3], sig[4], sig[5]];
    let snorm = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2] + 2.0 * (s[3] * s[3] + s[4] * s[4] + s[5] * s[5])).sqrt();
    let q = (1.5f64).sqrt() * snorm;
    let f = q - (m.sy + m.h * st.alpha);
    if f <= 0.0 || snorm <= 0.0 {
        return (sig, c, *st);
    }
    let g = m.shear();
    let k = m.bulk();
    let dg = f / (3.0 * g + m.h);
    let n: [f64; 6] = std::array::from_fn(|i| s[i] / snorm);
    let dl = (1.5f64).sqrt() * dg;
    let mut out = *st;
    for i in 0..6 {
        let shear = if i >= 3 { 2.0 } else { 1.0 };
        out.eps_p[i] += dl * n[i] * shear;
        sig[i] -= 2.0 * g * dl * n[i];
    }
    out.alpha += dg;
    let theta = 1.0 - 2.0 * g * dl / snorm;
    let theta_bar = 1.0 / (1.0 + m.h / (3.0 * g)) - (1.0 - theta);
    let mut ct = [[0.0; 6]; 6];
    for i in 0..6 {
        for j in 0..6 {
            let mut v = 0.0;
            if i < 3 && j < 3 {
                v += k + 2.0 * g * theta * (if i == j { 1.0 } else { 0.0 } - 1.0 / 3.0);
            } else if i == j {
                v += g * theta;
            }
            v -= 2.0 * g * theta_bar * n[i] * n[j];
            ct[i][j] = v;
        }
    }
    (sig, ct, out)
}

/// Plane stress update: stress `[σxx, σyy, τxy]`, condensed tangent, new state.
pub type PlaneUpdate = ([f64; 3], [[f64; 3]; 3], PointState);

/// Plane stress update for in-plane strains `[εxx, εyy, γxy]`: `(stress [σxx, σyy, τxy],
/// condensed tangent 3x3, new state)`. Out-of-plane shears are zero.
pub fn plane_stress(m: &J2Material, e2: &[f64; 3], st: &PointState) -> Result<PlaneUpdate, String> {
    let mut ezz = st.eps_zz;
    let tol = 1e-10 * m.sy;
    for _ in 0..50 {
        let eps = [e2[0], e2[1], ezz, e2[2], 0.0, 0.0];
        let (sig, c, mut out) = return_3d(m, &eps, st);
        if sig[2].abs() <= tol {
            out.eps_zz = ezz;
            let idx = [0usize, 1, 3];
            let mut cp = [[0.0; 3]; 3];
            for (a, &ia) in idx.iter().enumerate() {
                for (b, &ib) in idx.iter().enumerate() {
                    cp[a][b] = c[ia][ib] - c[ia][2] * c[2][ib] / c[2][2];
                }
            }
            return Ok(([sig[0], sig[1], sig[3]], cp, out));
        }
        ezz -= sig[2] / c[2][2];
    }
    Err("plane stress: σzz = 0 not reached at an integration point".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steel() -> J2Material {
        J2Material::bilinear(200_000.0, 0.3, 250.0, 2_000.0)
    }

    #[test]
    fn uniaxial_bilinear() {
        let m = steel();
        let mut st = PointState::default();
        let mut sig = 0.0;
        for k in 1..=100 {
            let (s, _, n) = uniaxial(&m, 0.0001 * k as f64, &st);
            st = n;
            sig = s;
        }
        // eps = 0.01: sy + Et (eps - sy/E).
        let want = 250.0 + 2000.0 * (0.01 - 250.0 / 200_000.0);
        assert!((sig - want).abs() < 1e-9, "{sig} {want}");
    }

    #[test]
    fn tangent_matches_finite_difference() {
        let m = steel();
        let st = PointState { eps_p: [0.001, -0.0005, -0.0005, 0.0002, 0.0, 0.0], alpha: 0.001, eps_zz: 0.0 };
        let eps = [0.004, -0.001, -0.0012, 0.003, 0.0005, -0.0004];
        let (_, c, _) = return_3d(&m, &eps, &st);
        let h = 1e-8;
        for j in 0..6 {
            let mut ep = eps;
            ep[j] += h;
            let mut em = eps;
            em[j] -= h;
            let (sp, _, _) = return_3d(&m, &ep, &st);
            let (sm, _, _) = return_3d(&m, &em, &st);
            for i in 0..6 {
                let fd = (sp[i] - sm[i]) / (2.0 * h);
                assert!((fd - c[i][j]).abs() < 1e-3 * 200_000.0 * 1e-2 + 1e-3 * fd.abs(), "C[{i}][{j}] {} vs fd {fd}", c[i][j]);
            }
        }
    }

    #[test]
    fn plane_stress_uniaxial_matches_1d() {
        let m = steel();
        // Drive σxx through εxx with σyy = 0 by iterating εyy (outer loop, test only).
        let mut st = PointState::default();
        let mut eyy = 0.0;
        let mut sxx = 0.0;
        for k in 1..=50 {
            let exx = 0.0002 * k as f64;
            let mut ok = None;
            for _ in 0..50 {
                let (s, c, n) = plane_stress(&m, &[exx, eyy, 0.0], &st).unwrap();
                if s[1].abs() < 1e-9 {
                    ok = Some((s, n));
                    break;
                }
                eyy -= s[1] / c[1][1];
            }
            let (s, n) = ok.unwrap();
            st = n;
            sxx = s[0];
        }
        let want = 250.0 + 2000.0 * (0.01 - 250.0 / 200_000.0);
        assert!((sxx - want).abs() / want < 1e-6, "{sxx} {want}");
    }
}
