//! `viaform.measure/1` records for the test loop: `modal_test` from an identification,
//! `deflection_test` from static readings. Every record is validated before it is returned.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use viaform_measure::{
    Anchor, BlobRef, Clock, ClockSource, Consent, DeflectionMethod, DeflectionPoint,
    DeflectionTestContent, Evaluation, Excitation, Fabrication, Instrument, InstrumentKind,
    MeasureRecord, Measured, Measurement, ModalTestContent, Mode, ModelLink, Producer, Quantity,
    SeriesData, Support, SupportKind, TimeSeries, Timing, Uncertainty, Unit,
};

use crate::signal::{IdentifiedMode, UncertaintyType};

/// Notice version used when the caller gives no consent block: the record stays local.
pub const DEFAULT_NOTICE: &str = "2026-11-27";

/// `sha256:<hex>` of some bytes.
pub fn sha256_tagged(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    let mut s = String::with_capacity(71);
    s.push_str("sha256:");
    for b in d {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// The common part of a record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordMeta {
    /// Default: derived from the content (`test-<hash>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub created_utc: String,
    pub project: String,
    pub revision: String,
    /// Body measured (whole-record anchor).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent: Option<Consent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fabrication: Option<Fabrication>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// The sensing instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstrumentSpec {
    #[serde(default = "default_kind")]
    pub kind: InstrumentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Device hosting a built-in sensor (`iPhone18,2`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

fn default_kind() -> InstrumentKind {
    InstrumentKind::ExternalImport
}

impl Default for InstrumentSpec {
    fn default() -> Self {
        InstrumentSpec {
            kind: default_kind(),
            model: None,
            host: None,
        }
    }
}

/// Where the raw recording lives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawAudio {
    pub uri: String,
    pub sha256: String,
    pub rate_hz: f64,
    pub samples: u64,
    pub bytes: u64,
}

/// What a modal record needs besides the common part.
#[derive(Debug, Clone, PartialEq)]
pub struct ModalInput {
    pub modes: Vec<IdentifiedMode>,
    pub hits: u32,
    pub rejected: u32,
    pub mass_g: Option<f64>,
    pub mass_sigma_g: Option<f64>,
    pub support: SupportKind,
    pub excitation: Excitation,
    pub instrument: InstrumentSpec,
    pub tap_points_mm: Vec<[f64; 3]>,
    pub sensor_spot_mm: Option<[f64; 3]>,
    pub raw: Option<RawAudio>,
}

fn measured(value: f64, unit: Unit, sigma: f64, kind: UncertaintyType, hits: u32) -> Measured {
    if !(sigma > 0.0 && sigma.is_finite()) {
        return Measured::exact(value, unit);
    }
    Measured {
        value,
        unit,
        uncertainty: Some(Uncertainty {
            standard: sigma,
            k: 2.0,
            evaluation: match kind {
                UncertaintyType::A => Evaluation::A,
                UncertaintyType::B => Evaluation::B,
            },
            dof: (kind == UncertaintyType::A && hits >= 2).then(|| (hits - 1) as f64),
            budget: Vec::new(),
        }),
    }
}

fn finish(
    meta: &RecordMeta,
    instruments: Vec<Instrument>,
    m: Measurement,
) -> Result<MeasureRecord, String> {
    let consent = meta
        .consent
        .clone()
        .unwrap_or_else(|| Consent::local_only(DEFAULT_NOTICE));
    let producer = Producer {
        app: "viaform".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        engine: Some(format!("testlab {}", env!("CARGO_PKG_VERSION"))),
    };
    let mut r = MeasureRecord::new("pending", &meta.created_utc, producer, consent, m);
    r.model = Some(ModelLink {
        project: meta.project.clone(),
        revision: meta.revision.clone(),
        anchor: meta.body.as_ref().map(|b| Anchor::Body { body: b.clone() }),
    });
    r.fabrication = meta.fabrication.clone();
    r.instruments = instruments;
    r.notes = meta.notes.clone();
    r.id = match &meta.id {
        Some(id) => id.clone(),
        None => {
            let fp = r.fingerprint();
            format!("test-{}", &fp["sha256:".len().."sha256:".len() + 20])
        }
    };
    r.validate()
        .map_err(|e| format!("record is not valid: {e}"))?;
    Ok(r)
}

fn instrument(id: &str, spec: &InstrumentSpec, settings: BTreeMap<String, Value>) -> Instrument {
    Instrument {
        id: id.into(),
        kind: spec.kind,
        model: spec.model.clone(),
        serial: None,
        firmware: None,
        host: spec.host.clone(),
        resolution: None,
        calibration: None,
        settings,
    }
}

/// A `modal_test` record.
pub fn modal_record(meta: &RecordMeta, input: &ModalInput) -> Result<MeasureRecord, String> {
    let mut settings = BTreeMap::new();
    if let Some(raw) = &input.raw {
        settings.insert("rate_hz".into(), serde_json::json!(raw.rate_hz));
    }
    let sensor = instrument("sensor", &input.instrument, settings);
    let modes = input
        .modes
        .iter()
        .enumerate()
        .map(|(i, m)| Mode {
            order: i as u32 + 1,
            frequency: measured(m.f_hz, Unit::Hertz, m.sigma_hz, m.uncertainty, m.hits),
            damping_ratio: Some(measured(
                m.zeta,
                Unit::One,
                m.sigma_zeta,
                m.uncertainty,
                m.hits,
            )),
            hits: Some(m.hits),
        })
        .collect();
    let mass = input.mass_g.map(|g| match input.mass_sigma_g {
        Some(s) if s > 0.0 => Measured::with_u(g, Unit::Gram, s, 2.0),
        // A 0.01 g kitchen scale read once: resolution / sqrt(12) and a 0.05 g type B floor.
        _ => Measured::with_u(g, Unit::Gram, 0.05, 2.0),
    });
    let raw = input
        .raw
        .iter()
        .map(|r| TimeSeries {
            id: "audio".into(),
            quantity: Quantity::Ratio,
            unit: Unit::One,
            instrument: "sensor".into(),
            anchor: None,
            start_utc: meta.created_utc.clone(),
            timing: Timing::Uniform { rate_hz: r.rate_hz },
            clock: Clock {
                source: ClockSource::HostMonotonic,
                drift_ppm: None,
                sync: None,
            },
            uncertainty: None,
            data: SeriesData::External {
                blob: BlobRef {
                    uri: r.uri.clone(),
                    media_type: "audio/wav".into(),
                    sha256: Some(r.sha256.clone()),
                    bytes: Some(r.bytes),
                },
                count: r.samples,
            },
        })
        .collect();
    let content = ModalTestContent {
        excitation: input.excitation,
        support: Support {
            kind: input.support,
            target: None,
        },
        sensor: "sensor".into(),
        tap_points_mm: input.tap_points_mm.clone(),
        sensor_spot_mm: input.sensor_spot_mm,
        mass,
        hits: input.hits,
        rejected: input.rejected,
        modes,
        raw,
    };
    finish(meta, vec![sensor], Measurement::ModalTest(content))
}

/// One static reading, in the units the test loop uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeflectionReading {
    pub id: String,
    pub load_n: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_sigma_n: Option<f64>,
    pub at_mm: [f64; 3],
    pub direction: [f64; 3],
    pub disp_mm: f64,
    pub disp_sigma_mm: f64,
}

/// A `deflection_test` record.
pub fn deflection_record(
    meta: &RecordMeta,
    method: DeflectionMethod,
    support: SupportKind,
    instrument_spec: &InstrumentSpec,
    points: &[DeflectionReading],
) -> Result<MeasureRecord, String> {
    let inst = instrument("gauge", instrument_spec, BTreeMap::new());
    let points = points
        .iter()
        .map(|p| DeflectionPoint {
            id: p.id.clone(),
            load: match p.load_sigma_n {
                Some(s) if s > 0.0 => Measured::with_u(p.load_n, Unit::Newton, s, 2.0),
                // A reference mass known to 0.1 %.
                _ => Measured::with_u(
                    p.load_n,
                    Unit::Newton,
                    (p.load_n.abs() * 1e-3).max(1e-6),
                    2.0,
                ),
            },
            at_mm: p.at_mm,
            direction: p.direction,
            displacement: Measured {
                value: p.disp_mm,
                unit: Unit::Millimetre,
                uncertainty: Some(Uncertainty {
                    standard: p.disp_sigma_mm,
                    k: 2.0,
                    evaluation: Evaluation::Combined,
                    dof: None,
                    budget: Vec::new(),
                }),
            },
            instrument: "gauge".into(),
            anchor: None,
        })
        .collect();
    let content = DeflectionTestContent {
        method,
        support: Support {
            kind: support,
            target: None,
        },
        points,
        raw: Vec::new(),
    };
    finish(meta, vec![inst], Measurement::DeflectionTest(content))
}
