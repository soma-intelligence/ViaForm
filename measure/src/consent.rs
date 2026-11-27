//! Consent and what leaves the device for the shared model (decision P-D9).
//!
//! P-D9: training data is pooled in one shared model on the ViaForm cloud, and what is collected
//! is told plainly to the user. A record therefore carries the consent it was made under: whether
//! it may feed the shared model, which notice the user saw, when they accepted, and the parts they
//! chose to hold back. [`crate::MeasureRecord::shareable`] builds the exact JSON that would be
//! sent; the app shows that same JSON to the user.
//!
//! Always removed before sharing: `operator`, `notes`. Always pseudonymised: instrument serial
//! numbers (replaced by a short hash, so drift per probe stays learnable without the serial).

use serde::{Deserialize, Serialize};

use crate::validate::Ctx;

/// Top-level fields that may never be withheld: without them the record cannot be read.
pub const PROTECTED: [&str; 5] = ["/schema", "/id", "/kind", "/consent", "/created_utc"];

/// Fields removed from every shared copy.
pub const ALWAYS_PRIVATE: [&str; 2] = ["/operator", "/notes"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    /// The record may feed the shared model.
    pub shared_model: bool,
    /// Version of the collection notice shown to the user (`2026-11-27`).
    pub notice_version: String,
    /// When the user accepted; required when `shared_model` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_utc: Option<String>,
    /// JSON pointers (RFC 6901) of parts the user holds back (`/model/project`, `/content/raw`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub withheld: Vec<String>,
}

impl Consent {
    /// Consent to share, under a notice version, accepted at a time.
    pub fn shared(notice_version: &str, accepted_utc: &str) -> Self {
        Consent {
            shared_model: true,
            notice_version: notice_version.into(),
            accepted_utc: Some(accepted_utc.into()),
            withheld: Vec::new(),
        }
    }

    /// The record stays local.
    pub fn local_only(notice_version: &str) -> Self {
        Consent {
            shared_model: false,
            notice_version: notice_version.into(),
            accepted_utc: None,
            withheld: Vec::new(),
        }
    }

    pub(crate) fn validate(&self, cx: &mut Ctx, path: &str) {
        cx.non_empty(&format!("{path}.notice_version"), &self.notice_version);
        match &self.accepted_utc {
            Some(t) => cx.timestamp(&format!("{path}.accepted_utc"), t),
            None if self.shared_model => cx.err(
                &format!("{path}.accepted_utc"),
                "is required when shared_model is true (when did the user accept?)",
            ),
            None => {}
        }
        for (i, w) in self.withheld.iter().enumerate() {
            let p = format!("{path}.withheld[{i}]");
            if !w.starts_with('/') || w.len() < 2 {
                cx.err(
                    &p,
                    format!("`{w}` is not a JSON pointer to a field (`/model/project`)"),
                );
            } else if PROTECTED
                .iter()
                .any(|k| w == k || w.starts_with(&format!("{k}/")))
            {
                cx.err(
                    &p,
                    format!("`{w}` cannot be withheld, the record would be unreadable"),
                );
            }
        }
    }
}

/// Most records the cloud takes in one batch (`POST /v1/measure/records`).
pub const MAX_SHARE_BATCH: usize = 1000;

/// Longest notice version the cloud records, in bytes.
pub const MAX_NOTICE_LEN: usize = 64;

/// Whether the cloud accepts `id` as a record id: `[A-Za-z0-9._:-]{1,128}`.
pub fn cloud_record_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b':' | b'-'))
}

/// The batches the ViaForm cloud takes at `POST /v1/measure/records` (`cloud/API.md`,
/// `cloud/internal/measure`): `{"schema": "viaform.measure/1", "records": [...]}`, each record
/// the exact [`crate::MeasureRecord::shareable`] JSON, 1 to [`MAX_SHARE_BATCH`] per batch.
///
/// Left out: records without consent, without an acceptance time, with an empty or over-long
/// notice version, with an id the cloud refuses, and repeats of an id already taken (first wins).
/// No batch at all when nothing is shareable.
pub fn share_batches(records: &[crate::MeasureRecord]) -> Vec<serde_json::Value> {
    let mut seen = std::collections::BTreeSet::new();
    let shared: Vec<serde_json::Value> = records
        .iter()
        .filter(|r| {
            r.consent.accepted_utc.is_some()
                && !r.consent.notice_version.is_empty()
                && r.consent.notice_version.len() <= MAX_NOTICE_LEN
                && cloud_record_id(&r.id)
                && seen.insert(r.id.clone())
        })
        .filter_map(crate::MeasureRecord::shareable)
        .collect();
    shared
        .chunks(MAX_SHARE_BATCH)
        .map(|c| serde_json::json!({"schema": crate::SCHEMA, "records": c}))
        .collect()
}
