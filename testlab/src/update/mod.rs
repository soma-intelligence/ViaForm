//! Model updating (step E2): measured frequencies and deflections recalibrate model parameters.
//!
//! * Weighted least squares on `r = (y_model - y_measured) / sigma`, solved by
//!   Levenberg-Marquardt ([`crate::lm`]). Positive parameters are moved in log space, so a
//!   modulus never turns negative and a factor of two up or down costs the same.
//! * Optional Gaussian priors (`(theta - mean) / sigma` rows), for a shared prior or to pin a
//!   parameter the data cannot see.
//! * Laplace approximation at the optimum: covariance `(J^T J)^-1` (the residuals are already
//!   divided by their standard uncertainties), 95 % intervals, correlations, and which parameters
//!   the data actually determine.
//!
//! The model is anything behind [`ForwardModel`]: parameters in, natural frequencies and
//! deflections out. [`beam::BeamModel`] is the analytical model built in; the voxel modal solver of
//! `viaform-generative` will plug in behind the same trait.

pub mod beam;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::linalg;
use crate::lm::{self, LmOptions};

/// A parameter a model exposes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamInfo {
    pub name: String,
    pub unit: String,
    /// Value used when the request gives none.
    pub default: f64,
    /// Strictly positive (moved in log space).
    pub positive: bool,
    pub description: String,
}

/// One computed mode, with a stable label (`flex_t1`, `torsion1`) for pairing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelMode {
    pub label: String,
    pub f_hz: f64,
}

/// What a model predicts for one parameter set. Modes sorted by frequency.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Response {
    pub modes: Vec<ModelMode>,
    /// `(load case id, displacement in mm)`.
    pub deflections: Vec<(String, f64)>,
}

/// A simulation the test can recalibrate.
pub trait ForwardModel {
    /// One line naming the model (`beam timoshenko free-free 200x20x10 mm`).
    fn describe(&self) -> String;
    fn parameters(&self) -> Vec<ParamInfo>;
    /// Predictions for a full parameter set (every name of [`Self::parameters`] present).
    fn evaluate(&self, params: &BTreeMap<String, f64>) -> Result<Response, String>;
    /// The parameter set with tied values resolved, for reporting (a shear modulus left to
    /// follow `E` and `nu`, say). Default: unchanged.
    fn derived(&self, params: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
        params.clone()
    }
}

/// Gaussian prior on a parameter, in its own unit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prior {
    pub mean: f64,
    pub sigma: f64,
}

/// How a parameter enters the calibration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamSpec {
    pub name: String,
    /// Start value (or the fixed value when `free` is false). Default: the model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<f64>,
    #[serde(default = "yes")]
    pub free: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior: Option<Prior>,
}

fn yes() -> bool {
    true
}

/// A measured natural frequency. Extra fields (an identification's `zeta`, `spread_hz`...) are
/// ignored, so `test.identify` modes can be passed as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeObs {
    pub order: u32,
    pub f_hz: f64,
    pub sigma_hz: f64,
    /// Model mode label to pair with. Default: by order (see [`calibrate`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_mode: Option<String>,
}

/// A measured deflection for one of the model's load cases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeflectionObs {
    pub id: String,
    pub disp_mm: f64,
    pub sigma_mm: f64,
}

/// Everything a calibration needs besides the model.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CalibrationRequest {
    pub params: Vec<ParamSpec>,
    #[serde(default)]
    pub modes: Vec<ModeObs>,
    #[serde(default)]
    pub deflections: Vec<DeflectionObs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_iter: Option<usize>,
}

/// One parameter after calibration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamResult {
    pub name: String,
    pub unit: String,
    pub initial: f64,
    pub value: f64,
    /// Posterior standard deviation (0 for a fixed parameter).
    pub sigma: f64,
    /// 95 % interval (log-normal for positive parameters).
    pub interval95: [f64; 2],
    pub free: bool,
    /// The data (with the prior, if any) determine it.
    pub identifiable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior: Option<Prior>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObsKind {
    Mode,
    Deflection,
}

/// One observation, before and after.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Residual {
    pub kind: ObsKind,
    /// Mode order or load case id.
    pub id: String,
    /// Model mode label or load case id it was paired with.
    pub model: String,
    pub measured: f64,
    pub sigma: f64,
    pub before: f64,
    pub after: f64,
    pub error_before_pct: f64,
    pub error_after_pct: f64,
    /// `(after - measured) / sigma`.
    pub normalized: f64,
}

