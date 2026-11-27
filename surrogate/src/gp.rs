//! Scalar surrogate: ridge trend plus a Gaussian process on the residual, on standardised
//! descriptors, with a predictive standard deviation.
//!
//! The kernel is isotropic squared exponential. Length scale and noise come from a small grid
//! searched by log marginal likelihood (deterministic, no optimiser). The Cholesky factor is
//! rebuilt when a model is loaded ([`Gp::prepare`]), so the file holds only the points.

use serde::{Deserialize, Serialize};

use crate::linalg::{cholesky, solve_lower, solve_spd, solve_upper_t};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gp {
    /// Standardised training inputs.
    pub x: Vec<Vec<f64>>,
    /// Residual of the trend at each input.
    pub r: Vec<f64>,
    /// Linear trend: `b + w · x`.
    pub w: Vec<f64>,
    pub b: f64,
    pub length: f64,
    /// Signal and noise variances.
    pub signal: f64,
    pub noise: f64,
    #[serde(skip)]
    chol: Vec<f64>,
    #[serde(skip)]
    alpha: Vec<f64>,
}

impl PartialEq for Gp {
    fn eq(&self, o: &Self) -> bool {
        self.x == o.x && self.r == o.r && self.w == o.w && self.b == o.b && self.length == o.length && self.signal == o.signal && self.noise == o.noise
    }
}

fn sq(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}

fn factor(x: &[Vec<f64>], r: &[f64], length: f64, signal: f64, noise: f64) -> Result<(Vec<f64>, Vec<f64>, f64), String> {
    let n = x.len();
    let mut k = vec![0.0; n * n];
    let inv = 1.0 / (2.0 * length * length);
    for i in 0..n {
        for j in 0..=i {
            let v = signal * (-sq(&x[i], &x[j]) * inv).exp();
            k[i * n + j] = v;
            k[j * n + i] = v;
        }
        k[i * n + i] += noise;
    }
    cholesky(&mut k, n)?;
    let mut alpha = r.to_vec();
    solve_lower(&k, n, &mut alpha);
    let fit: f64 = alpha.iter().map(|a| a * a).sum();
    let logdet: f64 = (0..n).map(|i| k[i * n + i].ln()).sum();
    let lml = -0.5 * fit - logdet - 0.5 * n as f64 * std::f64::consts::TAU.ln();
    solve_upper_t(&k, n, &mut alpha);
    Ok((k, alpha, lml))
}

impl Gp {
    /// Fits on standardised inputs `x` and targets `y`.
    pub fn fit(x: Vec<Vec<f64>>, y: &[f64]) -> Result<Self, String> {
        let n = x.len();
        if n < 2 || y.len() != n {
            return Err("gp: at least two examples are needed".into());
        }
        let d = x[0].len();
        let b = y.iter().sum::<f64>() / n as f64;
        // Ridge trend on the standardised descriptors.
        let lambda = 1.0;
        let mut a = vec![0.0; d * d];
        let mut rhs = vec![0.0; d];
        for (xi, yi) in x.iter().zip(y) {
            for p in 0..d {
                rhs[p] += xi[p] * (yi - b);
                for q in 0..d {
                    a[p * d + q] += xi[p] * xi[q];
                }
            }
        }
        for p in 0..d {
            a[p * d + p] += lambda;
        }
        let w = solve_spd(&a, d, &rhs)?;
        let r: Vec<f64> = x.iter().zip(y).map(|(xi, yi)| yi - b - xi.iter().zip(&w).map(|(u, v)| u * v).sum::<f64>()).collect();
        let var = (r.iter().map(|v| v * v).sum::<f64>() / n as f64).max(1e-12);
        let active = (0..d).filter(|&j| x.iter().any(|xi| xi[j].abs() > 1e-12)).count().max(1);
        let base = (active as f64).sqrt();
        let mut best: Option<(f64, f64, f64)> = None;
        for lf in [0.1, 0.2, 0.4, 0.8, 1.6] {
            for nf in [1e-4, 1e-3, 1e-2, 1e-1] {
                let (length, noise) = (lf * base, nf * var);
                if let Ok((_, _, lml)) = factor(&x, &r, length, var, noise)
                    && best.is_none_or(|(l, _, _)| lml > l)
                {
                    best = Some((lml, length, noise));
                }
            }
        }
        let (_, length, noise) = best.ok_or("gp: no kernel setting gave a positive definite matrix")?;
        let mut gp = Self { x, r, w, b, length, signal: var, noise, chol: Vec::new(), alpha: Vec::new() };
        gp.prepare()?;
        Ok(gp)
    }

    /// Rebuilds the factor after loading.
    pub fn prepare(&mut self) -> Result<(), String> {
        let (l, alpha, _) = factor(&self.x, &self.r, self.length, self.signal, self.noise)?;
        self.chol = l;
        self.alpha = alpha;
        Ok(())
    }

    /// Mean and standard deviation (noise included) at a standardised input.
    pub fn predict(&self, z: &[f64]) -> (f64, f64) {
        let n = self.x.len();
        let inv = 1.0 / (2.0 * self.length * self.length);
        let mut k: Vec<f64> = self.x.iter().map(|xi| self.signal * (-sq(xi, z) * inv).exp()).collect();
        let trend = self.b + z.iter().zip(&self.w).map(|(u, v)| u * v).sum::<f64>();
        let mu = trend + k.iter().zip(&self.alpha).map(|(a, b)| a * b).sum::<f64>();
        solve_lower(&self.chol, n, &mut k);
        let var = (self.signal - k.iter().map(|v| v * v).sum::<f64>()).max(0.0) + self.noise;
        (mu, var.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_a_smooth_function_with_honest_uncertainty() {
        let f = |x: f64| (3.0 * x).sin() + 0.5 * x;
        let xs: Vec<Vec<f64>> = (0..30).map(|i| vec![-1.5 + 3.0 * i as f64 / 29.0]).collect();
        let ys: Vec<f64> = xs.iter().map(|x| f(x[0])).collect();
        let gp = Gp::fit(xs, &ys).unwrap();
        let (mu, sd) = gp.predict(&[0.33]);
        assert!((mu - f(0.33)).abs() < 0.02, "{mu} vs {}", f(0.33));
        let (_, far) = gp.predict(&[6.0]);
        assert!(far > 10.0 * sd, "uncertainty grows away from the data: {far} vs {sd}");
    }
}
