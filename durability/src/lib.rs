//! ViaForm durability (palier 2 of the pro roadmap, simulation): fatigue, a nonlinear material
//! reference solver and multibody motion studies.
//!
//! Units. Fatigue and the nonlinear solver use MPa, mm and N, like `generative/` (stresses in
//! Voigt order `xx yy zz xy yz zx`, engineering shears). Motion studies use SI (m, kg, s, N,
//! N m), like `phys/`. [`fatigue::history::LoadHistory`] is the bridge: a motion study exports
//! joint wrenches as load channels, a linear stress solve gives the stress per unit load, and
//! superposition gives the stress history that fatigue counts.
//!
//! - [`fatigue`]: S-N curves (Basquin, Shigley construction), material presets with sources,
//!   mean stress corrections (Goodman, Gerber, Soderberg, SWT), Marin factors, rainflow
//!   (ASTM E1049), Miner, life and fatigue safety factor, signed von Mises and critical plane.
//! - [`nonlinear`]: bar and plane stress plate (Q4, Q8) finite elements with J2 plasticity and
//!   isotropic hardening, Newton-Raphson under load control, penalty contact on a rigid plane.
//! - [`motion`]: rigid bodies, revolute, prismatic and spherical joints, imposed motion laws,
//!   index-1 Lagrange multiplier formulation with Baumgarte stabilisation, implicit trapezoidal
//!   integration, joint reactions, motor effort, load export.
//! - [`commands`]: `durability.*` and `motion.*` JSON commands, each checked against its schema.

#![forbid(unsafe_code)]
// Dense numerical kernels index several arrays with the same loop counter on purpose.
#![allow(clippy::needless_range_loop)]

pub mod commands;
pub mod fatigue;
pub mod linalg;
pub mod motion;
pub mod nonlinear;
pub mod schema;
