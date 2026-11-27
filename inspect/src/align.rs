//! Rigid registration of a scan onto the design: point-to-plane ICP (Besl and McKay 1992; Chen and
//! Medioni 1992) on the triangle grid. Never fits scale: a similarity would absorb the very
//! shrinkage the inspection measures.
//!
//! Two modes, as the design asks:
//! * `best_fit`: every scan point counts the same, to see the shape alone;
//! * `datums`: after a best fit, only the points on the datum faces A, B, C count, weighted
//!   1e4, 1e2 and 1 per point share, so A fixes three degrees of freedom, B two and C one (3-2-1),
//!   as the drawing defines the part.

use serde::Serialize;

use crate::geom::{Rigid, V3, cross, dot, rotation_from_vector, solve, sub};
use crate::grid::{Feature, TriGrid};
use crate::mesh::{Aabb, Mesh};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignMethod {
    BestFit,
    Datums,
}

#[derive(Debug, Clone)]
pub struct AlignSpec {
    pub method: AlignMethod,
    /// Region names of the datum faces, A first.
    pub datums: Vec<String>,
    /// Starting pose (scan to design). Default: centroids matched, no rotation (the part lies
    /// face down as printed, so the print orientation is the first guess).
    pub initial: Option<Rigid>,
    /// Keep only scan points within this distance of the design's box after the first guess.
    pub crop_mm: Option<f64>,
    /// Final pairing distance.
    pub max_distance_mm: f64,
    pub max_iterations: usize,
    /// Scan points used at most (evenly picked).
    pub max_points: usize,
}

