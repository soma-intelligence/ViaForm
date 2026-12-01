//! Efficient RANSAC for planes, cylinders and spheres.
//!
//! Port of `ScanCore/Parametric/PrimitiveFitter.swift` from SomaScan (Soma Labs, commit
//! `82ea53ec342a3d5a820a0908bd54c46f9c67278b`, see `NOTICE`), after Schnabel, Wahl and Klein,
//! "Efficient RANSAC for Point-Cloud Shape Detection" (Computer Graphics Forum 2007).
//! Candidates come from minimal sets of oriented points drawn locally (one point and its normal
//! fix a plane, two fix a sphere or a cylinder), they are scored on a random subset first, and
//! only the best one is evaluated on all remaining points. Its inliers must agree in distance and
//! normal and form one connected patch; the shape is then refined by least squares (PCA plane,
//! algebraic sphere, axis from the normals and a circle fit for cylinders), removed, and the
//! search repeats.
//!
//! Differences with the Swift source, all deliberate:
//! * millimetres and `f64` instead of metres and `Float`;
//! * a seeded generator, so the same scan gives the same shapes and region ids;
//! * the inlier tolerance floor is 0.05 mm instead of 1.5 mm (CAD parts are small), and a caller
//!   can force an absolute tolerance;
//! * a caller can restrict the shape kinds;
//! * a final geometric refinement (Gauss-Newton on point distances) for cylinders and spheres,
//!   which removes the bias of the algebraic fits on noisy data.
//!
//! The source has no cone; neither does this port.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::geom::{P2, Rng, V3, add_outer, convex_hull, eigen3, fit_circle, fit_sphere, pca, polygon_area, solve};
use crate::mesh::Sample;

/// Primitive kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Plane,
    Cylinder,
    Sphere,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "plane" => Some(Kind::Plane),
            "cylinder" => Some(Kind::Cylinder),
            "sphere" => Some(Kind::Sphere),
            _ => None,
        }
    }
}

/// A fitted primitive, in millimetres (same fields as ScanKit `ParametricModel.Primitive`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Primitive {
    pub id: u32,
    pub kind: Kind,
    /// Plane: centre of the outline. Cylinder: centre of the base cap. Sphere: centre.
    pub origin: V3,
    /// Plane: unit normal (towards the surface normals). Cylinder: unit axis base to top.
    /// Sphere: +Y, unused.
    pub axis: V3,
    /// In-plane X direction (plane) or a reference direction across the axis (cylinder).
    pub u_axis: V3,
    /// Cylinder and sphere radius.
    #[serde(default)]
    pub radius: f64,
    /// Cylinder length along the axis.
    #[serde(default)]
    pub height: f64,
    /// Plane outline (convex hull of the inliers) in the (u_axis, axis x u_axis) basis around
    /// `origin`, counter clockwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<P2>,
    /// Plane: width along u_axis and height along v when the outline is close to a rectangle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rectangle: Option<[f64; 2]>,
    /// Points explained.
    pub support: usize,
    /// RMS distance of the inliers to the primitive.
    pub rms_mm: f64,
}

impl Primitive {
    pub fn v_axis(&self) -> V3 {
        self.axis.cross(self.u_axis)
    }

    pub fn area_mm2(&self) -> f64 {
        match self.kind {
            Kind::Plane => polygon_area(&self.outline).abs(),
            Kind::Cylinder => 2.0 * std::f64::consts::PI * self.radius * self.height,
            Kind::Sphere => 4.0 * std::f64::consts::PI * self.radius * self.radius,
        }
    }

    /// Unsigned distance from a point to the unbounded surface.
    pub fn surface_distance(&self, p: V3) -> f64 {
        match self.kind {
            Kind::Plane => (p - self.origin).dot(self.axis).abs(),
            Kind::Sphere => (p.dist(self.origin) - self.radius).abs(),
            Kind::Cylinder => {
                let w = p - self.origin;
                ((w - self.axis * w.dot(self.axis)).norm() - self.radius).abs()
            }
        }
    }

