//! `viaform-inspect`: loop 3 of the real-to-virtual pillar, inspect the made part.
//!
//! The part comes off the printer; the user scans it or measures it with a caliper. This crate
//! imports the scan in millimetres, fixes its scale with reference spheres, registers it on the
//! design with a rigid point-to-plane ICP (never a scale), maps the signed deviation on the design
//! vertices, fits features, and says conforming, nonconforming or indeterminate for every
//! tolerance under the ISO 14253-1 guard band. Each check feeds the machine + material + settings
//! profile, whose compensation (`scale`, `scale_holes`) pre-compensates the next print through
//! slicer settings or a pre-compensated mesh written to a 3MF.
//!
//! Every action is a command with a JSON Schema ([`commands`]), run by [`Session::call`]; the
//! record it produces is a validated `viaform.measure/1` [`viaform_measure::MeasureRecord`].
//!
//! Units: millimetres and degrees, design frame, Z up.

#![forbid(unsafe_code)]
// Small fixed-size linear algebra reads better with explicit indices.
#![allow(clippy::needless_range_loop)]

pub mod align;
pub mod artifact;
pub mod commands;
pub mod deviation;
pub mod fit;
pub mod geom;
pub mod grid;
pub mod io;
pub mod mesh;
pub mod profile;
mod record;
mod report;
pub mod schema;
pub mod session;
pub mod spheres;
pub mod synth;
pub mod threemf;

pub use commands::{Command, commands};
pub use session::{InspectError, Session};
