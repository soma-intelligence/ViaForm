//! ViaForm smoothing step (roadmap pillar P-D7, tier 1): from the lumpy result of topology
//! optimisation to a clean part, and what the smoothing cost.
//!
//! - Level 1, [`taubin`]: Taubin mesh smoothing (shrink `lambda`, inflate `mu`) that keeps the
//!   volume, follows sharp edges and never moves frozen vertices (support and load faces).
//! - Level 2, [`surface`]: a continuous surface from the densities. The solid is cleaned (small
//!   islands dropped, small cavities filled), turned into a signed distance field, filtered,
//!   thickened where a member is thinner than the minimum, and meshed by marching tetrahedra
//!   (the marching cubes family, watertight by construction).
//! - [`measure`]: volume, mass, area, thinnest wall, gap between raw and smoothed meshes,
//!   triangle quality and watertightness, before and after; [`judges`] hands them to the
//!   `viaform-learn` judges.
//! - [`io`]: binary STL and a plain 3MF; [`command`]: the `generate.smooth` command and its
//!   JSON schema.

#![forbid(unsafe_code)]
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

pub mod command;
mod extract;
pub mod grid;
pub mod io;
pub mod judges;
pub mod measure;
pub mod mesh;
pub mod surface;
pub mod synth;
pub mod taubin;

use serde::{Deserialize, Serialize};
use viaform_learn::Smoothing;

pub use grid::DensityGrid;
pub use measure::{Cost, Metrics, Quality};
pub use mesh::{Mesh, Topology};
pub use surface::{Cleanup, SurfaceParams};
pub use taubin::{TaubinParams, TaubinReport};

/// Why smoothing could not run, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmoothError {
    /// The grid, the mesh or the parameters are not usable.
    Input(String),
    /// Writing a file failed.
    Io(String),
}

impl std::fmt::Display for SmoothError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SmoothError::Input(m) => write!(f, "invalid input: {m}"),
            SmoothError::Io(m) => write!(f, "write failed: {m}"),
        }
    }
}

impl std::error::Error for SmoothError {}

/// An axis-aligned box, world mm. Vertices (and, at level 2, voxels) inside a frozen box are
/// not moved: the faces the part is held by and loaded through stay where the study put them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Self { min, max }
    }

    pub fn contains(&self, p: [f64; 3]) -> bool {
        (0..3).all(|a| p[a] >= self.min[a] && p[a] <= self.max[a])
    }

    /// Distance from `p` to the box, 0 inside.
    pub fn distance(&self, p: [f64; 3]) -> f64 {
        let d: [f64; 3] = std::array::from_fn(|a| (self.min[a] - p[a]).max(p[a] - self.max[a]).max(0.0));
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }
}

/// Which level of smoothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Method {
    /// Level 1: Taubin smoothing of the mesh.
    Taubin(TaubinParams),
    /// Level 2: continuous surface from a filtered signed distance field (grid input only).
    Surface(SurfaceParams),
}

impl Default for Method {
    fn default() -> Self {
        Method::Taubin(TaubinParams::default())
    }
}

/// Everything [`smooth`] needs besides the input.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmoothParams {
    pub method: Method,
    /// Density threshold that makes a voxel solid (grid input), 0..1.
    pub level: f64,
    pub frozen: Vec<Aabb>,
    /// Material density, g/mm³ (`viaform_learn::mirror::Material::density_g_mm3`); default
    /// 6061 aluminium, as the learning store's default material.
    pub density_g_mm3: f64,
}

impl Default for SmoothParams {
    fn default() -> Self {
        Self { method: Method::default(), level: 0.5, frozen: Vec::new(), density_g_mm3: 2.7e-3 }
    }
}

/// What to smooth.
#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    /// Densities from the optimiser.
    Grid(&'a DensityGrid),
    /// A triangle mesh (level 1 only).
    Mesh(&'a Mesh),
}

/// The smoothed part, the raw one, and what the smoothing cost.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// The surface before smoothing: the given mesh, or the grid's surface at `level`.
    pub raw: Mesh,
    pub smoothed: Mesh,
    /// Vertices of `smoothed` inside a frozen box.
    pub frozen_vertices: Vec<bool>,
    pub before: Metrics,
    pub after: Metrics,
    pub cost: Cost,
    /// Level 2 only: islands, cavities and thin members dealt with.
    pub cleanup: Option<Cleanup>,
    /// Level 1 only: creases, corners and frozen vertices.
    pub taubin: Option<TaubinReport>,
    /// The smoothing as the learning store records it.
    pub smoothing: Smoothing,
}

/// The closed surface of `grid ≥ level`, unsmoothed (marching tetrahedra on the voxel centres,
/// the grid padded with empty voxels so the surface closes on the design space's walls).
pub fn raw_surface(grid: &DensityGrid, level: f64) -> Result<Mesh, SmoothError> {
    grid.validate()?;
    if !level.is_finite() {
        return Err(SmoothError::Input("level is not a number".into()));
    }
    Ok(surface::raw(grid, level, 1))
}

/// Which vertices of `mesh` lie in one of `boxes`.
pub fn frozen_mask(mesh: &Mesh, boxes: &[Aabb]) -> Vec<bool> {
    mesh.positions.iter().map(|&p| boxes.iter().any(|b| b.contains(p))).collect()
}

/// Smooths `input`, measures before and after.
pub fn smooth(input: Input, params: &SmoothParams) -> Result<Outcome, SmoothError> {
    if !(params.density_g_mm3.is_finite() && params.density_g_mm3 >= 0.0) {
        return Err(SmoothError::Input("density_g_mm3 must be a number at or over 0".into()));
    }
    if !(params.level.is_finite() && params.level > 0.0 && params.level < 1.0) {
        return Err(SmoothError::Input("level must lie strictly between 0 and 1".into()));
    }
    let raw = match input {
        Input::Grid(g) => raw_surface(g, params.level)?,
        Input::Mesh(m) => {
            m.validate()?;
            m.clone()
        }
    };
    if raw.triangles.is_empty() {
        return Err(SmoothError::Input("no material: the surface is empty".into()));
    }
    let (smoothed, frozen_vertices, cleanup, taubin, reference) = match (&params.method, input) {
        (Method::Taubin(p), _) => {
            p.validate()?;
            let mut m = raw.clone();
            let frozen = frozen_mask(&m, &params.frozen);
            let report = taubin::taubin(&mut m, p, &frozen, &[]);
            (m, frozen, None, Some(report), None)
        }
        (Method::Surface(p), Input::Grid(g)) => {
            p.validate()?;
            let (m, cleanup, reference) = surface::surface(g, params.level, p, &params.frozen)?;
            let frozen = frozen_mask(&m, &params.frozen);
            (m, frozen, Some(cleanup), None, Some(reference))
        }
        (Method::Surface(_), Input::Mesh(_)) => {
            return Err(SmoothError::Input("the surface method needs a density grid, not a mesh".into()));
        }
    };
    let before = measure::metrics(&raw, params.density_g_mm3);
    let after = measure::metrics(&smoothed, params.density_g_mm3);
    // Level 2 measures the gap from the cleaned solid: a dropped island or a filled pinhole is
    // reported in `cleanup`, not as smoothing deviation.
    let cost = measure::cost(reference.as_ref().unwrap_or(&raw), &smoothed, &before, &after);
    let smoothing = match &params.method {
        Method::Taubin(p) => p.to_learn(),
        Method::Surface(_) => Smoothing::Surface { tolerance_mm: cost.max_deviation_mm },
    };
    Ok(Outcome { raw, smoothed, frozen_vertices, before, after, cost, cleanup, taubin, smoothing })
}
