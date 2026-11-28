//! The item model: items, interfaces, contracts and evidence.

use crate::canon::fingerprint;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What an item is. One item per printed or bought part, never per feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Part,
    Board,
    Firmware,
    Assembly,
    Cable,
    Bought,
}

/// A place where an item uses another item's interface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    pub item: String,
    pub interface: String,
}

/// Whether an interface offers something or needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Provides,
    Requires,
}

/// How an interface got there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Extracted,
    Accepted,
    Manual,
}

/// An interface the user wrote by hand on an item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ManualInterface {
    pub name: String,
    pub role: Role,
    pub contract: Contract,
}

/// One printed, built or bought part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: ItemKind,
    pub name: String,
    /// What the item is made from, such as `body:Arm Block` or `lib:feetech/STS3215`.
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub uses: Vec<Use>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Requirement name to the contract sha the user accepted.
    #[serde(default)]
    pub accepted: BTreeMap<String, String>,
    #[serde(default)]
    pub manual: Vec<ManualInterface>,
}

/// One interface of an item at one save. The contract is held by sha.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interface {
    pub item: String,
    pub name: String,
    pub role: Role,
    pub contract: String,
    /// The provider item a requirement points at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The provider interface a requirement wants; the requirement's own name when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub want: Option<String>,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub at: [f64; 2],
    pub d_mm: f64,
}

/// A contract: the exact thing two items must agree on. Lengths in mm, angles in degrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Contract {
    HolePattern {
        holes: Vec<Hole>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tol_mm: Option<f64>,
    },
    ShaftBore {
        at: [f64; 3],
        axis: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        d_mm: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tol_mm: Option<f64>,
    },
    Envelope {
        min: [f64; 3],
        max: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clearance_mm: Option<f64>,
    },
    BoardOutline {
        polygon: Vec<[f64; 2]>,
        thickness_mm: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tol_mm: Option<f64>,
    },
    Connector {
        reference: String,
        footprint: String,
        at: [f64; 2],
        rot_deg: f64,
        pins: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tol_mm: Option<f64>,
    },
    Pinout {
        part: String,
        pins: BTreeMap<String, String>,
    },
    Protocol {
        name: String,
        version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_payload: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accepts: Option<[u32; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload_needed: Option<u32>,
    },
    Count {
        what: String,
        n: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at_least: Option<u32>,
    },
}

impl Contract {
    /// The fingerprint of the contract's canonical JSON.
    pub fn sha(&self) -> String {
        fingerprint(&serde_json::to_value(self).unwrap_or(serde_json::Value::Null))
    }
}

/// What the extractor found in one item at one save.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemState {
    pub item: String,
    pub source_hash: String,
    pub interfaces: Vec<Interface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub extractor: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Pass,
    Fail,
}

/// A recorded check of two versions together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub check: String,
    /// Version refs, sorted.
    pub inputs: Vec<String>,
    pub result: Outcome,
    #[serde(default)]
    pub numbers: BTreeMap<String, f64>,
    pub tool: String,
    pub date: i64,
}

impl Evidence {
    /// The fingerprint of the record. The inputs are sorted first, so the same inputs in
    /// another order give the same sha.
    pub fn sha(&self) -> String {
        let mut sorted = self.clone();
        sorted.inputs.sort();
        fingerprint(&serde_json::to_value(&sorted).unwrap_or(serde_json::Value::Null))
    }
}

/// `<item-id>@<first 12 hex of the source hash>`.
pub fn version_ref(item: &str, source_hash: &str) -> String {
    let short: String = source_hash.chars().take(12).collect();
    format!("{item}@{short}")
}