/// The result of [`calibrate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub model: String,
    pub params: Vec<ParamResult>,
    /// Names of the free parameters, in the order of `cov` and `corr`.
    pub free: Vec<String>,
    /// Posterior covariance of the free parameters, in their units.
    pub cov: Vec<Vec<f64>>,
    pub corr: Vec<Vec<f64>>,
    pub residuals: Vec<Residual>,
    pub chi2: f64,
    pub dof: i64,
    pub rms_pct_before: f64,
    pub rms_pct_after: f64,
    pub iterations: usize,
    pub converged: bool,
    pub warnings: Vec<String>,
}

impl Calibration {
    pub fn param(&self, name: &str) -> Option<&ParamResult> {
        self.params.iter().find(|p| p.name == name)
    }
}

struct Pairing {
    /// For each mode observation, the model label.
    modes: Vec<String>,
}

fn pair_modes(obs: &[ModeObs], initial: &Response) -> Result<Pairing, String> {
    let mut labels = vec![String::new(); obs.len()];
    let mut taken: Vec<&str> = Vec::new();
    for (i, o) in obs.iter().enumerate() {
        if let Some(l) = &o.model_mode {
            if !initial.modes.iter().any(|m| &m.label == l) {
                let known: Vec<&str> = initial.modes.iter().map(|m| m.label.as_str()).collect();
                return Err(format!(
                    "mode {}: the model has no mode `{l}` (it has {})",
                    o.order,
                    known.join(", ")
                ));
            }
            if taken.contains(&l.as_str()) {
                return Err(format!("model mode `{l}` is paired twice"));
            }
            taken.push(l);
            labels[i] = l.clone();
        }
    }
    let mut free_obs: Vec<usize> = (0..obs.len()).filter(|&i| labels[i].is_empty()).collect();
    free_obs.sort_by_key(|&i| obs[i].order);
    let available: Vec<&ModelMode> = initial
        .modes
        .iter()
        .filter(|m| !taken.contains(&m.label.as_str()))
        .collect();
    if free_obs.len() > available.len() {
        return Err(format!(
            "{} measured modes to pair but the model computes only {} more; ask the model for more modes",
            free_obs.len(),
            available.len()
        ));
    }
    for (k, &i) in free_obs.iter().enumerate() {
        labels[i] = available[k].label.clone();
    }
    Ok(Pairing { modes: labels })
}

fn pct(model: f64, measured: f64) -> f64 {
    100.0 * (model - measured) / measured
}