    /// Distance to the bounded patch: the plane outline, the cylinder between its caps.
    pub fn bounded_distance(&self, p: V3) -> f64 {
        match self.kind {
            Kind::Sphere => self.surface_distance(p),
            Kind::Plane => {
                let w = p - self.origin;
                let h = w.dot(self.axis);
                let q = [w.dot(self.u_axis), w.dot(self.v_axis())];
                let lateral = if self.outline.len() < 3 || crate::geom::point_in_polygon(q, &self.outline) {
                    0.0
                } else {
                    crate::geom::dist_to_polygon_boundary(q, &self.outline)
                };
                (h * h + lateral * lateral).sqrt()
            }
            Kind::Cylinder => {
                let w = p - self.origin;
                let t = w.dot(self.axis);
                let radial = (w - self.axis * t).norm() - self.radius;
                let over = if t < 0.0 {
                    -t
                } else if t > self.height {
                    t - self.height
                } else {
                    0.0
                };
                (radial * radial + over * over).sqrt()
            }
        }
    }

    /// Apply a similarity transform (scale changes radius, height, outline and rms).
    pub fn transform(&mut self, x: &crate::geom::Xform) {
        let s = x.scale_factor();
        self.origin = x.point(self.origin);
        self.axis = x.dir(self.axis);
        self.u_axis = x.dir(self.u_axis);
        self.radius *= s;
        self.height *= s;
        self.rms_mm *= s;
        for p in &mut self.outline {
            p[0] *= s;
            p[1] *= s;
        }
        if let Some(r) = &mut self.rectangle {
            r[0] *= s;
            r[1] *= s;
        }
    }
}

/// Fitting options (defaults from the Swift source, lengths in mm).
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Inlier distance as a fraction of the bounding box diagonal.
    pub relative_tolerance: f64,
    /// Clamp of the relative tolerance, in mm.
    pub min_tolerance_mm: f64,
    pub max_tolerance_mm: f64,
    /// Absolute inlier distance in mm; overrides the relative rule.
    pub tolerance_mm: Option<f64>,
    /// Normals within this angle count as agreeing.
    pub max_normal_angle_deg: f64,
    /// A shape needs at least this fraction of the points, and `min_support` points.
    pub min_support_fraction: f64,
    pub min_support: usize,
    pub max_primitives: usize,
    pub max_points: usize,
    pub candidates_per_round: usize,
    /// Kinds allowed (empty means all).
    pub kinds: Vec<Kind>,
    pub seed: u64,
    /// Geometric refinement of cylinders and spheres after the algebraic fit.
    pub refine: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            relative_tolerance: 0.006,
            min_tolerance_mm: 0.05,
            max_tolerance_mm: 30.0,
            tolerance_mm: None,
            max_normal_angle_deg: 25.0,
            min_support_fraction: 0.004,
            min_support: 150,
            max_primitives: 60,
            max_points: 120_000,
            candidates_per_round: 300,
            kinds: Vec::new(),
            seed: 0x5CA1_AB1E,
            refine: true,
        }
    }
}

/// Fitting result. `inliers[i]` lists indices into `points` for `primitives[i]`.
#[derive(Debug, Clone, PartialEq)]
pub struct FitResult {
    pub primitives: Vec<Primitive>,
    pub inliers: Vec<Vec<usize>>,
    /// Points actually used (after the even subsample).
    pub points: Vec<Sample>,
    /// Fraction of the points explained.
    pub coverage: f64,
    /// Inlier distance used, mm.
    pub tolerance_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    kind: Kind,
    origin: V3,
    axis: V3,
    radius: f64,
}

type Key = (i64, i64, i64);

fn key(p: V3, cell: f64) -> Key {
    ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64, (p.z / cell).floor() as i64)
}

