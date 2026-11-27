//! Motion studies: a mechanism described in JSON (rigid bodies, revolute, prismatic and
//! spherical joints, motors with imposed laws), simulated as constrained multibody dynamics.
//! Outputs positions, velocities, joint reactions, motor effort, energy, and the load history
//! of any joint for fatigue. SI units.

pub mod model;
pub mod sim;

pub use model::{BodySpec, JointKind, JointSpec, Law, Mechanism, MotionOptions, MotorSpec};
pub use sim::{BodyTrace, JointTrace, MotionResult, MotorTrace, Side, simulate};