/// Recalibrate `model` from measured modes and deflections.
///
/// Pairing: an observation with `model_mode` pairs with that label; the others pair by order with
/// the remaining model modes sorted by frequency at the initial parameters. Labels then stay fixed
/// for the whole run, so modes swapping order during the iterations cannot confuse the fit.
pub fn calibrate(
    model: &dyn ForwardModel,
    req: &CalibrationRequest,
) -> Result<Calibration, String> {
    let infos = model.parameters();
    for p in &req.params {
        if !infos.iter().any(|i| i.name == p.name) {
            let known: Vec<&str> = infos.iter().map(|i| i.name.as_str()).collect();
            return Err(format!(
                "unknown parameter `{}` (the model has {})",
                p.name,
                known.join(", ")
            ));
        }
        if let Some(pr) = p.prior
            && !(pr.sigma > 0.0 && pr.sigma.is_finite() && pr.mean.is_finite())
        {
            return Err(format!(
                "parameter `{}`: prior sigma must be positive",
                p.name
            ));
        }
    }
    for o in &req.modes {
        if !(o.f_hz > 0.0 && o.sigma_hz > 0.0 && o.f_hz.is_finite() && o.sigma_hz.is_finite()) {
            return Err(format!(
                "mode {}: f_hz and sigma_hz must be positive",
                o.order
            ));
        }
    }
    for d in &req.deflections {
        if !(d.sigma_mm > 0.0 && d.disp_mm.is_finite() && d.sigma_mm.is_finite()) {
            return Err(format!("deflection `{}`: sigma_mm must be positive", d.id));
        }
    }
    if req.modes.is_empty() && req.deflections.is_empty() {
        return Err("nothing to calibrate against: give measured modes or deflections".into());
    }

    // Full parameter set at the start, and the free ones.
    let mut base: BTreeMap<String, f64> = BTreeMap::new();
    let mut initial_of: BTreeMap<String, f64> = BTreeMap::new();
    for i in &infos {
        let spec = req.params.iter().find(|p| p.name == i.name);
        let v = spec.and_then(|p| p.initial).unwrap_or(i.default);
        if i.positive && v <= 0.0 {
            return Err(format!("parameter `{}` must be positive", i.name));
        }
        base.insert(i.name.clone(), v);
    }
    // A free parameter left at a tied default starts from its tied value.
    let resolved = model.derived(&base);
    for i in &infos {
        let is_free = req.params.iter().any(|p| p.name == i.name && p.free);
        if is_free && !base[&i.name].is_finite() {
            let v = resolved.get(&i.name).copied().unwrap_or(f64::NAN);
            if !v.is_finite() {
                return Err(format!(
                    "parameter `{}` is free: give it an initial value",
                    i.name
                ));
            }
            base.insert(i.name.clone(), v);
        }
    }
    for (k, v) in model.derived(&base) {
        initial_of.insert(k, v);
    }
    let free: Vec<(&ParamInfo, &ParamSpec)> = infos
        .iter()
        .filter_map(|i| {
            req.params
                .iter()
                .find(|p| p.name == i.name && p.free)
                .map(|p| (i, p))
        })
        .collect();
    let names: Vec<String> = free.iter().map(|(i, _)| i.name.clone()).collect();
    let initial = model.evaluate(&base)?;
    let pairing = pair_modes(&req.modes, &initial)?;
    for d in &req.deflections {
        if !initial.deflections.iter().any(|(id, _)| id == &d.id) {
            return Err(format!(
                "deflection `{}`: the model has no load case with that id",
                d.id
            ));
        }
    }

    let to_theta = |phi: &[f64]| -> BTreeMap<String, f64> {
        let mut p = base.clone();
        for (k, (info, _)) in free.iter().enumerate() {
            let v = if info.positive { phi[k].exp() } else { phi[k] };
            p.insert(info.name.clone(), v);
        }
        p
    };
    let predict = |r: &Response| -> Option<(Vec<f64>, Vec<f64>)> {
        let f: Option<Vec<f64>> = pairing
            .modes
            .iter()
            .map(|l| r.modes.iter().find(|m| &m.label == l).map(|m| m.f_hz))
            .collect();
        let d: Option<Vec<f64>> = req
            .deflections
            .iter()
            .map(|o| {
                r.deflections
                    .iter()
                    .find(|(id, _)| id == &o.id)
                    .map(|(_, v)| *v)
            })
            .collect();
        Some((f?, d?))
    };
    let residuals = |phi: &[f64]| -> Option<Vec<f64>> {
        let theta = to_theta(phi);
        let r = model.evaluate(&theta).ok()?;
        let (f, d) = predict(&r)?;
        let mut out = Vec::with_capacity(f.len() + d.len() + free.len());
        for (o, v) in req.modes.iter().zip(&f) {
            out.push((v - o.f_hz) / o.sigma_hz);
        }
        for (o, v) in req.deflections.iter().zip(&d) {
            out.push((v - o.disp_mm) / o.sigma_mm);
        }
        for (info, spec) in &free {
            if let Some(pr) = spec.prior {
                out.push((theta[&info.name] - pr.mean) / pr.sigma);
            }
        }
        Some(out)
    };
    let phi0: Vec<f64> = free
        .iter()
        .map(|(i, _)| {
            let v = base[&i.name];
            if i.positive { v.ln() } else { v }
        })
        .collect();
    let opts = LmOptions {
        max_iter: req.max_iter.unwrap_or(200),
        ..LmOptions::default()
    };
    let res = lm::minimize(residuals, &phi0, &opts)?;
    let theta = to_theta(&res.x);
    let after = model.evaluate(&theta)?;
    let reported = model.derived(&theta);
    let (f_before, d_before) = predict(&initial).ok_or("model lost a paired mode")?;
    let (f_after, d_after) = predict(&after).ok_or("model lost a paired mode at the optimum")?;

    // Laplace approximation in the working (log) space, then mapped to parameter units.
    let n = names.len();
    let info = res.information();
    let mut warnings = Vec::new();
    let (cov_phi, dropped, null_dirs) = if n == 0 {
        (Vec::new(), 0, Vec::new())
    } else if let Some(inv) = linalg::spd_inverse(&info, n).filter(|_| {
        let (vals, _) = linalg::sym_eigen(&info, n);
        vals[0] > 1e-12 * vals[n - 1]
    }) {
        (inv, 0, Vec::new())
    } else {
        let (inv, dropped) = linalg::sym_pinv(&info, n, 1e-12);
        let (vals, vecs) = linalg::sym_eigen(&info, n);
        let max = vals[n - 1].max(1e-300);
        let null: Vec<Vec<f64>> = (0..n)
            .filter(|&k| vals[k] <= 1e-12 * max)
            .map(|k| (0..n).map(|i| vecs[i * n + k]).collect())
            .collect();
        (inv, dropped, null)
    };
    if dropped > 0 {
        warnings.push(format!(
            "{dropped} parameter combination(s) are not determined by the data: add a prior, fix a parameter or measure another mode"
        ));
    }
    let scale: Vec<f64> = free
        .iter()
        .enumerate()
        .map(|(k, (i, _))| if i.positive { res.x[k].exp() } else { 1.0 })
        .collect();
    let mut cov = vec![vec![0.0; n]; n];
    let mut corr = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..n {
            cov[i][j] = scale[i] * scale[j] * cov_phi[i * n + j];
        }
    }
    for i in 0..n {
        for j in 0..n {
            let d = (cov[i][i] * cov[j][j]).sqrt();
            corr[i][j] = if d > 0.0 {
                cov[i][j] / d
            } else if i == j {
                1.0
            } else {
                0.0
            };
        }
    }
    let z95 = 1.959_963_984_540_054;
    let mut params = Vec::with_capacity(infos.len());
    for i in &infos {
        let spec = req.params.iter().find(|p| p.name == i.name);
        let k = names.iter().position(|nm| nm == &i.name);
        let value = reported.get(&i.name).copied().unwrap_or(theta[&i.name]);
        let (sigma, interval, identifiable) = match k {
            None => (0.0, [value, value], true),
            Some(k) => {
                let s_phi = cov_phi[k * n + k].max(0.0).sqrt();
                let sigma = cov[k][k].max(0.0).sqrt();
                let interval = if i.positive {
                    [value * (-z95 * s_phi).exp(), value * (z95 * s_phi).exp()]
                } else {
                    [value - z95 * sigma, value + z95 * sigma]
                };
                let in_null = null_dirs.iter().any(|v| v[k].abs() > 0.1);
                let ident = !in_null
                    && match spec.and_then(|s| s.prior) {
                        Some(pr) => sigma < 0.7 * pr.sigma,
                        None => {
                            if i.positive {
                                s_phi < 0.2
                            } else {
                                sigma < 0.2 * value.abs().max(1e-300)
                            }
                        }
                    };
                (sigma, interval, ident)
            }
        };
        params.push(ParamResult {
            name: i.name.clone(),
            unit: i.unit.clone(),
            initial: initial_of.get(&i.name).copied().unwrap_or(f64::NAN),
            value,
            sigma,
            interval95: interval,
            free: k.is_some(),
            identifiable,
            prior: spec.and_then(|s| s.prior),
        });
    }
    for p in &params {
        if p.free && !p.identifiable {
            warnings.push(format!(
                "`{}` is poorly determined by this test (interval {:.4} to {:.4} {})",
                p.name, p.interval95[0], p.interval95[1], p.unit
            ));
        }
    }

    let mut out_res = Vec::new();
    for (k, o) in req.modes.iter().enumerate() {
        out_res.push(Residual {
            kind: ObsKind::Mode,
            id: o.order.to_string(),
            model: pairing.modes[k].clone(),
            measured: o.f_hz,
            sigma: o.sigma_hz,
            before: f_before[k],
            after: f_after[k],
            error_before_pct: pct(f_before[k], o.f_hz),
            error_after_pct: pct(f_after[k], o.f_hz),
            normalized: (f_after[k] - o.f_hz) / o.sigma_hz,
        });
    }
    for (k, o) in req.deflections.iter().enumerate() {
        out_res.push(Residual {
            kind: ObsKind::Deflection,
            id: o.id.clone(),
            model: o.id.clone(),
            measured: o.disp_mm,
            sigma: o.sigma_mm,
            before: d_before[k],
            after: d_after[k],
            error_before_pct: pct(d_before[k], o.disp_mm),
            error_after_pct: pct(d_after[k], o.disp_mm),
            normalized: (d_after[k] - o.disp_mm) / o.sigma_mm,
        });
    }
    let rms = |sel: fn(&Residual) -> f64| {
        if out_res.is_empty() {
            0.0
        } else {
            (out_res.iter().map(|r| sel(r).powi(2)).sum::<f64>() / out_res.len() as f64).sqrt()
        }
    };
    let rms_before = rms(|r| r.error_before_pct);
    let rms_after = rms(|r| r.error_after_pct);
    let n_obs = (req.modes.len() + req.deflections.len()) as i64;
    let n_prior = free.iter().filter(|(_, s)| s.prior.is_some()).count() as i64;
    let dof = n_obs + n_prior - n as i64;
    let chi2 = res.cost;
    if !res.converged {
        warnings.push("the calibration did not converge within the iteration limit".into());
    }
    if dof <= 0 {
        warnings.push(
            "as many free parameters as observations: the fit cannot be checked against the data"
                .into(),
        );
    } else if chi2 / dof as f64 > 4.0 {
        warnings.push(format!(
            "residuals exceed the stated uncertainties (chi2/dof = {:.1}): the model or the pairing may not match, intervals are optimistic",
            chi2 / dof as f64
        ));
    }
    Ok(Calibration {
        model: model.describe(),
        params,
        free: names,
        cov,
        corr,
        residuals: out_res,
        chi2,
        dof,
        rms_pct_before: rms_before,
        rms_pct_after: rms_after,
        iterations: res.iterations,
        converged: res.converged,
        warnings,
    })
}
