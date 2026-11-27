//! One generation, as the store keeps it: schema `viaform.learn/1`.

use serde::{Deserialize, Serialize};

use crate::judge::{JudgeNote, Verdict};
use crate::mirror::{Brief, ResultSummary, Settings};

/// Schema tag of a [`GenerationRecord`].
pub const SCHEMA: &str = "viaform.learn/1";

/// Schema tag of the measurement records a real test points to (crate `measure`, not a
/// dependency: the link is by identifier only).
pub const MEASURE_SCHEMA: &str = "viaform.measure/1";

/// The part produced, by fingerprint: the store never holds the mesh itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Geometry {
    /// Content fingerprint of the mesh ([`fingerprint_mesh`]), 32 hex digits.
    pub fingerprint: String,
    pub triangles: usize,
    pub vertices: usize,
    /// Mesh file next to the project (3MF, STL, OBJ), when kept. Local only: never exported.
    pub mesh_path: Option<String>,
}

/// Surface smoothing applied after the optimiser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Smoothing {
    #[default]
    None,
    /// Taubin passes (`Study::smoothing`), shrink `lambda`, inflate `mu`.
    Taubin { passes: usize, lambda: f64, mu: f64 },
    /// Plain Laplacian passes.
    Laplacian { passes: usize, lambda: f64 },
    /// Fitted continuous surface (B-spline), patch tolerance in mm.
    Surface { tolerance_mm: f64 },
}

/// A real test of the part: the identifier of a `viaform.measure/1` record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeasureLink {
    pub schema: String,
    pub id: String,
}

impl MeasureLink {
    pub fn new(id: &str) -> Self {
        Self { schema: MEASURE_SCHEMA.into(), id: id.into() }
    }
}

/// Whether a record joins the shared model (P-D9). Everything pools by default once the user has
/// read the collection notice; `notice` names the notice version they were shown, so what was
/// said at collection time can be traced. `LocalOnly` keeps a record out of every export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "sharing")]
pub enum Consent {
    /// Shared with the common model; the user was shown notice `notice`.
    Pooled { notice: String },
    LocalOnly,
}

impl Consent {
    /// Pooled under a notice version. An empty notice counts as not shown: the record stays local.
    pub fn pooled(notice: &str) -> Self {
        Self::Pooled { notice: notice.into() }
    }

