//! The compat entries of a `.viaform` zip and of every history commit, as one value.

use crate::model::{Contract, Evidence, Item, ItemState};
use std::collections::BTreeMap;
use viaform_history::Snapshot;

pub const ITEMS: &str = "items/";
pub const INTERFACES: &str = "compat/interfaces/";
pub const CONTRACTS: &str = "compat/contracts/";
pub const EVIDENCE: &str = "compat/evidence/";
pub const FIRMWARE: &str = "firmware/";
pub const CABLES: &str = "cables/";

/// Entries the compat stage rewrites in full, so a save passes them in `drop` only when the
/// stage ran. Contracts and evidence are content addressed and only ever added.
pub const OWNED: [&str; 4] = [ITEMS, INTERFACES, FIRMWARE, CABLES];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entries {
    pub items: BTreeMap<String, Item>,
    pub states: BTreeMap<String, ItemState>,
    pub contracts: BTreeMap<String, Contract>,
    pub evidence: BTreeMap<String, Evidence>,
    /// Everything under `firmware/` and `cables/`, as raw files.
    pub files: Snapshot,
}

fn json_key<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(prefix)?;
    if rest.contains('/') {
        return None;
    }
    rest.strip_suffix(".json").filter(|k| !k.is_empty())
}

fn parse<T: serde::de::DeserializeOwned>(path: &str, bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("{path}: {e}"))
}

fn put<T: serde::Serialize>(out: &mut Snapshot, path: String, v: &T) {
    // Serialising these plain types cannot fail: every map key is a string.
    let mut bytes = serde_json::to_vec_pretty(v).unwrap_or_default();
    bytes.push(b'\n');
    out.insert(path, bytes);
}

impl Entries {
    /// Reads the entries under the six prefixes; every other path is ignored.
    pub fn from_files(files: &Snapshot) -> Result<Entries, String> {
        let mut e = Entries::default();
        for (path, bytes) in files {
            if let Some(id) = json_key(path, ITEMS) {
                e.items.insert(id.to_string(), parse(path, bytes)?);
            } else if let Some(id) = json_key(path, INTERFACES) {
                e.states.insert(id.to_string(), parse(path, bytes)?);
            } else if let Some(sha) = json_key(path, CONTRACTS) {
                e.contracts.insert(sha.to_string(), parse(path, bytes)?);
            } else if let Some(sha) = json_key(path, EVIDENCE) {
                e.evidence.insert(sha.to_string(), parse(path, bytes)?);
            } else if path.starts_with(FIRMWARE) || path.starts_with(CABLES) {
                e.files.insert(path.clone(), bytes.clone());
            }
        }
        Ok(e)
    }

    /// Adds every entry to `out`, replacing a path that is already there.
    pub fn write_files(&self, out: &mut Snapshot) {
        for (id, v) in &self.items {
            put(out, format!("{ITEMS}{id}.json"), v);
        }
        for (id, v) in &self.states {
            put(out, format!("{INTERFACES}{id}.json"), v);
        }
        for (sha, v) in &self.contracts {
            put(out, format!("{CONTRACTS}{sha}.json"), v);
        }
        for (sha, v) in &self.evidence {
            put(out, format!("{EVIDENCE}{sha}.json"), v);
        }
        for (path, bytes) in &self.files {
            out.insert(path.clone(), bytes.clone());
        }
    }

    /// Stores a contract under its sha and returns the sha.
    pub fn put_contract(&mut self, c: Contract) -> String {
        let sha = c.sha();
        self.contracts.insert(sha.clone(), c);
        sha
    }

    /// Stores an evidence record under its sha and returns the sha.
    pub fn add_evidence(&mut self, mut e: Evidence) -> String {
        e.inputs.sort();
        let sha = e.sha();
        self.evidence.insert(sha.clone(), e);
        sha
    }

    pub fn contract(&self, sha: &str) -> Option<&Contract> {
        self.contracts.get(sha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Interface, ItemKind, Origin, Outcome, Role, Use};

    fn sample() -> Entries {
        let mut e = Entries::default();
        let sha = e.put_contract(Contract::Count { what: "m3".into(), n: 4, at_least: None });
        e.items.insert(
            "arm".into(),
            Item {
                id: "arm".into(),
                kind: ItemKind::Part,
                name: "Arm".into(),
                sources: vec!["body:Arm".into()],
                uses: vec![Use { item: "servo".into(), interface: "horn".into() }],
                origin: None,
                accepted: BTreeMap::from([("horn".to_string(), sha.clone())]),
                manual: vec![],
            },
        );
        e.states.insert(
            "arm".into(),
            ItemState {
                item: "arm".into(),
                source_hash: "ab".repeat(32),
                interfaces: vec![Interface {
                    item: "arm".into(),
                    name: "horn".into(),
                    role: Role::Requires,
                    contract: sha,
                    from: Some("servo".into()),
                    want: None,
                    origin: Origin::Extracted,
                }],
                error: None,
                extractor: "body/1".into(),
            },
        );
        e.add_evidence(Evidence {
            check: "fit".into(),
            inputs: vec!["arm@abababababab".into()],
            result: Outcome::Pass,
            numbers: BTreeMap::from([("gap_mm".to_string(), 0.25)]),
            tool: "t".into(),
            date: 1_700_000_000,
        });
        e.files.insert("firmware/x/src/lib.rs".into(), b"fn main() {}".to_vec());
        e
    }

    #[test]
    fn entries_round_trip_through_a_file_map() {
        let e = sample();
        let mut files = Snapshot::new();
        e.write_files(&mut files);
        files.insert("design.solidcraft".into(), vec![1, 2, 3]);
        assert!(files.contains_key("items/arm.json"));
        assert!(files.contains_key("compat/interfaces/arm.json"));
        assert!(files.keys().any(|k| k.starts_with(CONTRACTS)));
        assert!(files.keys().any(|k| k.starts_with(EVIDENCE)));
        assert!(files.contains_key("firmware/x/src/lib.rs"));
        let back = Entries::from_files(&files).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn a_bad_entry_names_its_path() {
        let mut files = Snapshot::new();
        files.insert("items/x.json".into(), b"{".to_vec());
        let err = Entries::from_files(&files).unwrap_err();
        assert!(err.contains("items/x.json"), "{err}");
    }

    #[test]
    fn owned_prefixes_are_the_four_rewritten_folders() {
        assert_eq!(OWNED, ["items/", "compat/interfaces/", "firmware/", "cables/"]);
    }
}
