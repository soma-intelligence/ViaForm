//! HandKit simulation, training and software in the loop (handkit/SPEC.md, workstream 3).
//!
//! - [`spec`]: SPEC numbers (and the CAD workstream's `handkit/spec.json` when present).
//! - [`cad`]: the CAD hand (joints, masses, inertias, collision hulls from the part STLs).
//! - [`model`]: the kin + phys model of the hand on its stand, and the balls.
//! - [`validate`]: ROM sweep, thumb opposition, fingertip force, close time, ball rebound.

pub mod cad;
pub mod catch;
pub mod model;
pub mod net;
pub mod throw;
pub mod train;
pub mod trained;
pub mod trained_gen;
pub mod spec;
pub mod validate;
pub mod sil;
#[cfg(feature = "mujoco")]
pub mod mj;
pub mod eval;

/// Repository root (two levels above this crate).
pub fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("repo root")
}
