//! `viaform-router`: interactive PCB routing for ViaForm.
//!
//! | Module | Does |
//! |---|---|
//! | [`model`] | board, layers, nets and classes, segments, arcs, vias, pads, keep-outs, grid index |
//! | [`shape`] | capsule, arc and polygon shapes with exact distances |
//! | [`view`] | copy-on-write view of a board and collision queries |
//! | [`drc`] | internal clearance check |
//! | [`walk`] | walkaround: shortest 45 degree path around obstacles |
//! | [`shove`] | push and shove of lines and vias, chained, with rollback |
//! | [`smooth`] | corner and detour optimisation |
//! | [`pair`] | differential pair heads and the `viaform-ecadpro` pair check |
//! | [`tune`] | interactive length tuning with `viaform-ecadpro` meanders |
//! | [`router`] | sessions (`start`, `move`, `via`, `commit`, `cancel`), undo by snapshots |
//! | [`commands`] | `route.*` commands with JSON Schemas |
//! | [`svg`] | board pictures |
//!
//! Units follow `viaform-pcb`: integer nanometres inside, millimetres and KiCad layer names at
//! the JSON boundary. Same inputs, same outputs: ordered maps only, no randomness, no clocks.
//! Clean-room: written from public descriptions of interactive routers (walkaround, segment
//! shove, hugging) and textbook geometry; no EDA router source was read.

#![forbid(unsafe_code)]

pub mod commands;
pub mod demo;
pub mod drc;
pub mod geom;
pub mod line;
pub mod model;
pub mod pair;
pub mod router;
pub mod shape;
pub mod shove;
pub mod smooth;
pub mod svg;
pub mod tune;
pub mod view;
pub mod walk;
