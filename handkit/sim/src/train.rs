//! Training, as for the drone (sim/src/train.rs): the policy parameters by the cross-entropy
//! method, then the neural correction by evolution strategies (mirrored sampling, rank-weighted
//! steps with Adam), every candidate scored on the same randomized episodes (common random
//! numbers), episodes run in parallel with rayon. Held-out evaluation with Wilson 95 %
//! intervals.

use std::sync::Arc;

use rayon::prelude::*;
use serde::Serialize;
use viaform_kin::math::Rng;

use crate::catch::{Dr, EpisodeCfg, Kinematics, NP, Outcome, PARAMS, Policy, run_episode};
use crate::model::BallKind;
use crate::net::{NET_SIZE, Net};
use crate::spec::HandSpec;

/// Episode set: seeds and balls. Training seeds and held-out seeds never overlap (held-out
/// seeds start at 1_000_000).
pub fn episodes(n: usize, offset: u64, balls: &[BallKind], randomize: bool) -> Vec<EpisodeCfg> {
    let mut out = vec![];
    for i in 0..n {
        let seed = offset + i as u64;
        let ball = balls[i % balls.len()];
        out.push(EpisodeCfg { dr: Dr::sample(ball, seed, randomize), throw_seed: seed.wrapping_mul(7919).wrapping_add(1), record_hz: None });
    }
    out
}

/// Runs every episode in parallel.
pub fn run_all(spec: &HandSpec, kin: &Arc<Kinematics>, pol: &Policy, net: Option<Arc<Net>>, eps: &[EpisodeCfg]) -> Vec<Outcome> {
    eps.par_iter().map(|e| run_episode(spec, kin, pol, net.clone(), e, None)).collect()
}

pub fn score(o: &[Outcome]) -> f64 {
    o.iter().map(|x| x.score).sum::<f64>() / o.len().max(1) as f64
}

pub fn success(o: &[Outcome]) -> f64 {
    o.iter().filter(|x| x.success).count() as f64 / o.len().max(1) as f64
}

/// Wilson score interval, 95 %.
pub fn wilson(k: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let z = 1.959964;
    let nf = n as f64;
    let p = k as f64 / nf;
    let den = 1.0 + z * z / nf;
    let c = (p + z * z / (2.0 * nf)) / den;
    let h = z * ((p * (1.0 - p) / nf + z * z / (4.0 * nf * nf)).sqrt()) / den;
    ((c - h).max(0.0), (c + h).min(1.0))
}

#[derive(Clone, Debug, Serialize)]
pub struct IterLog {
    pub iter: usize,
    pub best: f64,
    pub mean: f64,
    pub success_of_mean: f64,
    pub seconds: f64,
}

pub struct CemOpts {
    pub iters: usize,
    pub pop: usize,
    pub elite: usize,
    pub episodes: usize,
    pub seed: u64,
}

/// Cross-entropy method on the policy parameters (normalised to their bounds).
pub fn cem(spec: &HandSpec, kin: &Arc<Kinematics>, start: &Policy, o: &CemOpts, log: &mut Vec<IterLog>) -> Policy {
    let mut mean: Vec<f64> = start.x.clone();
    let mut std: Vec<f64> = PARAMS.iter().map(|p| 0.25 * (p.3 - p.2)).collect();
    let mut rng = Rng::new(o.seed);
    let balls = [BallKind::Tennis, BallKind::Foam];
    let mut best_ever = (f64::NEG_INFINITY, start.clone());
    for it in 0..o.iters {
        let t0 = std::time::Instant::now();
        let eps = episodes(o.episodes, o.seed * 1000 + (it as u64) * 10_000, &balls, true);
        let mut cands: Vec<Policy> = vec![Policy { x: mean.clone() }];
        while cands.len() < o.pop {
            let mut p = Policy { x: (0..NP).map(|i| mean[i] + std[i] * rng.normal()).collect() };
            p.clamp();
            cands.push(p);
        }
        // Every (candidate, episode) pair in one parallel pool.
        let jobs: Vec<(usize, usize)> = (0..cands.len()).flat_map(|c| (0..eps.len()).map(move |e| (c, e))).collect();
        let res: Vec<f64> = jobs.par_iter().map(|&(c, e)| run_episode(spec, kin, &cands[c], None, &eps[e], None).score).collect();
        let mut scores: Vec<(f64, usize)> = (0..cands.len()).map(|c| (res[c * eps.len()..(c + 1) * eps.len()].iter().sum::<f64>() / eps.len() as f64, c)).collect();
        let mean_score = scores[0].0;
        scores.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let elite: Vec<&Policy> = scores.iter().take(o.elite).map(|s| &cands[s.1]).collect();
        if scores[0].0 > best_ever.0 {
            best_ever = (scores[0].0, cands[scores[0].1].clone());
        }
        for i in 0..NP {
            let m = elite.iter().map(|p| p.x[i]).sum::<f64>() / elite.len() as f64;
            let v = elite.iter().map(|p| (p.x[i] - m).powi(2)).sum::<f64>() / elite.len() as f64;
            mean[i] = m;
            std[i] = (v.sqrt() + 0.02 * (PARAMS[i].3 - PARAMS[i].2)).min(0.3 * (PARAMS[i].3 - PARAMS[i].2));
        }
        let l = IterLog { iter: it, best: scores[0].0, mean: mean_score, success_of_mean: f64::NAN, seconds: t0.elapsed().as_secs_f64() };
        eprintln!("CEM {it}: best {:.3} mean-candidate {:.3} ({:.1} s)", l.best, l.mean, l.seconds);
        log.push(l);
    }
    let mut p = Policy { x: mean };
    p.clamp();
    p
}

