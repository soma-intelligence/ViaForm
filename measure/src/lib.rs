//! `viaform-measure`: one measurement record for the four real-to-virtual loops.
//!
//! A [`MeasureRecord`] (`schema: "viaform.measure/1"`) is the single file a scan, a modal test, a
//! deflection test, an inspection or a sensor stream writes. The common part says who measured
//! what with which instrument, under which conditions and calibration, on which revision of which
//! design, and whether it may feed the shared model. The `kind` and `content` fields hold the
//! loop's own typed data ([`Measurement`]).
//!
//! * Values carry SI-checked units and GUM uncertainties ([`Measured`], [`Uncertainty`]).
//! * [`MeasureRecord::validate`] returns every problem with its path.
//! * [`MeasureRecord::from_json`] refuses newer schemas with a clear message and upgrades older ones.
//! * [`MeasureRecord::to_json`] is stable: reading and writing again gives the same bytes.
//! * [`MeasureRecord::fingerprint`] hashes the content (not the id or the creation time) for
//!   deduplication.

#![forbid(unsafe_code)]

pub mod anchor;
mod canonical;
pub mod consent;
pub mod content;
pub mod instrument;
pub mod series;
mod time;
pub mod uncertainty;
pub mod units;
pub mod validate;

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use anchor::{Anchor, Frame, ModelLink, Placement};
pub use consent::{Consent, MAX_SHARE_BATCH, share_batches};
pub use content::*;
pub use instrument::{
    Calibration, CalibrationMethod, CalibrationModel, Certificate, Instrument, InstrumentKind,
    Traceability,
};
pub use series::{
    BlobRef, Clock, ClockSource, SeriesData, SyncEstimate, SyncMethod, TimeSeries, Timing,
};
pub use uncertainty::{Component, Evaluation, Measured, Uncertainty};
pub use units::{Quantity, Unit, UnitError};
pub use validate::{ValidationError, ValidationErrors};

use validate::Ctx;

/// Schema family written in every record.
pub const SCHEMA_FAMILY: &str = "viaform.measure";
/// Newest schema version this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
/// `viaform.measure/1`.
pub const SCHEMA: &str = "viaform.measure/1";

/// Top-level keys of a version 1 record.
const ROOT_KEYS: [&str; 14] = [
    "schema",
    "id",
    "created_utc",
    "producer",
    "operator",
    "model",
    "fabrication",
    "instruments",
    "conditions",
    "consent",
    "related",
    "notes",
    "kind",
    "content",
];

/// Software that wrote the record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Producer {
    /// `viaform`, `viaform-ios`, an importer name.
    pub app: String,
    pub version: String,
    /// Engine or crate build (`solidcraft@<commit>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
}

/// Ambient conditions during the measurement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<Measured>,
    /// Relative humidity, as a ratio (`%` or `1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humidity: Option<Measured>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure: Option<Measured>,
    /// Instrument id that read them, or a short note (`room thermostat`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Process {
    Fdm,
    Sls,
    Resin,
    Cnc,
    Injection,
    Sheet,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// `PETG`, `PA12`, `6061-T6`.
    pub family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<String>,
}

/// How the measured part was made (shared by tests and inspections).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fabrication {
    pub process: Process,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Material>,
    /// Make manifest item or 3MF this part came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub make_item: Option<String>,
    /// Process settings (`layer_mm`, `infill`, `nozzle_c`, `build_dir`). Sorted keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelatedRole {
    Scan,
    ModalTest,
    DeflectionTest,
    Inspection,
    SensorStream,
    GenerativeCandidate,
    Calibration,
}

/// Link to another record or object, by id or fingerprint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Related {
    pub role: RelatedRole,
    pub record: String,
}

/// The measurement record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasureRecord {
    pub schema: String,
    pub id: String,
    pub created_utc: String,
    pub producer: Producer,
    /// Pseudonymous operator id. Never shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fabrication: Option<Fabrication>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instruments: Vec<Instrument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Conditions>,
    pub consent: Consent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<Related>,
    /// Free text. Never shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(flatten)]
    pub measurement: Measurement,
}