    /// Pooled under a notice the cloud can record: not blank, at most
    /// [`crate::export::MAX_NOTICE_LEN`] bytes (it travels as `consent.version`).
    pub fn shareable(&self) -> bool {
        matches!(self, Consent::Pooled { notice } if !notice.trim().is_empty() && notice.len() <= crate::export::MAX_NOTICE_LEN)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GenerationRecord {
    /// Always [`SCHEMA`].
    pub schema: String,
    /// Content identifier, 32 hex digits ([`GenerationRecord::new`]).
    pub id: String,
    /// Unix time, milliseconds.
    pub created_at_ms: u64,
    /// Version of the generative engine that produced the part.
    pub engine_version: String,
    pub brief: Brief,
    pub settings: Settings,
    pub geometry: Geometry,
    pub smoothing: Smoothing,
    pub result: ResultSummary,
    pub notes: Vec<JudgeNote>,
    pub verdict: Verdict,
    pub measure: Option<MeasureLink>,
    pub consent: Consent,
    /// Free label for the person (body name, project). Local only: never exported.
    #[serde(default)]
    pub label: Option<String>,
}

/// The parts of a record, before its identifier and time are set.
pub struct Draft {
    pub engine_version: String,
    pub brief: Brief,
    pub settings: Settings,
    pub geometry: Geometry,
    pub smoothing: Smoothing,
    pub result: ResultSummary,
    pub notes: Vec<JudgeNote>,
    pub verdict: Verdict,
    pub measure: Option<MeasureLink>,
    pub consent: Consent,
    pub label: Option<String>,
}

impl GenerationRecord {
    /// A record stamped at `created_at_ms`; the identifier hashes the time, the brief, the
    /// settings and the geometry fingerprint.
    pub fn new(d: Draft, created_at_ms: u64) -> Self {
        let mut h = Fnv128::new();
        h.write(&created_at_ms.to_le_bytes());
        h.write(serde_json::to_string(&d.brief).unwrap_or_default().as_bytes());
        h.write(serde_json::to_string(&d.settings).unwrap_or_default().as_bytes());
        h.write(d.geometry.fingerprint.as_bytes());
        Self {
            schema: SCHEMA.into(),
            id: h.hex(),
            created_at_ms,
            engine_version: d.engine_version,
            brief: d.brief,
            settings: d.settings,
            geometry: d.geometry,
            smoothing: d.smoothing,
            result: d.result,
            notes: d.notes,
            verdict: d.verdict,
            measure: d.measure,
            consent: d.consent,
            label: d.label,
        }
    }

    /// [`GenerationRecord::new`] at the current time.
    pub fn now(d: Draft) -> Self {
        Self::new(d, now_ms())
    }
}

/// Unix time in milliseconds (0 if the clock is before 1970).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// FNV-1a, 128 bits: a stable content fingerprint (not a cryptographic hash).
pub struct Fnv128(u128);

impl Default for Fnv128 {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv128 {
    pub fn new() -> Self {
        Self(0x6c62272e07bb014262b821756295c58d)
    }
    pub fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u128;
            self.0 = self.0.wrapping_mul(0x0000000001000000000000000000013b);
        }
    }
    pub fn hex(&self) -> String {
        format!("{:032x}", self.0)
    }
}

/// Fingerprint of a triangle mesh (xyz per vertex, three indices per triangle). Positions are
/// rounded to a micrometre first, so a mesh written and read back as f32 keeps its fingerprint.
pub fn fingerprint_mesh(positions: &[f32], indices: &[u32]) -> String {
    let mut h = Fnv128::new();
    h.write(&(positions.len() as u64).to_le_bytes());
    h.write(&(indices.len() as u64).to_le_bytes());
    for &p in positions {
        let q = (p as f64 * 1000.0).round() as i64;
        h.write(&q.to_le_bytes());
    }
    for &i in indices {
        h.write(&i.to_le_bytes());
    }
    h.hex()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::judge::Panel;

    pub fn sample(brief: Brief, settings: Settings, result: ResultSummary, at: u64, consent: Consent) -> GenerationRecord {
        let (notes, verdict) = Panel::standard().judge(&brief, &result);
        let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, settings.volume_fraction as f32];
        let geometry = Geometry { fingerprint: fingerprint_mesh(&positions, &[0, 1, 2]), triangles: 1, vertices: 3, mesh_path: Some("/Users/someone/part.3mf".into()) };
        GenerationRecord::new(
            Draft {
                engine_version: "0.2.0".into(),
                brief,
                settings,
                geometry,
                smoothing: Smoothing::Taubin { passes: 12, lambda: 0.5, mu: -0.53 },
                result,
                notes,
                verdict,
                measure: Some(MeasureLink::new("m-0001")),
                consent,
                label: Some("Bracket of Quentin".into()),
            },
            at,
        )
    }

    #[test]
    fn record_round_trips_with_schema() {
        let r = sample(Brief::default(), Settings::default(), ResultSummary { max_stress_mpa: 50.0, ..Default::default() }, 1_700_000_000_000, Consent::pooled("2026-11"));
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"schema\":\"viaform.learn/1\""));
        assert!(json.contains("\"viaform.measure/1\""));
        let back: GenerationRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
        assert_eq!(r.id.len(), 32);
    }

    #[test]
    fn id_depends_on_content() {
        let a = sample(Brief::default(), Settings::default(), ResultSummary::default(), 1, Consent::LocalOnly);
        let b = sample(Brief::default(), Settings { penal: 4.0, ..Settings::default() }, ResultSummary::default(), 1, Consent::LocalOnly);
        let c = sample(Brief::default(), Settings::default(), ResultSummary::default(), 1, Consent::LocalOnly);
        assert_ne!(a.id, b.id);
        assert_eq!(a.id, c.id);
    }

    #[test]
    fn fingerprint_survives_f32_noise_and_sees_topology() {
        let p = [0.0f32, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0];
        let mut q = p;
        q[3] += 1e-6;
        assert_eq!(fingerprint_mesh(&p, &[0, 1, 2]), fingerprint_mesh(&q, &[0, 1, 2]));
        assert_ne!(fingerprint_mesh(&p, &[0, 1, 2]), fingerprint_mesh(&p, &[0, 2, 1]));
    }

    #[test]
    fn consent_needs_a_notice() {
        assert!(Consent::pooled("v1").shareable());
        assert!(!Consent::pooled("  ").shareable());
        assert!(!Consent::pooled(&"v".repeat(65)).shareable(), "the cloud caps the notice version at 64 bytes");
        assert!(!Consent::LocalOnly.shareable());
    }
}
