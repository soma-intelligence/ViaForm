//! Minimal settings tuning: from the records of near briefs, propose the settings to try next.
//!
//! The tuned knobs are the volume fraction, the SIMP penalty, the filter radius (in voxels),
//! the final projection sharpness (log scale) and the MMA move limit, each mapped to 0..1.
//! Every record near the brief is a point (its settings) with a value (its global note, halved
//! when the verdict fails) and a weight that falls with the brief distance.
//!
//! The proposal is a small surrogate search, deterministic for a seed:
//! 1. candidates are drawn uniformly over the box, around the best record (a wide and a narrow
//!    Gaussian step) and around the five best;
//! 2. each is scored by expected improvement under a small Gaussian process fitted to the
//!    records (squared exponential kernel, records of a farther brief counted as noisier):
//!    simple Bayesian optimisation;
//! 3. the best-scoring candidate becomes the next settings, the other fields copied from the
//!    best record.
//!
//! Without records the engine defaults for the brief come back.

use serde::{Deserialize, Serialize};

use crate::mirror::{Brief, Settings};
use crate::record::GenerationRecord;

/// Number of tuned knobs.
pub const DIMS: usize = 5;

/// Knob bounds: volume fraction, penalty, filter radius in voxels, log2 of `max_beta`, move limit.
const LOW: [f64; DIMS] = [0.05, 2.0, 1.2, 0.0, 0.02];
const HIGH: [f64; DIMS] = [0.6, 5.0, 6.0, 6.0, 0.5];

/// Settings to 0..1 coordinates for a brief (the filter radius is read in voxels).
pub fn encode(s: &Settings, brief: &Brief) -> [f64; DIMS] {
    let h = brief.voxel_mm.max(1e-9);
    let raw = [s.volume_fraction, s.penal, s.filter_radius_mm / h, s.max_beta.max(1.0).log2(), s.mma.move_limit];
    let mut x = [0.0; DIMS];
    for i in 0..DIMS {
        x[i] = ((raw[i] - LOW[i]) / (HIGH[i] - LOW[i])).clamp(0.0, 1.0);
    }
    x
}

