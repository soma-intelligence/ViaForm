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
