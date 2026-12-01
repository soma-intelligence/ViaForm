//! ViaForm surrogates for the generative engine (pro roadmap, learning pillar: tier 2 learned
//! starting shape, tier 3 sub-second field prediction).
//!
//! - [`dataset`]: examples from a `viaform.learn/1` store plus field files, deterministic split;
//! - [`problem`]: the spatial cahier des charges and its grid encoding;
//! - [`gp`]: scalar surrogate (mass, compliance, worst stress) with uncertainty;
//! - [`nn`], [`field`]: a small CPU U-Net for the density and stress fields, and the seed;
//! - [`domain`]: the guard that refuses queries outside the training data;
//! - [`eval`]: validation metrics against mean and nearest-neighbour baselines;
//! - [`model`]: the versioned model file; [`command`]: JSON commands; [`synth`]: test data.
//!
//! Rule P-D8: a surrogate never replaces the final physical calculation.

#![forbid(unsafe_code)]
#![allow(clippy::needless_range_loop)]

pub mod command;
pub mod dataset;
pub mod domain;
pub mod eval;
pub mod features;
pub mod field;
pub mod gp;
pub mod linalg;
pub mod model;
pub mod nn;
pub mod problem;
pub mod rng;
pub mod synth;

pub use dataset::{Dataset, Example, FIELD_SCHEMA, FieldFile};
pub use domain::{Domain, Trust};
pub use field::{FieldConfig, FieldModel};
pub use model::{MODEL_SCHEMA, Prediction, Query, Seed, SurrogateModel, Target, TrainOptions};
pub use problem::{Aabb, DensityGrid, Load, PROBLEM_SCHEMA, Problem, Support};
