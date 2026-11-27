//! Instruments and their calibration.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::uncertainty::Measured;
use crate::units::Unit;
use crate::validate::Ctx;

/// What took the measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentKind {
    IphoneMicrophone,
    IphoneImu,
    IphoneCamera,
    IphoneLidar,
    IphoneTruedepth,
    /// A probe of the ViaForm sensor kit (load cell, gauge, thermocouple, accelerometer...).
    KitProbe,
    /// The kit hub itself (clock, ambient sensor, sync IMU).
    KitHub,
    /// Bluetooth caliper, dial gauge or touch probe (Sylvac SDS, Mitutoyo U-WAVE, SHAHE).
    BleCaliper,
    /// Data imported from another tool (CMM report, external scanner, lab file).
    ExternalImport,
    /// Typed by hand from a reading.
    ManualEntry,
}

impl InstrumentKind {
    pub fn is_iphone(self) -> bool {
        matches!(
            self,
            InstrumentKind::IphoneMicrophone
                | InstrumentKind::IphoneImu
                | InstrumentKind::IphoneCamera
                | InstrumentKind::IphoneLidar
                | InstrumentKind::IphoneTruedepth
        )
    }
}

/// One instrument used by the record, referenced by `id` elsewhere.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instrument {
    pub id: String,
    pub kind: InstrumentKind,
    /// Model name (`VF-STRAIN-2`, `Sylvac S_Cal EVO`), or software name for an import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    /// Device hosting a built-in sensor (`iPhone18,2`), or the hub serial for a kit probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Smallest step the instrument displays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Measured>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration: Option<Calibration>,
    /// Capture settings (audio mode, frame rate, exposure lock, port). Free form, sorted keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, Value>,
}

/// How a calibration was obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibrationMethod {
    Factory,
    ReferenceMass,
    Shunt,
    GaugeBlock,
    KnownLength,
    ReferenceSpheres,
    ReferenceThermometer,
    SelfCheck,
}

/// Map from the raw reading to the calibrated value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum CalibrationModel {
    Identity,
    Scale {
        factor: f64,
    },
    /// `value = c0 + c1 raw + c2 raw^2 + ...`
    Polynomial {
        coeffs: Vec<f64>,
    },
}

impl CalibrationModel {
    /// Calibrated value of a raw reading.
    pub fn apply(&self, raw: f64) -> f64 {
        match self {
            CalibrationModel::Identity => raw,
            CalibrationModel::Scale { factor } => raw * factor,
            CalibrationModel::Polynomial { coeffs } => {
                coeffs.iter().rev().fold(0.0, |acc, c| acc * raw + c)
            }
        }
    }
}

/// Who stands behind a calibration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Traceability {
    /// Accredited laboratory (ISO/IEC 17025).
    Iso17025,
    Manufacturer,
    Internal,
    None,
}

/// A calibration certificate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    pub number: String,
    pub issuer: String,
    pub traceability: Traceability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
}

/// A calibration of one instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calibration {
    pub id: String,
    /// Day the calibration was made (`YYYY-MM-DD`).
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
    pub method: CalibrationMethod,
    pub model: CalibrationModel,
    /// Unit of the calibrated output.
    pub output_unit: Unit,
    /// Uncertainty of the calibration itself, in `output_unit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<crate::uncertainty::Uncertainty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<Certificate>,
}

impl Calibration {
    /// True when `day` (`YYYY-MM-DD`) falls between the calibration date and its end of validity.
    pub fn is_valid_on(&self, day: &str) -> bool {
        day >= self.date.as_str() && self.valid_until.as_deref().is_none_or(|end| day <= end)
    }

    pub(crate) fn validate(&self, cx: &mut Ctx, path: &str, measured_on: Option<&str>) {
        cx.non_empty(&format!("{path}.id"), &self.id);
        cx.date(&format!("{path}.date"), &self.date);
        if let Some(end) = &self.valid_until {
            cx.date(&format!("{path}.valid_until"), end);
            if end.as_str() < self.date.as_str() {
                cx.err(
                    &format!("{path}.valid_until"),
                    format!("{end} is before the calibration date {}", self.date),
                );
            }
        }
        if let Some(day) = measured_on {
            if day < self.date.as_str() {
                cx.err(
                    &format!("{path}.date"),
                    format!(
                        "calibration dated {} is after the measurement ({day})",
                        self.date
                    ),
                );
            } else if let Some(end) = self.valid_until.as_deref().filter(|end| day > *end) {
                cx.err(
                    &format!("{path}.valid_until"),
                    format!("calibration expired on {end}, before the measurement ({day})"),
                );
            }
        }
        match &self.model {
            CalibrationModel::Identity => {}
            CalibrationModel::Scale { factor } => {
                let p = format!("{path}.model.factor");
                if cx.finite(&p, *factor) && *factor == 0.0 {
                    cx.err(&p, "must not be zero");
                }
            }
            CalibrationModel::Polynomial { coeffs } => {
                let p = format!("{path}.model.coeffs");
                if coeffs.is_empty() {
                    cx.err(&p, "needs at least one coefficient");
                } else if coeffs.iter().any(|c| !c.is_finite()) {
                    cx.err(&p, "coefficients must be finite numbers");
                }
            }
        }
        if let Some(u) = &self.uncertainty {
            cx.uncertainty(&format!("{path}.uncertainty"), u);
        }
        if let Some(c) = &self.certificate {
            cx.non_empty(&format!("{path}.certificate.number"), &c.number);
            cx.non_empty(&format!("{path}.certificate.issuer"), &c.issuer);
        }
    }
}

