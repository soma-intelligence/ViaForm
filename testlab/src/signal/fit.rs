//! Time-domain fit of a sum of damped sinusoids to one free decay.
//!
//! Model: `y(t) = c + sum_i exp(-s_i t) (a_i cos(w_i t) + b_i sin(w_i t))`. The amplitudes
//! `(c, a_i, b_i)` enter linearly and are solved exactly for every trial of the nonlinear
//! parameters `(w_i, ln s_i)` (variable projection, Golub and Pereyra). Levenberg-Marquardt moves
//! the nonlinear parameters. The starting point comes from the spectrum peaks, so the fit only has
//! to refine: it reaches a small fraction of the FFT bin width where a peak alone cannot, which is
//! what a short, quickly damped tap needs.
//!
//! The covariance of the nonlinear parameters is `s^2 (J^T J)^-1` with the projected Jacobian,
//! `s^2` the residual variance: the per-hit standard errors.

use crate::linalg;
use crate::lm::{self, LmOptions};

/// One mode found by the fit.
#[derive(Debug, Clone, PartialEq)]
pub struct FittedMode {
    /// Undamped natural frequency `sqrt(w_d^2 + s^2) / 2 pi`.
    pub f_hz: f64,
    pub zeta: f64,
    /// Initial amplitude `sqrt(a^2 + b^2)`, full scale = 1.
    pub amp: f64,
    /// Standard errors from the fit (white-noise assumption).
    pub sigma_f_hz: f64,
    pub sigma_zeta: f64,
    /// Mode energy over the residual noise, dB.
    pub snr_db: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FitResult {
    pub modes: Vec<FittedMode>,
    pub residual_rms: f64,
    pub converged: bool,
    pub iterations: usize,
}

struct Basis {
    m: usize,
    p: usize,
}

impl Basis {
    fn new(m: usize) -> Self {
        Basis { m, p: 2 * m + 1 }
    }

    /// Calls `visit(n, phi)` for every sample with the basis row.
    fn each(&self, n: usize, dt: f64, params: &[f64], mut visit: impl FnMut(usize, &[f64])) {
        let m = self.m;
        let mut z = vec![(0.0, 0.0); m];
        for (i, zi) in z.iter_mut().enumerate() {
            let w = params[i];
            let s = params[m + i].exp();
            let r = (-s * dt).exp();
            *zi = (r * (w * dt).cos(), r * (w * dt).sin());
        }
        let mut cur = vec![(1.0, 0.0); m];
        let mut phi = vec![0.0; self.p];
        phi[2 * m] = 1.0;
        for k in 0..n {
            for i in 0..m {
                phi[2 * i] = cur[i].0;
                phi[2 * i + 1] = cur[i].1;
                let (cr, ci) = cur[i];
                let (zr, zi) = z[i];
                cur[i] = (cr * zr - ci * zi, cr * zi + ci * zr);
            }
            visit(k, &phi);
        }
    }

    /// Linear amplitudes for given nonlinear parameters.
    fn solve(&self, y: &[f64], dt: f64, params: &[f64]) -> Option<Vec<f64>> {
        let p = self.p;
        let mut g = vec![0.0; p * p];
        let mut h = vec![0.0; p];
        self.each(y.len(), dt, params, |k, phi| {
            for i in 0..p {
                h[i] += phi[i] * y[k];
                for j in i..p {
                    g[i * p + j] += phi[i] * phi[j];
                }
            }
        });
        for i in 0..p {
            for j in 0..i {
                g[i * p + j] = g[j * p + i];
            }
        }
        let tr: f64 = (0..p).map(|i| g[i * p + i]).sum();
        for i in 0..p {
            g[i * p + i] += 1e-12 * tr / p as f64;
        }
        linalg::spd_solve(&g, p, &h)
    }

