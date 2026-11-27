//! Export to the shared model (P-D9): a batch of the shareable fields of pooled records, in the
//! exact envelope the ViaForm cloud reads (`POST /v1/learn/records`, `cloud/API.md`,
//! `cloud/internal/learn`). One canonical wire form, so what the app shows the user is what the
//! cloud stores.
//!
//! Batch, one JSON object:
//!
//! ```json
//! {
//!   "schema": "viaform.learn/1",
//!   "learn_version": "0.1.0",
//!   "created_at_ms": 1795780800000,
//!   "records": [
//!     {
//!       "schema": "viaform.learn/1",
//!       "id": "…32 hex…",
//!       "consent": { "granted": true, "notice_id": "learn-notice-2026-11-27",
//!                    "notice_sha256": "…64 hex…" },
//!       "created_at_ms": 0, "engine_version": "0.2.0",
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
//! The cloud checks only the envelope (`schema`, `id`, `consent`) and keeps the rest as sent:
//! batch and record `schema` are [`SCHEMA`], `id` matches `[A-Za-z0-9._:-]{1,128}` and is unique
//! in the batch, `consent.granted` is true, `consent.notice_id` names a notice the cloud knows
//! ([`crate::notice`], `[a-z0-9._-]{1,64}`) and `consent.notice_sha256` is the SHA-256 of that
//! notice's text. The text itself never leaves the device. The cloud refuses the whole batch
//! (HTTP 400) on a missing, unknown or too long notice id, so only records whose consent is
//! [`Consent::shareable`] are exported. A batch holds 1 to [`MAX_BATCH_RECORDS`] records:
//! [`batches`] splits a store into batches the cloud accepts.
//!
//! The local store keeps its own consent form ([`Consent::Pooled`] / [`Consent::LocalOnly`]);
//! only pooled records under a known notice reach the wire, so `granted` is always true there.
//!
//! Kept: the brief, settings, smoothing, result figures, geometry fingerprint and counts,
//! judge notes without their wording, the verdict, the measurement identifier and the notice id
//! and hash the user was shown. Left out: the record's label, the mesh path (local paths name
//! people and folders), the judges' explanations (free text, an outside model may write anything
//! there), the notice text, and every record whose consent is `LocalOnly`, whose notice is not
//! a registered one with a matching hash, or whose id the cloud would refuse.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::judge::{Category, Verdict};
use crate::mirror::{Brief, ResultSummary, Settings};
use crate::record::{Consent, GenerationRecord, SCHEMA, Smoothing};

/// Most records the cloud takes in one batch.
pub const MAX_BATCH_RECORDS: usize = 1000;

/// Whether the cloud accepts `id` as a record id: `[A-Za-z0-9._:-]{1,128}`.
pub fn valid_record_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b':' | b'-'))
}

/// The consent the cloud reads: always granted on the wire, with the id and text hash of the
/// notice shown, as stored in [`Consent::Pooled`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedConsent {
    pub granted: bool,
    pub notice_id: String,
    pub notice_sha256: String,
}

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
    /// Always [`SCHEMA`].
    pub schema: String,
    pub id: String,
    pub consent: SharedConsent,
    pub created_at_ms: u64,
    pub engine_version: String,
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
    /// Always [`SCHEMA`].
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

