//! Multiaxial stress histories reduced to what a uniaxial S-N curve can count.
//!
//! - Signed von Mises: von Mises magnitude with the sign of the principal stress of largest
//!   magnitude (or of the hydrostatic stress). Good for proportional loading.
//! - Signed largest principal stress.
//! - Critical plane (simple, normal stress): on every plane of a hemisphere grid the normal
//!   stress history `σn(t) = n·σ(t)·n` is counted and summed with Miner; the worst plane wins.
//!   Suited to tensile, crack-opening failures (brittle metals, printed polymers across
//!   layers); for shear-driven ductile failure use signed von Mises.

use serde::{Deserialize, Serialize};

use crate::linalg::{dot, mat_vec, principal, voigt_to_mat, von_mises};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SignRule {
    /// Sign of the principal stress of largest magnitude.
    #[default]
    Principal,
    /// Sign of the trace (hydrostatic stress).
    Hydrostatic,
}

pub fn signed_von_mises(s: &[f64; 6], rule: SignRule) -> f64 {
    let vm = von_mises(s);
    let sign = match rule {
        SignRule::Principal => {
            let p = principal(s);
            if p[0].abs() >= p[2].abs() { p[0].signum() } else { p[2].signum() }
        }
        SignRule::Hydrostatic => {
            let tr = s[0] + s[1] + s[2];
            if tr < 0.0 { -1.0 } else { 1.0 }
        }
    };
    sign * vm
}

/// The principal stress of largest magnitude, with its sign.
pub fn signed_max_principal(s: &[f64; 6]) -> f64 {
    let p = principal(s);
    if p[0].abs() >= p[2].abs() { p[0] } else { p[2] }
}

/// Unit normals covering a hemisphere (`z >= 0`) at about `step_deg` spacing.
pub fn hemisphere(step_deg: f64) -> Vec<[f64; 3]> {
    let step = step_deg.clamp(1.0, 45.0).to_radians();
    let mut out = vec![[0.0, 0.0, 1.0]];
    let rings = (std::f64::consts::FRAC_PI_2 / step).round().max(1.0) as usize;
    for i in 1..=rings {
        let theta = i as f64 * std::f64::consts::FRAC_PI_2 / rings as f64;
        let n_phi = ((2.0 * std::f64::consts::PI * theta.sin()) / step).round().max(1.0) as usize;
        // On the equator only half the circle is distinct.
        let (span, count) = if i == rings { (std::f64::consts::PI, n_phi.div_ceil(2).max(1)) } else { (2.0 * std::f64::consts::PI, n_phi) };
        for j in 0..count {
            let phi = j as f64 * span / count as f64;
            out.push([theta.sin() * phi.cos(), theta.sin() * phi.sin(), theta.cos()]);
        }
    }
    out
}

/// Normal stress history on the plane of normal `n`.
pub fn normal_stress(history: &[[f64; 6]], n: [f64; 3]) -> Vec<f64> {
    history.iter().map(|s| dot(n, mat_vec(&voigt_to_mat(s), n))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_rules() {
        let comp = [-100.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert!((signed_von_mises(&comp, SignRule::Principal) + 100.0).abs() < 1e-9);
        assert!((signed_von_mises(&comp, SignRule::Hydrostatic) + 100.0).abs() < 1e-9);
        let shear = [0.0, 0.0, 0.0, 50.0, 0.0, 0.0];
        assert!((signed_von_mises(&shear, SignRule::Principal).abs() - 50.0 * 3f64.sqrt()).abs() < 1e-9);
        assert!((signed_max_principal(&shear).abs() - 50.0).abs() < 1e-9);
    }

    #[test]
    fn hemisphere_finds_the_shear_plane() {
        // Pure shear xy: the worst normal stress is at 45 degrees in the xy plane.
        let h = [[0.0, 0.0, 0.0, 50.0, 0.0, 0.0]];
        let best = hemisphere(5.0).into_iter().map(|n| normal_stress(&h, n)[0]).fold(f64::MIN, f64::max);
        assert!((best - 50.0).abs() < 0.5, "{best}");
        for n in hemisphere(10.0) {
            assert!((dot(n, n) - 1.0).abs() < 1e-12);
        }
    }
}
