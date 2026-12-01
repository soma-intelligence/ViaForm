//! Values with their uncertainty, after the GUM (JCGM 100:2008).
//!
//! A [`Measured`] value holds a number, its unit and, when known, an [`Uncertainty`]: the
//! standard uncertainty `u` (one standard deviation, in the value's unit), the coverage factor
//! `k` that gives the expanded uncertainty `U = k u`, how it was evaluated (type A from repeated
//! samples, type B from other knowledge, or combined) and, optionally, the budget it came from.

use serde::{Deserialize, Serialize};

use crate::units::{Unit, UnitError};

/// How an uncertainty was evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evaluation {
    /// Statistics on repeated observations.
    A,
    /// Other knowledge: calibration certificate, resolution, specification, drift.
    B,
    /// Root sum of squares of several components.
    Combined,
}

/// One line of an uncertainty budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    /// What the component comes from (`"calibration"`, `"resolution"`, `"placement"`).
    pub source: String,
    pub evaluation: Evaluation,
    /// Standard uncertainty of this component, in the value's unit.
    pub standard: f64,
}

/// Uncertainty of a value, in the value's unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Uncertainty {
    /// Standard uncertainty `u`. Strictly positive.
    pub standard: f64,
    /// Coverage factor `k` (2 gives about 95 % for a normal law).
    pub k: f64,
    pub evaluation: Evaluation,
    /// Effective degrees of freedom, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dof: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub budget: Vec<Component>,
}

impl Uncertainty {
    /// Type B uncertainty with a given standard uncertainty and coverage factor.
    pub fn type_b(standard: f64, k: f64) -> Self {
        Uncertainty {
            standard,
            k,
            evaluation: Evaluation::B,
            dof: None,
            budget: Vec::new(),
        }
    }

    /// Type A uncertainty of the mean of repeated samples: `s / sqrt(n)`, `n - 1` degrees of
    /// freedom. `None` with fewer than two samples.
    pub fn type_a_of_mean(samples: &[f64], k: f64) -> Option<Self> {
        let n = samples.len();
        if n < 2 {
            return None;
        }
        let mean = samples.iter().sum::<f64>() / n as f64;
        let var = samples.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
        Some(Uncertainty {
            standard: (var / n as f64).sqrt(),
            k,
            evaluation: Evaluation::A,
            dof: Some((n - 1) as f64),
            budget: Vec::new(),
        })
    }

    /// Standard uncertainty of a rectangular law of half-width `a`: `a / sqrt(3)`.
    pub fn rectangular(half_width: f64) -> f64 {
        half_width / 3f64.sqrt()
    }

    /// Standard uncertainty due to a display resolution `r`: `r / sqrt(12)`.
    pub fn resolution(step: f64) -> f64 {
        step / 12f64.sqrt()
    }

    /// Combined uncertainty from a budget (root sum of squares), keeping the budget.
    pub fn combine(budget: Vec<Component>, k: f64) -> Self {
        let standard = budget
            .iter()
            .map(|c| c.standard * c.standard)
            .sum::<f64>()
            .sqrt();
        Uncertainty {
            standard,
            k,
            evaluation: Evaluation::Combined,
            dof: None,
            budget,
        }
    }

    /// Expanded uncertainty `U = k u`.
    pub fn expanded(&self) -> f64 {
        self.k * self.standard
    }

    /// Root sum of squares of the budget, if there is one.
    pub fn budget_rss(&self) -> Option<f64> {
        if self.budget.is_empty() {
            None
        } else {
            Some(
                self.budget
                    .iter()
                    .map(|c| c.standard * c.standard)
                    .sum::<f64>()
                    .sqrt(),
            )
        }
    }

    /// The same uncertainty expressed after a change of unit (multiplies every term).
    fn scaled(&self, factor: f64) -> Self {
        let f = factor.abs();
        Uncertainty {
            standard: self.standard * f,
            k: self.k,
            evaluation: self.evaluation,
            dof: self.dof,
            budget: self
                .budget
                .iter()
                .map(|c| Component {
                    standard: c.standard * f,
                    ..c.clone()
                })
                .collect(),
        }
    }
}