/// The shareable view of a record, or none when its consent keeps it local, its notice is not
/// a registered one with a matching hash, or its id is one the cloud refuses.
pub fn share(r: &GenerationRecord) -> Option<SharedRecord> {
    if !r.consent.shareable() || !valid_record_id(&r.id) {
        return None;
    }
    let Consent::Pooled { notice_id, notice_sha256 } = &r.consent else { return None };
    Some(SharedRecord {
        schema: SCHEMA.into(),
        id: r.id.clone(),
        consent: SharedConsent { granted: true, notice_id: notice_id.clone(), notice_sha256: notice_sha256.clone() },
        created_at_ms: r.created_at_ms,
        engine_version: r.engine_version.clone(),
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

/// The shareable records among `records`, each id once (first wins), in order.
fn shareable(records: &[GenerationRecord]) -> Vec<SharedRecord> {
    let mut seen = BTreeSet::new();
    records.iter().filter_map(share).filter(|r| seen.insert(r.id.clone())).collect()
}

fn wrap(records: Vec<SharedRecord>, created_at_ms: u64) -> ExportBatch {
    ExportBatch { schema: SCHEMA.into(), learn_version: env!("CARGO_PKG_VERSION").into(), created_at_ms, records }
}

/// One batch of the shareable records among `records`, stamped `created_at_ms`. It may hold no
/// record, or more than [`MAX_BATCH_RECORDS`]: send [`batches`] to the cloud instead.
pub fn batch(records: &[GenerationRecord], created_at_ms: u64) -> ExportBatch {
    wrap(shareable(records), created_at_ms)
}

/// The shareable records among `records`, in batches the cloud accepts: 1 to
/// [`MAX_BATCH_RECORDS`] records each, no batch when nothing is shareable.
pub fn batches(records: &[GenerationRecord], created_at_ms: u64) -> Vec<ExportBatch> {
    shareable(records).chunks(MAX_BATCH_RECORDS).map(|c| wrap(c.to_vec(), created_at_ms)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{Aesthetic, Panel};
    use crate::mirror::ResultSummary;
    use crate::notice::CURRENT;
    use crate::record::tests::sample;

    #[test]
    fn only_pooled_records_and_only_shareable_fields() {
        let result = ResultSummary { max_stress_mpa: 50.0, ..Default::default() };
        let mut pooled = sample(Brief::default(), Settings::default(), result.clone(), 10, Consent::current());
        let (notes, verdict) = Panel::with_aesthetic(Aesthetic::scored(0.8, "model:x", vec!["see /Users/someone/secret".into()])).judge(&pooled.brief, &pooled.result);
        pooled.notes = notes;
        pooled.verdict = verdict;
        let local = sample(Brief::default(), Settings { penal: 4.0, ..Settings::default() }, result.clone(), 11, Consent::LocalOnly);
        let silent = sample(Brief::default(), Settings { penal: 3.5, ..Settings::default() }, result, 12, Consent::pooled(""));

        let b = batch(&[pooled.clone(), local, silent], 99);
        assert_eq!(b.schema, SCHEMA);
        assert_eq!(b.records.len(), 1);
        let r = &b.records[0];
        assert_eq!(r.id, pooled.id);
        assert_eq!(r.schema, SCHEMA);
        assert_eq!(r.consent, SharedConsent { granted: true, notice_id: CURRENT.id.into(), notice_sha256: CURRENT.sha256() });
        assert_eq!(r.measure_id.as_deref(), Some("m-0001"));
        assert_eq!(r.notes.len(), pooled.notes.len());

        let json = b.to_json();
        for leak in ["/Users/", "Quentin", "mesh_path", "label", "explanations", "secret", CURRENT.text, "ViaForm learns"] {
            assert!(!json.contains(leak), "export must not carry {leak:?}: {json}");
        }
        let back: ExportBatch = serde_json::from_str(&json).unwrap();
        assert_eq!(back, b);
    }

    #[test]
    fn records_under_an_unknown_or_old_notice_stay_local() {
        let ok = sample(Brief::default(), Settings::default(), ResultSummary::default(), 1, Consent::current());
        let unknown = sample(Brief::default(), Settings { penal: 4.0, ..Settings::default() }, ResultSummary::default(), 2, Consent::pooled("learn-notice-1999-01-01"));
        let mut long = sample(Brief::default(), Settings { penal: 3.5, ..Settings::default() }, ResultSummary::default(), 3, Consent::LocalOnly);
        long.consent = Consent::Pooled { notice_id: CURRENT.text.into(), notice_sha256: CURRENT.sha256() };
        let b = batch(&[ok.clone(), unknown, long], 4);
        assert_eq!(b.records.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec![ok.id.as_str()]);
    }

    #[test]
    fn empty_batch_is_valid() {
        let b = batch(&[], 1);
        assert!(b.records.is_empty());
        assert!(b.to_json().contains("\"schema\":\"viaform.learn/1\""));
        assert!(batches(&[], 1).is_empty(), "the cloud refuses an empty batch");
    }

    #[test]
    fn duplicates_and_ids_the_cloud_refuses_are_left_out() {
        let a = sample(Brief::default(), Settings::default(), ResultSummary::default(), 1, Consent::current());
        let mut bad = sample(Brief::default(), Settings { penal: 4.0, ..Settings::default() }, ResultSummary::default(), 2, Consent::current());
        bad.id = "has space".into();
        let b = batch(&[a.clone(), a.clone(), bad], 3);
        assert_eq!(b.records.len(), 1);
        assert_eq!(b.records[0].id, a.id);
        assert!(valid_record_id("gen-2026.11:0001_a") && !valid_record_id("") && !valid_record_id(&"x".repeat(129)));
    }

    #[test]
    fn batches_respect_the_cloud_limit() {
        let records: Vec<_> = (0..MAX_BATCH_RECORDS as u64 + 5)
            .map(|i| sample(Brief::default(), Settings::default(), ResultSummary::default(), i, Consent::current()))
            .collect();
        let all = batches(&records, 7);
        assert_eq!(all.iter().map(|b| b.records.len()).collect::<Vec<_>>(), vec![MAX_BATCH_RECORDS, 5]);
        assert!(all.iter().all(|b| b.schema == SCHEMA && b.created_at_ms == 7));
    }

    /// The export the cloud's Go validator reads (`cloud/internal/learn/envelope_test.go`,
    /// `TestAcceptsLearnCrateExport`). `VIAFORM_WRITE_TESTDATA=1 cargo test` rewrites it; otherwise
    /// the file must match what this crate emits today, so the two sides cannot drift apart.
    #[test]
    fn cloud_testdata_matches_the_export() {
        let result = ResultSummary { max_stress_mpa: 50.0, ..Default::default() };
        let mut pooled = sample(Brief::default(), Settings::default(), result.clone(), 1_795_780_800_000, Consent::current());
        let (notes, verdict) = Panel::with_aesthetic(Aesthetic::scored(0.8, "model:x", vec!["free text".into()])).judge(&pooled.brief, &pooled.result);
        pooled.notes = notes;
        pooled.verdict = verdict;
        let second = sample(Brief::default(), Settings { volume_fraction: 0.35, ..Settings::default() }, result.clone(), 1_795_780_800_001, Consent::current());
        let local = sample(Brief::default(), Settings { penal: 4.0, ..Settings::default() }, result, 1_795_780_800_002, Consent::LocalOnly);
        let b = batch(&[pooled, second, local], 1_795_780_900_000);
        assert_eq!(b.records.len(), 2);
        let text = b.to_json() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../cloud/testdata/learn-export.json");
        if std::env::var_os("VIAFORM_WRITE_TESTDATA").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(on_disk, text, "{} is stale: run VIAFORM_WRITE_TESTDATA=1 cargo test", path.display());
        let back: ExportBatch = serde_json::from_str(&on_disk).unwrap();
        assert_eq!(back, b);
    }
}
