//! Field surrogate: the U-Net that maps the encoded cahier des charges to the optimal density
//! (and the stress field when the data has it), and the starting density built from it.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::domain::{Domain, Trust};
use crate::features::{problem_names, problem_values};
use crate::nn::{Adam, Grads, Tensor, UNet};
use crate::problem::{CHANNELS, DensityGrid, Problem, resample};
use crate::rng::Rng;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldConfig {
    /// Channels of the first level (then twice and four times as many).
    pub base: usize,
    pub epochs: usize,
    pub batch: usize,
    pub learning_rate: f32,
    /// Weight of the stress loss against the density loss.
    pub stress_weight: f32,
    /// Largest working grid; each side is rounded to a multiple of 4.
    pub max_resolution: [usize; 3],
}

impl Default for FieldConfig {
    fn default() -> Self {
        Self { base: 8, epochs: 120, batch: 8, learning_rate: 3e-3, stress_weight: 0.5, max_resolution: [64, 64, 32] }
    }
}

/// One training pair.
pub struct FieldExample<'a> {
    pub problem: &'a Problem,
    pub density: &'a [f32],
    pub stress: Option<&'a [f32]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldModel {
    /// Working grid of the network; problems are encoded on it and results resampled back.
    pub resolution: [usize; 3],
    pub net: UNet,
    pub has_stress: bool,
    pub domain: Domain,
    /// Mean training density on the working grid (the mean baseline).
    pub mean_density: Vec<f32>,
}

/// A predicted field on the problem's own grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldPrediction {
    pub density: DensityGrid,
    /// Von Mises stress per voxel, MPa (0 in void), when the model learned it.
    pub stress_mpa: Option<Vec<f32>>,
    pub trust: Trust,
}

fn round4(n: usize) -> usize {
    n.div_ceil(4) * 4
}