/// Fit primitives to oriented points.
pub fn fit(all: &[Sample], opt: &Options) -> Result<FitResult, String> {
    if all.len() < 50 {
        return Err("not enough surface to fit shapes (fewer than 50 points)".into());
    }
    let allowed = |k: Kind| opt.kinds.is_empty() || opt.kinds.contains(&k);
    let mut rng = Rng::new(opt.seed);
    let points: Vec<Sample> = if all.len() > opt.max_points {
        let step = all.len() as f64 / opt.max_points as f64;
        (0..opt.max_points).map(|i| all[(i as f64 * step) as usize]).collect()
    } else {
        all.to_vec()
    };
    let n = points.len();
    let (mut lo, mut hi) = (points[0].p, points[0].p);
    for s in &points {
        lo = lo.min(s.p);
        hi = hi.max(s.p);
    }
    let diag = (hi - lo).norm();
    let eps = opt
        .tolerance_mm
        .unwrap_or_else(|| (diag * opt.relative_tolerance).clamp(opt.min_tolerance_mm, opt.max_tolerance_mm));
    let cos_max = opt.max_normal_angle_deg.to_radians().cos();
    let min_support = opt.min_support.max((n as f64 * opt.min_support_fraction) as usize);
    let cell = (eps * 6.0).max(diag / 40.0);
    let mut grid: HashMap<Key, Vec<u32>> = HashMap::new();
    for (i, s) in points.iter().enumerate() {
        grid.entry(key(s.p, cell)).or_default().push(i as u32);
    }
    let comp_cell = (eps * 3.0).max(diag / 200.0);

    let mut remaining = vec![true; n];
    let mut remaining_count = n;
    let mut primitives = Vec::new();
    let mut inliers_out = Vec::new();
    let mut failures = 0;
    let agrees_i = |c: &Candidate, i: usize| agrees(c, points[i].p, points[i].n, eps, cos_max);

    while primitives.len() < opt.max_primitives && remaining_count >= min_support && failures < 4 {
        let alive: Vec<usize> = (0..n).filter(|&i| remaining[i]).collect();
        let subset: Vec<usize> = if alive.len() <= 6000 {
            alive.clone()
        } else {
            (0..6000).map(|_| alive[rng.below(alive.len())]).collect()
        };
        let scale = alive.len() as f64 / subset.len() as f64;
        let mut best: Option<Candidate> = None;
        let mut best_score = 0.0;
        for _ in 0..opt.candidates_per_round {
            let i = alive[rng.below(alive.len())];
            let Some(nearby) = grid.get(&key(points[i].p, cell)) else { continue };
            if nearby.len() <= 3 {
                continue;
            }
            let j = nearby[rng.below(nearby.len())] as usize;
            if j == i || !remaining[j] {
                continue;
            }
            for c in candidates(points[i].p, points[i].n, points[j].p, points[j].n, eps, diag) {
                if !allowed(c.kind) {
                    continue;
                }
                let score = subset.iter().filter(|&&k| agrees_i(&c, k)).count();
                // Prefer the simpler shape on ties: planes, then spheres, then cylinders.
                let bias = match c.kind {
                    Kind::Plane => 1.03,
                    Kind::Sphere => 1.01,
                    Kind::Cylinder => 1.0,
                };
                let s = (score as f64 * bias).floor();
                if s > best_score {
                    best_score = s;
                    best = Some(c);
                }
            }
        }
        let Some(mut cand) = best.filter(|_| best_score * scale >= min_support as f64) else {
            failures += 1;
            continue;
        };
        // Full evaluation, largest connected patch, refit, evaluate again.
        for _ in 0..3 {
            let inl: Vec<usize> = alive.iter().copied().filter(|&k| agrees_i(&cand, k)).collect();
            let inl = largest_component(&inl, &points, comp_cell);
            if inl.len() < min_support {
                break;
            }
            match refit(cand.kind, &inl, &points) {
                Some(r) => cand = r,
                None => break,
            }
        }
        if opt.refine && cand.kind != Kind::Plane {
            let inl: Vec<usize> = alive.iter().copied().filter(|&k| agrees_i(&cand, k)).collect();
            let inl = largest_component(&inl, &points, comp_cell);
            if inl.len() >= min_support
                && let Some(r) = refine_geometric(&cand, &inl, &points)
            {
                cand = r;
            }
        }
        let inl: Vec<usize> = alive.iter().copied().filter(|&k| agrees_i(&cand, k)).collect();
        let inl = largest_component(&inl, &points, comp_cell);
        if inl.len() < min_support {
            failures += 1;
            continue;
        }
        failures = 0;
        for &k in &inl {
            remaining[k] = false;
        }
        remaining_count -= inl.len();
        let pts: Vec<V3> = inl.iter().map(|&k| points[k].p).collect();
        primitives.push(describe(&cand, &pts, primitives.len() as u32 + 1));
        inliers_out.push(inl);
    }
    if primitives.is_empty() {
        return Err("no plane, cylinder or sphere found in this scan".into());
    }
    Ok(FitResult {
        primitives,
        inliers: inliers_out,
        points,
        coverage: 1.0 - remaining_count as f64 / n as f64,
        tolerance_mm: eps,
    })
}

