//! Calibration from reference points (masses, a reference thermometer, a shunt) and its check.
//!
//! Least squares of the applied values on the mean raw codes, polynomial of degree 1 or 2. The
//! standard uncertainty of the result combines, after the GUM:
//!
//! * the fit residual standard deviation `s = sqrt(SSR / (n - p))` (type A, `n - p` degrees of
//!   freedom), which also holds the noise of the averaged readings and the non-linearity the
//!   model does not follow;
//! * the root mean square of the reference uncertainties (type B: mass class, thermometer
//!   certificate).
//!
//! [`check`] then measures points that were not used for the fit: the maximum error over full
//! scale is the acceptance criterion (E3: under 0.5 %).

use std::fmt;

use crate::descriptor::{BudgetLine, CalibrationDescriptor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitModel {
    Poly1,
    Poly2,
}

impl FitModel {
    fn terms(self) -> usize {
        match self {
            FitModel::Poly1 => 2,
            FitModel::Poly2 => 3,
        }
    }
}

/// One reference point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalPoint {
    /// Applied value, in the channel unit (N for a mass: `m x g`).
    pub applied: f64,
    /// Standard uncertainty of the applied value, same unit.
    pub u_applied: f64,
    /// Mean raw code read while it was applied.
    pub raw: f64,
}

/// Result of a fit.
#[derive(Debug, Clone, PartialEq)]
pub struct CalFit {
    pub model: FitModel,
    /// `value = c0 + c1 raw (+ c2 raw^2)`.
    pub coeffs: Vec<f64>,
    pub residual_sd: f64,
    pub u_reference: f64,
    /// Combined standard uncertainty of a calibrated value.
    pub u: f64,
    pub dof: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CalError {
    /// A degree `p` fit needs more than `p + 1` points to estimate its residual.
    TooFewPoints { need: usize, got: usize },
    /// The raw codes do not separate the points.
    Singular,
    NotFinite,
}

impl fmt::Display for CalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CalError::TooFewPoints { need, got } => {
                write!(f, "calibration needs at least {need} points, got {got}")
            }
            CalError::Singular => f.write_str("calibration points do not separate (same raw code)"),
            CalError::NotFinite => f.write_str("calibration points must be finite numbers"),
        }
    }
}

impl std::error::Error for CalError {}

/// Solve `a x = b` (small, dense) by Gaussian elimination with partial pivoting.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let piv = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for row in col + 1..n {
            let f = a[row][col] / a[col][col];
            let pivot_row = a[col].clone();
            for (x, p) in a[row].iter_mut().zip(pivot_row.iter()).skip(col) {
                *x -= f * p;
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let s: f64 = (row + 1..n).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - s) / a[row][row];
    }
    Some(x)
}

/// Fit a calibration.
pub fn fit(points: &[CalPoint], model: FitModel) -> Result<CalFit, CalError> {
    let p = model.terms();
    if points.len() <= p {
        return Err(CalError::TooFewPoints {
            need: p + 1,
            got: points.len(),
        });
    }
    if points
        .iter()
        .any(|q| !(q.applied.is_finite() && q.raw.is_finite() && q.u_applied.is_finite()))
    {
        return Err(CalError::NotFinite);
    }
    // Scale raw to [-1, 1] so the normal equations stay well conditioned.
    let scale = points.iter().map(|q| q.raw.abs()).fold(0.0, f64::max).max(1.0);
    let mut ata = vec![vec![0.0; p]; p];
    let mut atb = vec![0.0; p];
    for q in points {
        let x = q.raw / scale;
        let row: Vec<f64> = (0..p).map(|i| x.powi(i as i32)).collect();
        for i in 0..p {
            for j in 0..p {
                ata[i][j] += row[i] * row[j];
            }
            atb[i] += row[i] * q.applied;
        }
    }
    let scaled = solve(ata, atb).ok_or(CalError::Singular)?;
    let coeffs: Vec<f64> = scaled
        .iter()
        .enumerate()
        .map(|(i, c)| c / scale.powi(i as i32))
        .collect();
    if coeffs.len() < 2 || coeffs[1] == 0.0 || coeffs.iter().any(|c| !c.is_finite()) {
        return Err(CalError::Singular);
    }
    let eval = |raw: f64| coeffs.iter().rev().fold(0.0, |acc, c| acc * raw + c);
    let ssr: f64 = points.iter().map(|q| (q.applied - eval(q.raw)).powi(2)).sum();
    let dof = points.len() - p;
    let residual_sd = (ssr / dof as f64).sqrt();
    let u_reference =
        (points.iter().map(|q| q.u_applied * q.u_applied).sum::<f64>() / points.len() as f64).sqrt();
    let u = (residual_sd * residual_sd + u_reference * u_reference).sqrt();
    Ok(CalFit {
        model,
        coeffs,
        residual_sd,
        u_reference,
        u,
        dof,
    })
}

