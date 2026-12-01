//! The trained surrogate as one versioned file (`viaform.surrogate.model/1`): scalar models,
//! field model, guards, and the validation report they were trained with.
//!
//! Rule P-D8: a surrogate never stands in for the final physical calculation. Every prediction
//! carries `physics_required: true`; the seed only starts the optimiser, whose own solve decides.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use viaform_learn::mirror::{Brief, Settings};

use crate::dataset::{Dataset, Example};
use crate::domain::{Domain, Trust};
use crate::eval::{self, Report};
use crate::features::{brief_names, brief_values, problem_names, problem_values};
use crate::field::{FieldConfig, FieldExample, FieldModel, FieldPrediction};
use crate::gp::Gp;
use crate::problem::{DensityGrid, Problem};

pub const MODEL_SCHEMA: &str = "viaform.surrogate.model/1";
pub const PREDICTION_SCHEMA: &str = "viaform.surrogate.prediction/1";
pub const SEED_SCHEMA: &str = "viaform.surrogate.seed/1";

/// What the scalar surrogate predicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    MassG,
    ComplianceNmm,
    MaxStressMpa,
}

impl Target {
    pub const ALL: [Target; 3] = [Target::MassG, Target::ComplianceNmm, Target::MaxStressMpa];

    pub fn name(self) -> &'static str {
        match self {
            Target::MassG => "mass_g",
            Target::ComplianceNmm => "compliance_nmm",
            Target::MaxStressMpa => "max_stress_mpa",
        }
    }

    /// The recorded value, when it is usable (positive, finite).
    pub fn of(self, e: &Example) -> Option<f64> {
        let r = e.result.as_ref()?;
        let v = match self {
            Target::MassG => r.mass_g,
            Target::ComplianceNmm => r.compliance,
            Target::MaxStressMpa => r.max_stress_mpa,
        };
        (v.is_finite() && v > 0.0).then_some(v)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScalarModel {
    /// Descriptors include the spatial problem (every training example had one).
    pub uses_problem: bool,
    pub domain: Domain,
    /// One process per target, on `ln(value)`.
    pub targets: Vec<(Target, Gp)>,
}

/// A scalar prediction: the median `value` and a two-sigma band.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub value: f64,
    pub low: f64,
    pub high: f64,
    /// Standard deviation of `ln(value)`: about the relative uncertainty.
    pub log_sd: f64,
}

/// What the surrogate is asked about.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Query {
    #[serde(default)]
    pub brief: Option<Brief>,
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub problem: Option<Problem>,
}

/// Brief of a problem when the caller gives only the problem (material at its default).
pub fn brief_of(p: &Problem) -> Brief {
    Brief { min: p.min, max: p.max, voxel_mm: p.voxel_mm, load_cases: 1, peak_force_n: p.peak_force(), volume_target: Some(p.volume_target), process: p.process, ..Brief::default() }
}

impl ScalarModel {
    /// Descriptor of a query, or why it cannot be built.
    pub fn descriptor(&self, q: &Query) -> Result<Vec<f64>, String> {
        let brief = match (&q.brief, &q.problem) {
            (Some(b), _) => b.clone(),
            (None, Some(p)) => brief_of(p),
            (None, None) => return Err("a brief or a problem is needed".into()),
        };
        let settings = q.settings.clone().unwrap_or_else(|| Settings::for_brief(&brief));
        let mut v = brief_values(&brief, &settings);
        if self.uses_problem {
            match &q.problem {
                Some(p) => v.extend(problem_values(p)),
                None => return Err("this model was trained with spatial problems: a problem is needed".into()),
            }
        }
        Ok(v)
    }

    pub fn names(uses_problem: bool) -> Vec<String> {
        let mut n = brief_names();
        if uses_problem {
            n.extend(problem_names());
        }
        n
    }

    pub fn descriptor_of(e: &Example, uses_problem: bool) -> Option<Vec<f64>> {
        let b = e.brief.as_ref()?;
        let s = e.settings.as_ref()?;
        let mut v = brief_values(b, s);
        if uses_problem {
            v.extend(problem_values(e.problem.as_ref()?));
        }
        Some(v)
    }

