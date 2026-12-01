//! Reference spheres and the scan scale.
//!
//! A photogrammetry scan has no scale of its own, and a 0.5 % error would hide the very
//! shrinkage being measured. Three steel balls of known diameter (grade G10 or better) sit on the
//! measuring mat: they are found in the cloud, fitted, and their diameters and spacings give the
//! scale factor, its uncertainty and a quality check of the capture (VDI/VDE 2634-3 spirit).

use serde::Serialize;

use crate::geom::{self, Rng, V3, dist, least_squares, sub};
use crate::grid::PointGrid;

/// A fitted sphere.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SphereFit {
    pub center: V3,
    pub radius: f64,
    /// RMS of the radial residuals.
    pub rms: f64,
    pub points: usize,
    /// Standard uncertainty of the centre (mean over the axes) and of the radius.
    pub u_center: f64,
    pub u_radius: f64,
}

/// Least-squares sphere through points: algebraic start, then geometric Gauss-Newton.
pub fn fit_sphere(points: &[V3]) -> Option<SphereFit> {
    if points.len() < 4 {
        return None;
    }
    let c0 = geom::centroid(points);
    let rows: Vec<Vec<f64>> = points
        .iter()
        .map(|p| {
            let d = sub(*p, c0);
            vec![d[0], d[1], d[2], 1.0]
        })
        .collect();
    let y: Vec<f64> = points
        .iter()
        .map(|p| {
            let d = sub(*p, c0);
            -(d[0] * d[0] + d[1] * d[1] + d[2] * d[2])
        })
        .collect();
    let (x, _) = least_squares(&rows, &y)?;
    let cc = [-x[0] / 2.0, -x[1] / 2.0, -x[2] / 2.0];
    let r2 = geom::dot(cc, cc) - x[3];
    if r2 <= 0.0 {
        return None;
    }
    let mut c = geom::add(c0, cc);
    let mut r = r2.sqrt();
    let mut inv = vec![vec![0.0; 4]; 4];
    for _ in 0..30 {
        let mut jrows = Vec::with_capacity(points.len());
        let mut res = Vec::with_capacity(points.len());
        for p in points {
            let d = sub(*p, c);
            let l = geom::norm(d).max(1e-12);
            jrows.push(vec![-d[0] / l, -d[1] / l, -d[2] / l, -1.0]);
            res.push(-(l - r));
        }
        let (dx, i) = least_squares(&jrows, &res)?;
        inv = i;
        c = geom::add(c, [dx[0], dx[1], dx[2]]);
        r += dx[3];
        if dx.iter().map(|v| v.abs()).fold(0.0, f64::max) < 1e-12 * (1.0 + r) {
            break;
        }
    }
    let ss: f64 = points.iter().map(|p| (dist(*p, c) - r).powi(2)).sum();
    let dof = (points.len() as f64 - 4.0).max(1.0);
    let sigma2 = ss / dof;
    let rms = (ss / points.len() as f64).sqrt();
    let u_center = ((inv[0][0] + inv[1][1] + inv[2][2]) / 3.0 * sigma2).max(0.0).sqrt();
    let u_radius = (inv[3][3] * sigma2).max(0.0).sqrt();
    (r.is_finite() && r > 0.0).then_some(SphereFit {
        center: c,
        radius: r,
        rms,
        points: points.len(),
        u_center,
        u_radius,
    })
}

/// A sphere found in a cloud, with the indices of its points.
#[derive(Debug, Clone)]
pub struct Found {
    pub fit: SphereFit,
    pub inliers: Vec<u32>,
}

/// Find up to `count` spheres of radius near `radius` (within `window`, a fraction) in `points`,
/// skipping indices flagged in `skip`. Deterministic for a given `seed`.
pub fn detect(
    points: &[V3],
    skip: &[bool],
    radius: f64,
    window: f64,
    count: usize,
    seed: u64,
) -> Vec<Found> {
    let mut taken: Vec<bool> = (0..points.len())
        .map(|i| skip.get(i).copied().unwrap_or(false))
        .collect();
    let grid = PointGrid::new(points, radius.max(1e-6));
    let tol = (0.02 * radius).clamp(0.05, 0.5);
    let mut rng = Rng::new(seed);
    let mut out: Vec<Found> = Vec::new();
    for _ in 0..count {
        let free: Vec<u32> = (0..points.len() as u32).filter(|&i| !taken[i as usize]).collect();
        if free.len() < 20 {
            break;
        }
        let mut best: Option<(usize, SphereFit)> = None;
        for _attempt in 0..1500 {
            let seed_i = free[rng.below(free.len())];
            let near: Vec<u32> = grid
                .within(points[seed_i as usize], 1.5 * radius)
                .into_iter()
                .filter(|&i| !taken[i as usize])
                .collect();
            if near.len() < 12 {
                continue;
            }
            let sample: Vec<V3> = (0..10).map(|_| points[near[rng.below(near.len())] as usize]).collect();
            let Some(f) = fit_sphere(&sample) else {
                continue;
            };
            if (f.radius / radius - 1.0).abs() > window {
                continue;
            }
            let inl = inliers(points, &grid, &taken, f.center, f.radius, tol);
            if best.as_ref().is_none_or(|(n, _)| inl.len() > *n) {
                best = Some((inl.len(), f));
            }
        }
        let Some((_, mut f)) = best else {
            break;
        };
        let mut inl = Vec::new();
        for _ in 0..4 {
            inl = inliers(points, &grid, &taken, f.center, f.radius, tol);
            let pts: Vec<V3> = inl.iter().map(|&i| points[i as usize]).collect();
            match fit_sphere(&pts) {
                Some(g) => f = g,
                None => break,
            }
        }
        if inl.len() < 30 || (f.radius / radius - 1.0).abs() > window {
            break;
        }
        for &i in &grid.within(f.center, f.radius + 4.0 * tol) {
            taken[i as usize] = true;
        }
        out.push(Found { fit: f, inliers: inl });
    }
    out
}