/// Working grid for a set of problems: the largest grid, capped, sides multiples of 4 (1 along
/// z when every problem is a plate).
pub fn working_resolution(problems: &[&Problem], max: [usize; 3]) -> [usize; 3] {
    let mut r = [1usize; 3];
    for p in problems {
        let d = p.grid().dims;
        for a in 0..3 {
            r[a] = r[a].max(d[a]);
        }
    }
    let mut out = [0; 3];
    for a in 0..3 {
        out[a] = if a == 2 && r[2] == 1 { 1 } else { round4(r[a]).min((max[a] / 4).max(1) * 4).max(4) };
    }
    out
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

struct Target {
    density: Vec<f32>,
    /// `ln(1 + σ / σ_scale)` on the working grid.
    stress: Option<Vec<f32>>,
}

fn target(e: &FieldExample, res: [usize; 3]) -> Target {
    let dims = e.problem.grid().dims;
    let density = resample(e.density, dims, res).into_iter().map(|v| v.clamp(0.0, 1.0)).collect();
    let stress = e.stress.map(|s| {
        let scale = e.problem.stress_scale() as f32;
        let t: Vec<f32> = s.iter().map(|v| (v.max(0.0) / scale).ln_1p()).collect();
        resample(&t, dims, res)
    });
    Target { density, stress }
}

/// Loss gradient on the network output for one example, and the loss.
fn output_grad(out: &Tensor, t: &Target, has_stress: bool, stress_weight: f32) -> (Tensor, f64) {
    let p = out.plane();
    let mut g = Tensor::zeros(out.c, out.dims);
    let inv = 1.0 / p as f32;
    let mut loss = 0.0f64;
    for i in 0..p {
        let y = t.density[i];
        let q = sigmoid(out.data[i]).clamp(1e-6, 1.0 - 1e-6);
        loss -= ((y * q.ln() + (1.0 - y) * (1.0 - q).ln()) * inv) as f64;
        g.data[i] = (q - y) * inv;
    }
    if let (true, Some(s)) = (has_stress, &t.stress) {
        for i in 0..p {
            let d = out.data[p + i] - s[i];
            loss += (stress_weight * d * d * inv) as f64;
            g.data[p + i] = 2.0 * stress_weight * d * inv;
        }
    }
    (g, loss)
}

impl FieldModel {
    pub fn train(examples: &[FieldExample], cfg: &FieldConfig, seed: u64) -> Result<Self, String> {
        if examples.is_empty() {
            return Err("field: no examples with a problem and a density".into());
        }
        if cfg.base == 0 || cfg.batch == 0 {
            return Err("field: base and batch must be positive".into());
        }
        let problems: Vec<&Problem> = examples.iter().map(|e| e.problem).collect();
        let res = working_resolution(&problems, cfg.max_resolution);
        let has_stress = examples.iter().any(|e| e.stress.is_some());
        let inputs: Vec<Tensor> = examples.par_iter().map(|e| e.problem.encode(res)).collect();
        let targets: Vec<Target> = examples.par_iter().map(|e| target(e, res)).collect();
        let mut rng = Rng::new(seed);
        let mut net = UNet::new(CHANNELS, if has_stress { 2 } else { 1 }, cfg.base, res[2] > 1, &mut rng);
        let cells: usize = res.iter().product();
        let mut mean_density = vec![0.0f32; cells];
        for t in &targets {
            for (m, v) in mean_density.iter_mut().zip(&t.density) {
                *m += v / targets.len() as f32;
            }
        }
        let mean = (mean_density.iter().sum::<f32>() / cells as f32).clamp(0.02, 0.98);
        let head = net.convs.len() - 1;
        net.convs[head].b[0] = (mean / (1.0 - mean)).ln();
        let mut adam = Adam::new(&net);
        let mut order: Vec<usize> = (0..examples.len()).collect();
        let steps_per_epoch = examples.len().div_ceil(cfg.batch);
        let total = (cfg.epochs * steps_per_epoch).max(1);
        let mut step = 0usize;
        for _ in 0..cfg.epochs {
            rng.shuffle(&mut order);
            for chunk in order.chunks(cfg.batch) {
                let grads: Vec<Grads> = chunk
                    .par_iter()
                    .map(|&i| {
                        let (out, cache) = net.forward_train(&inputs[i]);
                        let (g, _) = output_grad(&out, &targets[i], has_stress, cfg.stress_weight);
                        net.backward(&cache, &g)
                    })
                    .collect();
                let mut sum = Grads::zeros(&net);
                for g in &grads {
                    sum.add(g);
                }
                sum.scale(1.0 / chunk.len() as f32);
                // Cosine decay to 5 % of the starting rate.
                let frac = step as f32 / total as f32;
                let lr = cfg.learning_rate * (0.05 + 0.95 * 0.5 * (1.0 + (std::f32::consts::PI * frac).cos()));
                adam.step(&mut net, &sum, lr);
                step += 1;
            }
        }
        let raw: Vec<Vec<f64>> = problems.iter().map(|p| problem_values(p)).collect();
        let domain = Domain::fit(problem_names(), &raw)?;
        Ok(Self { resolution: res, net, has_stress, domain, mean_density })
    }

    pub fn check(&self, problem: &Problem) -> Trust {
        if let Err(e) = problem.validate() {
            return Trust::refused(e);
        }
        self.domain.check(&problem_values(problem))
    }

    /// The raw network output on the problem grid, without the guard (evaluation only).
    pub fn infer(&self, problem: &Problem) -> (Vec<f32>, Option<Vec<f32>>) {
        let dims = problem.grid().dims;
        let out = self.net.forward(&problem.encode(self.resolution));
        let d: Vec<f32> = out.channel(0).iter().map(|&v| sigmoid(v)).collect();
        let density = resample(&d, self.resolution, dims);
        let stress = self.has_stress.then(|| {
            let scale = problem.stress_scale() as f32;
            let s: Vec<f32> = out.channel(1).iter().map(|&v| v.max(0.0).exp_m1() * scale).collect();
            resample(&s, self.resolution, dims)
        });
        (density, stress)
    }

    /// Prediction behind the guard: `Err` carries the refusal.
    pub fn predict(&self, problem: &Problem) -> Result<FieldPrediction, Trust> {
        let trust = self.check(problem);
        if !trust.in_domain {
            return Err(trust);
        }
        let g = problem.grid();
        let (density, stress_mpa) = self.infer(problem);
        Ok(FieldPrediction { density: DensityGrid { dims: g.dims, voxel_mm: g.h, origin: g.origin, values: density }, stress_mpa, trust })
    }

    /// Starting density for the optimiser: the predicted field shifted so its mean is the volume
    /// target, clamped to `rho_min..1`.
    pub fn seed(&self, problem: &Problem, rho_min: f32) -> Result<(DensityGrid, Trust), Trust> {
        let p = self.predict(problem)?;
        let mut grid = p.density;
        match_volume(&mut grid.values, problem.volume_target as f32, rho_min);
        Ok((grid, p.trust))
    }
}

/// Shifts `v` by the constant that brings the mean of `clamp(v + s, rho_min, 1)` to `target`.
pub fn match_volume(v: &mut [f32], target: f32, rho_min: f32) {
    if v.is_empty() {
        return;
    }
    let target = target.clamp(rho_min, 1.0);
    let mean_at = |s: f32| v.iter().map(|x| (x + s).clamp(rho_min, 1.0) as f64).sum::<f64>() / v.len() as f64;
    let (mut lo, mut hi) = (-1.0f32, 1.0f32);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if mean_at(mid) < target as f64 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let s = 0.5 * (lo + hi);
    v.iter_mut().for_each(|x| *x = (*x + s).clamp(rho_min, 1.0));
}

/// Intersection over union of the voxels at or above 0.5 in `truth` and the top cells of
/// `pred` holding the same volume as the target (each prediction gets the threshold that hits
/// the volume target, so a blurry baseline is not penalised for its grey levels alone).
pub fn iou_volume_matched(pred: &[f32], truth: &[f32], volume: f64) -> f64 {
    let n = pred.len();
    let keep = ((volume.clamp(0.0, 1.0) * n as f64).round() as usize).min(n);
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&a, &b| pred[b].total_cmp(&pred[a]).then(a.cmp(&b)));
    let mut on = vec![false; n];
    for &i in &idx[..keep] {
        on[i] = true;
    }
    let (mut inter, mut uni) = (0usize, 0usize);
    for i in 0..n {
        let t = truth[i] >= 0.5;
        inter += (t && on[i]) as usize;
        uni += (t || on[i]) as usize;
    }
    if uni == 0 { 1.0 } else { inter as f64 / uni as f64 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_matching_hits_the_target() {
        let mut v: Vec<f32> = (0..100).map(|i| i as f32 / 99.0).collect();
        match_volume(&mut v, 0.3, 0.001);
        let m = v.iter().sum::<f32>() / 100.0;
        assert!((m - 0.3).abs() < 1e-3, "{m}");
        assert!(v.iter().all(|x| (0.001..=1.0).contains(x)));
    }

    #[test]
    fn iou_is_one_for_the_truth() {
        let t: Vec<f32> = (0..50).map(|i| if i < 20 { 1.0 } else { 0.0 }).collect();
        assert_eq!(iou_volume_matched(&t, &t, 0.4), 1.0);
    }
}