/// Shapes through two oriented points.
fn candidates(p1: V3, n1: V3, p2: V3, n2: V3, eps: f64, diag: f64) -> Vec<Candidate> {
    let mut out = vec![Candidate { kind: Kind::Plane, origin: p1, axis: n1, radius: 0.0 }];
    let c12 = n1.dot(n2);
    if c12.abs() >= 0.98 {
        return out; // nearly parallel normals: plane only
    }
    // Sphere: closest point of the two normal lines.
    let w = p1 - p2;
    let (b, d, e) = (c12, n1.dot(w), n2.dot(w));
    let den = 1.0 - b * b;
    let t = (b * e - d) / den;
    let s = (e - b * d) / den;
    let q1 = p1 + n1 * t;
    let q2 = p2 + n2 * s;
    if q1.dist(q2) < eps * 2.0 {
        let center = (q1 + q2) / 2.0;
        let r = (center.dist(p1) + center.dist(p2)) / 2.0;
        if r > eps * 3.0 && r < diag * 0.6 {
            out.push(Candidate { kind: Kind::Sphere, origin: center, axis: V3::Y, radius: r });
        }
    }
    // Cylinder: axis across both normals, centre where the projected normal lines meet.
    let axis = n1.cross(n2).normalized();
    let flat = |v: V3| v - axis * v.dot(axis);
    let (a1, a2) = (flat(p1), flat(p2));
    let (m1, m2) = (flat(n1).normalized(), flat(n2).normalized());
    let bb = m1.dot(m2);
    let ww = a1 - a2;
    let (dd, ee) = (m1.dot(ww), m2.dot(ww));
    let den2 = 1.0 - bb * bb;
    if den2 > 1e-4 {
        let t2 = (bb * ee - dd) / den2;
        let center = a1 + m1 * t2;
        let r = center.dist(a1);
        if r > eps * 3.0 && r < diag * 0.5 {
            // Keep the axis line through the centre at the height of p1.
            out.push(Candidate { kind: Kind::Cylinder, origin: center + axis * p1.dot(axis), axis, radius: r });
        }
    }
    out
}

fn agrees(c: &Candidate, p: V3, n: V3, eps: f64, cos_max: f64) -> bool {
    match c.kind {
        Kind::Plane => (p - c.origin).dot(c.axis).abs() < eps && n.dot(c.axis).abs() > cos_max,
        Kind::Sphere => {
            let v = p - c.origin;
            let l = v.norm();
            l > 1e-9 && (l - c.radius).abs() < eps && (n.dot(v) / l).abs() > cos_max
        }
        Kind::Cylinder => {
            let v = p - c.origin;
            let radial = v - c.axis * v.dot(c.axis);
            let l = radial.norm();
            l > 1e-9 && (l - c.radius).abs() < eps && (n.dot(radial) / l).abs() > cos_max
        }
    }
}

/// Largest set of inliers connected through a voxel grid (26 neighbourhood).
fn largest_component(idx: &[usize], points: &[Sample], cell: f64) -> Vec<usize> {
    if idx.len() <= 1 {
        return idx.to_vec();
    }
    let mut cells: HashMap<Key, Vec<usize>> = HashMap::new();
    for &i in idx {
        cells.entry(key(points[i].p, cell)).or_default().push(i);
    }
    // Deterministic visiting order.
    let mut keys: Vec<Key> = cells.keys().copied().collect();
    keys.sort_unstable();
    let mut seen: HashMap<Key, ()> = HashMap::new();
    let mut best: Vec<usize> = Vec::new();
    for start in keys {
        if seen.contains_key(&start) {
            continue;
        }
        let mut members = Vec::new();
        let mut stack = vec![start];
        seen.insert(start, ());
        while let Some(c) = stack.pop() {
            members.extend_from_slice(&cells[&c]);
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let nb = (c.0 + dx, c.1 + dy, c.2 + dz);
                        if cells.contains_key(&nb) && !seen.contains_key(&nb) {
                            seen.insert(nb, ());
                            stack.push(nb);
                        }
                    }
                }
            }
        }
        if members.len() > best.len() {
            best = members;
        }
    }
    best.sort_unstable();
    best
}