impl Instrument {
    pub(crate) fn validate(&self, cx: &mut Ctx, path: &str, measured_on: Option<&str>) {
        let need = |cx: &mut Ctx, field: &str, v: &Option<String>, why: &str| match v {
            Some(s) => cx.non_empty(&format!("{path}.{field}"), s),
            None => cx.err(&format!("{path}.{field}"), format!("is required for {why}")),
        };
        match self.kind {
            InstrumentKind::KitProbe => {
                need(cx, "model", &self.model, "a kit probe");
                need(cx, "serial", &self.serial, "a kit probe");
                match &self.calibration {
                    None => cx.err(
                        &format!("{path}.calibration"),
                        "is required for a kit probe",
                    ),
                    Some(c) if c.certificate.is_none() => cx.err(
                        &format!("{path}.calibration.certificate"),
                        "is required for a kit probe (factory or lab certificate)",
                    ),
                    Some(_) => {}
                }
            }
            InstrumentKind::KitHub => need(cx, "serial", &self.serial, "a kit hub"),
            InstrumentKind::BleCaliper => need(cx, "model", &self.model, "a Bluetooth caliper"),
            InstrumentKind::ExternalImport => {
                need(cx, "model", &self.model, "an import (name the source tool)")
            }
            k if k.is_iphone() => need(
                cx,
                "host",
                &self.host,
                "a built-in iPhone sensor (device model)",
            ),
            _ => {}
        }
        for (field, v) in [
            ("model", &self.model),
            ("serial", &self.serial),
            ("firmware", &self.firmware),
            ("host", &self.host),
        ] {
            let p = format!("{path}.{field}");
            if v.as_ref().is_some_and(|s| s.trim().is_empty())
                && !cx.errors.iter().any(|e| e.path == p)
            {
                cx.err(&p, "must not be empty when present");
            }
        }
        if let Some(r) = &self.resolution {
            let p = format!("{path}.resolution");
            if cx.finite(&format!("{p}.value"), r.value) && r.value <= 0.0 {
                cx.err(&format!("{p}.value"), "must be positive");
            }
            if let Some(c) = &self.calibration
                && r.unit.quantity() != c.output_unit.quantity()
            {
                cx.err(
                    &format!("{p}.unit"),
                    format!(
                        "unit `{}` does not match the calibration output `{}`",
                        r.unit, c.output_unit
                    ),
                );
            }
        }
        if let Some(c) = &self.calibration {
            c.validate(cx, &format!("{path}.calibration"), measured_on);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal() -> Calibration {
        Calibration {
            id: "cal-1".into(),
            date: "2026-11-20".into(),
            valid_until: Some("2027-11-20".into()),
            method: CalibrationMethod::ReferenceMass,
            model: CalibrationModel::Polynomial {
                coeffs: vec![0.5, 2.0, 0.1],
            },
            output_unit: Unit::Newton,
            uncertainty: None,
            certificate: None,
        }
    }

    #[test]
    fn polynomial_model_applies_horner() {
        assert!((cal().model.apply(3.0) - 7.4).abs() < 1e-12);
        assert_eq!(CalibrationModel::Scale { factor: 2.0 }.apply(3.0), 6.0);
        assert_eq!(CalibrationModel::Identity.apply(3.0), 3.0);
    }

    #[test]
    fn validity_window() {
        let c = cal();
        assert!(c.is_valid_on("2026-12-03"));
        assert!(!c.is_valid_on("2026-11-19"));
        assert!(!c.is_valid_on("2027-11-21"));
        let mut cx = Ctx::default();
        c.validate(&mut cx, "c", Some("2028-01-01"));
        assert_eq!(cx.errors.len(), 1);
        assert_eq!(
            cx.errors[0].message,
            "calibration expired on 2027-11-20, before the measurement (2028-01-01)"
        );
    }

    #[test]
    fn kit_probe_needs_serial_and_certificate() {
        let probe = Instrument {
            id: "p1".into(),
            kind: InstrumentKind::KitProbe,
            model: Some("VF-LOAD-1".into()),
            serial: None,
            firmware: None,
            host: None,
            resolution: None,
            calibration: Some(cal()),
            settings: BTreeMap::new(),
        };
        let mut cx = Ctx::default();
        probe.validate(&mut cx, "i", Some("2026-12-03"));
        let paths: Vec<_> = cx.errors.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["i.serial", "i.calibration.certificate"]);
    }
}
