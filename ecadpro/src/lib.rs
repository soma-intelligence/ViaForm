//! `viaform-ecadpro`: pro electronics building blocks for the ViaForm PCB engine.
//!
//! | Module | Does |
//! |---|---|
//! | [`stackup`] | layer stack model (copper, dielectrics, Dk/Df over frequency), validation, fab templates |
//! | [`impedance`] | closed-form line impedance (microstrip, stripline, grounded coplanar, coupled pairs), a 2D field solver, inverse synthesis |
//! | [`diffpair`] | differential pair rules and the check of a routed pair |
//! | [`length`] | electrical length (delay per layer), matched groups, deviation report |
//! | [`meander`] | trombone and sawtooth meanders inside a zone, with spacing and clearance checks |
//! | [`commands`] | the `ecad.*` commands, JSON in and out, each with a published JSON Schema |
//!
//! Units follow `viaform-pcb`: lengths are millimetres at the JSON boundary, layer names are the
//! KiCad ones (`F.Cu`, `In1.Cu`.., `B.Cu`). Geometry here is `f64` millimetres; points the
//! meander generator returns are rounded to whole nanometres so they map exactly onto the PCB
//! engine's integer coordinates. Clean-room: written from published papers and textbooks cited
//! next to each formula, no EDA tool source read.

#![forbid(unsafe_code)]

pub mod commands;
pub mod consts;
pub mod diffpair;
pub mod elliptic;
pub mod geom;
pub mod impedance;
pub mod length;
pub mod meander;
pub mod schema;
pub mod stackup;