impl Default for AlignSpec {
    fn default() -> Self {
        AlignSpec {
            method: AlignMethod::BestFit,
            datums: Vec::new(),
            initial: None,
            crop_mm: Some(10.0),
            max_distance_mm: 1.0,
            max_iterations: 80,
            max_points: 40_000,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AlignResult {
    pub method: AlignMethod,
    /// Scan (scaled) to design.
    #[serde(skip)]
    pub transform: Rigid,
    /// Row-major 4x4, translation in mm.
    pub matrix: [f64; 16],
    pub rotation_deg: f64,
    pub translation_mm: V3,
    /// RMS point-to-plane distance of the paired points in the final pose.
    pub rms_mm: f64,
    /// Paired points in the final pose.
    pub points: usize,
    pub iterations: usize,
    pub converged: bool,
    pub datums: Vec<DatumFit>,
    /// Always false.
    pub allow_scale: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DatumFit {
    pub name: String,
    pub points: usize,
    pub rms_mm: f64,
}

struct Pair {
    p: V3,
    q: V3,
    n: V3,
    w: f64,
    k: Option<usize>,
}

/// Solve one linearised point-to-plane step: rotation vector and translation.
fn step(pairs: &[Pair]) -> Option<(V3, V3)> {
    let mut a = vec![vec![0.0; 6]; 6];
    let mut b = vec![0.0; 6];
    // Centre the points so the rotation and translation decouple better.
    let wsum: f64 = pairs.iter().map(|p| p.w).sum();
    if wsum <= 0.0 {
        return None;
    }
    let mut c = [0.0; 3];
    for p in pairs {
        for k in 0..3 {
            c[k] += p.w * p.p[k] / wsum;
        }
    }
    for pr in pairs {
        let pc = sub(pr.p, c);
        let j = cross(pc, pr.n);
        let row = [j[0], j[1], j[2], pr.n[0], pr.n[1], pr.n[2]];
        let r = dot(sub(pr.q, pr.p), pr.n);
        for i in 0..6 {
            b[i] += pr.w * row[i] * r;
            for k in 0..6 {
                a[i][k] += pr.w * row[i] * row[k];
            }
        }
    }
    let tr: f64 = (0..6).map(|i| a[i][i]).sum();
    for (i, row) in a.iter_mut().enumerate() {
        row[i] += 1e-9 * tr.max(1e-12);
    }
    let x = solve(a, b)?;
    let w = [x[0], x[1], x[2]];
    // The step was solved about the centroid c: x -> R (x - c) + c + t.
    let r = rotation_from_vector(w);
    let rc = crate::geom::mat_vec(&r, c);
    let t = [c[0] - rc[0] + x[3], c[1] - rc[1] + x[4], c[2] - rc[2] + x[5]];
    Some((w, t))
}

/// Align `points` (scan, already scaled, in mm) onto `model`. `skip[i]` drops a point (reference
/// spheres, cropped clutter).
pub fn align(
    model: &Mesh,
    grid: &TriGrid,
    points: &[V3],
    skip: &[bool],
    spec: &AlignSpec,
) -> Result<AlignResult, String> {
    let mut used: Vec<V3> = points
        .iter()
        .enumerate()
        .filter(|(i, _)| !skip.get(*i).copied().unwrap_or(false))
        .map(|(_, p)| *p)
        .collect();
    if used.len() < 6 {
        return Err("fewer than 6 scan points to align".into());
    }
    if used.len() > spec.max_points {
        let stride = used.len() as f64 / spec.max_points as f64;
        used = (0..spec.max_points)
            .map(|k| used[(k as f64 * stride) as usize])
            .collect();
    }
    let (names, tri_region) = model.triangle_regions();
    let datum_idx: Vec<u32> = spec
        .datums
        .iter()
        .map(|d| {
            names
                .iter()
                .position(|n| n == d)
                .map(|i| i as u32)
                .ok_or_else(|| format!("datum `{d}` is not a named face of the part"))
        })
        .collect::<Result<_, _>>()?;
    if spec.method == AlignMethod::Datums && datum_idx.is_empty() {
        return Err("method `datums` needs at least one datum face".into());
    }
    let mut t = match spec.initial {
        Some(t) => t,
        None => {
            let sc = crate::geom::centroid(&used);
            let mc = model.surface_centroid();
            Rigid::translation(sub(mc, sc))
        }
    };
    if let Some(crop) = spec.crop_mm {
        let b: Aabb = model.bbox().inflate(crop);
        let kept: Vec<V3> = used.iter().copied().filter(|p| b.contains(t.apply(*p))).collect();
        if kept.len() >= 6 {
            used = kept;
        }
    }
    let diag = model.bbox().diagonal().max(1e-6);
    let final_d = spec.max_distance_mm.max(1e-6);
    let mut threshold = (0.1 * diag).max(final_d * 4.0);
    let mut iterations = 0;
    let mut converged = false;

    // Pairs in a pose; with `datums_only`, only points on a datum face, `k` set to its rank.
    let pairs_for = |t: &Rigid, threshold: f64, faces_only: bool, datums_only: bool| -> Vec<Pair> {
        let mut out = Vec::with_capacity(used.len());
        for p in &used {
            let x = t.apply(*p);
            let Some(h) = grid.closest(x, threshold) else {
                continue;
            };
            if faces_only && h.feature != Feature::Face {
                continue;
            }
            let k = tri_region[h.triangle as usize]
                .and_then(|r| datum_idx.iter().position(|&d| d == r));
            if datums_only && k.is_none() {
                continue;
            }
            out.push(Pair {
                p: x,
                q: h.point,
                n: grid.normal(h.triangle),
                w: 1.0,
                k,
            });
        }
        out
    };

    // Best fit: shrinking pairing distance, then fine iterations at the final distance.
    let mut rms = f64::INFINITY;
    for _ in 0..spec.max_iterations {
        iterations += 1;
        let coarse = threshold > 2.0 * final_d;
        let pairs = pairs_for(&t, threshold, !coarse, false);
        if pairs.len() < 6 {
            return Err(format!(
                "only {} scan points lie within {:.2} mm of the part: check the units, the scale or the starting pose",
                pairs.len(),
                threshold
            ));
        }
        let Some((w, dt)) = step(&pairs) else {
            return Err("the alignment is degenerate (the paired surface does not fix all six degrees of freedom)".into());
        };
        let inc = Rigid {
            r: rotation_from_vector(w),
            t: dt,
        };
        t = inc.compose(&t).orthonormalized();
        let ss: f64 = pairs
            .iter()
            .map(|p| dot(sub(p.q, p.p), p.n).powi(2))
            .sum::<f64>();
        rms = (ss / pairs.len() as f64).sqrt();
        let small = crate::geom::norm(w) < 1e-7 && crate::geom::norm(dt) < 1e-6;
        if coarse {
            threshold = (3.0 * rms).max(final_d).min(threshold * 0.7).max(final_d);
        } else if small {
            converged = true;
            break;
        }
    }

    let mut datum_fits = Vec::new();
    if spec.method == AlignMethod::Datums {
        converged = false;
        for _ in 0..spec.max_iterations {
            iterations += 1;
            let mut pairs = pairs_for(&t, final_d, true, true);
            let mut n = vec![0usize; datum_idx.len()];
            for p in &pairs {
                n[p.k.unwrap_or(0)] += 1;
            }
            for p in pairs.iter_mut() {
                let k = p.k.unwrap_or(0);
                p.w = 100f64.powi(2 - k.min(2) as i32) / n[k].max(1) as f64;
            }
            if pairs.len() < 6 {
                return Err("too few scan points on the datum faces".into());
            }
            let Some((w, dt)) = step(&pairs) else {
                return Err("the datum faces do not fix all six degrees of freedom: add datum B or C".into());
            };
            let inc = Rigid {
                r: rotation_from_vector(w),
                t: dt,
            };
            t = inc.compose(&t).orthonormalized();
            if crate::geom::norm(w) < 1e-7 && crate::geom::norm(dt) < 1e-6 {
                converged = true;
                break;
            }
        }
        let pairs = pairs_for(&t, final_d, true, true);
        for (k, name) in spec.datums.iter().enumerate() {
            let mine: Vec<&Pair> = pairs.iter().filter(|p| p.k == Some(k)).collect();
            let ss: f64 = mine.iter().map(|p| dot(sub(p.q, p.p), p.n).powi(2)).sum();
            datum_fits.push(DatumFit {
                name: name.clone(),
                points: mine.len(),
                rms_mm: if mine.is_empty() { 0.0 } else { (ss / mine.len() as f64).sqrt() },
            });
        }
    }

    let final_pairs = pairs_for(&t, final_d, true, false);
    if !final_pairs.is_empty() {
        let ss: f64 = final_pairs
            .iter()
            .map(|p| dot(sub(p.q, p.p), p.n).powi(2))
            .sum();
        rms = (ss / final_pairs.len() as f64).sqrt();
    }
    Ok(AlignResult {
        method: spec.method,
        transform: t,
        matrix: t.to_matrix(),
        rotation_deg: t.angle_deg(),
        translation_mm: t.t,
        rms_mm: rms,
        points: final_pairs.len(),
        iterations,
        converged,
        datums: datum_fits,
        allow_scale: false,
    })
}
