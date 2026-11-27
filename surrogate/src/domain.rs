//! The guard: is a query inside what the training data covered?
//!
//! Two tests, both must pass. Each descriptor must sit within the training range widened by
//! 10 % of that range (a descriptor that never varied, such as the process, must match exactly).
//! And the distance to the k-th nearest training point, in standardised units, must stay under a
//! threshold learned from the data: 1.5 times the 95th percentile of the same distance measured
//! leave-one-out on the training set. Outside, the surrogate refuses: no number comes out.

use serde::{Deserialize, Serialize};

/// What the guard says about one query.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trust {
    pub in_domain: bool,
    /// 0..1: 0 when refused; from 1 at a training point down to 0.5 at the threshold.
    pub confidence: f64,
    /// Distance to the k-th nearest training point, standardised units.
    pub distance: f64,
    pub threshold: f64,
    /// Why the query was refused, in words.
    pub reasons: Vec<String>,
}

impl Trust {
    pub fn refused(reason: String) -> Self {
        Self { in_domain: false, confidence: 0.0, distance: f64::MAX, threshold: 0.0, reasons: vec![reason] }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Domain {
    pub names: Vec<String>,
    pub mean: Vec<f64>,
    /// Standard deviation per descriptor; 1 where it never varied (the standardised value is 0).
    pub scale: Vec<f64>,
    pub lo: Vec<f64>,
    pub hi: Vec<f64>,
    /// Training points, standardised.
    pub points: Vec<Vec<f64>>,
    pub k: usize,
    pub threshold: f64,
}

fn dist(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f64>().sqrt()
}

impl Domain {
    pub fn fit(names: Vec<String>, raw: &[Vec<f64>]) -> Result<Self, String> {
        let n = raw.len();
        if n == 0 {
            return Err("domain: no training points".into());
        }
        let d = names.len();
        if raw.iter().any(|r| r.len() != d) {
            return Err("domain: descriptor length mismatch".into());
        }
        let mut mean = vec![0.0; d];
        let mut lo = vec![f64::INFINITY; d];
        let mut hi = vec![f64::NEG_INFINITY; d];
        for r in raw {
            for j in 0..d {
                mean[j] += r[j] / n as f64;
                lo[j] = lo[j].min(r[j]);
                hi[j] = hi[j].max(r[j]);
            }
        }
        let mut scale = vec![0.0; d];
        for r in raw {
            for j in 0..d {
                scale[j] += (r[j] - mean[j]).powi(2) / n as f64;
            }
        }
        for (j, s) in scale.iter_mut().enumerate() {
            *s = s.sqrt();
            if *s <= 1e-12 * mean[j].abs().max(1.0) {
                *s = 1.0;
            }
        }
        let mut dom = Self { names, mean, scale, lo, hi, points: Vec::new(), k: 1, threshold: 0.0 };
        dom.points = raw.iter().map(|r| dom.standardize(r)).collect();
        dom.k = 3.min(n.saturating_sub(1)).max(1);
        if n > 1 {
            let mut loo: Vec<f64> = (0..n).map(|i| dom.kth(&dom.points[i], Some(i))).collect();
            loo.sort_by(f64::total_cmp);
            let q = loo[((0.95 * (n - 1) as f64).round() as usize).min(n - 1)];
            dom.threshold = 1.5 * q + 1e-9;
        } else {
            dom.threshold = 1e-9;
        }
        Ok(dom)
    }

    pub fn standardize(&self, raw: &[f64]) -> Vec<f64> {
        raw.iter().enumerate().map(|(j, v)| (v - self.mean[j]) / self.scale[j]).collect()
    }

    /// Distance from a standardised point to its k-th nearest training point (skipping `skip`).
    fn kth(&self, z: &[f64], skip: Option<usize>) -> f64 {
        let mut d: Vec<f64> = self.points.iter().enumerate().filter(|(i, _)| Some(*i) != skip).map(|(_, p)| dist(z, p)).collect();
        if d.is_empty() {
            return f64::INFINITY;
        }
        let k = self.k.min(d.len());
        d.select_nth_unstable_by(k - 1, f64::total_cmp);
        d[k - 1]
    }

    /// Index of and distance to the nearest training point.
    pub fn nearest(&self, raw: &[f64]) -> (usize, f64) {
        let z = self.standardize(raw);
        self.points.iter().enumerate().map(|(i, p)| (i, dist(&z, p))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, f64::INFINITY))
    }

    pub fn check(&self, raw: &[f64]) -> Trust {
        if raw.len() != self.names.len() {
            return Trust::refused(format!("descriptor has {} values, the model expects {}", raw.len(), self.names.len()));
        }
        let mut reasons = Vec::new();
        for j in 0..raw.len() {
            let v = raw[j];
            if !v.is_finite() {
                reasons.push(format!("{} is not finite", self.names[j]));
                continue;
            }
            let span = self.hi[j] - self.lo[j];
            if span <= 1e-12 * self.lo[j].abs().max(1.0) {
                if (v - self.lo[j]).abs() > 1e-6 * self.lo[j].abs().max(1.0) {
                    reasons.push(format!("{} = {v:.4} but every training example had {:.4}", self.names[j], self.lo[j]));
                }
            } else {
                let m = 0.1 * span;
                if v < self.lo[j] - m || v > self.hi[j] + m {
                    reasons.push(format!("{} = {v:.4} is outside the training range {:.4} to {:.4}", self.names[j], self.lo[j], self.hi[j]));
                }
            }
        }
        let d = self.kth(&self.standardize(raw), None).min(f64::MAX);
        if d.is_nan() || d > self.threshold {
            reasons.push(format!("too far from the training examples: distance {d:.3} over threshold {:.3}", self.threshold));
        }
        let in_domain = reasons.is_empty();
        let confidence = if in_domain { (1.0 - 0.5 * d / self.threshold).clamp(0.0, 1.0) } else { 0.0 };
        Trust { in_domain, confidence, distance: d, threshold: self.threshold, reasons }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_outside_and_accepts_inside() {
        let raw: Vec<Vec<f64>> = (0..50).map(|i| vec![i as f64 / 49.0, ((i * 7) % 50) as f64 / 49.0, 1.0]).collect();
        let d = Domain::fit(vec!["a".into(), "b".into(), "c".into()], &raw).unwrap();
        assert!(d.check(&[0.5, 0.5, 1.0]).in_domain);
        let t = d.check(&[2.0, 0.5, 1.0]);
        assert!(!t.in_domain && t.reasons[0].contains("a = 2"));
        assert!(!d.check(&[0.5, 0.5, 2.0]).in_domain, "a constant descriptor must match");
        assert_eq!(d.check(&[0.5, 0.5]).confidence, 0.0);
    }
}
