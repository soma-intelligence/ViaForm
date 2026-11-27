//! Levenberg-Marquardt least squares with a finite-difference Jacobian.
//!
//! Minimises `sum r_i(x)^2`. The residual function returns `None` when the model cannot be
//! evaluated at `x` (the step is then rejected like an uphill one). Deterministic: no random
//! restarts, fixed step rules.

use crate::linalg;

#[derive(Debug, Clone, Copy)]
pub struct LmOptions {
    pub max_iter: usize,
    /// Stop when the relative decrease of the cost falls below this.
    pub ftol: f64,
    /// Stop when the step is this small relative to `x`.
    pub xtol: f64,
    /// Relative finite-difference step.
    pub rel_step: f64,
    /// Central differences (two evaluations per parameter) instead of forward ones.
    pub central: bool,
}

impl Default for LmOptions {
    fn default() -> Self {
        LmOptions {
            max_iter: 200,
            ftol: 1e-14,
            xtol: 1e-12,
            rel_step: 1e-6,
            central: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LmResult {
    pub x: Vec<f64>,
    pub residuals: Vec<f64>,
    /// `sum r^2` at `x`.
    pub cost: f64,
    /// Jacobian at `x`, `m x n` row-major.
    pub jacobian: Vec<f64>,
    pub iterations: usize,
    pub converged: bool,
}

impl LmResult {
    /// `J^T J`, `n x n`.
    pub fn information(&self) -> Vec<f64> {
        let n = self.x.len();
        let m = self.residuals.len();
        let mut a = vec![0.0; n * n];
        for r in 0..m {
            let row = &self.jacobian[r * n..(r + 1) * n];
            for i in 0..n {
                for j in i..n {
                    a[i * n + j] += row[i] * row[j];
                }
            }
        }
        for i in 0..n {
            for j in 0..i {
                a[i * n + j] = a[j * n + i];
            }
        }
        a
    }
}

fn sumsq(r: &[f64]) -> f64 {
    r.iter().map(|v| v * v).sum()
}

fn jacobian<F>(f: &mut F, x: &[f64], r0: &[f64], opts: &LmOptions) -> Option<Vec<f64>>
where
    F: FnMut(&[f64]) -> Option<Vec<f64>>,
{
    let n = x.len();
    let m = r0.len();
    let mut jac = vec![0.0; m * n];
    let mut xp = x.to_vec();
    for j in 0..n {
        let h = opts.rel_step * x[j].abs().max(1.0);
        xp[j] = x[j] + h;
        let rp = f(&xp)?;
        if opts.central {
            xp[j] = x[j] - h;
            let rm = f(&xp)?;
            for i in 0..m {
                jac[i * n + j] = (rp[i] - rm[i]) / (2.0 * h);
            }
        } else {
            for i in 0..m {
                jac[i * n + j] = (rp[i] - r0[i]) / h;
            }
        }
        xp[j] = x[j];
        if rp.len() != m {
            return None;
        }
    }
    Some(jac)
}

/// Minimise `sum f(x)^2` from `x0`.
pub fn minimize<F>(mut f: F, x0: &[f64], opts: &LmOptions) -> Result<LmResult, String>
where
    F: FnMut(&[f64]) -> Option<Vec<f64>>,
{
    let n = x0.len();
    let mut x = x0.to_vec();
    let mut r = f(&x).ok_or("the model cannot be evaluated at the starting point")?;
    if r.iter().any(|v| !v.is_finite()) {
        return Err("the residuals are not finite at the starting point".into());
    }
    let mut cost = sumsq(&r);
    let mut lambda = 1e-3;
    let mut converged = false;
    let mut iterations = 0;
    if n == 0 {
        return Ok(LmResult {
            x,
            residuals: r,
            cost,
            jacobian: Vec::new(),
            iterations,
            converged: true,
        });
    }
    let m = r.len();
    while iterations < opts.max_iter {
        iterations += 1;
        let jac =
            jacobian(&mut f, &x, &r, opts).ok_or("the model failed near the current point")?;
        let mut a = vec![0.0; n * n];
        let mut g = vec![0.0; n];
        for row_i in 0..m {
            let row = &jac[row_i * n..(row_i + 1) * n];
            for i in 0..n {
                g[i] += row[i] * r[row_i];
                for j in i..n {
                    a[i * n + j] += row[i] * row[j];
                }
            }
        }
        for i in 0..n {
            for j in 0..i {
                a[i * n + j] = a[j * n + i];
            }
        }
        let dmax = (0..n).map(|i| a[i * n + i]).fold(0.0, f64::max).max(1e-300);
        let mut accepted = false;
        let mut small_step = false;
        while lambda < 1e16 {
            let mut aa = a.clone();
            for i in 0..n {
                aa[i * n + i] += lambda * a[i * n + i].max(1e-12 * dmax);
            }
            let neg_g: Vec<f64> = g.iter().map(|v| -v).collect();
            let Some(delta) = linalg::spd_solve(&aa, n, &neg_g) else {
                lambda *= 10.0;
                continue;
            };
            let xn: Vec<f64> = x.iter().zip(&delta).map(|(a, b)| a + b).collect();
            let step = delta.iter().map(|v| v * v).sum::<f64>().sqrt();
            let xnorm = x.iter().map(|v| v * v).sum::<f64>().sqrt();
            if let Some(rn) = f(&xn)
                && rn.len() == m
                && rn.iter().all(|v| v.is_finite())
            {
                let cn = sumsq(&rn);
                if cn < cost {
                    let decrease = (cost - cn) / cost.max(1e-300);
                    x = xn;
                    r = rn;
                    cost = cn;
                    lambda = (lambda / 3.0).max(1e-12);
                    accepted = true;
                    if decrease <= opts.ftol || step <= opts.xtol * (xnorm + opts.xtol) {
                        converged = true;
                    }
                    break;
                }
            }
            if step <= opts.xtol * (xnorm + opts.xtol) {
                small_step = true;
                break;
            }
            lambda *= 4.0;
        }
        if !accepted {
            // No downhill step left: a minimum within numerical precision.
            converged = small_step || lambda >= 1e16 || cost <= 1e-300;
            break;
        }
        if converged || cost <= 1e-300 {
            converged = true;
            break;
        }
    }
    let jacobian = jacobian(&mut f, &x, &r, opts).ok_or("the model failed at the optimum")?;
    Ok(LmResult {
        x,
        residuals: r,
        cost,
        jacobian,
        iterations,
        converged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rosenbrock() {
        let res = minimize(
            |x| Some(vec![10.0 * (x[1] - x[0] * x[0]), 1.0 - x[0]]),
            &[-1.2, 1.0],
            &LmOptions::default(),
        )
        .unwrap();
        assert!(res.converged);
        assert!((res.x[0] - 1.0).abs() < 1e-8 && (res.x[1] - 1.0).abs() < 1e-8);
    }

    #[test]
    fn exponential_fit() {
        let t: Vec<f64> = (0..50).map(|i| i as f64 * 0.1).collect();
        let y: Vec<f64> = t.iter().map(|t| 3.0 * (-0.7 * t).exp()).collect();
        let res = minimize(
            |p| {
                Some(
                    t.iter()
                        .zip(&y)
                        .map(|(t, y)| p[0] * (-p[1] * t).exp() - y)
                        .collect(),
                )
            },
            &[1.0, 0.1],
            &LmOptions::default(),
        )
        .unwrap();
        assert!((res.x[0] - 3.0).abs() < 1e-8 && (res.x[1] - 0.7).abs() < 1e-8);
    }
}