impl CalFit {
    pub fn apply(&self, raw: f64) -> f64 {
        self.coeffs.iter().rev().fold(0.0, |acc, c| acc * raw + c)
    }

    /// The calibration to write on the probe. Signed by the user's own calibration: internal
    /// traceability, certificate number = calibration id.
    pub fn to_descriptor(&self, id: &str, date: &str, method: &str, valid_until: Option<&str>, issuer: &str) -> CalibrationDescriptor {
        let mut budget = vec![BudgetLine {
            source: "fit residual".into(),
            u: self.residual_sd.max(f64::MIN_POSITIVE),
            type_a: true,
        }];
        if self.u_reference > 0.0 {
            budget.push(BudgetLine {
                source: "reference".into(),
                u: self.u_reference,
                type_a: false,
            });
        }
        CalibrationDescriptor {
            id: id.into(),
            date: date.into(),
            valid_until: valid_until.map(Into::into),
            method: method.into(),
            coeffs: self.coeffs.clone(),
            u: self.u.max(f64::MIN_POSITIVE),
            k: 2.0,
            certificate: Some(id.into()),
            issuer: Some(issuer.into()),
            traceability: Some("internal".into()),
            budget: Some(budget),
        }
    }
}

/// Error of each control point and the worst one, over `full_scale`, in percent.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckReport {
    /// `(applied, measured, error)` in the channel unit.
    pub points: Vec<(f64, f64, f64)>,
    pub max_error_pct_fs: f64,
    /// Points whose `k = 2` interval holds the applied value.
    pub covered: usize,
}

/// Measure control points with a calibration (not the points it was fitted on).
pub fn check(cal: &CalibrationDescriptor, points: &[CalPoint], full_scale: f64) -> CheckReport {
    let mut out = Vec::new();
    let mut worst: f64 = 0.0;
    let mut covered = 0;
    for q in points {
        let m = cal.apply(q.raw);
        let e = m - q.applied;
        worst = worst.max(e.abs());
        let u = (cal.u * cal.u + q.u_applied * q.u_applied).sqrt();
        if e.abs() <= cal.k * u {
            covered += 1;
        }
        out.push((q.applied, m, e));
    }
    CheckReport {
        points: out,
        max_error_pct_fs: 100.0 * worst / full_scale,
        covered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_line_is_recovered() {
        let pts: Vec<CalPoint> = (0..5)
            .map(|i| CalPoint {
                applied: 2.0 + 3.0 * f64::from(i),
                u_applied: 0.0,
                raw: f64::from(i),
            })
            .collect();
        let f = fit(&pts, FitModel::Poly1).unwrap();
        assert!((f.coeffs[0] - 2.0).abs() < 1e-9 && (f.coeffs[1] - 3.0).abs() < 1e-9);
        assert!(f.residual_sd < 1e-9);
    }

    #[test]
    fn quadratic_on_large_codes() {
        let pts: Vec<CalPoint> = [0.0, 4e5, 9e5, 1.3e6, 2.1e6]
            .iter()
            .map(|&r| CalPoint {
                applied: 0.1 + 2.3e-5 * r + 1e-14 * r * r,
                u_applied: 0.0,
                raw: r,
            })
            .collect();
        let f = fit(&pts, FitModel::Poly2).unwrap();
        assert!((f.apply(1.7e6) - (0.1 + 2.3e-5 * 1.7e6 + 1e-14 * 1.7e6 * 1.7e6)).abs() < 1e-6);
    }

    #[test]
    fn too_few_points() {
        let p = CalPoint {
            applied: 1.0,
            u_applied: 0.0,
            raw: 1.0,
        };
        assert_eq!(
            fit(&[p, p], FitModel::Poly1),
            Err(CalError::TooFewPoints { need: 3, got: 2 })
        );
    }
}
