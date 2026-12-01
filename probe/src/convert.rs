//! Raw code to SI value, with the calibration of the probe descriptor and a GUM uncertainty.
//!
//! The hub sends raw converter codes; the calibration lives on the host, so recalibrating a
//! probe corrects past sessions too. `value_si = to_si(sum(c_i raw^i)) - tare`.

use std::fmt;

use viaform_measure::{Component, Evaluation, Quantity, Uncertainty, Unit};

use crate::descriptor::{CalibrationDescriptor, ChannelDescriptor};

#[derive(Debug, Clone, PartialEq)]
pub enum ConvertError {
    /// The channel has no calibration on its descriptor.
    NotCalibrated,
    UnknownQuantity(String),
    UnknownUnit(String),
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConvertError::NotCalibrated => f.write_str("channel was never calibrated"),
            ConvertError::UnknownQuantity(q) => write!(f, "unknown quantity `{q}`"),
            ConvertError::UnknownUnit(u) => write!(f, "unknown unit `{u}`"),
        }
    }
}

impl std::error::Error for ConvertError {}

/// Converts the raw codes of one channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Converter {
    pub quantity: Quantity,
    /// Unit of the calibration output.
    pub unit: Unit,
    /// SI unit of the converted values.
    pub si_unit: Unit,
    pub calibration: CalibrationDescriptor,
    /// Subtracted from every value, in the SI unit.
    pub tare_si: f64,
}

impl Converter {
    pub fn new(ch: &ChannelDescriptor) -> Result<Self, ConvertError> {
        let quantity = ch
            .quantity()
            .ok_or_else(|| ConvertError::UnknownQuantity(ch.quantity.clone()))?;
        let unit = ch
            .unit()
            .ok_or_else(|| ConvertError::UnknownUnit(ch.unit.clone()))?;
        let calibration = ch.calibration.clone().ok_or(ConvertError::NotCalibrated)?;
        Ok(Converter {
            quantity,
            unit,
            si_unit: quantity.si_unit(),
            calibration,
            tare_si: 0.0,
        })
    }

    /// Value in the calibration unit, before tare.
    pub fn value_in_unit(&self, raw: f64) -> f64 {
        self.calibration.apply(raw)
    }

    /// SI value of a raw code, tare applied.
    pub fn value_si(&self, raw: i32) -> f64 {
        self.unit.to_si(self.value_in_unit(f64::from(raw))) - self.tare_si
    }

    /// Set the tare so that the mean of these raw codes reads zero.
    pub fn tare(&mut self, raws: &[i32]) {
        if raws.is_empty() {
            return;
        }
        self.tare_si = 0.0;
        self.tare_si = raws.iter().map(|&r| self.value_si(r)).sum::<f64>() / raws.len() as f64;
    }

    /// SI size of one raw code at `raw`.
    pub fn step_si(&self, raw: f64) -> f64 {
        self.unit.delta_to_si(self.calibration.slope(raw).abs())
    }

    /// Standard uncertainty of one reading near `raw`, in the SI unit: the calibration budget
    /// plus the resolution of one code (rectangular, `step / sqrt(12)`). `noise` adds a type A
    /// line (standard deviation of a steady reading, SI) when known.
    pub fn uncertainty(&self, raw: f64, noise_si: Option<f64>) -> Uncertainty {
        let to_si = |u: f64| self.unit.delta_to_si(u);
        let mut budget: Vec<Component> = Vec::new();
        match &self.calibration.budget {
            Some(lines) if !lines.is_empty() => {
                let rss = lines.iter().map(|l| l.u * l.u).sum::<f64>().sqrt();
                for l in lines {
                    budget.push(Component {
                        source: format!("calibration: {}", l.source),
                        evaluation: if l.type_a { Evaluation::A } else { Evaluation::B },
                        standard: to_si(l.u),
                    });
                }
                // A stated u above its own budget keeps the difference as one line.
                if self.calibration.u > rss * 1.0001 {
                    budget.push(Component {
                        source: "calibration: other".into(),
                        evaluation: Evaluation::B,
                        standard: to_si((self.calibration.u.powi(2) - rss * rss).sqrt()),
                    });
                }
            }
            _ => budget.push(Component {
                source: "calibration".into(),
                evaluation: Evaluation::B,
                standard: to_si(self.calibration.u),
            }),
        }
        let res = Uncertainty::resolution(self.step_si(raw));
        if res > 0.0 {
            budget.push(Component {
                source: "resolution".into(),
                evaluation: Evaluation::B,
                standard: res,
            });
        }
        if let Some(n) = noise_si.filter(|n| *n > 0.0) {
            budget.push(Component {
                source: "noise".into(),
                evaluation: Evaluation::A,
                standard: n,
            });
        }
        Uncertainty::combine(budget, 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit;

    #[test]
    fn thermocouple_code_to_kelvin() {
        let d = kit::tc_descriptor("T1");
        let c = Converter::new(&d.channels[0]).unwrap();
        assert_eq!(c.si_unit, Unit::Kelvin);
        // 25 °C is 3200 codes of 2^-7 °C.
        assert!((c.value_si(3200) - 298.15).abs() < 1e-9);
        let u = c.uncertainty(3200.0, None);
        assert!(u.standard > 1.3 && u.standard < 1.4, "{}", u.standard);
        assert_eq!(u.k, 2.0);
    }

    #[test]
    fn tare_zeroes_the_mean() {
        let d = kit::bridge_descriptor("B1");
        let mut c = Converter::new(&d.channels[0]).unwrap();
        c.tare(&[1000, 1002, 998]);
        assert!(c.value_si(1000).abs() < 1e-12);
        assert!(c.value_si(2000) > 0.0);
    }

    #[test]
    fn uncalibrated_channel_is_refused() {
        let mut d = kit::bridge_descriptor("B1");
        d.channels[0].calibration = None;
        assert_eq!(Converter::new(&d.channels[0]), Err(ConvertError::NotCalibrated));
    }
}
