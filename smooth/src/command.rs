//! The `generate.smooth` command: JSON parameters in, JSON report out, with its schema.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use viaform_learn::Smoothing;

use crate::{Aabb, Cleanup, Cost, DensityGrid, Input, Mesh, Method, Metrics, SmoothError, SmoothParams, TaubinReport, io, smooth};

/// Command identifier.
pub const ID: &str = "generate.smooth";
/// Schema tag of the report.
pub const REPORT_SCHEMA: &str = "viaform.smooth/1";

/// Parameters of `generate.smooth`: a grid or a mesh, and how to smooth it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub grid: Option<DensityGrid>,
    #[serde(default)]
    pub mesh: Option<Mesh>,
    #[serde(default)]
    pub method: Method,
    #[serde(default = "default_level")]
    pub level: f64,
    #[serde(default)]
    pub frozen: Vec<Aabb>,
    #[serde(default = "default_density")]
    pub density_g_mm3: f64,
    #[serde(default)]
    pub output: Option<Output>,
    /// Put the smoothed mesh in the report.
    #[serde(default)]
    pub return_mesh: bool,
}

fn default_level() -> f64 {
    0.5
}

fn default_density() -> f64 {
    SmoothParams::default().density_g_mm3
}

/// Where to write the smoothed mesh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub path: PathBuf,
    /// `stl` or `3mf`; from the path's extension when left out.
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

/// A file written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Written {
    pub path: PathBuf,
    pub format: String,
    pub bytes: usize,
}

/// The result of `generate.smooth`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Always [`REPORT_SCHEMA`].
    pub schema: String,
    /// `taubin` or `surface`.
    pub method: String,
    pub before: Metrics,
    pub after: Metrics,
    pub cost: Cost,
    pub cleanup: Option<Cleanup>,
    pub taubin: Option<TaubinReport>,
    /// The smoothing as `viaform-learn` records it.
    pub smoothing: Smoothing,
    pub written: Option<Written>,
    pub mesh: Option<Mesh>,
}

/// Runs `generate.smooth` on typed parameters.
pub fn run(req: &Request) -> Result<Report, SmoothError> {
    let input = match (&req.grid, &req.mesh) {
        (Some(g), None) => Input::Grid(g),
        (None, Some(m)) => Input::Mesh(m),
        (Some(_), Some(_)) => return Err(SmoothError::Input("give a grid or a mesh, not both".into())),
        (None, None) => return Err(SmoothError::Input("give a grid or a mesh".into())),
    };
    let params = SmoothParams { method: req.method.clone(), level: req.level, frozen: req.frozen.clone(), density_g_mm3: req.density_g_mm3 };
    let out = smooth(input, &params)?;
    let written = match &req.output {
        Some(o) => {
            let format = o.format.clone().unwrap_or_else(|| io::format_of(&o.path)).to_ascii_lowercase();
            let name = o.name.clone().unwrap_or_else(|| "smoothed part".into());
            let bytes = io::write(&out.smoothed, &format, &name, &o.path)?;
            Some(Written { path: o.path.clone(), format, bytes })
        }
        None => None,
    };
    Ok(Report {
        schema: REPORT_SCHEMA.into(),
        method: match req.method {
            Method::Taubin(_) => "taubin".into(),
            Method::Surface(_) => "surface".into(),
        },
        before: out.before,
        after: out.after,
        cost: out.cost,
        cleanup: out.cleanup,
        taubin: out.taubin,
        smoothing: out.smoothing,
        written,
        mesh: req.return_mesh.then_some(out.smoothed),
    })
}