/// Item ids are lowercase ASCII letters, digits, `.`, `-` and `_`, start with a letter or
/// digit and are at most 80 characters, so `<id>/<label>` passes `check_ref_name`.
pub fn check_item_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 80 {
        return Err(format!("item id {id:?}: empty or longer than 80 characters"));
    }
    let mut chars = id.chars();
    let first = chars.next().unwrap_or(' ');
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(format!("item id {id:?}: must start with a lowercase letter or digit"));
    }
    if !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_')) {
        return Err(format!("item id {id:?}: only lowercase letters, digits, '.', '-' and '_' are allowed"));
    }
    if id.ends_with(".lock") {
        return Err(format!("item id {id:?}: reserved ending"));
    }
    Ok(())
}

/// A ref safe slug of a name: lowercase ASCII alphanumerics, runs of anything else become
/// one `-`, trimmed, at most 80 characters, `part` when nothing is left.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c.to_ascii_lowercase());
        } else {
            gap = true;
        }
    }
    out.truncate(80);
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "part".to_string() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_is_stable_and_moves_with_a_micron() {
        let pat = |x: f64| Contract::HolePattern { holes: vec![Hole { at: [x, 7.0], d_mm: 3.2 }], tol_mm: None };
        assert_eq!(pat(7.0).sha().len(), 64);
        assert_eq!(pat(7.0).sha(), pat(7.0004).sha());
        assert_ne!(pat(7.0).sha(), pat(7.001).sha());
    }

    #[test]
    fn item_ids_are_ref_safe() {
        for ok in ["handkit.hk-md-l", "arm-block", "a"] {
            assert!(check_item_id(ok).is_ok());
        }
        for bad in ["", "Arm Block", ".x", "a/b", &"x".repeat(81)] {
            assert!(check_item_id(bad).is_err());
        }
        assert_eq!(slug("Arm Block"), "arm-block");
        assert_eq!(slug("Ärm"), "rm");
        assert_eq!(slug("  "), "part");
        assert!(viaform_history::check_ref_name(&format!("{}/rev-c", slug("Arm Block"))).is_ok());
    }

    #[test]
    fn slug_collapses_and_truncates() {
        assert_eq!(slug("Arm--Block!!2"), "arm-block-2");
        assert_eq!(slug(&"a".repeat(100)).len(), 80);
    }

    #[test]
    fn contracts_serialise_with_a_snake_case_tag() {
        let c = Contract::Count { what: "m3".into(), n: 4, at_least: None };
        assert_eq!(serde_json::to_string(&c).unwrap(), r#"{"type":"count","what":"m3","n":4}"#);
        let back: Contract = serde_json::from_str(r#"{"type":"shaft_bore","at":[0,0,0],"axis":[0,0,1]}"#).unwrap();
        assert!(matches!(back, Contract::ShaftBore { d_mm: None, .. }));
    }

    #[test]
    fn version_ref_takes_twelve_hex() {
        assert_eq!(version_ref("arm", "0123456789abcdef0123"), "arm@0123456789ab");
    }

    #[test]
    fn evidence_sha_does_not_depend_on_input_order() {
        let mk = |inputs: Vec<&str>| Evidence {
            check: "fit".into(),
            inputs: inputs.into_iter().map(String::from).collect(),
            result: Outcome::Pass,
            numbers: BTreeMap::new(),
            tool: "t".into(),
            date: 1,
        };
        assert_eq!(mk(vec!["a@1", "b@2"]).sha(), mk(vec!["b@2", "a@1"]).sha());
        assert_ne!(mk(vec!["a@1", "b@2"]).sha(), mk(vec!["a@1", "c@3"]).sha());
    }

    #[test]
    fn evidence_sha_ignores_nothing_it_holds() {
        let e = Evidence {
            check: "fit".into(),
            inputs: vec!["a@1".into(), "b@2".into()],
            result: Outcome::Pass,
            numbers: BTreeMap::from([("gap_mm".to_string(), 0.2)]),
            tool: "t".into(),
            date: 1,
        };
        let mut f = e.clone();
        f.result = Outcome::Fail;
        assert_eq!(e.sha().len(), 64);
        assert_ne!(e.sha(), f.sha());
    }
}
