//! Validation metrics against two baselines: the training mean and the nearest training
//! example (by descriptor). A surrogate that does not beat the nearest neighbour is not worth
//! its file.

use serde::{Deserialize, Serialize};

use crate::dataset::Example;
use crate::features::problem_values;
use crate::field::iou_volume_matched;
use crate::model::{ScalarModel, SurrogateModel, Target};
use crate::problem::resample;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScalarMetrics {
    pub target: String,
    pub validation: usize,
    /// Mean relative error `|predicted - true| / true`.
    pub model_rel_error: f64,
    pub mean_rel_error: f64,
    pub nearest_rel_error: f64,
    /// Share of validation values inside the predicted two-sigma band.
    pub coverage_2sd: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldMetrics {
    pub validation: usize,
    /// Volume-matched IoU against the true density thresholded at 0.5 (see
    /// [`iou_volume_matched`]).
    pub model_iou: f64,
    pub mean_iou: f64,
    pub nearest_iou: f64,
    /// Mean absolute density error.
    pub model_mae: f64,
    pub mean_mae: f64,
    pub nearest_mae: f64,
    /// Relative error of the worst stress in the solid, when stress was learned.
    pub model_stress_rel_error: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub scalar: Vec<ScalarMetrics>,
    pub field: Option<FieldMetrics>,
    /// Share of validation queries the guard refused (they are still scored above, to show what
    /// the raw model would have said).
    pub refused_share: f64,
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

pub fn evaluate(m: &SurrogateModel, train: &[&Example], val: &[&Example]) -> Report {
    let mut report = Report::default();
    let mut asked = 0usize;
    let mut refused = 0usize;
    if let Some(s) = &m.scalar {
        let tr: Vec<(&Example, Vec<f64>)> = train.iter().filter_map(|e| ScalarModel::descriptor_of(e, s.uses_problem).map(|d| (*e, d))).collect();
        let va: Vec<(&Example, Vec<f64>)> = val.iter().filter_map(|e| ScalarModel::descriptor_of(e, s.uses_problem).map(|d| (*e, d))).collect();
        for (_, d) in &va {
            asked += 1;
            refused += (!s.domain.check(d).in_domain) as usize;
        }
        let tz: Vec<Vec<f64>> = tr.iter().map(|(_, d)| s.domain.standardize(d)).collect();
        for (t, _) in &s.targets {
            let t = *t;
            let logs: Vec<f64> = tr.iter().filter_map(|(e, _)| t.of(e).map(f64::ln)).collect();
            let base = mean(&logs).exp();
            let (mut em, mut eb, mut en, mut cover, mut n) = (Vec::new(), Vec::new(), Vec::new(), 0usize, 0usize);
            for (e, d) in &va {
                let Some(truth) = t.of(e) else { continue };
                let est = s.estimate(d).into_iter().find(|(x, _)| *x == t).map(|(_, e)| e).expect("target trained");
                let z = s.domain.standardize(d);
                let nearest = tr
                    .iter()
                    .zip(&tz)
                    .filter_map(|((e, _), p)| t.of(e).map(|v| (v, p.iter().zip(&z).map(|(a, b)| (a - b) * (a - b)).sum::<f64>())))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(v, _)| v)
                    .unwrap_or(base);
                em.push((est.value - truth).abs() / truth);
                eb.push((base - truth).abs() / truth);
                en.push((nearest - truth).abs() / truth);
                cover += (truth >= est.low && truth <= est.high) as usize;
                n += 1;
            }
            report.scalar.push(ScalarMetrics {
                target: t.name().into(),
                validation: n,
                model_rel_error: mean(&em),
                mean_rel_error: mean(&eb),
                nearest_rel_error: mean(&en),
                coverage_2sd: if n == 0 { 0.0 } else { cover as f64 / n as f64 },
            });
        }
    }
    if let Some(f) = &m.field {
        let tr: Vec<&Example> = train.iter().copied().filter(|e| e.problem.is_some() && e.density.is_some()).collect();
        let va: Vec<&Example> = val.iter().copied().filter(|e| e.problem.is_some() && e.density.is_some()).collect();
        let tr_desc: Vec<Vec<f64>> = tr.iter().map(|e| problem_values(e.problem.as_ref().unwrap())).collect();
        let mut fm = FieldMetrics { validation: va.len(), ..Default::default() };
        let (mut iou, mut mae) = ([Vec::new(), Vec::new(), Vec::new()], [Vec::new(), Vec::new(), Vec::new()]);
        let mut stress_err = Vec::new();
        for e in &va {
            let p = e.problem.as_ref().unwrap();
            let truth = e.density.as_ref().unwrap();
            let dims = p.grid().dims;
            asked += 1;
            refused += (!f.check(p).in_domain) as usize;
            let (pred, stress) = f.infer(p);
            let mean_field = resample(&f.mean_density, f.resolution, dims);
            let d = problem_values(p);
            let (k, _) = nearest(&f.domain, &tr_desc, &d);
            let nb = tr[k];
            let nb_field = resample(nb.density.as_ref().unwrap(), nb.problem.as_ref().unwrap().grid().dims, f.resolution);
            let nb_field = resample(&nb_field, f.resolution, dims);
            for (j, cand) in [&pred, &mean_field, &nb_field].into_iter().enumerate() {
                iou[j].push(iou_volume_matched(cand, truth, p.volume_target));
                mae[j].push(cand.iter().zip(truth.iter()).map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / truth.len() as f64);
            }
            if let (Some(sp), Some(st)) = (stress, e.stress.as_ref()) {
                let worst = |s: &[f32]| s.iter().zip(truth.iter()).filter(|(_, d)| **d >= 0.5).map(|(v, _)| *v as f64).fold(0.0, f64::max);
                let (wp, wt) = (worst(&sp), worst(st));
                if wt > 0.0 {
                    stress_err.push((wp - wt).abs() / wt);
                }
            }
        }
        fm.model_iou = mean(&iou[0]);
        fm.mean_iou = mean(&iou[1]);
        fm.nearest_iou = mean(&iou[2]);
        fm.model_mae = mean(&mae[0]);
        fm.mean_mae = mean(&mae[1]);
        fm.nearest_mae = mean(&mae[2]);
        fm.model_stress_rel_error = (!stress_err.is_empty()).then(|| mean(&stress_err));
        report.field = Some(fm);
    }
    report.refused_share = if asked == 0 { 0.0 } else { refused as f64 / asked as f64 };
    report
}

fn nearest(domain: &crate::domain::Domain, train: &[Vec<f64>], d: &[f64]) -> (usize, f64) {
    let z = domain.standardize(d);
    train
        .iter()
        .enumerate()
        .map(|(i, t)| (i, domain.standardize(t).iter().zip(&z).map(|(a, b)| (a - b) * (a - b)).sum::<f64>()))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, f64::INFINITY))
}

/// Target names, for the schema.
pub fn target_names() -> Vec<&'static str> {
    Target::ALL.iter().map(|t| t.name()).collect()
}
