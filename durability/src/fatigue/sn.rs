//! S-N curve: `S = a N^b` between 10^3 cycles and the knee, Basquin form `S = σf' (2N)^b`.
//! Past the knee: flat (endurance limit, no damage below), the same slope, or Haibach's
//! shallower slope `k' = 2k - 1` (with `k = -1/b`) for damage sums.

use serde::{Deserialize, Serialize};

use super::marin::MarinFactors;
use super::material::FatigueMaterial;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KneeRule {
    /// The material's own: cut-off for a true endurance limit, the same slope otherwise.
    #[default]
    Material,
    /// No damage below the knee.
    Cutoff,
    /// Slope continues past the knee.
    Continue,
    /// Haibach: past the knee, exponent `2k - 1`.
    Haibach,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnCurve {
    /// `S = a N^b`, MPa.
    pub a: f64,
    pub b: f64,
    /// Basquin coefficient `σf' = a / 2^b` (with the same `b`).
    pub sf: f64,
    /// Knee: cycles and strength.
    pub n_e: f64,
    pub se: f64,
    pub s_1e3: f64,
    /// Static ultimate, MPa: an amplitude at or above it fails in the first cycle.
    pub su: f64,
    pub endurance_limit: bool,
}

impl SnCurve {
    /// The curve through `(10^3, s_1e3)` and `(n_e, k Se')`, Marin factors applied to the knee
    /// only (Shigley's construction).
    pub fn from_material(m: &FatigueMaterial, marin: Option<&MarinFactors>) -> Result<SnCurve, String> {
        m.check()?;
        let k = marin.map_or(1.0, |f| f.k);
        let se = k * m.se_prime;
        if se >= m.s_1e3 {
            return Err(format!("corrected knee strength {se:.1} MPa is not below S(1e3) = {:.1} MPa", m.s_1e3));
        }
        Ok(Self::through(m.s_1e3, se, m.n_e, m.su, m.endurance_limit))
    }

    /// Through `(10^3, s_1e3)` and `(n_e, se)`.
    pub fn through(s_1e3: f64, se: f64, n_e: f64, su: f64, endurance_limit: bool) -> SnCurve {
        let b = (se / s_1e3).log10() / (n_e / 1.0e3).log10();
        let a = s_1e3 / 1.0e3f64.powf(b);
        SnCurve { a, b, sf: a / 2f64.powf(b), n_e, se, s_1e3, su, endurance_limit }
    }

    /// Strength (fully reversed amplitude) at `n` cycles.
    pub fn strength(&self, n: f64) -> f64 {
        if n >= self.n_e && self.endurance_limit {
            return self.se;
        }
        (self.a * n.powf(self.b)).min(self.su)
    }

    /// Cycles to failure at the fully reversed amplitude `s`; `f64::INFINITY` below a cut-off.
    pub fn life(&self, s: f64, rule: KneeRule) -> f64 {
        if s <= 0.0 {
            return f64::INFINITY;
        }
        if s >= self.su {
            return 0.5;
        }
        let rule = match rule {
            KneeRule::Material if self.endurance_limit => KneeRule::Cutoff,
            KneeRule::Material => KneeRule::Continue,
            r => r,
        };
        if s >= self.se {
            return (s / self.a).powf(1.0 / self.b);
        }
        match rule {
            KneeRule::Cutoff => f64::INFINITY,
            KneeRule::Continue | KneeRule::Material => (s / self.a).powf(1.0 / self.b),
            KneeRule::Haibach => {
                let k = -1.0 / self.b;
                self.n_e * (self.se / s).powf(2.0 * k - 1.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shigley_construction() {
        // Shigley Ex. 6-2 style: Su = 690 MPa, f = 0.9 -> not the same f, but the formula holds:
        // a = (f Su)^2 / Se, b = -1/3 log10(f Su / Se) for Ne = 1e6.
        let c = SnCurve::through(0.9 * 690.0, 345.0, 1.0e6, 690.0, true);
        let a = (0.9f64 * 690.0).powi(2) / 345.0;
        let b = -(0.9f64 * 690.0 / 345.0).log10() / 3.0;
        assert!((c.a - a).abs() / a < 1e-12);
        assert!((c.b - b).abs() < 1e-12);
        assert!((c.life(345.0, KneeRule::Material) - 1.0e6).abs() < 1.0);
        assert!(c.life(300.0, KneeRule::Material).is_infinite());
        assert!((c.strength(1.0e3) - 621.0).abs() < 1e-9);
    }

    #[test]
    fn basquin_round_trip() {
        let m = FatigueMaterial::from_basquin("x", super::super::material::Family::Steel, 1240.0, 1170.0, 2.07e5, 1758.0, -0.0977, 1.0e6, true, "t", true);
        let c = SnCurve::from_material(&m, None).unwrap();
        assert!((c.sf - 1758.0).abs() < 1e-6);
        assert!((c.b + 0.0977).abs() < 1e-12);
    }

    #[test]
    fn haibach_is_shallower() {
        let c = SnCurve::through(300.0, 100.0, 1.0e7, 400.0, false);
        let s = 80.0;
        assert!(c.life(s, KneeRule::Haibach) > c.life(s, KneeRule::Continue));
        assert!((c.life(100.0, KneeRule::Haibach) - 1.0e7).abs() / 1.0e7 < 1e-9);
    }
}
