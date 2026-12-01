//! ViaForm CAM (`viaform-cam`): 2.5-axis and 3-axis toolpaths, a heightmap machining
//! simulation and G-code post-processors.
//!
//! Units are millimetres, mm/min and rev/min. The tool axis is +Z, a 3-axis machine cutting from
//! the top, the same model as the milling `tool_access` check of the generative crate (one tool
//! axis, faces turned down out of reach). A toolpath position is the tool tip (its lowest point)
//! on the tool axis.
//!
//! - [`geom`]: points, profiles (polygons with holes) and polygon offsets.
//! - [`tool`]: tool library, materials, spindle speed and feed.
//! - [`path`]: moves, toolpaths, programs and the time estimate.
//! - [`ops2d`]: facing, pocket, contour, drilling, chamfer.
//! - [`mesh`] and [`ops3d`]: drop cutter on a triangle mesh, Z-level roughing, raster finishing.
//! - [`sim`]: material removal on a heightmap, collisions, remaining material.
//! - [`post`]: G-code posts (GRBL, Fanuc-like) with arc fitting.
//! - [`commands`]: `cam.*` commands with JSON schemas.
//! - [`image`]: PNG and SVG previews.
#![forbid(unsafe_code)]

pub mod commands;
pub mod geom;
pub mod image;
pub mod mesh;
pub mod ops2d;
pub mod ops3d;
pub mod path;
pub mod post;
pub mod sim;
pub mod tool;

use std::fmt;

/// Error of a CAM call.
#[derive(Debug, Clone, PartialEq)]
pub enum CamError {
    /// The input is wrong (bad numbers, empty profile, wrong tool for the operation).
    Invalid(String),
    /// The request is valid but not supported (a post without cutter compensation, say).
    Unsupported(String),
}

impl fmt::Display for CamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CamError::Invalid(m) => write!(f, "invalid input: {m}"),
            CamError::Unsupported(m) => write!(f, "unsupported: {m}"),
        }
    }
}

impl std::error::Error for CamError {}

/// Result of a CAM call.
pub type Result<T> = std::result::Result<T, CamError>;

pub(crate) fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(CamError::Invalid(msg.into()))
}

pub(crate) fn finite(name: &str, v: f64) -> Result<()> {
    if v.is_finite() {
        Ok(())
    } else {
        invalid(format!("{name} must be a finite number"))
    }
}

pub(crate) fn positive(name: &str, v: f64) -> Result<()> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        invalid(format!("{name} must be a positive number"))
    }
}

pub(crate) fn non_negative(name: &str, v: f64) -> Result<()> {
    if v.is_finite() && v >= 0.0 {
        Ok(())
    } else {
        invalid(format!("{name} must be zero or more"))
    }
}