fn refit(kind: Kind, idx: &[usize], points: &[Sample]) -> Option<Candidate> {
    if idx.len() < 6 {
        return None;
    }
    let pts: Vec<V3> = idx.iter().map(|&i| points[i].p).collect();
    match kind {
        Kind::Plane => {
            let (c, axes, _) = pca(&pts);
            let mut n = axes[2];
            let mean = idx.iter().fold(V3::ZERO, |a, &i| a + points[i].n);
            if n.dot(mean) < 0.0 {
                n = -n;
            }
            Some(Candidate { kind, origin: c, axis: n, radius: 0.0 })
        }
        Kind::Sphere => {
            let (c, r) = fit_sphere(&pts)?;
            Some(Candidate { kind, origin: c, axis: V3::Y, radius: r })
        }
        Kind::Cylinder => {
            // The axis is the direction all normals are perpendicular to.
            let mut m = [[0.0; 3]; 3];
            for &i in idx {
                add_outer(&mut m, points[i].n, 1.0);
            }
            let axis = eigen3(&m).1[2];
            let u = axis.any_perpendicular();
            let v = axis.cross(u);
            let flat: Vec<P2> = pts.iter().map(|p| [p.dot(u), p.dot(v)]).collect();
            let (c2, r) = fit_circle(&flat)?;
            let h = pts.iter().map(|p| p.dot(axis)).sum::<f64>() / pts.len() as f64;
            Some(Candidate { kind, origin: u * c2[0] + v * c2[1] + axis * h, axis, radius: r })
        }
    }
}

/// Gauss-Newton on orthogonal distances. Cylinder: axis as two small rotations, centre as two
/// shifts across the axis, and radius. Sphere: centre and radius.
fn refine_geometric(c: &Candidate, idx: &[usize], points: &[Sample]) -> Option<Candidate> {
    let pts: Vec<V3> = idx.iter().map(|&i| points[i].p).collect();
    let mut cur = *c;
    for _ in 0..10 {
        match cur.kind {
            Kind::Sphere => {
                let mut jtj = [0.0; 16];
                let mut jtr = [0.0; 4];
                for &p in &pts {
                    let d = p - cur.origin;
                    let l = d.norm().max(1e-12);
                    let r = l - cur.radius;
                    let g = [-d.x / l, -d.y / l, -d.z / l, -1.0];
                    for a in 0..4 {
                        jtr[a] += g[a] * r;
                        for b in 0..4 {
                            jtj[a * 4 + b] += g[a] * g[b];
                        }
                    }
                }
                let s = solve(&jtj, &jtr.map(|x| -x), 4)?;
                cur.origin += V3::new(s[0], s[1], s[2]);
                cur.radius += s[3];
                if s.iter().map(|x| x * x).sum::<f64>().sqrt() < 1e-9 {
                    break;
                }
            }
            Kind::Cylinder => {
                let a = cur.axis;
                let u = a.any_perpendicular();
                let v = a.cross(u);
                // Parameters: rotation about u (tilts axis toward v), about v, shift along u, v, radius.
                let mut jtj = [0.0; 25];
                let mut jtr = [0.0; 5];
                for &p in &pts {
                    let w = p - cur.origin;
                    let t = w.dot(a);
                    let radial = w - a * t;
                    let l = radial.norm().max(1e-12);
                    let e = radial / l;
                    let r = l - cur.radius;
                    // d(radial)/d(axis tilt δ along dir k) ≈ -t k - (w·k) a ; projected on e: -t (e·k)
                    let g = [-t * e.dot(v), -t * e.dot(u), -e.dot(u), -e.dot(v), -1.0];
                    for i in 0..5 {
                        jtr[i] += g[i] * r;
                        for j in 0..5 {
                            jtj[i * 5 + j] += g[i] * g[j];
                        }
                    }
                }
                let s = solve(&jtj, &jtr.map(|x| -x), 5)?;
                cur.axis = (a + v * s[0] + u * s[1]).normalized();
                cur.origin = cur.origin + u * s[2] + v * s[3];
                cur.radius += s[4];
                if s.iter().map(|x| x * x).sum::<f64>().sqrt() < 1e-10 {
                    break;
                }
            }
            Kind::Plane => return Some(cur),
        }
    }
    (cur.radius > 0.0 && cur.origin.is_finite() && cur.axis.is_finite()).then_some(cur)
}

