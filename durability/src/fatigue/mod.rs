//! Fatigue: S-N curves, materials, Marin factors, mean stress corrections, rainflow counting,
//! Miner damage, multiaxial reduction and whole studies. MPa.

pub mod damage;
pub mod history;
pub mod marin;
pub mod material;
pub mod mean;
pub mod multiaxial;
pub mod rainflow;
pub mod sn;
pub mod study;

pub use damage::{CycleDamage, DamageModel};
pub use history::{LoadHistory, StressHistory, UnitStress, WrenchSeries, superpose};
pub use marin::{MarinFactors, MarinInput};
pub use material::{Family, FatigueMaterial};
pub use mean::MeanCorrection;
pub use rainflow::{Cycle, rainflow};
pub use sn::{KneeRule, SnCurve};
pub use study::{FatigueReport, FatigueStudy, MaterialSpec, Reduction, StressInput};