fn inliers(points: &[V3], grid: &PointGrid, taken: &[bool], c: V3, r: f64, tol: f64) -> Vec<u32> {
    grid.within(c, r + tol)
        .into_iter()
        .filter(|&i| !taken[i as usize] && (dist(points[i as usize], c) - r).abs() <= tol)
        .collect()
}

/// Reference lengths between the sphere centres.
#[derive(Debug, Clone, PartialEq)]
pub enum Spacing {
    /// Every pair at the same distance (equilateral mat).
    Equal(f64),
    /// Distances in any order; matched to the measured ones by rank.
    List(Vec<f64>),
}

/// Inputs to the sphere scale.
#[derive(Debug, Clone)]
pub struct ScaleSpec {
    pub diameter_mm: f64,
    pub spacing: Option<Spacing>,
    /// Standard uncertainty of the reference spacing (certificate or caliper).
    pub spacing_u_mm: f64,
    /// Standard uncertainty of the ball diameter (G10: under a micron).
    pub diameter_u_mm: f64,
    /// Largest diameter error, after scaling, for the capture to be accepted.
    pub diameter_tol_mm: f64,
    /// Largest relative disagreement between pair factors.
    pub consistency: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScaleResult {
    pub method: String,
    /// Multiply scan coordinates by this to get millimetres.
    pub factor: f64,
    /// Relative standard uncertainty of the factor.
    pub u_rel: f64,
    /// The same, as a length error over 100 mm.
    pub u_mm_per_100mm: f64,
    pub accepted: bool,
    pub problems: Vec<String>,
    pub spheres: Vec<SphereReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SphereReport {
    pub center: V3,
    /// Diameter after scaling.
    pub diameter_mm: f64,
    pub diameter_error_mm: f64,
    pub rms: f64,
    pub points: usize,
}

/// Scale from fitted spheres.
pub fn solve_scale(spheres: &[SphereFit], spec: &ScaleSpec) -> Result<ScaleResult, String> {
    if spheres.is_empty() {
        return Err("no reference sphere found in the scan".into());
    }
    if spec.diameter_mm.is_nan() || spec.diameter_mm <= 0.0 {
        return Err("sphere_diameter_mm must be positive".into());
    }
    let mut problems = Vec::new();
    let mut pairs: Vec<(f64, f64, f64)> = Vec::new(); // (measured d, u_d, true S)
    if let Some(sp) = &spec.spacing {
        if spheres.len() < 2 {
            return Err("a spacing needs at least two spheres".into());
        }
        let mut measured: Vec<(f64, f64)> = Vec::new();
        for i in 0..spheres.len() {
            for j in i + 1..spheres.len() {
                let d = dist(spheres[i].center, spheres[j].center);
                let u = (spheres[i].u_center.powi(2) + spheres[j].u_center.powi(2)).sqrt();
                measured.push((d, u));
            }
        }
        match sp {
            Spacing::Equal(s) => pairs.extend(measured.iter().map(|&(d, u)| (d, u, *s))),
            Spacing::List(list) => {
                if list.len() != measured.len() {
                    return Err(format!(
                        "{} spacings given for {} sphere pairs",
                        list.len(),
                        measured.len()
                    ));
                }
                let mut m = measured.clone();
                m.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut l = list.clone();
                l.sort_by(f64::total_cmp);
                pairs.extend(m.iter().zip(&l).map(|(&(d, u), &s)| (d, u, s)));
            }
        }
    }
    let (factor, u_rel) = if !pairs.is_empty() {
        let fs: Vec<f64> = pairs.iter().map(|&(d, _, s)| s / d).collect();
        let f = fs.iter().sum::<f64>() / fs.len() as f64;
        let n = fs.len() as f64;
        let stat: f64 = pairs
            .iter()
            .map(|&(d, u, s)| (u / d).powi(2) + (spec.spacing_u_mm / s).powi(2))
            .sum::<f64>()
            / (n * n);
        let spread = if fs.len() > 1 {
            let var = fs.iter().map(|x| (x / f - 1.0).powi(2)).sum::<f64>() / (n - 1.0);
            var / n
        } else {
            0.0
        };
        for (k, x) in fs.iter().enumerate() {
            if (x / f - 1.0).abs() > spec.consistency {
                problems.push(format!(
                    "sphere pair {} disagrees by {:.3} % (limit {:.3} %): a sphere moved or the capture is warped",
                    k + 1,
                    (x / f - 1.0).abs() * 100.0,
                    spec.consistency * 100.0
                ));
            }
        }
        (f, (stat + spread).sqrt())
    } else {
        let fs: Vec<f64> = spheres.iter().map(|s| spec.diameter_mm / (2.0 * s.radius)).collect();
        let n = fs.len() as f64;
        let f = fs.iter().sum::<f64>() / n;
        let stat: f64 = spheres
            .iter()
            .map(|s| (s.u_radius / s.radius).powi(2) + (spec.diameter_u_mm / spec.diameter_mm).powi(2))
            .sum::<f64>()
            / (n * n);
        (f, stat.sqrt())
    };
    let reports: Vec<SphereReport> = spheres
        .iter()
        .map(|s| {
            let d = 2.0 * s.radius * factor;
            SphereReport {
                center: s.center,
                diameter_mm: d,
                diameter_error_mm: d - spec.diameter_mm,
                rms: s.rms,
                points: s.points,
            }
        })
        .collect();
    for (i, r) in reports.iter().enumerate() {
        if r.diameter_error_mm.abs() > spec.diameter_tol_mm {
            problems.push(format!(
                "sphere {} measures {:.3} mm after scaling, {:+.3} mm from {:.3} mm (limit {:.3} mm)",
                i + 1,
                r.diameter_mm,
                r.diameter_error_mm,
                spec.diameter_mm,
                spec.diameter_tol_mm
            ));
        }
    }
    Ok(ScaleResult {
        method: "spheres".into(),
        factor,
        u_rel,
        u_mm_per_100mm: u_rel * 100.0,
        accepted: problems.is_empty(),
        problems,
        spheres: reports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(c: V3, r: f64, n: usize, noise: f64, rng: &mut Rng) -> Vec<V3> {
        (0..n)
            .filter_map(|_| {
                let z = rng.uniform() * 2.0 - 1.0;
                if z < -0.3 {
                    return None;
                }
                let ph = rng.uniform() * std::f64::consts::TAU;
                let s = (1.0 - z * z).sqrt();
                let rr = r + noise * rng.normal();
                Some([c[0] + rr * s * ph.cos(), c[1] + rr * s * ph.sin(), c[2] + rr * z])
            })
            .collect()
    }

    #[test]
    fn fits_a_noisy_cap() {
        let mut rng = Rng::new(1);
        let pts = cap([1.0, 2.0, 3.0], 6.35, 3000, 0.02, &mut rng);
        let f = fit_sphere(&pts).unwrap();
        assert!(dist(f.center, [1.0, 2.0, 3.0]) < 0.005);
        assert!((f.radius - 6.35).abs() < 0.003);
        assert!(f.u_center > 0.0 && f.u_center < 0.005);
    }

    #[test]
    fn finds_three_balls_and_the_scale() {
        let mut rng = Rng::new(7);
        let s = 1.004; // the scan reads 0.4 % large
        let centers = [[0.0, 86.6, 6.35], [-75.0, -43.3, 6.35], [75.0, -43.3, 6.35]];
        let mut pts = Vec::new();
        for c in centers {
            pts.extend(cap(c, 6.35, 3000, 0.02, &mut rng).into_iter().map(|p| geom::scale(p, s)));
        }
        // Clutter: a plane.
        for _ in 0..5000 {
            pts.push([rng.uniform() * 200.0 - 100.0, rng.uniform() * 200.0 - 100.0, 0.0]);
        }
        let found = detect(&pts, &[], 6.35, 0.15, 3, 11);
        assert_eq!(found.len(), 3);
        let spec = ScaleSpec {
            diameter_mm: 12.7,
            spacing: Some(Spacing::Equal(150.0)),
            spacing_u_mm: 0.005,
            diameter_u_mm: 0.0005,
            diameter_tol_mm: 0.05,
            consistency: 0.001,
        };
        let fits: Vec<SphereFit> = found.iter().map(|f| f.fit).collect();
        let r = solve_scale(&fits, &spec).unwrap();
        let spacing = dist(centers[0], centers[1]);
        let truth = 150.0 / (spacing * s);
        assert!((r.factor / truth - 1.0).abs() < 1e-4, "{} vs {truth}", r.factor);
        assert!(r.accepted, "{:?}", r.problems);
    }
}