/// Final description: extents, outline and error.
fn describe(c: &Candidate, pts: &[V3], id: u32) -> Primitive {
    let rms_of = |f: &dyn Fn(V3) -> f64| (pts.iter().map(|&p| f(p).powi(2)).sum::<f64>() / pts.len() as f64).sqrt();
    match c.kind {
        Kind::Plane => {
            let (center, axes, _) = pca(pts);
            let n = c.axis;
            let mut u = axes[0] - n * axes[0].dot(n);
            u = if u.norm() > 1e-9 { u.normalized() } else { n.any_perpendicular() };
            let v = n.cross(u);
            let origin0 = center - n * (center - c.origin).dot(n);
            let flat: Vec<P2> = pts.iter().map(|&p| [(p - origin0).dot(u), (p - origin0).dot(v)]).collect();
            let hull = convex_hull(&flat);
            // Oriented minimum area rectangle (rotating the hull edges).
            let mut best_area = f64::INFINITY;
            let mut best = (0.0, [0.0, 0.0], [0.0, 0.0]);
            for i in 0..hull.len() {
                let e = [hull[(i + 1) % hull.len()][0] - hull[i][0], hull[(i + 1) % hull.len()][1] - hull[i][1]];
                if (e[0] * e[0] + e[1] * e[1]).sqrt() <= 1e-9 {
                    continue;
                }
                let ang = e[1].atan2(e[0]);
                let (ca, sa) = ((-ang).cos(), (-ang).sin());
                let mut lo = [f64::INFINITY; 2];
                let mut hi = [f64::NEG_INFINITY; 2];
                for p in &hull {
                    let r = [p[0] * ca - p[1] * sa, p[0] * sa + p[1] * ca];
                    lo = [lo[0].min(r[0]), lo[1].min(r[1])];
                    hi = [hi[0].max(r[0]), hi[1].max(r[1])];
                }
                let a = (hi[0] - lo[0]) * (hi[1] - lo[1]);
                if a < best_area {
                    best_area = a;
                    best = (ang, lo, hi);
                }
            }
            let (ca, sa) = (best.0.cos(), best.0.sin());
            let ru = u * ca + v * sa;
            let rv = n.cross(ru);
            let mid = [(best.1[0] + best.2[0]) / 2.0, (best.1[1] + best.2[1]) / 2.0];
            let origin = origin0 + ru * mid[0] + rv * mid[1];
            let outline: Vec<P2> = hull
                .iter()
                .map(|p| {
                    let w = origin0 + u * p[0] + v * p[1] - origin;
                    [w.dot(ru), w.dot(rv)]
                })
                .collect();
            let hull_area = polygon_area(&hull).abs();
            let size = [best.2[0] - best.1[0], best.2[1] - best.1[1]];
            Primitive {
                id,
                kind: Kind::Plane,
                origin,
                axis: n,
                u_axis: ru,
                radius: 0.0,
                height: 0.0,
                outline,
                rectangle: (best_area.is_finite() && hull_area > 0.88 * best_area).then_some(size),
                support: pts.len(),
                rms_mm: rms_of(&|p| (p - origin).dot(n)),
            }
        }
        Kind::Sphere => Primitive {
            id,
            kind: Kind::Sphere,
            origin: c.origin,
            axis: V3::Y,
            u_axis: V3::X,
            radius: c.radius,
            height: 0.0,
            outline: Vec::new(),
            rectangle: None,
            support: pts.len(),
            rms_mm: rms_of(&|p| p.dist(c.origin) - c.radius),
        },
        Kind::Cylinder => {
            let hs: Vec<f64> = pts.iter().map(|&p| (p - c.origin).dot(c.axis)).collect();
            let lo = hs.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = hs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            Primitive {
                id,
                kind: Kind::Cylinder,
                origin: c.origin + c.axis * lo,
                axis: c.axis,
                u_axis: c.axis.any_perpendicular(),
                radius: c.radius,
                height: hi - lo,
                outline: Vec::new(),
                rectangle: None,
                support: pts.len(),
                rms_mm: rms_of(&|p| {
                    let w = p - c.origin;
                    (w - c.axis * w.dot(c.axis)).norm() - c.radius
                }),
            }
        }
    }
}
