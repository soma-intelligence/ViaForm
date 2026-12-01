//! Feature fits on measured points: plane, cylinder, sphere, circle. Least squares (Gauss), or
//! minimum zone (Chebyshev, the form tolerance definition; least squares over-reads flatness:
//! FARO; NISTIR 4509) found by a simplex search started from the least-squares answer.
//!
//! Every result carries standard uncertainties: statistics of the fit, the capture's systematic
//! uncertainty and the scale uncertainty. Scan noise inflates form errors (measured flatness =
//! true flatness + noise), so a form uncertainty never drops below the capture's.

use serde::Serialize;

use crate::geom::{self, V3, add, basis, cross, dot, norm, normalize, scale, sub, sym_eigen};
use crate::spheres::fit_sphere;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKind {
    Plane,
    Cylinder,
    Sphere,
    Circle,
}

impl FeatureKind {
    pub fn parse(s: &str) -> Option<FeatureKind> {
        match s {
            "plane" => Some(FeatureKind::Plane),
            "cylinder" => Some(FeatureKind::Cylinder),
            "sphere" => Some(FeatureKind::Sphere),
            "circle" => Some(FeatureKind::Circle),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Criterion {
    LeastSquares,
    MinimumZone,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeatureFit {
    pub kind: FeatureKind,
    pub criterion: Criterion,
    pub points: usize,
    /// Diameter for a cylinder, sphere or circle; none for a plane.
    pub size_mm: Option<f64>,
    /// Width of the zone holding every point: flatness, cylindricity, sphericity, roundness.
    pub form_mm: f64,
    /// Centroid (plane), a point on the axis (cylinder), centre (sphere, circle).
    pub position: V3,
    /// Normal (plane, circle) or axis direction (cylinder).
    pub axis: Option<V3>,
    /// RMS of the least-squares residuals.
    pub rms_mm: f64,
    pub u_size_mm: Option<f64>,
    pub u_form_mm: f64,
    pub u_position_mm: f64,
}

/// What the capture contributes to every uncertainty.
#[derive(Debug, Clone, Copy)]
pub struct CaptureU {
    /// Systematic standard uncertainty of a surface point (capture method, matte spray...).
    pub surface_mm: f64,
    /// Relative standard uncertainty of the scale.
    pub scale_rel: f64,
}

fn range(v: impl Iterator<Item = f64>) -> f64 {
    let (lo, hi) = v.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
    hi - lo
}

/// Fit a feature. `axis_hint` seeds the cylinder axis (from the design face normals).
pub fn fit(
    kind: FeatureKind,
    points: &[V3],
    criterion: Criterion,
    axis_hint: Option<V3>,
    cap: CaptureU,
) -> Result<FeatureFit, String> {
    let need = match kind {
        FeatureKind::Plane | FeatureKind::Circle => 6,
        FeatureKind::Sphere => 8,
        FeatureKind::Cylinder => 10,
    };
    if points.len() < need {
        return Err(format!(
            "{} points on the face, a {:?} fit needs at least {need}",
            points.len(),
            kind
        )
        .to_lowercase());
    }
    let n = points.len() as f64;
    let ucap = cap.surface_mm.max(0.0);
    match kind {
        FeatureKind::Plane => {
            let (c, cov) = geom::covariance(points);
            let (_, vecs) = sym_eigen(&cov);
            let nrm = vecs[0];
            let res: Vec<f64> = points.iter().map(|p| dot(sub(*p, c), nrm)).collect();
            let rms = (res.iter().map(|r| r * r).sum::<f64>() / (n - 3.0).max(1.0)).sqrt();
            let (form, nrm) = match criterion {
                Criterion::LeastSquares => (range(res.iter().copied()), nrm),
                Criterion::MinimumZone => {
                    let (u, v) = basis(nrm);
                    let dir = |x: &[f64]| normalize(add(nrm, add(scale(u, x[0]), scale(v, x[1])))).unwrap_or(nrm);
                    let f = |x: &[f64]| {
                        let d = dir(x);
                        range(points.iter().map(|p| dot(*p, d)))
                    };
                    let best = geom::nelder_mead(&f, &[0.0, 0.0], 1e-3, 400);
                    (f(&best), dir(&best))
                }
            };
            Ok(FeatureFit {
                kind,
                criterion,
                points: points.len(),
                size_mm: None,
                form_mm: form,
                position: c,
                axis: Some(nrm),
                rms_mm: rms,
                u_size_mm: None,
                u_form_mm: (ucap * ucap + rms * rms).sqrt(),
                u_position_mm: (rms * rms / n + ucap * ucap).sqrt(),
            })
        }
        FeatureKind::Sphere => {
            let s = fit_sphere(points).ok_or("the points do not define a sphere")?;
            let mut center = s.center;
            let mut radius = s.radius;
            let ls_form = range(points.iter().map(|p| geom::dist(*p, s.center)));
            let form = match criterion {
                Criterion::LeastSquares => ls_form,
                Criterion::MinimumZone => {
                    let f = |x: &[f64]| range(points.iter().map(|p| geom::dist(*p, [x[0], x[1], x[2]])));
                    let best = geom::nelder_mead(&f, &s.center, s.rms.max(1e-4), 800);
                    center = [best[0], best[1], best[2]];
                    let ds: Vec<f64> = points.iter().map(|p| geom::dist(*p, center)).collect();
                    let lo = ds.iter().copied().fold(f64::INFINITY, f64::min);
                    let hi = ds.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    radius = 0.5 * (lo + hi);
                    hi - lo
                }
            };
            let d = 2.0 * radius;
            let u_size = ((2.0 * s.u_radius).powi(2) + (cap.scale_rel * d).powi(2) + ucap * ucap).sqrt();
            Ok(FeatureFit {
                kind,
                criterion,
                points: points.len(),
                size_mm: Some(d),
                form_mm: form,
                position: center,
                axis: None,
                rms_mm: s.rms,
                u_size_mm: Some(u_size),
                u_form_mm: (ucap * ucap + s.rms * s.rms).sqrt(),
                u_position_mm: (s.u_center.powi(2) + ucap * ucap).sqrt(),
            })
        }
        FeatureKind::Circle => {
            let (c, cov) = geom::covariance(points);
            let (_, vecs) = sym_eigen(&cov);
            let nrm = vecs[0];
            let (u, v) = basis(nrm);
            let pts2: Vec<[f64; 2]> = points
                .iter()
                .map(|p| {
                    let d = sub(*p, c);
                    [dot(d, u), dot(d, v)]
                })
                .collect();
            let (cc, r, rms, u_r) = circle_2d(&pts2).ok_or("the points do not define a circle")?;
            let mut center2 = cc;
            let mut radius = r;
            let form = match criterion {
                Criterion::LeastSquares => range(pts2.iter().map(|q| ((q[0] - cc[0]).powi(2) + (q[1] - cc[1]).powi(2)).sqrt())),
                Criterion::MinimumZone => {
                    let f = |x: &[f64]| range(pts2.iter().map(|q| ((q[0] - x[0]).powi(2) + (q[1] - x[1]).powi(2)).sqrt()));
                    let best = geom::nelder_mead(&f, &cc, rms.max(1e-4), 600);
                    center2 = [best[0], best[1]];
                    let ds: Vec<f64> = pts2
                        .iter()
                        .map(|q| ((q[0] - best[0]).powi(2) + (q[1] - best[1]).powi(2)).sqrt())
                        .collect();
                    let lo = ds.iter().copied().fold(f64::INFINITY, f64::min);
                    let hi = ds.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    radius = 0.5 * (lo + hi);
                    hi - lo
                }
            };
            let center = add(c, add(scale(u, center2[0]), scale(v, center2[1])));
            let d = 2.0 * radius;
            Ok(FeatureFit {
                kind,
                criterion,
                points: points.len(),
                size_mm: Some(d),
                form_mm: form,
                position: center,
                axis: Some(nrm),
                rms_mm: rms,
                u_size_mm: Some(((2.0 * u_r).powi(2) + (cap.scale_rel * d).powi(2) + ucap * ucap).sqrt()),
                u_form_mm: (ucap * ucap + rms * rms).sqrt(),
                u_position_mm: (rms * rms * 2.0 / n + ucap * ucap).sqrt(),
            })
        }
        FeatureKind::Cylinder => cylinder(points, criterion, axis_hint, cap),
    }
}

/// Least-squares circle in 2D: Kasa start, then geometric Gauss-Newton. Centre, radius, RMS and
/// the radius standard uncertainty.
fn circle_2d(p: &[[f64; 2]]) -> Option<([f64; 2], f64, f64, f64)> {
    let rows: Vec<Vec<f64>> = p.iter().map(|q| vec![q[0], q[1], 1.0]).collect();
    let y: Vec<f64> = p.iter().map(|q| -(q[0] * q[0] + q[1] * q[1])).collect();
    let (x, _) = geom::least_squares(&rows, &y)?;
    let mut c = [-x[0] / 2.0, -x[1] / 2.0];
    let r2 = c[0] * c[0] + c[1] * c[1] - x[2];
    if r2 <= 0.0 {
        return None;
    }
    let mut r = r2.sqrt();
    let mut inv = vec![vec![0.0; 3]; 3];
    for _ in 0..30 {
        let mut j = Vec::with_capacity(p.len());
        let mut res = Vec::with_capacity(p.len());
        for q in p {
            let dx = q[0] - c[0];
            let dy = q[1] - c[1];
            let l = (dx * dx + dy * dy).sqrt().max(1e-12);
            j.push(vec![-dx / l, -dy / l, -1.0]);
            res.push(-(l - r));
        }
        let (d, i) = geom::least_squares(&j, &res)?;
        inv = i;
        c = [c[0] + d[0], c[1] + d[1]];
        r += d[2];
        if d.iter().map(|v| v.abs()).fold(0.0, f64::max) < 1e-12 * (1.0 + r) {
            break;
        }
    }
    let ss: f64 = p
        .iter()
        .map(|q| (((q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2)).sqrt() - r).powi(2))
        .sum();
    let sigma2 = ss / (p.len() as f64 - 3.0).max(1.0);
    Some((c, r, (ss / p.len() as f64).sqrt(), (inv[2][2] * sigma2).max(0.0).sqrt()))
}

fn cylinder(points: &[V3], criterion: Criterion, axis_hint: Option<V3>, cap: CaptureU) -> Result<FeatureFit, String> {
    let n = points.len() as f64;
    let (c0, cov) = geom::covariance(points);
    let mut axis = match axis_hint.and_then(normalize) {
        Some(a) => a,
        None => sym_eigen(&cov).1[2],
    };
    // Start: circle through the points projected on the plane normal to the axis.
    let (u, v) = basis(axis);
    let p2: Vec<[f64; 2]> = points
        .iter()
        .map(|p| {
            let d = sub(*p, c0);
            [dot(d, u), dot(d, v)]
        })
        .collect();
    let (cc, mut r, _, _) = circle_2d(&p2).ok_or("the points do not define a cylinder")?;
    let mut base = add(c0, add(scale(u, cc[0]), scale(v, cc[1])));
    let resid = |axis: V3, base: V3, r: f64, p: V3| norm(cross(sub(p, base), axis)) - r;
    // Gauss-Newton on (tilt u, tilt v, shift u, shift v, radius), numeric Jacobian, re-based each step.
    let mut inv = vec![vec![0.0; 5]; 5];
    for _ in 0..40 {
        let (u, v) = basis(axis);
        let model = |x: &[f64], p: V3| {
            let a = normalize(add(axis, add(scale(u, x[0]), scale(v, x[1])))).unwrap_or(axis);
            let b = add(base, add(scale(u, x[2]), scale(v, x[3])));
            resid(a, b, r + x[4], p)
        };
        let h = 1e-6;
        let mut jrows = Vec::with_capacity(points.len());
        let mut res = Vec::with_capacity(points.len());
        for p in points {
            let f0 = model(&[0.0; 5], *p);
            let mut row = vec![0.0; 5];
            for (k, slot) in row.iter_mut().enumerate() {
                let mut x = [0.0; 5];
                x[k] = h;
                let fp = model(&x, *p);
                x[k] = -h;
                let fm = model(&x, *p);
                *slot = (fp - fm) / (2.0 * h);
            }
            jrows.push(row);
            res.push(-f0);
        }
        let Some((d, i)) = geom::least_squares(&jrows, &res) else {
            return Err("the cylinder fit is degenerate (too short a patch, or a plane)".into());
        };
        inv = i;
        axis = normalize(add(axis, add(scale(u, d[0]), scale(v, d[1])))).unwrap_or(axis);
        base = add(base, add(scale(u, d[2]), scale(v, d[3])));
        r += d[4];
        if d.iter().map(|x| x.abs()).fold(0.0, f64::max) < 1e-11 {
            break;
        }
    }
    // Put the axis point at the middle of the points along the axis.
    let tmid = points.iter().map(|p| dot(sub(*p, base), axis)).sum::<f64>() / n;
    base = add(base, scale(axis, tmid));
    let res: Vec<f64> = points.iter().map(|p| resid(axis, base, r, *p)).collect();
    let ss: f64 = res.iter().map(|x| x * x).sum();
    let sigma2 = ss / (n - 5.0).max(1.0);
    let rms = (ss / n).sqrt();
    let mut form = range(res.iter().copied());
    if criterion == Criterion::MinimumZone {
        let (u, v) = basis(axis);
        let f = |x: &[f64]| {
            let a = normalize(add(axis, add(scale(u, x[0]), scale(v, x[1])))).unwrap_or(axis);
            let b = add(base, add(scale(u, x[2]), scale(v, x[3])));
            range(points.iter().map(|p| norm(cross(sub(*p, b), a))))
        };
        let best = geom::nelder_mead(&f, &[0.0; 4], rms.max(1e-4) * 0.1, 1500);
        let a = normalize(add(axis, add(scale(u, best[0]), scale(v, best[1])))).unwrap_or(axis);
        let b = add(base, add(scale(u, best[2]), scale(v, best[3])));
        let ds: Vec<f64> = points.iter().map(|p| norm(cross(sub(*p, b), a))).collect();
        let lo = ds.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = ds.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        form = hi - lo;
        r = 0.5 * (lo + hi);
        axis = a;
        base = b;
    }
    let d = 2.0 * r;
    let ucap = cap.surface_mm.max(0.0);
    let u_r = (inv[4][4] * sigma2).max(0.0).sqrt();
    Ok(FeatureFit {
        kind: FeatureKind::Cylinder,
        criterion,
        points: points.len(),
        size_mm: Some(d),
        form_mm: form,
        position: base,
        axis: Some(axis),
        rms_mm: rms,
        u_size_mm: Some(((2.0 * u_r).powi(2) + (cap.scale_rel * d).powi(2) + ucap * ucap).sqrt()),
        u_form_mm: (ucap * ucap + rms * rms).sqrt(),
        u_position_mm: ((inv[2][2] + inv[3][3]) / 2.0 * sigma2 + ucap * ucap).max(0.0).sqrt(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rng;

    const CAP: CaptureU = CaptureU {
        surface_mm: 0.0,
        scale_rel: 0.0,
    };

    #[test]
    fn plane_flatness_minimum_zone_not_above_least_squares() {
        let mut rng = Rng::new(5);
        let pts: Vec<V3> = (0..2000)
            .map(|_| {
                let x = rng.uniform() * 50.0;
                let y = rng.uniform() * 20.0;
                // A slight bow plus noise.
                [x, y, 3.0 + 0.0004 * (x - 25.0).powi(2) + 0.005 * rng.normal()]
            })
            .collect();
        let ls = fit(FeatureKind::Plane, &pts, Criterion::LeastSquares, None, CAP).unwrap();
        let mz = fit(FeatureKind::Plane, &pts, Criterion::MinimumZone, None, CAP).unwrap();
        assert!(mz.form_mm <= ls.form_mm + 1e-9);
        assert!((ls.axis.unwrap()[2].abs() - 1.0).abs() < 1e-3);
    }

    #[test]
    fn cylinder_recovers_a_tilted_hole() {
        let mut rng = Rng::new(9);
        let axis = normalize([0.05, -0.03, 1.0]).unwrap();
        let (u, v) = basis(axis);
        let base = [10.0, -4.0, 2.0];
        let pts: Vec<V3> = (0..3000)
            .map(|_| {
                let t = rng.uniform() * 4.0;
                let a = rng.uniform() * std::f64::consts::TAU;
                let r = 2.5 + 0.01 * rng.normal();
                add(base, add(scale(axis, t), add(scale(u, r * a.cos()), scale(v, r * a.sin()))))
            })
            .collect();
        let f = fit(FeatureKind::Cylinder, &pts, Criterion::LeastSquares, Some([0.0, 0.0, 1.0]), CAP).unwrap();
        assert!((f.size_mm.unwrap() - 5.0).abs() < 0.002, "{:?}", f.size_mm);
        assert!(dot(f.axis.unwrap(), axis).abs() > 0.99999);
        let mz = fit(FeatureKind::Cylinder, &pts, Criterion::MinimumZone, Some([0.0, 0.0, 1.0]), CAP).unwrap();
        assert!(mz.form_mm <= f.form_mm + 1e-6);
    }

    #[test]
    fn circle_and_sphere() {
        let mut rng = Rng::new(2);
        let circ: Vec<V3> = (0..500)
            .map(|_| {
                let a = rng.uniform() * std::f64::consts::TAU;
                [1.0 + 4.0 * a.cos(), 2.0 + 4.0 * a.sin(), 7.0]
            })
            .collect();
        let c = fit(FeatureKind::Circle, &circ, Criterion::LeastSquares, None, CAP).unwrap();
        assert!((c.size_mm.unwrap() - 8.0).abs() < 1e-9);
        assert!(geom::dist(c.position, [1.0, 2.0, 7.0]) < 1e-9);
        let sph: Vec<V3> = crate::mesh::sphere_mesh([0.0, 0.0, 0.0], 5.0, 24, 48).vertices;
        let s = fit(FeatureKind::Sphere, &sph, Criterion::MinimumZone, None, CAP).unwrap();
        assert!((s.size_mm.unwrap() - 10.0).abs() < 1e-6);
    }
}
