//! Marin factors: `Se = ka kb kc kd ke kf Se'` (Shigley's Mechanical Engineering Design,
//! 10th ed., section 6-9). The surface and size equations were fitted on steels; for polymers
//! give the factor directly or leave the surface out.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// No surface correction (ka = 1), for a polished specimen or a polymer.
    #[default]
    Polished,
    Ground,
    /// Machined or cold drawn.
    Machined,
    HotRolled,
    AsForged,
}

impl Surface {
    /// `ka = a Su^b`, Su in MPa (Shigley Table 6-2).
    pub fn ka(self, su: f64) -> f64 {
        let (a, b) = match self {
            Surface::Polished => return 1.0,
            Surface::Ground => (1.58, -0.085),
            Surface::Machined => (4.51, -0.265),
            Surface::HotRolled => (57.7, -0.718),
            Surface::AsForged => (272.0, -0.995),
        };
        (a * su.powf(b)).min(1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Loading {
    #[default]
    Bending,
    Axial,
    /// Pure torsion compared with a shear strength. With a von Mises equivalent use `bending`.
    Torsion,
}

impl Loading {
    pub fn kc(self) -> f64 {
        match self {
            Loading::Bending => 1.0,
            Loading::Axial => 0.85,
            Loading::Torsion => 0.59,
        }
    }
}

/// Cross-section for the size factor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Section {
    Round { d: f64 },
    Rectangle { h: f64, b: f64 },
}

/// What the Marin factors are computed from. Any `k*` given directly wins.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MarinInput {
    pub surface: Surface,
    pub ka: Option<f64>,
    pub section: Option<Section>,
    /// Round section rotating in bending (else the equivalent diameter is used).
    pub rotating: bool,
    pub kb: Option<f64>,
    pub loading: Loading,
    pub kc: Option<f64>,
    pub temperature_c: Option<f64>,
    pub kd: Option<f64>,
    /// Reliability, 0.5 to 0.999999 (0.5 = mean curve, ke = 1).
    pub reliability: Option<f64>,
    pub ke: Option<f64>,
    /// Miscellaneous factor (corrosion, plating, residual stress...).
    pub kf_misc: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MarinFactors {
    pub ka: f64,
    pub kb: f64,
    pub kc: f64,
    pub kd: f64,
    pub ke: f64,
    pub kf: f64,
    /// Product of all six.
    pub k: f64,
    pub warnings: Vec<String>,
}

impl MarinInput {
    pub fn factors(&self, su: f64) -> Result<MarinFactors, String> {
        let mut w = Vec::new();
        let ka = self.ka.unwrap_or_else(|| self.surface.ka(su));
        let kb = match (self.kb, self.section) {
            (Some(k), _) => k,
            (None, None) => 1.0,
            (None, Some(_)) if self.loading == Loading::Axial => 1.0,
            (None, Some(sec)) => {
                let de = match sec {
                    Section::Round { d } if self.rotating => d,
                    Section::Round { d } => 0.370 * d,
                    Section::Rectangle { h, b } => 0.808 * (h * b).sqrt(),
                };
                if de <= 0.0 {
                    return Err("section size must be > 0".into());
                }
                size_factor(de, &mut w)
            }
        };
        let kc = self.kc.unwrap_or_else(|| self.loading.kc());
        let kd = match (self.kd, self.temperature_c) {
            (Some(k), _) => k,
            (None, None) => 1.0,
            (None, Some(t)) => temperature_factor(t, &mut w),
        };
        let ke = match (self.ke, self.reliability) {
            (Some(k), _) => k,
            (None, None) => 1.0,
            (None, Some(r)) => {
                if !(0.5..1.0).contains(&r) {
                    return Err(format!("reliability must be in [0.5, 1) (got {r})"));
                }
                (1.0 - 0.08 * inverse_normal(r)).max(0.0)
            }
        };
        let kf = self.kf_misc.unwrap_or(1.0);
        for (name, v) in [("ka", ka), ("kb", kb), ("kc", kc), ("kd", kd), ("ke", ke), ("kf_misc", kf)] {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("Marin factor {name} must be > 0 (got {v})"));
            }
        }
        Ok(MarinFactors { ka, kb, kc, kd, ke, kf, k: ka * kb * kc * kd * ke * kf, warnings: w })
    }
}

/// Shigley eq. 6-20, d in mm.
fn size_factor(d: f64, w: &mut Vec<String>) -> f64 {
    if d < 2.79 {
        w.push(format!("size factor: diameter {d:.2} mm below 2.79 mm, kb = 1"));
        1.0
    } else if d <= 51.0 {
        1.24 * d.powf(-0.107)
    } else {
        if d > 254.0 {
            w.push(format!("size factor: diameter {d:.0} mm beyond 254 mm, extrapolated"));
        }
        1.51 * d.powf(-0.157)
    }
}

/// Shigley eq. 6-27 (steels, fourth order fit in Fahrenheit, 70 to 1000 F).
fn temperature_factor(t_c: f64, w: &mut Vec<String>) -> f64 {
    let mut tf = t_c * 9.0 / 5.0 + 32.0;
    if !(70.0..=1000.0).contains(&tf) {
        w.push(format!("temperature factor: {t_c} C outside 21 to 538 C, clamped"));
        tf = tf.clamp(70.0, 1000.0);
    }
    0.975 + 0.432e-3 * tf - 0.115e-5 * tf.powi(2) + 0.104e-8 * tf.powi(3) - 0.595e-12 * tf.powi(4)
}

/// Standard normal quantile (Acklam's rational approximation, relative error below 1.2e-9).
#[allow(clippy::excessive_precision)]
pub fn inverse_normal(p: f64) -> f64 {
    const A: [f64; 6] = [-3.969683028665376e1, 2.209460984245205e2, -2.759285104469687e2, 1.383577518672690e2, -3.066479806614716e1, 2.506628277459239];
    const B: [f64; 5] = [-5.447609879822406e1, 1.615858368580409e2, -1.556989798598866e2, 6.680131188771972e1, -1.328068155288572e1];
    const C: [f64; 6] = [-7.784894002430293e-3, -3.223964580411365e-1, -2.400758277161838, -2.549732539343734, 4.374664141464968, 2.938163982698783];
    const D: [f64; 4] = [7.784695709041462e-3, 3.224671290700398e-1, 2.445134137142996, 3.754408661907416];
    let pl = 0.02425;
    if p < pl {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5]) / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= 1.0 - pl {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        -inverse_normal(1.0 - p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shigley_example_6_x() {
        // Machined 1045 CD, Su = 630 MPa: ka = 4.51 * 630^-0.265 = 0.818.
        assert!((Surface::Machined.ka(630.0) - 0.8175).abs() < 1e-3);
        // Rotating round 32 mm: kb = 1.24 * 32^-0.107 = 0.856.
        let mut w = Vec::new();
        assert!((size_factor(32.0, &mut w) - 0.8564).abs() < 1e-3);
        // Shigley Table 6-5: 99 % reliability -> 0.814.
        let f = MarinInput { reliability: Some(0.99), ..Default::default() }.factors(630.0).unwrap();
        assert!((f.ke - 0.814).abs() < 1e-3);
        // Room temperature ~ 1.
        assert!((temperature_factor(20.0, &mut w) - 1.0).abs() < 0.01);
    }
}
