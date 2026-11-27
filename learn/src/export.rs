//! Export to the shared model (P-D9): a batch of the shareable fields of pooled records.
//!
//! Format `viaform.learn.export/1`, one JSON object:
//!
//! ```json
//! {
//!   "schema": "viaform.learn.export/1",
//!   "learn_version": "0.1.0",
//!   "created_at_ms": 1795780800000,
//!   "records": [
//!     {
//!       "id": "…32 hex…", "created_at_ms": 0, "engine_version": "0.2.0",
//!       "notice": "2026-11",
//!       "brief": { … }, "settings": { … }, "smoothing": { "kind": "taubin", … },
//!       "result": { … },
//!       "geometry": { "fingerprint": "…", "triangles": 0, "vertices": 0 },
//!       "notes": [ { "judge": "stress_margin", "category": "physics", "score": 1.0,
//!                    "passed": true, "applicable": true } ],
//!       "verdict": { "score": 0.9, "passed": true, "failed": [], "weights": { … } },
//!       "measure_id": "m-0001"
//!     }
//!   ]
//! }
//! ```
//!
//! Kept: the brief, settings, smoothing, result figures, geometry fingerprint and counts,
//! judge notes without their wording, the verdict, the measurement identifier and the notice
//! version the user was shown. Left out: the record's label, the mesh path (local paths name
//! people and folders), the judges' explanations (free text, an outside model may write anything
//! there), and every record whose consent is `LocalOnly` or whose notice is empty.

use serde::{Deserialize, Serialize};

use crate::judge::{Category, Verdict};
use crate::mirror::{Brief, ResultSummary, Settings};
use crate::record::{Consent, GenerationRecord, Smoothing};

pub const EXPORT_SCHEMA: &str = "viaform.learn.export/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedGeometry {
    pub fingerprint: String,
    pub triangles: usize,
    pub vertices: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedNote {
    pub judge: String,
    pub category: Category,
    pub score: f64,
    pub passed: bool,
    pub applicable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedRecord {
    pub id: String,
    pub created_at_ms: u64,
    pub engine_version: String,
    /// Collection notice the user was shown.
    pub notice: String,
    pub brief: Brief,
    pub settings: Settings,
    pub smoothing: Smoothing,
    pub result: ResultSummary,
    pub geometry: SharedGeometry,
    pub notes: Vec<SharedNote>,
    pub verdict: Verdict,
    pub measure_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportBatch {
    pub schema: String,
    pub learn_version: String,
    pub created_at_ms: u64,
    pub records: Vec<SharedRecord>,
}

impl ExportBatch {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// The shareable view of a record, or none when its consent keeps it local.
pub fn share(r: &GenerationRecord) -> Option<SharedRecord> {
    if !r.consent.shareable() {
        return None;
    }
    let Consent::Pooled { notice } = &r.consent else { return None };
    Some(SharedRecord {
        id: r.id.clone(),
        created_at_ms: r.created_at_ms,
        engine_version: r.engine_version.clone(),
        notice: notice.clone(),
        brief: r.brief.clone(),
        settings: r.settings.clone(),
        smoothing: r.smoothing,
        result: r.result.clone(),
        geometry: SharedGeometry { fingerprint: r.geometry.fingerprint.clone(), triangles: r.geometry.triangles, vertices: r.geometry.vertices },
        notes: r.notes.iter().map(|n| SharedNote { judge: n.judge.clone(), category: n.category, score: n.score, passed: n.passed, applicable: n.applicable }).collect(),
        verdict: r.verdict.clone(),
        measure_id: r.measure.as_ref().map(|m| m.id.clone()),
    })
}

/// A batch of the shareable records among `records`, stamped `created_at_ms`.
pub fn batch(records: &[GenerationRecord], created_at_ms: u64) -> ExportBatch {
    ExportBatch { schema: EXPORT_SCHEMA.into(), learn_version: env!("CARGO_PKG_VERSION").into(), created_at_ms, records: records.iter().filter_map(share).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{Aesthetic, Panel};
    use crate::mirror::ResultSummary;
    use crate::record::tests::sample;

    #[test]
    fn only_pooled_records_and_only_shareable_fields() {
        let result = ResultSummary { max_stress_mpa: 50.0, ..Default::default() };
        let mut pooled = sample(Brief::default(), Settings::default(), result.clone(), 10, Consent::pooled("2026-11"));
        let (notes, verdict) = Panel::with_aesthetic(Aesthetic::scored(0.8, "model:x", vec!["see /Users/someone/secret".into()])).judge(&pooled.brief, &pooled.result);
        pooled.notes = notes;
        pooled.verdict = verdict;
        let local = sample(Brief::default(), Settings { penal: 4.0, ..Settings::default() }, result.clone(), 11, Consent::LocalOnly);
        let silent = sample(Brief::default(), Settings { penal: 3.5, ..Settings::default() }, result, 12, Consent::pooled(""));

        let b = batch(&[pooled.clone(), local, silent], 99);
        assert_eq!(b.schema, EXPORT_SCHEMA);
        assert_eq!(b.records.len(), 1);
        let r = &b.records[0];
        assert_eq!(r.id, pooled.id);
        assert_eq!(r.notice, "2026-11");
        assert_eq!(r.measure_id.as_deref(), Some("m-0001"));
        assert_eq!(r.notes.len(), pooled.notes.len());

        let json = b.to_json();
        for leak in ["/Users/", "Quentin", "mesh_path", "label", "explanations", "secret"] {
            assert!(!json.contains(leak), "export must not carry {leak:?}: {json}");
        }
        let back: ExportBatch = serde_json::from_str(&json).unwrap();
        assert_eq!(back, b);
    }

    #[test]
    fn empty_batch_is_valid() {
        let b = batch(&[], 1);
        assert!(b.records.is_empty());
        assert!(b.to_json().contains("viaform.learn.export/1"));
    }
}