/// Runs command `id` on JSON parameters: `generate.smooth`, and `generate.smooth.schema`
/// (its schema).
pub fn dispatch(id: &str, params: &Value) -> Result<Value, String> {
    match id {
        ID => {
            let req: Request = serde_json::from_value(params.clone()).map_err(|e| format!("bad parameters for {ID}: {e}"))?;
            let report = run(&req).map_err(|e| e.to_string())?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "generate.smooth.schema" => Ok(schema()),
        other => Err(format!("unknown command {other:?}")),
    }
}

/// JSON Schema (draft 2020-12) of the parameters and of the result.
pub fn schema() -> Value {
    let v3 = json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let aabb = json!({
        "type": "object", "additionalProperties": false, "required": ["min", "max"],
        "properties": { "min": v3, "max": v3 },
        "description": "Axis-aligned box, world mm; vertices inside are frozen (support and load faces)."
    });
    let mesh = json!({
        "type": "object", "required": ["positions", "triangles"],
        "properties": {
            "positions": { "type": "array", "items": v3, "description": "Vertex positions, mm." },
            "triangles": { "type": "array", "items": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "minItems": 3, "maxItems": 3 }, "description": "Counter-clockwise seen from outside." }
        }
    });
    let grid = json!({
        "type": "object", "required": ["dims", "voxel_mm", "values"],
        "properties": {
            "dims": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 3, "maxItems": 3 },
            "voxel_mm": { "type": "number", "exclusiveMinimum": 0 },
            "origin": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "default": [0, 0, 0], "description": "Corner of the grid, mm." },
            "values": { "type": "array", "items": { "type": "number" }, "description": "Density 0..1 per voxel, index i + nx * (j + ny * k)." }
        }
    });
    let taubin = json!({
        "type": "object", "required": ["kind"],
        "properties": {
            "kind": { "const": "taubin" },
            "passes": { "type": "integer", "minimum": 0, "maximum": 10000, "default": 12 },
            "lambda": { "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1, "default": 0.5 },
            "mu": { "type": "number", "exclusiveMinimum": -1, "exclusiveMaximum": 0, "default": -0.53 },
            "feature_angle_deg": { "type": ["number", "null"], "exclusiveMinimum": 0, "exclusiveMaximum": 180, "default": null, "description": "Edges whose faces turn by more are creases." },
            "preserve_volume": { "type": "boolean", "default": true }
        }
    });
    let surface = json!({
        "type": "object", "required": ["kind"],
        "properties": {
            "kind": { "const": "surface" },
            "sigma_voxels": { "type": "number", "minimum": 0, "maximum": 8, "default": 1.0 },
            "min_thickness_mm": { "type": ["number", "null"], "minimum": 0, "default": null },
            "island_share": { "type": "number", "minimum": 0, "exclusiveMaximum": 1, "default": 0.01 },
            "min_island_voxels": { "type": "integer", "minimum": 0, "default": 8 },
            "max_hole_mm3": { "type": ["number", "null"], "minimum": 0, "default": null, "description": "Null: 8 voxels." },
            "post_passes": { "type": "integer", "minimum": 0, "maximum": 1000, "default": 0 },
            "preserve_volume": { "type": "boolean", "default": true }
        }
    });
    let topology = json!({
        "type": "object",
        "properties": {
            "open_edges": { "type": "integer" }, "nonmanifold_edges": { "type": "integer" }, "misoriented_edges": { "type": "integer" },
            "nonmanifold_vertices": { "type": "integer" }, "degenerate_triangles": { "type": "integer" },
            "shells": { "type": "integer" }, "bodies": { "type": "integer" }, "cavities": { "type": "integer" }, "watertight": { "type": "boolean" }
        }
    });
    let metrics = json!({
        "type": "object",
        "properties": {
            "vertices": { "type": "integer" }, "triangles": { "type": "integer" },
            "volume_mm3": { "type": "number" }, "mass_g": { "type": "number" }, "area_mm2": { "type": "number" },
            "min_thickness_mm": { "type": ["number", "null"], "description": "Wall 99 % of the surface reaches." },
            "min_thickness_abs_mm": { "type": ["number", "null"] },
            "quality": { "type": "object", "properties": { "min": { "type": "number" }, "mean": { "type": "number" }, "poor_share": { "type": "number" } } },
            "topology": topology,
            "bounds_min": v3, "bounds_max": v3
        }
    });
    json!({
        "id": ID,
        "title": "Smooth generated part",
        "params": {
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object", "additionalProperties": false,
            "oneOf": [{ "required": ["grid"] }, { "required": ["mesh"] }],
            "properties": {
                "grid": grid,
                "mesh": mesh,
                "method": { "oneOf": [taubin, surface], "default": { "kind": "taubin" } },
                "level": { "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1, "default": 0.5 },
                "frozen": { "type": "array", "items": aabb, "default": [] },
                "density_g_mm3": { "type": "number", "minimum": 0, "default": 0.0027 },
                "output": {
                    "type": "object", "additionalProperties": false, "required": ["path"],
                    "properties": { "path": { "type": "string" }, "format": { "enum": ["stl", "3mf"] }, "name": { "type": "string" } }
                },
                "return_mesh": { "type": "boolean", "default": false }
            }
        },
        "result": {
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "required": ["schema", "method", "before", "after", "cost", "smoothing"],
            "properties": {
                "schema": { "const": REPORT_SCHEMA },
                "method": { "enum": ["taubin", "surface"] },
                "before": metrics, "after": metrics,
                "cost": {
                    "type": "object",
                    "properties": {
                        "volume_change_pct": { "type": "number" }, "mass_change_g": { "type": "number" }, "area_change_pct": { "type": "number" },
                        "max_deviation_mm": { "type": "number" }, "mean_deviation_mm": { "type": "number" },
                        "min_thickness_change_mm": { "type": ["number", "null"] }, "watertight": { "type": "boolean" }
                    }
                },
                "cleanup": { "type": ["object", "null"] },
                "taubin": { "type": ["object", "null"] },
                "smoothing": { "type": "object", "required": ["kind"], "description": "viaform-learn Smoothing: taubin {passes, lambda, mu} or surface {tolerance_mm}." },
                "written": { "type": ["object", "null"], "properties": { "path": { "type": "string" }, "format": { "type": "string" }, "bytes": { "type": "integer" } } },
                "mesh": { "oneOf": [mesh, { "type": "null" }] }
            }
        }
    })
}