/// A measured (or declared) value with its unit and optional uncertainty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measured {
    pub value: f64,
    pub unit: Unit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<Uncertainty>,
}

impl Measured {
    /// A value without uncertainty.
    pub fn exact(value: f64, unit: Unit) -> Self {
        Measured {
            value,
            unit,
            uncertainty: None,
        }
    }

    /// A value with a standard uncertainty `u` and coverage factor `k` (type B).
    pub fn with_u(value: f64, unit: Unit, standard: f64, k: f64) -> Self {
        Measured {
            value,
            unit,
            uncertainty: Some(Uncertainty::type_b(standard, k)),
        }
    }

    /// Expanded uncertainty `U`, zero when unknown.
    pub fn expanded(&self) -> f64 {
        self.uncertainty.as_ref().map_or(0.0, Uncertainty::expanded)
    }

    /// Coverage interval `[value - U, value + U]`.
    pub fn interval(&self) -> (f64, f64) {
        let u = self.expanded();
        (self.value - u, self.value + u)
    }

    /// The value in the SI unit of its quantity.
    pub fn si(&self) -> f64 {
        self.unit.to_si(self.value)
    }

    /// The same value and uncertainty in another unit of the same quantity.
    pub fn to(&self, unit: Unit) -> Result<Measured, UnitError> {
        let value = self.unit.convert(self.value, unit)?;
        let factor = self.unit.convert_delta(1.0, unit)?;
        Ok(Measured {
            value,
            unit,
            uncertainty: self.uncertainty.as_ref().map(|u| u.scaled(factor)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_a_of_mean() {
        let u = Uncertainty::type_a_of_mean(&[10.0, 10.2, 9.8, 10.0], 2.0).unwrap();
        // s = sqrt(0.08 / 3), u = s / 2
        assert!((u.standard - (0.08f64 / 3.0).sqrt() / 2.0).abs() < 1e-12);
        assert_eq!(u.dof, Some(3.0));
        assert_eq!(u.evaluation, Evaluation::A);
        assert!(Uncertainty::type_a_of_mean(&[1.0], 2.0).is_none());
    }

    #[test]
    fn type_b_helpers() {
        assert!((Uncertainty::rectangular(3f64.sqrt()) - 1.0).abs() < 1e-12);
        assert!((Uncertainty::resolution(0.01) - 0.01 / 12f64.sqrt()).abs() < 1e-15);
    }

    #[test]
    fn combine_is_root_sum_of_squares() {
        let u = Uncertainty::combine(
            vec![
                Component {
                    source: "calibration".into(),
                    evaluation: Evaluation::B,
                    standard: 3.0,
                },
                Component {
                    source: "noise".into(),
                    evaluation: Evaluation::A,
                    standard: 4.0,
                },
            ],
            2.0,
        );
        assert_eq!(u.standard, 5.0);
        assert_eq!(u.expanded(), 10.0);
        assert_eq!(u.budget_rss(), Some(5.0));
    }

    #[test]
    fn interval_and_unit_change() {
        let m = Measured::with_u(42.30, Unit::Millimetre, 0.01, 2.0);
        let (lo, hi) = m.interval();
        assert!((lo - 42.28).abs() < 1e-12 && (hi - 42.32).abs() < 1e-12);
        let in_m = m.to(Unit::Metre).unwrap();
        assert!((in_m.value - 0.0423).abs() < 1e-15);
        assert!((in_m.uncertainty.unwrap().standard - 1e-5).abs() < 1e-18);
        let t = Measured::with_u(21.5, Unit::Celsius, 0.5, 2.0)
            .to(Unit::Kelvin)
            .unwrap();
        assert!((t.value - 294.65).abs() < 1e-9);
        assert!((t.uncertainty.unwrap().standard - 0.5).abs() < 1e-12);
        assert!(m.to(Unit::Hertz).is_err());
    }
}
