//! `viaform-testlab`: the physical test that recalibrates the simulation (real-to-virtual loop 1).
//!
//! * [`signal`]: tap recordings (WAV) to natural frequencies and damping ratios, with hit
//!   detection, quality checks and averaging over hits (design step E1).
//! * [`update`]: model updating by Levenberg-Marquardt with a Laplace approximation of the
//!   uncertainty, on any model behind [`update::ForwardModel`]; analytical beams built in
//!   (design step E2).
//! * [`commands`]: `test.ingest`, `test.identify`, `test.calibrate`, `test.apply`, `test.record`
//!   as JSON in, JSON out, each with a JSON Schema.
//! * [`record`]: `viaform.measure/1` records (`modal_test`, `deflection_test`).
//!
//! Design: `docs/research/real-virtual/1-test-recale-simulation.md`.

#![forbid(unsafe_code)]

pub mod astm;
pub mod commands;
pub mod linalg;
pub mod lm;
pub mod record;
pub mod schema;
pub mod signal;
pub mod update;
