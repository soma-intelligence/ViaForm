//! Newton-Raphson under load control (a load factor λ from 0 to 1 scales the external forces
//! and the prescribed displacements), with step cutting when an increment does not converge.

use serde::{Deserialize, Serialize};

use super::material::PointState;
use crate::linalg::{Mat, norm, solve};

/// What a model gives the solver.
pub trait Structure {
    fn ndof(&self) -> usize;
    /// Prescribed displacements at λ = 1, `(dof, value)`.
    fn fixed(&self) -> Vec<(usize, f64)>;
    /// External forces at λ = 1.
    fn external(&self) -> Vec<f64>;
    fn initial_states(&self) -> Vec<PointState>;
    /// Tangent, internal forces (contact included) and trial states at `u`.
    fn assemble(&self, u: &[f64], states: &[PointState]) -> Result<Assembly, String>;
}

pub struct Assembly {
    pub k: Mat,
    pub f_int: Vec<f64>,
    pub states: Vec<PointState>,
    /// Contact nodes active and the total contact force magnitude, N.
    pub contact_active: usize,
    pub contact_force: f64,
}

fn d_steps() -> usize {
    10
}
fn d_iter() -> usize {
    25
}
fn d_tol() -> f64 {
    1e-8
}
fn d_cuts() -> usize {
    8
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewtonOptions {
    /// Equal load increments from 0 to 1.
    #[serde(default = "d_steps")]
    pub steps: usize,
    #[serde(default = "d_iter")]
    pub max_iter: usize,
    /// Relative residual tolerance.
    #[serde(default = "d_tol")]
    pub tol: f64,
    /// Halvings allowed per increment.
    #[serde(default = "d_cuts")]
    pub max_cuts: usize,
}

impl Default for NewtonOptions {
    fn default() -> Self {
        NewtonOptions { steps: d_steps(), max_iter: d_iter(), tol: d_tol(), max_cuts: d_cuts() }
    }
}

/// One converged increment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepRecord {
    pub lambda: f64,
    pub iterations: usize,
    /// Relative residual at convergence.
    pub residual: f64,
    pub u: Vec<f64>,
    /// Internal forces (reactions at fixed dofs, applied loads elsewhere).
    pub f_int: Vec<f64>,
    pub contact_active: usize,
    pub contact_force: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solution {
    pub steps: Vec<StepRecord>,
    pub states: Vec<PointState>,
    /// Reached λ (1 when every increment converged).
    pub lambda: f64,
    pub converged: bool,
    pub message: String,
}

pub fn solve_nonlinear(s: &dyn Structure, opt: &NewtonOptions) -> Result<Solution, String> {
    let n = s.ndof();
    let fixed = s.fixed();
    let f_ext = s.external();
    if f_ext.len() != n {
        return Err("external force vector size".into());
    }
    if opt.steps == 0 || opt.max_iter == 0 {
        return Err("steps and max_iter must be >= 1".into());
    }
    let mut is_fixed = vec![false; n];
    for &(d, _) in &fixed {
        if d >= n {
            return Err(format!("fixed dof {d} out of range"));
        }
        is_fixed[d] = true;
    }
    let mut u = vec![0.0; n];
    let mut states = s.initial_states();
    let mut lam = 0.0;
    let mut dl = 1.0 / opt.steps as f64;
    let mut cuts = 0;
    let mut out = Vec::new();
    while lam < 1.0 - 1e-12 {
        let target = (lam + dl).min(1.0);
        match newton(s, &u, &states, target, &fixed, &is_fixed, &f_ext, opt) {
            Ok((un, st, rec)) => {
                u = un;
                states = st;
                lam = target;
                out.push(rec);
                cuts = 0;
            }
            Err(e) => {
                if cuts >= opt.max_cuts {
                    return Ok(Solution { steps: out, states, lambda: lam, converged: false, message: format!("stopped at λ = {lam:.4}: {e}") });
                }
                cuts += 1;
                dl *= 0.5;
            }
        }
    }
    Ok(Solution { steps: out, states, lambda: 1.0, converged: true, message: "converged".into() })
}

#[allow(clippy::too_many_arguments)]
fn newton(
    s: &dyn Structure,
    u0: &[f64],
    st0: &[PointState],
    lam: f64,
    fixed: &[(usize, f64)],
    is_fixed: &[bool],
    f_ext: &[f64],
    opt: &NewtonOptions,
) -> Result<(Vec<f64>, Vec<PointState>, StepRecord), String> {
    let n = u0.len();
    // Start from the last converged state; the prescribed increment enters the first
    // correction through the tangent (`K_ff du_f = r_f - K_fc du_c`), so a pulled node does not
    // tear its neighbours on the first trial.
    let mut u = u0.to_vec();
    let target: Vec<(usize, f64)> = fixed.iter().map(|&(d, v)| (d, lam * v)).collect();
    let fl: Vec<f64> = f_ext.iter().map(|f| f * lam).collect();
    for it in 0..=opt.max_iter {
        let a = s.assemble(&u, st0)?;
        let mut r: Vec<f64> = (0..n).map(|i| if is_fixed[i] { 0.0 } else { fl[i] - a.f_int[i] }).collect();
        let mut duc = vec![0.0; n];
        for &(d, v) in &target {
            duc[d] = v - u[d];
        }
        let pending = norm(&duc);
        let reference = norm(&fl).max(norm(&a.f_int)).max(1e-9);
        let rel = norm(&r) / reference;
        if !rel.is_finite() {
            return Err("residual is not finite".into());
        }
        if rel <= opt.tol && pending == 0.0 {
            let rec = StepRecord { lambda: lam, iterations: it, residual: rel, u: u.clone(), f_int: a.f_int, contact_active: a.contact_active, contact_force: a.contact_force };
            return Ok((u, a.states, rec));
        }
        if it == opt.max_iter {
            break;
        }
        let mut k = a.k;
        if pending > 0.0 {
            for i in 0..n {
                if !is_fixed[i] {
                    r[i] -= (0..n).filter(|&j| duc[j] != 0.0).map(|j| k.get(i, j) * duc[j]).sum::<f64>();
                }
            }
        }
        for i in 0..n {
            if is_fixed[i] {
                for j in 0..n {
                    k.set(i, j, 0.0);
                    k.set(j, i, 0.0);
                }
                k.set(i, i, 1.0);
                r[i] = duc[i];
            }
        }
        let du = solve(&k, &r)?;
        for i in 0..n {
            u[i] += du[i];
        }
    }
    Err(format!("no convergence in {} iterations at λ = {lam:.4}", opt.max_iter))
}