/// Why a record could not be read.
#[derive(Debug)]
pub enum ReadError {
    /// Not JSON, or JSON that does not fit the schema (serde explains where).
    Json(serde_json::Error),
    NotAnObject,
    MissingSchema,
    /// The `schema` names another format.
    ForeignSchema(String),
    /// Written by a newer ViaForm.
    NewerSchema {
        found: u32,
    },
    /// An old version no upgrade path covers.
    UnsupportedVersion(u32),
    UnknownField(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Json(e) => write!(f, "measure record is not valid: {e}"),
            ReadError::NotAnObject => f.write_str("measure record must be a JSON object"),
            ReadError::MissingSchema => {
                write!(
                    f,
                    "measure record has no `schema` field (expected \"{SCHEMA}\")"
                )
            }
            ReadError::ForeignSchema(s) => {
                write!(
                    f,
                    "`{s}` is not a measure record schema (expected \"{SCHEMA_FAMILY}/<version>\")"
                )
            }
            ReadError::NewerSchema { found } => write!(
                f,
                "this record uses {SCHEMA_FAMILY}/{found}, newer than this version of ViaForm can read \
                 ({SCHEMA}); update ViaForm to open it"
            ),
            ReadError::UnsupportedVersion(v) => {
                write!(
                    f,
                    "{SCHEMA_FAMILY}/{v} is not supported (no upgrade path to {SCHEMA})"
                )
            }
            ReadError::UnknownField(k) => {
                write!(f, "unknown top-level field `{k}` in a {SCHEMA} record")
            }
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ReadError::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<serde_json::Error> for ReadError {
    fn from(e: serde_json::Error) -> Self {
        ReadError::Json(e)
    }
}

/// Version number from a `schema` string.
fn schema_version(schema: &str) -> Result<u32, ReadError> {
    schema
        .strip_prefix(SCHEMA_FAMILY)
        .and_then(|r| r.strip_prefix('/'))
        .filter(|v| {
            !v.is_empty()
                && v.bytes().all(|c| c.is_ascii_digit())
                && !(v.len() > 1 && v.starts_with('0'))
        })
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| ReadError::ForeignSchema(schema.to_string()))
}

/// Upgrade a parsed record from `from` to [`SCHEMA_VERSION`], one step at a time. Each future
/// version adds one arm (`1 => upgrade_1_to_2(value)`), and readers keep opening old files.
fn upgrade(value: Value, from: u32) -> Result<Value, ReadError> {
    match from {
        SCHEMA_VERSION => Ok(value),
        // When version 2 lands: `1 => upgrade(upgrade_1_to_2(value)?, 2),`
        v => Err(ReadError::UnsupportedVersion(v)),
    }
}

impl MeasureRecord {
    /// A record with the current schema and no instruments, model or conditions yet.
    pub fn new(
        id: &str,
        created_utc: &str,
        producer: Producer,
        consent: Consent,
        measurement: Measurement,
    ) -> Self {
        MeasureRecord {
            schema: SCHEMA.to_string(),
            id: id.to_string(),
            created_utc: created_utc.to_string(),
            producer,
            operator: None,
            model: None,
            fabrication: None,
            instruments: Vec::new(),
            conditions: None,
            consent,
            related: Vec::new(),
            notes: None,
            measurement,
        }
    }

    /// The `kind` string.
    pub fn kind(&self) -> &'static str {
        self.measurement.kind()
    }

    /// Read a record. Checks the schema version first: a newer one is refused with a message
    /// asking to update, an older one is upgraded. Does not run [`Self::validate`].
    pub fn from_json(text: &str) -> Result<Self, ReadError> {
        let value: Value = serde_json::from_str(text)?;
        let obj = value.as_object().ok_or(ReadError::NotAnObject)?;
        let schema = obj
            .get("schema")
            .and_then(Value::as_str)
            .ok_or(ReadError::MissingSchema)?;
        let version = schema_version(schema)?;
        if version > SCHEMA_VERSION {
            return Err(ReadError::NewerSchema { found: version });
        }
        let mut value = upgrade(value, version)?;
        if let Some(obj) = value.as_object_mut() {
            if let Some(k) = obj.keys().find(|k| !ROOT_KEYS.contains(&k.as_str())) {
                return Err(ReadError::UnknownField(k.clone()));
            }
            obj.insert("schema".into(), Value::String(SCHEMA.into()));
        }
        Ok(serde_json::from_value(value)?)
    }

    /// Read and validate.
    pub fn from_json_validated(
        text: &str,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let r = Self::from_json(text).map_err(|e| e.to_string())?;
        r.validate()?;
        Ok(r)
    }

