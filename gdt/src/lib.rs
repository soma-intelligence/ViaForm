//! `viaform-gdt`: tier 2 of ViaForm pro, GD&T and tolerances on the model (MBD).
//!
//! - [`iso286`]: ISO 286-1 limits and fits (IT grades, fundamental deviations, H7/g6...).
//! - [`model`]: toleranced dimensions, datum features, feature control frames after
//!   ASME Y14.5-2018 and ISO 1101, each attached to a model entity by its persistent name.
//! - [`validate`]: semantic checks (symbol against entity, datums required or forbidden,
//!   modifiers) with clear messages.
//! - [`evaluate`]: a geometric tolerance judged on measured points (flatness, cylindricity,
//!   position with MMC bonus, surface profile), least squares or minimum zone, with a three-state
//!   ISO 14253-1 verdict whose characteristic reads as a `viaform.measure/1` characteristic, the
//!   one `viaform-inspect` judges.
//! - [`stackup`]: 1D and linearised 3D tolerance chains, worst case, RSS, Monte Carlo,
//!   contributions, estimated nonconforming rate.
//!
//! Every action is a command with a JSON Schema ([`commands`]), run by [`Session::call`].
//! Units: millimetres and degrees.

#![forbid(unsafe_code)]
// Small fixed-size linear algebra reads better with explicit indices.
#![allow(clippy::needless_range_loop)]

pub mod commands;
pub mod evaluate;
pub mod geom;
pub mod iso286;
pub mod model;
pub mod schema;
pub mod session;
pub mod stackup;
pub mod validate;
pub mod verdict;

pub use commands::{Command, commands};
pub use session::{GdtError, Session};
