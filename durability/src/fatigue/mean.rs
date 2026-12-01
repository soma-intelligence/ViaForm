//! Mean stress corrections: the fully reversed amplitude `Sar` that does the same damage as the
//! cycle `(Sa, Sm)`, and the safety factor along a proportional load line.
//!
//! - Goodman `Sa/Sar + Sm/Su = 1`, Gerber `Sa/Sar + (Sm/Su)^2 = 1`, Soderberg `Sa/Sar + Sm/Sy = 1`:
//!   compressive means are not credited (`Sar = Sa` for `Sm < 0`), as Shigley recommends.
//! - Smith-Watson-Topper `Sar = sqrt(Smax Sa)` for `Smax > 0`, no damage otherwise.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MeanCorrection {
    None,
    #[default]
    Goodman,
    Gerber,
    Soderberg,
    Swt,
}

impl MeanCorrection {
    /// Equivalent fully reversed amplitude. `f64::INFINITY` when the mean alone breaks the part.
    pub fn equivalent(self, sa: f64, sm: f64, su: f64, sy: f64) -> f64 {
        let sa = sa.abs();
        match self {
            MeanCorrection::None => sa,
            MeanCorrection::Goodman | MeanCorrection::Gerber | MeanCorrection::Soderberg if sm <= 0.0 => sa,
            MeanCorrection::Goodman => {
                let r = 1.0 - sm / su;
                if r <= 0.0 { f64::INFINITY } else { sa / r }
            }
            MeanCorrection::Gerber => {
                let r = 1.0 - (sm / su).powi(2);
                if r <= 0.0 { f64::INFINITY } else { sa / r }
            }
            MeanCorrection::Soderberg => {
                let r = 1.0 - sm / sy;
                if r <= 0.0 { f64::INFINITY } else { sa / r }
            }
            MeanCorrection::Swt => {
                let smax = sm + sa;
                if smax <= 0.0 { 0.0 } else { (smax * sa).sqrt() }
            }
        }
    }

    /// Safety factor `n` such that the cycle `(n Sa, n Sm)` sits on the strength `s` (the
    /// fatigue strength at the target life): closed form for each criterion.
    pub fn safety_factor(self, sa: f64, sm: f64, s: f64, su: f64, sy: f64) -> f64 {
        let sa = sa.abs();
        if sa <= 0.0 && sm <= 0.0 {
            return f64::INFINITY;
        }
        let tension = sm > 0.0;
        match self {
            MeanCorrection::None => s / sa,
            _ if !tension && self != MeanCorrection::Swt => s / sa,
            MeanCorrection::Goodman => 1.0 / (sa / s + sm / su),
            MeanCorrection::Soderberg => 1.0 / (sa / s + sm / sy),
            MeanCorrection::Gerber => {
                if sa <= 0.0 {
                    return su / sm;
                }
                // Shigley eq. 6-47.
                let r = 2.0 * sm * s / (su * sa);
                0.5 * (su / sm).powi(2) * (sa / s) * (-1.0 + (1.0 + r * r).sqrt())
            }
            MeanCorrection::Swt => {
                let e = MeanCorrection::Swt.equivalent(sa, sm, su, sy);
                if e <= 0.0 { f64::INFINITY } else { s / e }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goodman_by_hand() {
        // Sa = 100, Sm = 150, Su = 600, Se = 250: Sar = 100 / (1 - 0.25) = 133.33;
        // n = 1 / (100/250 + 150/600) = 1 / 0.65 = 1.5385.
        let g = MeanCorrection::Goodman;
        assert!((g.equivalent(100.0, 150.0, 600.0, 500.0) - 133.333_333_333).abs() < 1e-6);
        assert!((g.safety_factor(100.0, 150.0, 250.0, 600.0, 500.0) - 1.0 / 0.65).abs() < 1e-12);
        // Load line consistency: at n, the scaled cycle is exactly on the strength.
        let n = g.safety_factor(100.0, 150.0, 250.0, 600.0, 500.0);
        assert!((g.equivalent(n * 100.0, n * 150.0, 600.0, 500.0) - 250.0).abs() < 1e-9);
    }

    #[test]
    fn gerber_soderberg_swt_consistent() {
        for c in [MeanCorrection::Gerber, MeanCorrection::Soderberg, MeanCorrection::Swt] {
            let n = c.safety_factor(80.0, 120.0, 200.0, 600.0, 450.0);
            let e = c.equivalent(n * 80.0, n * 120.0, 600.0, 450.0);
            assert!((e - 200.0).abs() < 1e-8, "{c:?}: {e}");
        }
        // SWT: Smax = 200, Sa = 80 -> sqrt(16000) = 126.49.
        assert!((MeanCorrection::Swt.equivalent(80.0, 120.0, 600.0, 450.0) - 16000f64.sqrt()).abs() < 1e-12);
        // Compressive mean not credited.
        assert_eq!(MeanCorrection::Goodman.equivalent(80.0, -100.0, 600.0, 450.0), 80.0);
    }
}
