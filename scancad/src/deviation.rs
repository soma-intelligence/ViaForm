//! `scan.deviation`: distance from the scan surface to the fitted primitives (bounded patches),
//! with max, mean, p95 and per primitive figures.

use serde::Serialize;

use crate::mesh::Sample;
use crate::ransac::{Kind, Primitive};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PrimitiveDeviation {
    pub primitive: u32,
    pub kind: Kind,
    /// Samples whose nearest primitive is this one.
    pub count: usize,
    pub max_mm: f64,
    pub mean_mm: f64,
    pub p95_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Deviation {
    pub count: usize,
    pub max_mm: f64,
    pub mean_mm: f64,
    pub p95_mm: f64,
    pub rms_mm: f64,
    pub tolerance_mm: f64,
    /// Share of samples within the tolerance.
    pub within_tolerance: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<PrimitiveDeviation>,
}

/// Summary of unsigned distances.
pub fn summarize(d: &[f64], tol: f64) -> Deviation {
    let n = d.len();
    let mut s = d.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95 = if n == 0 { 0.0 } else { s[((n as f64 * 0.95).ceil() as usize).clamp(1, n) - 1] };
    Deviation {
        count: n,
        max_mm: s.last().copied().unwrap_or(0.0),
        mean_mm: if n == 0 { 0.0 } else { d.iter().sum::<f64>() / n as f64 },
        p95_mm: p95,
        rms_mm: if n == 0 { 0.0 } else { (d.iter().map(|x| x * x).sum::<f64>() / n as f64).sqrt() },
        tolerance_mm: tol,
        within_tolerance: if n == 0 { 1.0 } else { d.iter().filter(|x| **x <= tol).count() as f64 / n as f64 },
        regions: Vec::new(),
    }
}

/// Distance of each sample to its nearest bounded primitive.
pub fn to_primitives(samples: &[Sample], prims: &[Primitive], tol: f64) -> Result<Deviation, String> {
    if prims.is_empty() {
        return Err("no primitive to compare with (run scan.fit first)".into());
    }
    let mut d = Vec::with_capacity(samples.len());
    let mut owner = Vec::with_capacity(samples.len());
    for s in samples {
        let (k, dist) = prims
            .iter()
            .enumerate()
            .map(|(k, p)| (k, p.bounded_distance(s.p)))
            .fold((0, f64::INFINITY), |a, b| if b.1 < a.1 { b } else { a });
        d.push(dist);
        owner.push(k);
    }
    let mut out = summarize(&d, tol);
    out.regions = prims
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let mine: Vec<f64> = d.iter().zip(&owner).filter(|(_, o)| **o == k).map(|(x, _)| *x).collect();
            let s = summarize(&mine, tol);
            PrimitiveDeviation { primitive: p.id, kind: p.kind, count: s.count, max_mm: s.max_mm, mean_mm: s.mean_mm, p95_mm: s.p95_mm }
        })
        .collect();
    Ok(out)
}
