//! Simulated hub and converters, for tests and for the apps before hardware exists (E0).

pub mod hub;
pub mod rng;
pub mod sensors;

pub use hub::{SimChannel, SimHub};
pub use sensors::{Model, Signal};
