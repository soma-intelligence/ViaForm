//! Palmgren-Miner damage sum, life and fatigue safety factor of a counted spectrum.

use serde::{Deserialize, Serialize};

use super::mean::MeanCorrection;
use super::rainflow::Cycle;
use super::sn::{KneeRule, SnCurve};

/// How a cycle becomes damage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DamageModel<'a> {
    pub curve: &'a SnCurve,
    pub mean: MeanCorrection,
    pub knee: KneeRule,
    pub su: f64,
    pub sy: f64,
    /// Fatigue notch factor applied to amplitude and mean.
    pub kf: f64,
}

/// Damage of one cycle row (count / life).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CycleDamage {
    pub range: f64,
    pub mean: f64,
    pub count: f64,
    /// Equivalent fully reversed amplitude after notch and mean correction, MPa.
    pub equivalent: f64,
    /// Cycles to failure at that amplitude (`null` in JSON when infinite).
    pub life: Option<f64>,
    pub damage: f64,
}

impl DamageModel<'_> {
    pub fn equivalent(&self, c: &Cycle, scale: f64) -> f64 {
        let s = scale * self.kf;
        self.mean.equivalent(s * c.amplitude(), s * c.mean, self.su, self.sy)
    }

    /// Miner sum of one pass of the cycles at load scale `scale`.
    pub fn damage(&self, cycles: &[Cycle], scale: f64) -> f64 {
        cycles
            .iter()
            .map(|c| {
                let n = self.curve.life(self.equivalent(c, scale), self.knee);
                if n.is_infinite() { 0.0 } else { c.count / n }
            })
            .sum()
    }

    pub fn table(&self, cycles: &[Cycle]) -> Vec<CycleDamage> {
        cycles
            .iter()
            .map(|c| {
                let e = self.equivalent(c, 1.0);
                let n = self.curve.life(e, self.knee);
                CycleDamage {
                    range: c.range,
                    mean: c.mean,
                    count: c.count,
                    equivalent: e,
                    life: n.is_finite().then_some(n),
                    damage: if n.is_finite() { c.count / n } else { 0.0 },
                }
            })
            .collect()
    }

    /// Load scale that makes `repeats` passes of the cycles reach `D = 1`; `None` above 1e6
    /// (nothing in the spectrum can ever damage, for instance an all-compressive SWT history).
    pub fn safety_factor(&self, cycles: &[Cycle], repeats: f64) -> Option<f64> {
        let fails = |s: f64| self.damage(cycles, s) * repeats >= 1.0;
        let (mut lo, mut hi) = (1e-6f64, 1e6f64);
        if !fails(hi) {
            return None;
        }
        if fails(lo) {
            return Some(lo);
        }
        for _ in 0..200 {
            let mid = (lo * hi).sqrt();
            if fails(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
            if hi / lo - 1.0 < 1e-10 {
                break;
            }
        }
        Some((lo * hi).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn miner_by_hand() {
        // Curve through (1e3, 540) and (1e6, 300), no mean correction, no endurance limit.
        let curve = SnCurve::through(540.0, 300.0, 1.0e6, 600.0, false);
        let m = DamageModel { curve: &curve, mean: MeanCorrection::None, knee: KneeRule::Continue, su: 600.0, sy: 500.0, kf: 1.0 };
        let cyc = |amp: f64, count: f64| Cycle { range: 2.0 * amp, mean: 0.0, count, start: 0, end: 1 };
        // Block: 1000 cycles at 400 MPa and 10^4 cycles at 320 MPa.
        let cycles = [cyc(400.0, 1000.0), cyc(320.0, 1.0e4)];
        let n1 = (400.0 / curve.a).powf(1.0 / curve.b);
        let n2 = (320.0 / curve.a).powf(1.0 / curve.b);
        let d = 1000.0 / n1 + 1.0e4 / n2;
        assert!((m.damage(&cycles, 1.0) - d).abs() < 1e-12);
        // Hand numbers: b = log10(300/540)/3 = -0.085091, a = 540 / 1e3^b = 972, N(400) = (400/972)^(1/b) = 34 000.
        assert!((curve.b + 0.085_091).abs() < 1e-5);
        assert!((n1 - 34_000.0).abs() / 34_000.0 < 0.01, "{n1}");
        // Scale that gives D = 1 after 10 blocks.
        let s = m.safety_factor(&cycles, 10.0).unwrap();
        assert!((m.damage(&cycles, s) * 10.0 - 1.0).abs() < 1e-6);
    }
}