/// 0..1 coordinates back onto `base`.
pub fn decode(x: &[f64; DIMS], base: &Settings, brief: &Brief) -> Settings {
    let v = |i: usize| LOW[i] + x[i].clamp(0.0, 1.0) * (HIGH[i] - LOW[i]);
    let mut s = base.clone();
    s.volume_fraction = v(0);
    s.penal = v(1);
    s.filter_radius_mm = v(2) * brief.voxel_mm;
    s.max_beta = 2f64.powf(v(3));
    s.mma.move_limit = v(4);
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TuneOptions {
    pub seed: u64,
    /// Records farther than this ([`Brief::distance`]) are ignored.
    pub max_distance: f64,
    /// Candidates scored per proposal.
    pub candidates: usize,
    /// Gaussian step of the candidates drawn round the best records, in 0..1 units.
    pub step: f64,
    /// Kernel length of the Gaussian process, in 0..1 units.
    pub bandwidth: f64,
    /// Margin the expected improvement is measured over (higher explores more).
    pub explore: f64,
}

impl Default for TuneOptions {
    fn default() -> Self {
        Self { seed: 1, max_distance: 1.0, candidates: 512, step: 0.15, bandwidth: 0.2, explore: 0.01 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub settings: Settings,
    /// Surrogate value at the proposal (0 without data).
    pub predicted: f64,
    /// Record the proposal starts from, if any.
    pub basis: Option<String>,
    /// Records near enough to count.
    pub used: usize,
    pub rationale: String,
}

struct Point {
    x: [f64; DIMS],
    y: f64,
    w: f64,
}

/// Proposes the next settings for `brief` from `records`.
pub fn propose(records: &[GenerationRecord], brief: &Brief, opts: &TuneOptions) -> Proposal {
    let mut points = Vec::new();
    let mut best: Option<(f64, &GenerationRecord, usize)> = None;
    for r in records {
        let d = r.brief.distance(brief);
        if d > opts.max_distance {
            continue;
        }
        let y = value(r);
        let p = Point { x: encode(&r.settings, brief), y, w: (-d / 0.25).exp() };
        // Best by value, nearer brief on ties.
        if best.is_none_or(|(b, _, _)| y * p.w > b) {
            best = Some((y * p.w, r, points.len()));
        }
        points.push(p);
    }
    let Some((_, basis, bi)) = best else {
        return Proposal { settings: Settings::for_brief(brief), predicted: 0.0, basis: None, used: 0, rationale: "no record near this brief: engine defaults".into() };
    };

    let mut rng = Rng::new(opts.seed ^ (points.len() as u64).wrapping_mul(0x9e3779b97f4a7c15));
    let x_best = points[bi].x;
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&a, &b| (points[b].y * points[b].w).total_cmp(&(points[a].y * points[a].w)));
    // The GP is cubic in the records it holds: keep the best ones past a few hundred.
    order.truncate(MAX_POINTS);
    let kept: Vec<&Point> = order.iter().map(|&i| &points[i]).collect();
    let gp = Gp::fit(&kept, opts.bandwidth);
    let y_best = kept.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let elites = kept.len().min(5);

    let mut chosen = x_best;
    let mut chosen_acq = f64::NEG_INFINITY;
    let mut chosen_mu = 0.0;
    for c in 0..opts.candidates.max(1) {
        let mut x = [0.0; DIMS];
        match c % 4 {
            0 => (0..DIMS).for_each(|d| x[d] = rng.unit()),
            1 => (0..DIMS).for_each(|d| x[d] = x_best[d] + opts.step * rng.gauss()),
            2 => (0..DIMS).for_each(|d| x[d] = x_best[d] + 0.25 * opts.step * rng.gauss()),
            _ => {
                let e = kept[(rng.next_u64() % elites as u64) as usize].x;
                (0..DIMS).for_each(|d| x[d] = e[d] + 0.5 * opts.step * rng.gauss());
            }
        }
        x.iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
        let (mu, sd, nearest) = gp.predict(&x);
        if nearest < 1e-4 {
            continue; // already tried
        }
        let acq = expected_improvement(mu, sd, y_best + opts.explore);
        if acq > chosen_acq {
            chosen_acq = acq;
            chosen = x;
            chosen_mu = mu;
        }
    }
    let mut settings = decode(&chosen, &basis.settings, brief);
    settings.seed = basis.settings.seed.wrapping_add(1);
    Proposal {
        settings,
        predicted: chosen_mu,
        basis: Some(basis.id.clone()),
        used: points.len(),
        rationale: format!("{} near records, best note {:.3}; predicted {:.3}", points.len(), value(basis), chosen_mu),
    }
}

/// A record's value for the tuner: its global note, halved when the verdict fails.
fn value(r: &GenerationRecord) -> f64 {
    let s = r.verdict.score.clamp(0.0, 1.0);
    if r.verdict.passed { s } else { 0.5 * s }
}

/// Records the surrogate holds at most.
const MAX_POINTS: usize = 300;

/// A Gaussian process on the 0..1 box: squared exponential kernel, constant mean (the mean
/// value), signal variance from the values. Records of a farther brief count as noisier.
struct Gp {
    xs: Vec<[f64; DIMS]>,
    alpha: Vec<f64>,
    chol: Vec<Vec<f64>>,
    mean: f64,
    var: f64,
    length: f64,
}

impl Gp {
    fn fit(points: &[&Point], length: f64) -> Self {
        let n = points.len();
        let mean = points.iter().map(|p| p.y).sum::<f64>() / n as f64;
        let var = (points.iter().map(|p| (p.y - mean).powi(2)).sum::<f64>() / n as f64).max(0.01);
        let xs: Vec<[f64; DIMS]> = points.iter().map(|p| p.x).collect();
        let mut k = vec![vec![0.0; n]; n];
        for i in 0..n {
            for j in 0..=i {
                let v = var * kernel(&xs[i], &xs[j], length);
                k[i][j] = v;
                k[j][i] = v;
            }
            k[i][i] += var * (1e-4 + (1.0 - points[i].w.clamp(0.0, 1.0)));
        }
        let chol = cholesky(k);
        let r: Vec<f64> = points.iter().map(|p| p.y - mean).collect();
        let alpha = solve_upper_t(&chol, &solve_lower(&chol, &r));
        Self { xs, alpha, chol, mean, var, length }
    }

    /// (mean, standard deviation, distance to the nearest record) at `x`.
    fn predict(&self, x: &[f64; DIMS]) -> (f64, f64, f64) {
        let ks: Vec<f64> = self.xs.iter().map(|p| self.var * kernel(p, x, self.length)).collect();
        let mu = self.mean + ks.iter().zip(&self.alpha).map(|(a, b)| a * b).sum::<f64>();
        let v = solve_lower(&self.chol, &ks);
        let s2 = (self.var - v.iter().map(|a| a * a).sum::<f64>()).max(1e-12);
        let nearest = self.xs.iter().map(|p| p.iter().zip(x).map(|(a, b)| (a - b).powi(2)).sum::<f64>()).fold(f64::INFINITY, f64::min).sqrt();
        (mu, s2.sqrt(), nearest)
    }
}

fn kernel(a: &[f64; DIMS], b: &[f64; DIMS], length: f64) -> f64 {
    let d2: f64 = a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum();
    (-d2 / (2.0 * length * length)).exp()
}

/// Lower Cholesky factor; a pivot that would go non-positive is floored (jitter).
#[allow(clippy::needless_range_loop)] // triangular index arithmetic reads clearer
fn cholesky(mut a: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    let n = a.len();
    for j in 0..n {
        let mut d = a[j][j];
        for k in 0..j {
            d -= a[j][k] * a[j][k];
        }
        let d = d.max(1e-12).sqrt();
        a[j][j] = d;
        for i in j + 1..n {
            let mut s = a[i][j];
            for k in 0..j {
                s -= a[i][k] * a[j][k];
            }
            a[i][j] = s / d;
        }
        for i in 0..j {
            a[i][j] = 0.0;
        }
    }
    a
}

#[allow(clippy::needless_range_loop)] // triangular index arithmetic reads clearer
fn solve_lower(l: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let mut x = b.to_vec();
    for i in 0..x.len() {
        for k in 0..i {
            x[i] -= l[i][k] * x[k];
        }
        x[i] /= l[i][i];
    }
    x
}

#[allow(clippy::needless_range_loop)] // triangular index arithmetic reads clearer
fn solve_upper_t(l: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let mut x = b.to_vec();
    for i in (0..x.len()).rev() {
        for k in i + 1..x.len() {
            x[i] -= l[k][i] * x[k];
        }
        x[i] /= l[i][i];
    }
    x
}

/// Expected improvement over `target` of a normal (mu, sd).
fn expected_improvement(mu: f64, sd: f64, target: f64) -> f64 {
    let z = (mu - target) / sd;
    let pdf = (-0.5 * z * z).exp() / (std::f64::consts::TAU).sqrt();
    let cdf = 0.5 * erfc(-z / std::f64::consts::SQRT_2);
    (mu - target) * cdf + sd * pdf
}

/// Complementary error function (Numerical Recipes `erfcc`, relative error under 1.2e-7).
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let r = t * (-z * z - 1.26551223 + t * (1.00002368 + t * (0.37409196 + t * (0.09678418 + t * (-0.18628806 + t * (0.27886807 + t * (-1.13520398 + t * (1.48851587 + t * (-0.82215223 + t * 0.17087277))))))))).exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

/// SplitMix64, with Box-Muller normals: small, seedable, the same on every platform.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn gauss(&mut self) -> f64 {
        let u = self.unit().max(1e-300);
        let v = self.unit();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{Verdict, Weights};
    use crate::mirror::ResultSummary;
    use crate::record::Consent;
    use crate::record::tests::sample;

    const OPTIMUM: [f64; DIMS] = [0.3, 0.7, 0.5, 0.6, 0.4];

    /// Synthetic note: a bump at `OPTIMUM` in 0..1 coordinates.
    fn note(x: &[f64; DIMS]) -> f64 {
        let d2: f64 = x.iter().zip(OPTIMUM).map(|(a, b)| (a - b).powi(2)).sum();
        (-d2 / (2.0 * 0.2f64.powi(2))).exp()
    }

    fn record(brief: &Brief, s: Settings, i: u64) -> GenerationRecord {
        let y = note(&encode(&s, brief));
        let mut r = sample(brief.clone(), s, ResultSummary::default(), 1_795_780_800_000 + i, Consent::LocalOnly);
        r.verdict = Verdict { score: y, passed: true, failed: vec![], weights: Weights::default() };
        r
    }

    /// Two corner starts, far from the optimum.
    fn starts(brief: &Brief) -> Vec<GenerationRecord> {
        let base = Settings::for_brief(brief);
        vec![record(brief, decode(&[0.9, 0.1, 0.9, 0.1, 0.9], &base, brief), 0), record(brief, decode(&[0.95, 0.2, 0.1, 0.0, 0.8], &base, brief), 1)]
    }

    fn run(seed: u64, rounds: usize) -> Vec<f64> {
        let brief = Brief::default();
        let mut records = starts(&brief);
        let mut notes: Vec<f64> = records.iter().map(|r| r.verdict.score).collect();
        for i in 0..rounds {
            let p = propose(&records, &brief, &TuneOptions { seed, ..TuneOptions::default() });
            let r = record(&brief, p.settings, 10 + i as u64);
            notes.push(r.verdict.score);
            records.push(r);
        }
        notes
    }

    #[test]
    fn encode_decode_round_trip() {
        let brief = Brief { voxel_mm: 0.5, ..Brief::default() };
        let x = [0.1, 0.2, 0.3, 0.4, 0.5];
        let s = decode(&x, &Settings::default(), &brief);
        let y = encode(&s, &brief);
        for i in 0..DIMS {
            assert!((x[i] - y[i]).abs() < 1e-12);
        }
        assert!((s.filter_radius_mm / brief.voxel_mm - (1.2 + 0.3 * 4.8)).abs() < 1e-12);
    }

    #[test]
    fn no_records_gives_engine_defaults() {
        let brief = Brief { voxel_mm: 2.0, min_member_mm: 4.0, volume_target: Some(0.3), ..Brief::default() };
        let p = propose(&[], &brief, &TuneOptions::default());
        assert!(p.basis.is_none());
        assert_eq!(p.settings, Settings::for_brief(&brief));
        assert_eq!(p.settings.filter_radius_mm, 3.0);
        assert_eq!(p.settings.volume_fraction, 0.3);
    }

    #[test]
    fn far_briefs_are_ignored() {
        let brief = Brief::default();
        let far = Brief { method: crate::mirror::Method::Frame, objective: crate::mirror::Objective::Mass, ..Brief::default() };
        let p = propose(&starts(&far), &brief, &TuneOptions::default());
        assert_eq!(p.used, 0);
    }

    #[test]
    fn same_seed_same_proposal() {
        let brief = Brief::default();
        let rs = starts(&brief);
        let a = propose(&rs, &brief, &TuneOptions { seed: 7, ..TuneOptions::default() });
        let b = propose(&rs, &brief, &TuneOptions { seed: 7, ..TuneOptions::default() });
        let c = propose(&rs, &brief, &TuneOptions { seed: 8, ..TuneOptions::default() });
        assert_eq!(a, b);
        assert_ne!(a.settings, c.settings);
    }

    #[test]
    fn proposals_improve_on_a_synthetic_note() {
        for seed in [42, 7] {
            let notes = run(seed, 20);
            let best_by = |n: usize| notes[..n].iter().cloned().fold(0.0, f64::max);
            assert!(best_by(2) < 0.05, "starts far from the optimum: {}", best_by(2));
            assert!(best_by(7) > best_by(2), "five proposals already improve: {} then {}", best_by(2), best_by(7));
            assert!(best_by(22) > 0.9, "twenty proposals reach the optimum: {}", best_by(22));
        }
    }

    #[test]
    fn beats_random_search_on_average() {
        let rounds = 30;
        let mut tuned = 0.0;
        let mut random = 0.0;
        for seed in 1..=6u64 {
            tuned += run(seed, rounds).into_iter().fold(0.0, f64::max);
            let mut rng = Rng::new(seed * 1000);
            let mut b: f64 = 0.0;
            for _ in 0..rounds {
                let mut x = [0.0; DIMS];
                x.iter_mut().for_each(|v| *v = rng.unit());
                b = b.max(note(&x));
            }
            random += b;
        }
        assert!(tuned > random + 0.5, "tuned {tuned:.2} vs random {random:.2} over six seeds");
    }

    #[test]
    fn rng_is_reproducible() {
        let mut a = Rng::new(3);
        let mut b = Rng::new(3);
        for _ in 0..10 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut r = Rng::new(9);
        let m: f64 = (0..10_000).map(|_| r.gauss()).sum::<f64>() / 10_000.0;
        assert!(m.abs() < 0.05);
    }
}