    pub fn train(train: &[&Example], max_points: usize) -> Result<Option<Self>, String> {
        let usable: Vec<&Example> = train.iter().copied().filter(|e| e.brief.is_some() && e.settings.is_some() && e.result.is_some()).collect();
        if usable.len() < 3 {
            return Ok(None);
        }
        let uses_problem = usable.iter().all(|e| e.problem.is_some());
        let names = Self::names(uses_problem);
        // Deterministic thinning to `max_points`, evenly through the store order.
        let n = usable.len();
        let pick: Vec<&Example> = if n > max_points.max(3) { (0..max_points).map(|i| usable[i * n / max_points]).collect() } else { usable };
        let raw: Vec<Vec<f64>> = pick.iter().map(|e| Self::descriptor_of(e, uses_problem).expect("checked above")).collect();
        let domain = Domain::fit(names, &raw)?;
        let mut targets = Vec::new();
        for t in Target::ALL {
            let (xs, ys): (Vec<Vec<f64>>, Vec<f64>) = pick.iter().zip(&raw).filter_map(|(e, r)| t.of(e).map(|v| (domain.standardize(r), v.ln()))).unzip();
            if xs.len() >= 3 {
                targets.push((t, Gp::fit(xs, &ys)?));
            }
        }
        if targets.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self { uses_problem, domain, targets }))
    }

    /// Estimates without the guard (evaluation only).
    pub fn estimate(&self, desc: &[f64]) -> Vec<(Target, Estimate)> {
        let z = self.domain.standardize(desc);
        self.targets
            .iter()
            .map(|(t, gp)| {
                let (mu, sd) = gp.predict(&z);
                (*t, Estimate { value: mu.exp(), low: (mu - 2.0 * sd).exp(), high: (mu + 2.0 * sd).exp(), log_sd: sd })
            })
            .collect()
    }

    /// Estimates behind the guard. Confidence also falls with the predictive spread.
    pub fn predict(&self, q: &Query) -> Result<(Vec<(Target, Estimate)>, Trust), Trust> {
        let desc = self.descriptor(q).map_err(Trust::refused)?;
        let mut trust = self.domain.check(&desc);
        if !trust.in_domain {
            return Err(trust);
        }
        let est = self.estimate(&desc);
        let worst = est.iter().map(|(_, e)| e.log_sd).fold(0.0, f64::max);
        trust.confidence *= (-worst).exp();
        Ok((est, trust))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrainOptions {
    pub seed: u64,
    /// Share of examples kept for validation (by identifier hash).
    pub val_share: f64,
    /// Only records whose verdict passed.
    pub passed_only: bool,
    /// Cap on the Gaussian process training points.
    pub max_gp_points: usize,
    pub field: FieldConfig,
}

impl Default for TrainOptions {
    fn default() -> Self {
        Self { seed: 1, val_share: 0.2, passed_only: false, max_gp_points: 600, field: FieldConfig::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurrogateModel {
    pub schema: String,
    /// Crate version that trained it.
    pub surrogate_version: String,
    pub options: TrainOptions,
    pub train_examples: usize,
    pub validation_examples: usize,
    pub scalar: Option<ScalarModel>,
    pub field: Option<FieldModel>,
    pub report: Report,
}

/// The answer to a query. Values are absent when refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    pub schema: String,
    /// Always true (P-D8): run the physical solve before trusting the part.
    pub physics_required: bool,
    pub refused: bool,
    /// By target name (`mass_g`, `compliance_nmm`, `max_stress_mpa`).
    pub scalars: Option<BTreeMap<String, Estimate>>,
    pub scalar_trust: Option<Trust>,
    pub field: Option<FieldPrediction>,
    pub field_trust: Option<Trust>,
}

/// A starting density for the optimiser, or the refusal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seed {
    pub schema: String,
    pub physics_required: bool,
    pub refused: bool,
    pub grid: Option<DensityGrid>,
    pub volume_fraction: Option<f64>,
    pub trust: Trust,
}

impl SurrogateModel {
    pub fn train(ds: &Dataset, opts: &TrainOptions) -> Result<Self, String> {
        let keep = |e: &&Example| !opts.passed_only || e.passed != Some(false);
        let (train, val) = ds.split(opts.val_share);
        let train: Vec<&Example> = train.into_iter().filter(keep).collect();
        let val: Vec<&Example> = val.into_iter().filter(keep).collect();
        let scalar = ScalarModel::train(&train, opts.max_gp_points)?;
        let fex: Vec<FieldExample> = train
            .iter()
            .filter_map(|e| Some(FieldExample { problem: e.problem.as_ref()?, density: e.density.as_deref()?, stress: e.stress.as_deref() }))
            .collect();
        let field = if fex.is_empty() { None } else { Some(FieldModel::train(&fex, &opts.field, opts.seed)?) };
        if scalar.is_none() && field.is_none() {
            return Err(format!("no usable examples: {} in the store, need at least 3 with results or 1 with a density field", ds.examples.len()));
        }
        let mut m = Self {
            schema: MODEL_SCHEMA.into(),
            surrogate_version: env!("CARGO_PKG_VERSION").into(),
            options: opts.clone(),
            train_examples: train.len(),
            validation_examples: val.len(),
            scalar,
            field,
            report: Report::default(),
        };
        m.report = eval::evaluate(&m, &train, &val);
        Ok(m)
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("model file: {e}"))?;
        match v.get("schema").and_then(|s| s.as_str()) {
            Some(MODEL_SCHEMA) => {}
            Some(other) => return Err(format!("model schema {other} is not {MODEL_SCHEMA}")),
            None => return Err("model file has no schema".into()),
        }
        let mut m: Self = serde_json::from_value(v).map_err(|e| format!("model file: {e}"))?;
        if let Some(s) = m.scalar.as_mut() {
            for (_, gp) in &mut s.targets {
                gp.prepare()?;
            }
        }
        Ok(m)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        fs::write(path, self.to_json()?).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        Self::from_json(&fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)
    }

    pub fn predict(&self, q: &Query, with_field: bool) -> Prediction {
        let mut p = Prediction { schema: PREDICTION_SCHEMA.into(), physics_required: true, refused: false, scalars: None, scalar_trust: None, field: None, field_trust: None };
        if let Some(s) = &self.scalar {
            match s.predict(q) {
                Ok((est, t)) => {
                    p.scalars = Some(est.into_iter().map(|(t, e)| (t.name().to_string(), e)).collect());
                    p.scalar_trust = Some(t);
                }
                Err(t) => p.scalar_trust = Some(t),
            }
        }
        if with_field {
            match (&self.field, &q.problem) {
                (Some(f), Some(prob)) => match f.predict(prob) {
                    Ok(fp) => {
                        p.field_trust = Some(fp.trust.clone());
                        p.field = Some(fp);
                    }
                    Err(t) => p.field_trust = Some(t),
                },
                (Some(_), None) => p.field_trust = Some(Trust::refused("a problem is needed for a field".into())),
                _ => {}
            }
        }
        p.refused = p.scalars.is_none() && p.field.is_none();
        p
    }

    pub fn seed(&self, problem: &Problem, rho_min: f32) -> Seed {
        let mut s = Seed { schema: SEED_SCHEMA.into(), physics_required: true, refused: true, grid: None, volume_fraction: None, trust: Trust::refused("this model has no field surrogate".into()) };
        if let Some(f) = &self.field {
            match f.seed(problem, rho_min) {
                Ok((g, t)) => {
                    s.volume_fraction = Some(g.values.iter().map(|&v| v as f64).sum::<f64>() / g.values.len().max(1) as f64);
                    s.grid = Some(g);
                    s.trust = t;
                    s.refused = false;
                }
                Err(t) => s.trust = t,
            }
        }
        s
    }
}
