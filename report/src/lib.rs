//! viaform-report: automatic technical documentation for any ViaForm project.
//!
//! Given an assembly (meshes placed in links, optional joints, optional sim, FEA and BOM files)
//! it generates, with no project-specific code: orthographic views with dimensions and title
//! blocks, section views, an exploded view with balloons and a parts table, assembly steps from
//! a disassembly planner, BOM and print plates, ROM sweeps, stress maps, sim charts, photoreal
//! stills and films (Blender backend), one PDF dossier and an index.json of every file and
//! check. See docs/report/README.md.

pub mod bvh;
pub mod image;
pub mod math;
pub mod mesh;
pub mod model;

pub mod canvas;
pub mod chart;
pub mod pdf;
pub mod sheet;

pub mod raster;
pub mod section;
pub mod sha256;
pub mod views;

pub mod checks;
pub mod plan;

pub mod photo;

pub mod camera;
pub mod config;
pub mod dossier;
pub mod exact;

pub use config::Config;
pub use dossier::{generate, Report, SCHEMA};