    /// Pretty JSON with a final newline. Field order is fixed by the types and free-form maps are
    /// sorted, so writing what was read gives the same bytes.
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a measure record always serialises");
        s.push('\n');
        s
    }

    /// Content fingerprint, `sha256:<hex>`, over the canonical JSON (sorted keys, no spaces)
    /// without `id` and `created_utc`: the same measurement imported twice gives the same value.
    pub fn fingerprint(&self) -> String {
        let mut value = serde_json::to_value(self).expect("a measure record always serialises");
        if let Some(obj) = value.as_object_mut() {
            obj.remove("id");
            obj.remove("created_utc");
        }
        canonical::sha256_tagged(canonical::to_string(&value).as_bytes())
    }

    /// The JSON that would be sent to the shared model, or `None` when the user did not consent.
    /// Removes `operator`, `notes` and every withheld pointer, and replaces instrument serials by
    /// a short hash.
    pub fn shareable(&self) -> Option<Value> {
        if !self.consent.shared_model {
            return None;
        }
        let mut value = serde_json::to_value(self).expect("a measure record always serialises");
        if let Some(list) = value.get_mut("instruments").and_then(Value::as_array_mut) {
            for inst in list {
                if let Some(serial) = inst.get_mut("serial")
                    && let Some(s) = serial.as_str()
                {
                    let h = canonical::sha256_tagged(s.as_bytes());
                    *serial = Value::String(format!(
                        "hash:{}",
                        &h["sha256:".len().."sha256:".len() + 16]
                    ));
                }
            }
        }
        let mut pointers: Vec<&str> = consent::ALWAYS_PRIVATE.to_vec();
        pointers.extend(self.consent.withheld.iter().map(String::as_str));
        // Deepest and highest array index first, so a removal never shifts a later pointer.
        pointers.sort_by(|a, b| canonical::pointer_cmp(b, a));
        pointers.dedup();
        for p in pointers {
            canonical::remove_pointer(&mut value, p);
        }
        Some(value)
    }

    /// Check the whole record. Returns every problem, each with its path.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut cx = Ctx::default();
        if self.schema != SCHEMA {
            cx.err(
                "schema",
                format!("is `{}`, this build writes `{SCHEMA}`", self.schema),
            );
        }
        cx.non_empty("id", &self.id);
        cx.timestamp("created_utc", &self.created_utc);
        let measured_on = time::is_timestamp(&self.created_utc).then(|| &self.created_utc[..10]);
        cx.non_empty("producer.app", &self.producer.app);
        cx.non_empty("producer.version", &self.producer.version);
        if let Some(op) = &self.operator {
            cx.non_empty("operator", op);
        }
        match &self.model {
            Some(m) => m.validate(&mut cx, "model"),
            None if self.measurement.needs_model() => cx.err(
                "model",
                format!(
                    "is required for a `{}` record (project and revision measured)",
                    self.kind()
                ),
            ),
            None => {}
        }
        if let Some(f) = &self.fabrication
            && let Some(m) = &f.material
        {
            cx.non_empty("fabrication.material.family", &m.family);
        }
        let ids: HashSet<&str> = cx.unique_ids(
            "instruments",
            self.instruments.iter().map(|i| i.id.as_str()),
        );
        for (i, inst) in self.instruments.iter().enumerate() {
            inst.validate(&mut cx, &format!("instruments[{i}]"), measured_on);
        }
        if let Some(c) = &self.conditions {
            if let Some(t) = &c.temperature {
                cx.measured("conditions.temperature", t, Quantity::Temperature, false);
                if t.unit.quantity() == Quantity::Temperature && t.si() <= 0.0 {
                    cx.err(
                        "conditions.temperature.value",
                        "is at or below absolute zero",
                    );
                }
            }
            if let Some(h) = &c.humidity {
                cx.measured("conditions.humidity", h, Quantity::Ratio, false);
                if h.unit.quantity() == Quantity::Ratio && !(0.0..=1.0).contains(&h.si()) {
                    cx.err(
                        "conditions.humidity.value",
                        format!("{} {} is not a relative humidity", h.value, h.unit),
                    );
                }
            }
            if let Some(p) = &c.pressure {
                cx.measured("conditions.pressure", p, Quantity::Pressure, false);
                if p.unit.quantity() == Quantity::Pressure && p.si() <= 0.0 {
                    cx.err("conditions.pressure.value", "must be positive");
                }
            }
        }
        self.consent.validate(&mut cx, "consent");
        for (i, r) in self.related.iter().enumerate() {
            cx.non_empty(&format!("related[{i}].record"), &r.record);
        }
        let refs = content::Refs {
            instruments: &ids,
            has_model: self.model.is_some(),
        };
        self.measurement.validate(&mut cx, &refs);
        if cx.errors.is_empty() {
            Ok(())
        } else {
            Err(ValidationErrors(cx.errors))
        }
    }
}
