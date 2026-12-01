//! `viaform-scancad`: the Rust core of ViaForm's scan to CAD loop (real-virtual loop 2).
//!
//! * [`package`]: the `.vfscan` package. Its `scan.json` is a `viaform.measure/1` record of kind
//!   `scan` ([`viaform_measure`]); `cad.json` (`viaform.scan/1`) keeps regions, fits,
//!   conversion and the command log for the shared model.
//! * [`scan`]: [`scan::insert`] returns the reference mesh (mm, +Z up) ready for the engine;
//!   [`scan::scale`] imposes a reference length and propagates its uncertainty;
//!   [`scan::align`] sets the frame (resting plane, principal axes, a chosen face, datums);
//!   [`scan::segment`] finds regions.
//! * [`ransac`]: efficient RANSAC for planes, cylinders and spheres, ported from SomaScan.
//! * [`section`]: plane cut of the mesh, chained and fitted into lines, arcs and circles.
//! * [`deviation`] and [`solid`]: scan to primitives distance, and a prismatic solid description
//!   (`viaform.scan.solid/1`) the SolidCraft engine can replay.
//! * [`commands`]: the `scan.*` commands with their JSON schemas.
//!
//! Every length is in millimetres.

#![forbid(unsafe_code)]

pub mod commands;
pub mod deviation;
pub mod geom;
pub mod io;
pub mod mesh;
pub mod package;
pub mod ransac;
pub mod scan;
pub mod schema;
pub mod section;
pub mod solid;
pub mod synth;

pub use commands::{COMMANDS, CommandError, CommandSpec, Session};
pub use geom::V3;
pub use mesh::Mesh;
pub use scan::{InsertOptions, ReferenceMesh, Scan, insert};