pub struct EsOpts {
    pub iters: usize,
    pub pairs: usize,
    pub sigma: f64,
    pub lr: f64,
    pub episodes: usize,
    pub seed: u64,
}

/// Evolution strategies on the correction net (Salimans et al. 2017): mirrored pairs,
/// centred ranks, Adam.
pub fn es(spec: &HandSpec, kin: &Arc<Kinematics>, pol: &Policy, o: &EsOpts, log: &mut Vec<IterLog>) -> Net {
    let mut theta = Net::zeros().w;
    let mut rng = Rng::new(o.seed);
    for w in theta.iter_mut() {
        *w = 0.05 * rng.normal();
    }
    // Small output layer so the net starts close to zero correction.
    let (mut m, mut v) = (vec![0.0; NET_SIZE], vec![0.0; NET_SIZE]);
    let balls = [BallKind::Tennis, BallKind::Foam];
    let (b1, b2) = (0.9, 0.999);
    let mut best = (f64::NEG_INFINITY, theta.clone());
    for it in 0..o.iters {
        let t0 = std::time::Instant::now();
        let eps = episodes(o.episodes, 5_000_000 + o.seed * 1000 + (it as u64) * 10_000, &balls, true);
        let noise: Vec<Vec<f64>> = (0..o.pairs).map(|_| (0..NET_SIZE).map(|_| rng.normal()).collect()).collect();
        let mut nets: Vec<Arc<Net>> = vec![Arc::new(Net { w: theta.clone() })];
        for n in &noise {
            for s in [1.0, -1.0] {
                nets.push(Arc::new(Net { w: theta.iter().zip(n).map(|(t, e)| t + s * o.sigma * e).collect() }));
            }
        }
        let jobs: Vec<(usize, usize)> = (0..nets.len()).flat_map(|c| (0..eps.len()).map(move |e| (c, e))).collect();
        let res: Vec<f64> = jobs.par_iter().map(|&(c, e)| run_episode(spec, kin, pol, Some(nets[c].clone()), &eps[e], None).score).collect();
        let sc: Vec<f64> = (0..nets.len()).map(|c| res[c * eps.len()..(c + 1) * eps.len()].iter().sum::<f64>() / eps.len() as f64).collect();
        let centre = sc[0];
        if centre > best.0 {
            best = (centre, theta.clone());
        }
        // Centred ranks of the 2 * pairs perturbed scores.
        let pert = &sc[1..];
        let mut idx: Vec<usize> = (0..pert.len()).collect();
        idx.sort_by(|a, b| pert[*a].partial_cmp(&pert[*b]).unwrap());
        let mut rank = vec![0.0; pert.len()];
        for (r, &i) in idx.iter().enumerate() {
            rank[i] = r as f64 / (pert.len() - 1) as f64 - 0.5;
        }
        let mut g = vec![0.0; NET_SIZE];
        for (k, n) in noise.iter().enumerate() {
            let d = rank[2 * k] - rank[2 * k + 1];
            for i in 0..NET_SIZE {
                g[i] += d * n[i];
            }
        }
        let t = (it + 1) as i32;
        for i in 0..NET_SIZE {
            let gi = g[i] / (o.pairs as f64 * o.sigma) - 0.005 * theta[i];
            m[i] = b1 * m[i] + (1.0 - b1) * gi;
            v[i] = b2 * v[i] + (1.0 - b2) * gi * gi;
            let mh = m[i] / (1.0 - b1.powi(t));
            let vh = v[i] / (1.0 - b2.powi(t));
            theta[i] += o.lr * mh / (vh.sqrt() + 1e-8);
        }
        let l = IterLog { iter: it, best: pert.iter().cloned().fold(f64::NEG_INFINITY, f64::max), mean: centre, success_of_mean: f64::NAN, seconds: t0.elapsed().as_secs_f64() };
        eprintln!("ES {it}: centre {:.3} best perturbed {:.3} ({:.1} s)", l.mean, l.best, l.seconds);
        log.push(l);
    }
    // Keep the final weights (the centre scores are noisy single draws; the held-out table
    // decides whether the net helps).
    let _ = best;
    Net { w: theta }
}