    fn residual(&self, y: &[f64], dt: f64, params: &[f64]) -> Option<(Vec<f64>, Vec<f64>)> {
        let c = self.solve(y, dt, params)?;
        let mut r = vec![0.0; y.len()];
        self.each(y.len(), dt, params, |k, phi| {
            let model: f64 = phi.iter().zip(&c).map(|(a, b)| a * b).sum();
            r[k] = y[k] - model;
        });
        Some((r, c))
    }
}

/// Fit `init.len()` damped modes to `y` (sampled at `rate_hz`), starting from
/// `(natural frequency, damping ratio)` guesses.
pub fn fit_damped(y: &[f64], rate_hz: f64, init: &[(f64, f64)]) -> Result<FitResult, String> {
    let m = init.len();
    if m == 0 {
        return Err("no starting modes to fit".into());
    }
    let basis = Basis::new(m);
    if y.len() < 4 * basis.p + 8 {
        return Err("decay too short for the number of modes".into());
    }
    let dt = 1.0 / rate_hz;
    let tau = std::f64::consts::TAU;
    let mut x0 = vec![0.0; 2 * m];
    for (i, &(f, z)) in init.iter().enumerate() {
        let wn = tau * f;
        let z = z.clamp(1e-4, 0.5);
        x0[i] = wn * (1.0 - z * z).sqrt();
        x0[m + i] = (z * wn).ln();
    }
    let nyq = std::f64::consts::PI * rate_hz;
    let opts = LmOptions {
        max_iter: 60,
        ftol: 1e-12,
        xtol: 1e-12,
        rel_step: 1e-7,
        central: false,
    };
    let res = lm::minimize(
        |p| {
            if (0..m).any(|i| p[i] <= 0.0 || p[i] >= nyq || p[m + i] > 20.0) {
                return None;
            }
            basis.residual(y, dt, p).map(|(r, _)| r)
        },
        &x0,
        &opts,
    )?;
    let (r, c) = basis
        .residual(y, dt, &res.x)
        .ok_or("the fit is singular at its optimum")?;
    let n = y.len();
    let dof = (n - 2 * m - basis.p) as f64;
    let s2 = r.iter().map(|v| v * v).sum::<f64>() / dof;
    let info = res.information();
    let (cov, _) = linalg::sym_pinv(&info, 2 * m, 1e-14);
    let mut modes = Vec::with_capacity(m);
    for i in 0..m {
        let w = res.x[i];
        let s = res.x[m + i].exp();
        let wn = (w * w + s * s).sqrt();
        let zeta = s / wn;
        let amp = (c[2 * i].powi(2) + c[2 * i + 1].powi(2)).sqrt();
        let var_w = (s2 * cov[i * 2 * m + i]).max(0.0);
        let var_ls = (s2 * cov[(m + i) * 2 * m + m + i]).max(0.0);
        let energy = amp * amp / (4.0 * s) * rate_hz;
        modes.push(FittedMode {
            f_hz: wn / tau,
            zeta,
            amp,
            sigma_f_hz: var_w.sqrt() / tau,
            sigma_zeta: zeta * var_ls.sqrt(),
            snr_db: 10.0 * (energy / s2.max(1e-300)).log10(),
        });
    }
    Ok(FitResult {
        modes,
        residual_rms: s2.sqrt(),
        converged: res.converged,
        iterations: res.iterations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_two_modes_without_noise() {
        let fs = 48_000.0;
        let tau = std::f64::consts::TAU;
        let truth = [(812.0, 0.012, 0.5), (2140.0, 0.02, 0.3)];
        let y: Vec<f64> = (0..9600)
            .map(|k| {
                let t = k as f64 / fs;
                truth
                    .iter()
                    .map(|&(f, z, a)| {
                        let wn = tau * f;
                        a * (-z * wn * t).exp() * (wn * (1.0 - z * z).sqrt() * t + 0.3).sin()
                    })
                    .sum::<f64>()
                    + 0.01
            })
            .collect();
        let fit = fit_damped(&y, fs, &[(805.0, 0.02), (2150.0, 0.01)]).unwrap();
        for (m, &(f, z, a)) in fit.modes.iter().zip(&truth) {
            assert!((m.f_hz - f).abs() / f < 1e-7, "{} vs {f}", m.f_hz);
            assert!((m.zeta - z).abs() / z < 1e-5, "{} vs {z}", m.zeta);
            assert!((m.amp - a).abs() / a < 1e-5);
        }
    }
}
