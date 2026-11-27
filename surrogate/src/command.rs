//! Commands with JSON parameters: `surrogate.train`, `surrogate.predict`, `surrogate.seed`
//! (and `surrogate.synth` to write a synthetic store); [`schema`] gives their JSON Schemas.

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::dataset::Dataset;
use crate::eval::target_names;
use crate::model::{MODEL_SCHEMA, PREDICTION_SCHEMA, Query, SEED_SCHEMA, SurrogateModel, TrainOptions};
use crate::problem::Problem;

pub const TRAIN: &str = "surrogate.train";
pub const PREDICT: &str = "surrogate.predict";
pub const SEED: &str = "surrogate.seed";
pub const SYNTH: &str = "surrogate.synth";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainRequest {
    store: PathBuf,
    #[serde(default)]
    fields: Option<PathBuf>,
    out: PathBuf,
    #[serde(flatten)]
    options: TrainOptions,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PredictRequest {
    model: PathBuf,
    #[serde(flatten)]
    query: Query,
    #[serde(default = "yes")]
    field: bool,
}

fn yes() -> bool {
    true
}

fn rho_min() -> f32 {
    1e-3
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedRequest {
    model: PathBuf,
    problem: Problem,
    #[serde(default = "rho_min")]
    rho_min: f32,
    #[serde(default)]
    out: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SynthRequest {
    dir: PathBuf,
    #[serde(default = "synth_count")]
    count: usize,
    #[serde(default = "one")]
    seed: u64,
    #[serde(default = "nelx")]
    nelx: usize,
    #[serde(default = "nely")]
    nely: usize,
    #[serde(default = "iterations")]
    iterations: usize,
}

fn synth_count() -> usize {
    160
}
fn one() -> u64 {
    1
}
fn nelx() -> usize {
    32
}
fn nely() -> usize {
    16
}
fn iterations() -> usize {
    60
}

fn parse<T: for<'de> Deserialize<'de>>(id: &str, params: &Value) -> Result<T, String> {
    serde_json::from_value(params.clone()).map_err(|e| format!("bad parameters for {id}: {e}"))
}

fn to_value<T: serde::Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

pub fn dispatch(id: &str, params: &Value) -> Result<Value, String> {
    match id {
        TRAIN => {
            let req: TrainRequest = parse(id, params)?;
            let t0 = Instant::now();
            let ds = Dataset::from_store(&req.store, req.fields.as_deref()).map_err(|e| format!("{}: {e}", req.store.display()))?;
            let model = SurrogateModel::train(&ds, &req.options)?;
            model.save(&req.out)?;
            Ok(json!({
                "model": req.out,
                "schema": MODEL_SCHEMA,
                "examples": ds.examples.len(),
                "train": model.train_examples,
                "validation": model.validation_examples,
                "skipped_records": ds.skipped_records,
                "rejected_fields": ds.rejected_fields,
                "scalar": model.scalar.is_some(),
                "field": model.field.is_some(),
                "report": model.report,
                "seconds": t0.elapsed().as_secs_f64(),
            }))
        }
        PREDICT => {
            let req: PredictRequest = parse(id, params)?;
            let model = SurrogateModel::load(&req.model)?;
            to_value(&model.predict(&req.query, req.field))
        }
        SEED => {
            let req: SeedRequest = parse(id, params)?;
            let model = SurrogateModel::load(&req.model)?;
            let seed = model.seed(&req.problem, req.rho_min);
            if let (Some(out), Some(g)) = (&req.out, &seed.grid) {
                write_json(out, g)?;
            }
            to_value(&seed)
        }
        SYNTH => {
            let req: SynthRequest = parse(id, params)?;
            let n = crate::synth::write_store(&req.dir, req.count, req.seed, req.nelx, req.nely, req.iterations).map_err(|e| e.to_string())?;
            Ok(json!({ "dir": req.dir, "records": n, "fields": req.dir.join("fields") }))
        }
        "surrogate.schema" => Ok(schema()),
        other => Err(format!("unknown command {other:?}")),
    }
}

fn write_json<T: serde::Serialize>(path: &Path, v: &T) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, serde_json::to_string(v).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", path.display()))
}

/// JSON Schema (draft 2020-12) of each command's parameters and result.
pub fn schema() -> Value {
    let v3 = json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let b3 = json!({ "type": "array", "items": { "type": "boolean" }, "minItems": 3, "maxItems": 3 });
    let aabb = json!({ "type": "object", "required": ["min", "max"], "properties": { "min": v3, "max": v3 }, "description": "Axis-aligned box, world mm." });
    let process = json!({
        "type": "object", "required": ["kind"],
        "properties": { "kind": { "enum": ["free", "additive", "extrusion", "milling"] }, "overhang_deg": { "type": "number" } },
        "description": "viaform.learn/1 Process; overhang_deg only for additive."
    });
    let problem = json!({
        "$id": "viaform.surrogate.problem/1",
        "type": "object", "required": ["min", "max", "voxel_mm", "supports", "loads", "volume_target"],
        "properties": {
            "min": v3, "max": v3,
            "voxel_mm": { "type": "number", "exclusiveMinimum": 0 },
            "supports": { "type": "array", "minItems": 1, "items": { "type": "object", "required": ["region"], "properties": { "region": aabb, "fixed": b3 } } },
            "loads": { "type": "array", "minItems": 1, "items": { "type": "object", "required": ["region", "force_n"], "properties": { "region": aabb, "force_n": v3 } } },
            "volume_target": { "type": "number", "exclusiveMinimum": 0, "maximum": 1 },
            "process": process
        },
        "description": "Spatial cahier des charges: design space, supports, loads (N), volume share, process. The grid follows generative::solid::Grid::new."
    });
    let grid = json!({
        "type": "object", "required": ["dims", "voxel_mm", "values"],
        "properties": {
            "dims": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 3, "maxItems": 3 },
            "voxel_mm": { "type": "number" }, "origin": v3,
            "values": { "type": "array", "items": { "type": "number" }, "description": "0..1 per voxel, index i + nx * (j + ny * k)." }
        },
        "description": "Same shape as viaform-smooth DensityGrid."
    });
    let trust = json!({
        "type": "object",
        "properties": {
            "in_domain": { "type": "boolean" }, "confidence": { "type": "number", "minimum": 0, "maximum": 1 },
            "distance": { "type": "number" }, "threshold": { "type": "number" },
            "reasons": { "type": "array", "items": { "type": "string" } }
        }
    });
    let estimate = json!({ "type": "object", "properties": { "value": { "type": "number" }, "low": { "type": "number" }, "high": { "type": "number" }, "log_sd": { "type": "number" } }, "description": "Median and two-sigma band." });
    let field_cfg = json!({
        "type": "object",
        "properties": {
            "base": { "type": "integer", "minimum": 1, "default": 8 },
            "epochs": { "type": "integer", "minimum": 0, "default": 120 },
            "batch": { "type": "integer", "minimum": 1, "default": 8 },
            "learning_rate": { "type": "number", "default": 0.003 },
            "stress_weight": { "type": "number", "default": 0.5 },
            "max_resolution": { "type": "array", "items": { "type": "integer" }, "minItems": 3, "maxItems": 3, "default": [64, 64, 32] }
        }
    });
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        TRAIN: {
            "params": {
                "type": "object", "required": ["store", "out"], "additionalProperties": false,
                "properties": {
                    "store": { "type": "string", "description": "viaform.learn/1 store folder." },
                    "fields": { "type": "string", "description": "Field files folder, default <store>/fields; one viaform.surrogate.field/1 file per record id." },
                    "out": { "type": "string", "description": "Model file to write (viaform.surrogate.model/1)." },
                    "seed": { "type": "integer", "minimum": 0, "default": 1 },
                    "val_share": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.2 },
                    "passed_only": { "type": "boolean", "default": false },
                    "max_gp_points": { "type": "integer", "minimum": 3, "default": 600 },
                    "field": field_cfg
                }
            },
            "result": {
                "type": "object",
                "properties": {
                    "model": { "type": "string" }, "schema": { "const": MODEL_SCHEMA },
                    "examples": { "type": "integer" }, "train": { "type": "integer" }, "validation": { "type": "integer" },
                    "skipped_records": { "type": "integer" }, "rejected_fields": { "type": "array", "items": { "type": "string" } },
                    "scalar": { "type": "boolean" }, "field": { "type": "boolean" },
                    "report": { "type": "object", "description": "Validation metrics against the mean and nearest-neighbour baselines." },
                    "seconds": { "type": "number" }
                }
            }
        },
        PREDICT: {
            "params": {
                "type": "object", "required": ["model"], "additionalProperties": false,
                "properties": {
                    "model": { "type": "string" },
                    "brief": { "type": "object", "description": "viaform.learn/1 Brief; built from the problem when absent." },
                    "settings": { "type": "object", "description": "viaform.learn/1 Settings; engine defaults for the brief when absent." },
                    "problem": problem,
                    "field": { "type": "boolean", "default": true, "description": "Also predict the density (and stress) field." }
                }
            },
            "result": {
                "type": "object",
                "properties": {
                    "schema": { "const": PREDICTION_SCHEMA },
                    "physics_required": { "const": true, "description": "P-D8: the physical solve stays authoritative." },
                    "refused": { "type": "boolean" },
                    "scalars": { "type": ["object", "null"], "propertyNames": { "enum": target_names() }, "additionalProperties": estimate },
                    "scalar_trust": { "oneOf": [trust, { "type": "null" }] },
                    "field": { "type": ["object", "null"], "properties": { "density": grid, "stress_mpa": { "type": ["array", "null"], "items": { "type": "number" } }, "trust": trust } },
                    "field_trust": { "oneOf": [trust, { "type": "null" }] }
                }
            }
        },
        SEED: {
            "params": {
                "type": "object", "required": ["model", "problem"], "additionalProperties": false,
                "properties": {
                    "model": { "type": "string" }, "problem": problem,
                    "rho_min": { "type": "number", "default": 0.001 },
                    "out": { "type": "string", "description": "Also write the grid to this JSON file." }
                }
            },
            "result": {
                "type": "object",
                "properties": {
                    "schema": { "const": SEED_SCHEMA }, "physics_required": { "const": true }, "refused": { "type": "boolean" },
                    "grid": { "oneOf": [grid, { "type": "null" }], "description": "Starting density, mean equal to the volume target." },
                    "volume_fraction": { "type": ["number", "null"] }, "trust": trust
                }
            }
        },
        SYNTH: {
            "params": {
                "type": "object", "required": ["dir"], "additionalProperties": false,
                "properties": {
                    "dir": { "type": "string" }, "count": { "type": "integer", "default": 160 }, "seed": { "type": "integer", "default": 1 },
                    "nelx": { "type": "integer", "default": 32 }, "nely": { "type": "integer", "default": 16 }, "iterations": { "type": "integer", "default": 60 }
                }
            },
            "result": { "type": "object", "properties": { "dir": { "type": "string" }, "records": { "type": "integer" }, "fields": { "type": "string" } } }
        }
    })
}
