//! Nonlinear material reference solver: 1D bar and plane stress plate with J2 plasticity,
//! Newton-Raphson under load control, penalty contact against a rigid plane. Small and dense
//! on purpose: it is the validation reference for the future 3D nonlinear solver, not a
//! production solver.

pub mod bar;
pub mod material;
pub mod plate;
pub mod solver;

use serde::{Deserialize, Serialize};

pub use bar::BarModel;
pub use material::{J2Material, PointState};
pub use plate::{ElementKind, GaussStress, PlateModel};
pub use solver::{NewtonOptions, Solution, StepRecord, Structure, solve_nonlinear};

/// A dof to follow along the load path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Monitor {
    pub node: usize,
    /// `x` or `y` (a bar has `x` only).
    #[serde(default = "x_dof")]
    pub dof: plate::Dof,
}

fn x_dof() -> plate::Dof {
    plate::Dof::X
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NonlinearModel {
    Bar(BarModel),
    Plate(PlateModel),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NonlinearStudy {
    pub model: NonlinearModel,
    #[serde(default)]
    pub options: NewtonOptions,
    #[serde(default)]
    pub monitor: Vec<Monitor>,
}

/// One point of the load path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathPoint {
    pub lambda: f64,
    pub iterations: usize,
    pub residual: f64,
    /// Displacement of each monitored dof, mm.
    pub u: Vec<f64>,
    /// Internal force at each monitored dof (reaction if supported), N.
    pub force: Vec<f64>,
    /// Sum of reactions over supported dofs, per direction `[x, y]`, N.
    pub reaction: [f64; 2],
    pub contact_active: usize,
    pub contact_force: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NonlinearReport {
    pub converged: bool,
    pub lambda: f64,
    pub message: String,
    pub path: Vec<PathPoint>,
    /// Final displacements, per node `[ux, uy]` (bar: `uy = 0`).
    pub displacement: Vec<[f64; 2]>,
    /// Final stresses: per element (bar, `stress[0]` axial) or per Gauss point (plate).
    pub stresses: Vec<GaussStress>,
    pub max_von_mises: f64,
    pub max_plastic_strain: f64,
    pub plastic_points: usize,
}

impl NonlinearStudy {
    pub fn run(&self) -> Result<NonlinearReport, String> {
        let (s, dofs_per_node): (&dyn Structure, usize) = match &self.model {
            NonlinearModel::Bar(b) => {
                b.check()?;
                (b, 1)
            }
            NonlinearModel::Plate(p) => {
                p.check()?;
                (p, 2)
            }
        };
        let nnodes = s.ndof() / dofs_per_node;
        let mon: Vec<usize> = self
            .monitor
            .iter()
            .map(|m| {
                let d = if m.dof == plate::Dof::X { 0 } else { 1 };
                if m.node >= nnodes || d >= dofs_per_node {
                    Err(format!("monitor: node {} dof {:?} does not exist", m.node, m.dof))
                } else {
                    Ok(dofs_per_node * m.node + d)
                }
            })
            .collect::<Result<_, _>>()?;
        let fixed: Vec<usize> = s.fixed().iter().map(|f| f.0).collect();
        let sol = solve_nonlinear(s, &self.options)?;
        let path = sol
            .steps
            .iter()
            .map(|r| {
                let mut reaction = [0.0; 2];
                for &d in &fixed {
                    reaction[d % dofs_per_node] += r.f_int[d];
                }
                PathPoint {
                    lambda: r.lambda,
                    iterations: r.iterations,
                    residual: r.residual,
                    u: mon.iter().map(|&d| r.u[d]).collect(),
                    force: mon.iter().map(|&d| r.f_int[d]).collect(),
                    reaction,
                    contact_active: r.contact_active,
                    contact_force: r.contact_force,
                }
            })
            .collect();
        let u = sol.steps.last().map(|r| r.u.clone()).unwrap_or_else(|| vec![0.0; s.ndof()]);
        let displacement: Vec<[f64; 2]> = (0..nnodes).map(|i| if dofs_per_node == 1 { [u[i], 0.0] } else { [u[2 * i], u[2 * i + 1]] }).collect();
        let stresses = match &self.model {
            NonlinearModel::Bar(b) => b
                .element_fields(&u, &sol.states)
                .iter()
                .enumerate()
                .map(|(i, &(_, sig))| {
                    let [a, c] = b.elements[i].nodes;
                    GaussStress { element: i, at: [0.5 * (b.nodes[a] + b.nodes[c]), 0.0], stress: [sig, 0.0, 0.0], von_mises: sig.abs(), alpha: sol.states[i].alpha }
                })
                .collect(),
            NonlinearModel::Plate(p) => p.gauss_stresses(&u, &sol.states)?,
        };
        Ok(NonlinearReport {
            converged: sol.converged,
            lambda: sol.lambda,
            message: sol.message,
            path,
            displacement,
            max_von_mises: stresses.iter().map(|g| g.von_mises).fold(0.0, f64::max),
            max_plastic_strain: stresses.iter().map(|g| g.alpha).fold(0.0, f64::max),
            plastic_points: stresses.iter().filter(|g| g.alpha > 0.0).count(),
            stresses,
        })
    }
}
