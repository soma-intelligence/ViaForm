//! Training examples from a `viaform.learn/1` store plus field files.
//!
//! A record gives the brief, the settings and the scalar results (mass, compliance, worst
//! stress). The density grid and the spatial problem are not in the record: they come from a
//! field file `<fields>/<record id>.json` ([`FieldFile`], schema `viaform.surrogate.field/1`).
//! A field file whose `record_id` is absent or unknown is a field-only example.
//!
//! The split is deterministic and stable as the store grows: an example goes to validation when
//! the hash of its identifier falls in the validation share, whatever else is in the store.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use viaform_learn::mirror::{Brief, ResultSummary, Settings};
use viaform_learn::{Store, Verdict};

use crate::problem::{DensityGrid, Problem};
use crate::rng::hash_str;

pub const FIELD_SCHEMA: &str = "viaform.surrogate.field/1";

/// One field file: the problem and the fields the optimiser produced for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldFile {
    pub schema: String,
    /// Identifier of the `viaform.learn/1` record this belongs to.
    #[serde(default)]
    pub record_id: Option<String>,
    pub problem: Problem,
    /// Final density, on the problem grid.
    #[serde(default)]
    pub density: Option<DensityGrid>,
    /// Von Mises stress per voxel, MPa, same layout (0 in void).
    #[serde(default)]
    pub stress_mpa: Option<Vec<f32>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Example {
    pub id: String,
    pub brief: Option<Brief>,
    pub settings: Option<Settings>,
    pub result: Option<ResultSummary>,
    pub passed: Option<bool>,
    pub problem: Option<Problem>,
    /// Density on the problem grid.
    pub density: Option<Vec<f32>>,
    pub stress: Option<Vec<f32>>,
}

#[derive(Clone, Debug, Default)]
pub struct Dataset {
    pub examples: Vec<Example>,
    /// Store lines that did not parse.
    pub skipped_records: usize,
    /// Field files left out, with the reason.
    pub rejected_fields: Vec<String>,
}

/// Whether an identifier belongs to the validation share.
pub fn is_validation(id: &str, val_share: f64) -> bool {
    (hash_str(id) % 10_000) as f64 / 10_000.0 < val_share
}

fn passed(v: &Verdict) -> bool {
    v.rank().0
}

impl Dataset {
    /// Reads the store in `store_dir` and the field files in `fields_dir` (default
    /// `<store_dir>/fields`).
    pub fn from_store(store_dir: &Path, fields_dir: Option<&Path>) -> io::Result<Self> {
        let loaded = Store::open(store_dir)?.load()?;
        let mut ds = Dataset { skipped_records: loaded.skipped, ..Default::default() };
        let fields_dir = fields_dir.map(Path::to_path_buf).unwrap_or_else(|| store_dir.join("fields"));
        let mut seen = HashSet::new();
        for r in loaded.records {
            if !seen.insert(r.id.clone()) {
                continue;
            }
            let mut ex = Example {
                id: r.id.clone(),
                brief: Some(r.brief),
                settings: Some(r.settings),
                result: Some(r.result),
                passed: Some(passed(&r.verdict)),
                problem: None,
                density: None,
                stress: None,
            };
            let path = fields_dir.join(format!("{}.json", r.id));
            if path.exists() {
                match read_field(&path) {
                    Ok(f) => attach(&mut ex, f, &mut ds.rejected_fields, &path),
                    Err(e) => ds.rejected_fields.push(format!("{}: {e}", path.display())),
                }
            }
            ds.examples.push(ex);
        }
        if fields_dir.is_dir() {
            let mut files: Vec<_> = fs::read_dir(&fields_dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
            files.sort();
            for path in files {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                if seen.contains(&stem) {
                    continue;
                }
                match read_field(&path) {
                    Ok(f) => {
                        if f.record_id.as_ref().is_some_and(|id| seen.contains(id)) {
                            continue;
                        }
                        let id = f.record_id.clone().unwrap_or(stem);
                        if !seen.insert(id.clone()) {
                            continue;
                        }
                        let mut ex = Example { id, brief: None, settings: None, result: None, passed: None, problem: None, density: None, stress: None };
                        attach(&mut ex, f, &mut ds.rejected_fields, &path);
                        ds.examples.push(ex);
                    }
                    Err(e) => ds.rejected_fields.push(format!("{}: {e}", path.display())),
                }
            }
        }
        Ok(ds)
    }

    /// Training and validation examples.
    pub fn split(&self, val_share: f64) -> (Vec<&Example>, Vec<&Example>) {
        self.examples.iter().partition(|e| !is_validation(&e.id, val_share))
    }
}

fn read_field(path: &Path) -> Result<FieldFile, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let f: FieldFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if f.schema != FIELD_SCHEMA {
        return Err(format!("schema {} is not {FIELD_SCHEMA}", f.schema));
    }
    Ok(f)
}

fn attach(ex: &mut Example, f: FieldFile, rejected: &mut Vec<String>, path: &Path) {
    if let Err(e) = f.problem.validate() {
        rejected.push(format!("{}: {e}", path.display()));
        return;
    }
    let dims = f.problem.grid().dims;
    let cells: usize = dims.iter().product();
    if let Some(d) = &f.density {
        if d.dims != dims || d.values.len() != cells {
            rejected.push(format!("{}: density grid {:?} does not match the problem grid {dims:?}", path.display(), d.dims));
            return;
        }
        if d.values.iter().any(|v| !v.is_finite()) {
            rejected.push(format!("{}: density has non-finite values", path.display()));
            return;
        }
    }
    let stress = match f.stress_mpa {
        Some(s) if s.len() == cells && s.iter().all(|v| v.is_finite()) => Some(s),
        Some(_) => {
            rejected.push(format!("{}: stress field left out (size or values)", path.display()));
            None
        }
        None => None,
    };
    ex.density = f.density.map(|d| d.values.iter().map(|v| v.clamp(0.0, 1.0)).collect());
    ex.stress = stress;
    ex.problem = Some(f.problem);
}
