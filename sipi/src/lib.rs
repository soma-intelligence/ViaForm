//! ViaForm signal and power integrity.
//!
//! * [`tline`]: lossy lines with frequency-dependent RLGC (skin effect with roughness, causal
//!   Djordjevic-Sarkar dielectric) and coupled pairs by even and odd modes.
//! * [`sparams`] and [`touchstone`]: S parameters, conversions to Z, Y, ABCD and T, cascade,
//!   mixed mode, passivity and reciprocity; Touchstone `.sNp` read and write.
//! * [`transient`]: driver (resistive or simplified IBIS), lossless segments and termination
//!   in the time domain; reflections, step summary, TDR impedance.
//! * [`channel`]: lossy channels and S-parameter blocks to the time domain by inverse FFT,
//!   causality measure, convolution.
//! * [`eye`]: PRBS patterns, eye synthesis and measurement.
//! * [`pdn`]: PDN impedance, target impedance, decoupling choice, DC drop of a plane.
//! * [`rules`]: high-speed budget checks with DRC findings.
//! * [`commands`]: the `si.*` and `pi.*` commands with JSON Schemas.
//! * [`render`]: SVG and PNG plots.
//!
//! Line parameters (impedance, delay, losses) are inputs: a stackup solver supplies them.
//! Written clean-room from textbook formulas and published format descriptions.

#![forbid(unsafe_code)]

pub mod channel;
pub mod commands;
pub mod eye;
pub mod math;
pub mod pdn;
pub mod render;
pub mod rules;
pub mod sparams;
pub mod tline;
pub mod touchstone;
pub mod transient;

pub use commands::{CommandSpec, commands, run, to_json};
