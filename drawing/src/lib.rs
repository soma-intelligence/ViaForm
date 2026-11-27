//! Associative 2D drawings of the open design (`viaform-drawing/1`): sheets with a title block,
//! base, projected, isometric, section, detail and partial views with exact hidden lines,
//! dimensions that cite edges by their persistent names, ISO 286 fits, parts lists and balloons,
//! written to PDF and DXF. Each sheet compiles to one paper [`scene::Scene`] that the apps draw as
//! is and that the PDF and DXF writers write as is.
//!
//! The design is read in process from a `solidcraft_engine::Session` ([`source`] is the only file
//! that touches it); SolidCraft's MIT/Apache geometry layer does the exact hidden lines, sheet
//! borders, title block layout, view scales and solid cuts.

pub mod annot;
pub mod bom;
pub mod commands;
pub mod detail;
pub mod dims;
pub mod dims_multi;
pub mod dxf;
pub mod engine;
pub mod error;
pub mod font;
pub mod hidden;
pub mod job;
pub mod model;
pub mod pdf;
pub mod refs;
pub mod scene;
pub mod section;
pub mod sheet;
pub mod source;
pub mod store;
pub mod symbols;
pub mod tolerance;
pub mod views;

pub use commands::commands;
pub use engine::Draw;
pub use error::{DrawError, Result};
pub use model::Drawing;

use serde_json::{Value, json};
use solidcraft_engine::Session;

/// Runs `op` and answers `{"ok": ..}` or `{"error": message, "code": code}`.
pub fn call(d: &mut Draw, cad: Option<&mut Session>, op: &str, p: &Value) -> Value {
    match d.call(cad, op, p) {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e.message, "code": e.code}),
    }
}
