//! HandKit carrier board: the electronics of the HandKit robotic hand, drawn with viaform-pcb.
//!
//! `cargo run --release -p handkit-pcb` rebuilds everything under `docs/handkit/pcb`.

pub mod design;
pub mod export;
pub mod gcheck;
pub mod parts;
pub mod render;
pub mod silk;
pub mod step;
pub mod wiring;
pub mod zipw;
