//! Evaluate a geometric tolerance on measured points: flatness, cylindricity, position (with the
//! MMC or LMC bonus) and profile of a surface. Least squares (Gauss) or minimum zone (Chebyshev,
//! the definition of form tolerances; least squares over-reads them).
//!
//! Points are in mm, in the datum reference frame of the frame (the caller has already
//! registered the measurement on the datums, for example with `inspect.align`). The output
//! carries the three-state ISO 14253-1 verdict and a characteristic `viaform-inspect` can judge.

use serde::{Deserialize, Serialize};

use crate::geom::{self, V3, add, basis, cross, dot, minimize, norm, normalize, scale, sub};
use crate::model::{Bonus, EntityKind, MaterialCondition, MbdModel, Modifier, Symbol, Target, ZoneShape, bonus};
use crate::validate::{self, Severity};
use crate::verdict::{
    DecisionRule, InspectAnchor, InspectCharacteristic, InspectMeasured, InspectUncertainty, Verdict, judge_upper,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    LeastSquares,
    #[default]
    MinimumZone,
}

fn range(v: impl Iterator<Item = f64>) -> (f64, f64) {
    v.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)))
}

// ------------------------------------------------------------------------- plane

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaneFit {
    pub point: V3,
    pub normal: V3,
    /// Flatness: width of the zone of two parallel planes holding every point.
    pub value_mm: f64,
    /// RMS of the least-squares residuals.
    pub rms_mm: f64,
}

/// Flatness of a point set.
pub fn flatness(points: &[V3], method: Method) -> Result<PlaneFit, String> {
    if points.len() < 4 {
        return Err(format!("flatness needs at least 4 points, got {}", points.len()));
    }
    let c = geom::centroid(points);
    let (vals, vecs) = geom::sym_eigen(geom::scatter(points, c));
    if vals[1] <= 1e-18 * (vals[2] + 1e-300) {
        return Err("the points are collinear: they do not define a plane".into());
    }
    let n0 = vecs[0];
    let rms = (vals[0].max(0.0) / points.len() as f64).sqrt();
    let (lo, hi) = range(points.iter().map(|p| dot(sub(*p, c), n0)));
    let ls = PlaneFit {
        point: c,
        normal: n0,
        value_mm: hi - lo,
        rms_mm: rms,
    };
    if method == Method::LeastSquares {
        return Ok(ls);
    }
    let (u, v) = basis(n0);
    let local: Vec<V3> = points.iter().map(|p| {
        let d = sub(*p, c);
        [dot(d, u), dot(d, v), dot(d, n0)]
    })
    .collect();
    let extent = local.iter().map(|q| q[0].hypot(q[1])).fold(0.0, f64::max).max(1e-9);
    let width = |x: &[f64]| -> f64 {
        let k = 1.0 / (1.0 + x[0] * x[0] + x[1] * x[1]).sqrt();
        let (lo, hi) = range(local.iter().map(|q| (q[2] - x[0] * q[0] - x[1] * q[1]) * k));
        hi - lo
    };
    let s = (ls.value_mm / extent).max(1e-9);
    let (x, w) = minimize(&width, &[0.0, 0.0], &[s, s], 8);
    let (x, w) = if w <= ls.value_mm { (x, w) } else { (vec![0.0, 0.0], ls.value_mm) };
    let nl = normalize([-x[0], -x[1], 1.0]).unwrap_or([0.0, 0.0, 1.0]);
    let normal = normalize(add(add(scale(u, nl[0]), scale(v, nl[1])), scale(n0, nl[2]))).unwrap_or(n0);
    Ok(PlaneFit {
        point: c,
        normal,
        value_mm: w,
        rms_mm: rms,
    })
}

// ------------------------------------------------------------------------- cylinder

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CylinderFit {
    /// A point on the axis (projection of the centroid).
    pub point: V3,
    pub axis: V3,
    pub diameter_mm: f64,
    /// Cylindricity: radial width of the zone of two coaxial cylinders holding every point.
    pub value_mm: f64,
    pub rms_mm: f64,
    /// The axis between the extreme projections of the points.
    pub axis_ends: [V3; 2],
}

struct CylFrame {
    c: V3,
    e1: V3,
    e2: V3,
    w: V3,
}

impl CylFrame {
    fn axis(&self, x: &[f64]) -> (V3, V3) {
        let p0 = add(self.c, add(scale(self.e1, x[0]), scale(self.e2, x[1])));
        let d = normalize(add(self.w, add(scale(self.e1, x[2]), scale(self.e2, x[3])))).unwrap_or(self.w);
        (p0, d)
    }
}

/// Cylinder fit and cylindricity. `axis_hint` seeds the axis; otherwise each principal
/// direction of the points is tried and the best least-squares fit kept.
pub fn cylinder(points: &[V3], method: Method, axis_hint: Option<V3>) -> Result<CylinderFit, String> {
    if points.len() < 6 {
        return Err(format!("a cylinder fit needs at least 6 points, got {}", points.len()));
    }
    let c = geom::centroid(points);
    let seeds: Vec<V3> = match axis_hint.and_then(normalize) {
        Some(h) => vec![h],
        None => geom::sym_eigen(geom::scatter(points, c)).1.to_vec(),
    };
    let mut best: Option<(f64, CylFrame, Vec<f64>)> = None;
    for w in seeds {
        let (e1, e2) = basis(w);
        let fr = CylFrame { c, e1, e2, w };
        let radii = |x: &[f64]| -> Vec<f64> {
            let (p0, d) = fr.axis(x);
            points.iter().map(|p| geom::dist_to_line(*p, p0, d)).collect()
        };
        let ls_obj = |x: &[f64]| -> f64 {
            let r = radii(x);
            let m = r.iter().sum::<f64>() / r.len() as f64;
            r.iter().map(|ri| (ri - m) * (ri - m)).sum::<f64>()
        };
        let r0 = radii(&[0.0; 4]);
        let rm = (r0.iter().sum::<f64>() / r0.len() as f64).max(1e-9);
        let (x, f) = minimize(&ls_obj, &[0.0; 4], &[0.1 * rm, 0.1 * rm, 0.05, 0.05], 6);
        if best.as_ref().is_none_or(|b| f < b.0) {
            best = Some((f, fr, x));
        }
    }
    let (ssq, fr, x_ls) = best.ok_or("no cylinder seed")?;
    let rms = (ssq / points.len() as f64).sqrt();
    let radii = |x: &[f64]| -> Vec<f64> {
        let (p0, d) = fr.axis(x);
        points.iter().map(|p| geom::dist_to_line(*p, p0, d)).collect()
    };
    let zone = |x: &[f64]| -> f64 {
        let (lo, hi) = range(radii(x).into_iter());
        hi - lo
    };
    let x = match method {
        Method::LeastSquares => x_ls,
        Method::MinimumZone => {
            let r = radii(&x_ls);
            let w0 = zone(&x_ls);
            let rm = r.iter().sum::<f64>() / r.len() as f64;
            let s = w0.max(1e-9);
            let (x, w) = minimize(&zone, &x_ls, &[s, s, s / rm.max(1e-9), s / rm.max(1e-9)], 8);
            if w <= w0 { x } else { x_ls }
        }
    };
    let (p0, d) = fr.axis(&x);
    let r = radii(&x);
    let (lo, hi) = range(r.iter().copied());
    let diameter = match method {
        Method::LeastSquares => 2.0 * r.iter().sum::<f64>() / r.len() as f64,
        Method::MinimumZone => lo + hi,
    };
    let (tmin, tmax) = range(points.iter().map(|p| dot(sub(*p, p0), d)));
    let tc = dot(sub(c, p0), d);
    Ok(CylinderFit {
        point: add(p0, scale(d, tc)),
        axis: d,
        diameter_mm: diameter,
        value_mm: hi - lo,
        rms_mm: rms,
        axis_ends: [add(p0, scale(d, tmin)), add(p0, scale(d, tmax))],
    })
}

// ------------------------------------------------------------------------- position

/// Position deviation: twice the largest distance of the derived points (axis points, centres or
/// median plane points) from the true position. `direction` is the true axis for a diameter
/// zone, the zone normal for a width zone, unused for a spherical zone.
pub fn position_value(derived: &[V3], true_point: V3, direction: Option<V3>, zone: ZoneShape) -> Result<f64, String> {
    if derived.is_empty() {
        return Err("position needs at least one derived point (axis point, centre or median point)".into());
    }
    let dist: Box<dyn Fn(V3) -> f64> = match zone {
        ZoneShape::SphericalDiameter => Box::new(move |p| norm(sub(p, true_point))),
        ZoneShape::Diameter => {
            let d = direction
                .and_then(normalize)
                .ok_or("a diameter zone needs the direction of the true axis (true_position.direction)")?;
            Box::new(move |p| geom::dist_to_line(p, true_point, d))
        }
        ZoneShape::Width => {
            let n = direction
                .and_then(normalize)
                .ok_or("a width zone needs the zone normal (true_position.direction)")?;
            Box::new(move |p| dot(sub(p, true_point), n).abs())
        }
    };
    Ok(2.0 * derived.iter().map(|p| dist(*p)).fold(0.0, f64::max))
}

// ------------------------------------------------------------------------- profile

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NominalPoint {
    pub point: V3,
    /// Outward unit normal of the nominal surface (pointing away from the material).
    pub normal: V3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileFit {
    /// Width of the smallest zone centred like the specified one that holds every point.
    pub value_mm: f64,
    pub min_deviation_mm: f64,
    pub max_deviation_mm: f64,
    /// Small rigid motion applied by the best fit: translation (mm) and rotation (rad).
    pub best_fit: Option<[f64; 6]>,
}

/// Profile of a surface. Deviations are signed along the outward normal. `centre` is the offset
/// of the zone centre from the nominal (0 for an equally disposed zone, `outer - t/2` for an
/// unequal one). With `best_fit` (no datums), a small rigid motion is fitted first.
pub fn profile(points: &[V3], nominal: &[NominalPoint], method: Method, best_fit: bool, centre: f64) -> Result<ProfileFit, String> {
    if points.is_empty() || points.len() != nominal.len() {
        return Err(format!(
            "profile needs one nominal point and normal per measured point ({} points, {} nominals)",
            points.len(),
            nominal.len()
        ));
    }
    let mut normals = Vec::with_capacity(nominal.len());
    for (i, q) in nominal.iter().enumerate() {
        normals.push(normalize(q.normal).ok_or(format!("nominal normal {i} is zero"))?);
    }
    let d: Vec<f64> = points.iter().zip(nominal).zip(&normals).map(|((p, q), n)| dot(sub(*p, q.point), *n)).collect();
    if !best_fit {
        let (lo, hi) = range(d.iter().copied());
        let worst = d.iter().map(|x| (x - centre).abs()).fold(0.0, f64::max);
        return Ok(ProfileFit {
            value_mm: 2.0 * worst,
            min_deviation_mm: lo,
            max_deviation_mm: hi,
            best_fit: None,
        });
    }
    // Linearised rigid motion about the nominal centroid: r_i = d_i + n_i.t + (q_i x n_i).w
    let qc = geom::centroid(&nominal.iter().map(|q| q.point).collect::<Vec<_>>());
    let rows: Vec<[f64; 6]> = nominal
        .iter()
        .zip(&normals)
        .map(|(q, n)| {
            let m = cross(sub(q.point, qc), *n);
            [n[0], n[1], n[2], m[0], m[1], m[2]]
        })
        .collect();
    let mut ata = vec![vec![0.0; 6]; 6];
    let mut atd = vec![0.0; 6];
    for (r, di) in rows.iter().zip(&d) {
        for i in 0..6 {
            for j in 0..6 {
                ata[i][j] += r[i] * r[j];
            }
            atd[i] -= r[i] * (di - centre);
        }
    }
    let tr: f64 = (0..6).map(|i| ata[i][i]).sum::<f64>().max(1e-30);
    for i in 0..6 {
        ata[i][i] += 1e-10 * tr;
    }
    let x_ls = geom::solve(ata, atd).ok_or("the profile best fit is singular")?;
    let resid = |x: &[f64]| -> Vec<f64> {
        rows.iter().zip(&d).map(|(r, di)| di + (0..6).map(|k| r[k] * x[k]).sum::<f64>()).collect()
    };
    let worst = |x: &[f64]| resid(x).iter().map(|r| (r - centre).abs()).fold(0.0, f64::max);
    let x = match method {
        Method::LeastSquares => x_ls,
        Method::MinimumZone => {
            let w0 = worst(&x_ls);
            let extent = nominal.iter().map(|q| norm(sub(q.point, qc))).fold(0.0, f64::max).max(1e-9);
            let s = w0.max(1e-9);
            let step = [s, s, s, s / extent, s / extent, s / extent];
            let (x, w) = minimize(&worst, &x_ls, &step, 8);
            if w <= w0 { x } else { x_ls }
        }
    };
    let r = resid(&x);
    let (lo, hi) = range(r.iter().copied());
    Ok(ProfileFit {
        value_mm: 2.0 * worst(&x),
        min_deviation_mm: lo,
        max_deviation_mm: hi,
        best_fit: Some([x[0], x[1], x[2], x[3], x[4], x[5]]),
    })
}

// ------------------------------------------------------------------------- frame evaluation

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TruePosition {
    pub point: V3,
    #[serde(default)]
    pub direction: Option<V3>,
}

/// What `gdt.evaluate` takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalInput {
    pub frame_id: String,
    #[serde(default)]
    pub method: Method,
    /// Measured surface points (mm, datum reference frame).
    #[serde(default)]
    pub points: Vec<V3>,
    /// Derived points for position: axis points, centres or median plane points.
    #[serde(default)]
    pub axis_points: Vec<V3>,
    /// Nominal point and outward normal per measured point (profile).
    #[serde(default)]
    pub nominal: Vec<NominalPoint>,
    #[serde(default)]
    pub true_position: Option<TruePosition>,
    /// Actual size of the feature (MMC and LMC bonus). Defaults to the fitted size.
    #[serde(default)]
    pub actual_size_mm: Option<f64>,
    /// Standard uncertainty of the evaluated value, supplied by the caller.
    #[serde(default)]
    pub u_mm: Option<f64>,
    #[serde(default)]
    pub k: Option<f64>,
    #[serde(default)]
    pub decision_rule: Option<DecisionRule>,
    #[serde(default)]
    pub instrument: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub axis_hint: Option<V3>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evaluation {
    pub frame_id: String,
    pub symbol: Symbol,
    pub target: Target,
    pub method: Method,
    pub points: usize,
    pub value_mm: f64,
    pub tolerance_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonus: Option<Bonus>,
    /// Tolerance plus bonus: the upper limit the value is judged against.
    pub allowed_mm: f64,
    pub u_mm: f64,
    pub k: f64,
    pub expanded_mm: f64,
    pub interval_mm: [f64; 2],
    pub decision_rule: DecisionRule,
    pub verdict: Verdict,
    /// Allowed zone over twice the expanded uncertainty: under 1, conformity cannot be proven.
    pub capability: f64,
    pub note: String,
    pub fit: serde_json::Value,
    pub warnings: Vec<String>,
    pub characteristic: InspectCharacteristic,
}

fn inspect_kind(s: Symbol) -> &'static str {
    match s {
        Symbol::Flatness => "flatness",
        Symbol::Cylindricity => "cylindricity",
        Symbol::Position => "position",
        Symbol::SurfaceProfile | Symbol::LineProfile => "profile",
        Symbol::Straightness => "straightness",
        Symbol::Circularity => "roundness",
        Symbol::Parallelism => "parallelism",
        Symbol::Perpendicularity => "perpendicularity",
        _ => "profile",
    }
}

fn anchor_kind(e: EntityKind) -> &'static str {
    match e {
        EntityKind::Line | EntityKind::Circle => "edge",
        EntityKind::Point => "point",
        _ => "face",
    }
}

/// Evaluate a frame of the model on measured data.
pub fn evaluate(model: &MbdModel, input: &EvalInput) -> Result<Evaluation, String> {
    let f = model
        .frame(&input.frame_id)
        .ok_or_else(|| format!("frame `{}` is not on the model", input.frame_id))?;
    let rep = validate::validate_frame(model, f);
    if !rep.valid {
        let msgs: Vec<String> = rep.issues.iter().filter(|i| i.severity == Severity::Error).map(|i| i.message.clone()).collect();
        return Err(format!("frame `{}` is not valid: {}", f.id, msgs.join("; ")));
    }
    let mut warnings: Vec<String> = Vec::new();
    let k = input.k.unwrap_or(2.0);
    if k.is_nan() || k <= 0.0 {
        return Err("the coverage factor k must be positive".into());
    }
    let u = input.u_mm.unwrap_or(0.0);
    if u < 0.0 || !u.is_finite() {
        return Err("u_mm must be a non-negative standard uncertainty".into());
    }
    if input.u_mm.is_none() {
        warnings.push("no measurement uncertainty given: the guard band is empty and the verdict reads as the simple rule".into());
    }
    let rule = input.decision_rule.unwrap_or_default();
    let mut fitted_size: Option<f64> = None;
    let (value, npts, fit) = match f.symbol {
        Symbol::Flatness => {
            if f.target.entity != EntityKind::Plane {
                return Err("flatness of a derived median plane needs median points: not evaluated yet".into());
            }
            let p = flatness(&input.points, input.method)?;
            (p.value_mm, input.points.len(), serde_json::to_value(&p).unwrap_or_default())
        }
        Symbol::Cylindricity => {
            let c = cylinder(&input.points, input.method, input.axis_hint)?;
            (c.value_mm, input.points.len(), serde_json::to_value(&c).unwrap_or_default())
        }
        Symbol::Position => {
            let tp = input
                .true_position
                .as_ref()
                .ok_or("position needs true_position: the basic location in the datum reference frame")?;
            let (derived, fitv) = if !input.axis_points.is_empty() {
                (input.axis_points.clone(), serde_json::Value::Null)
            } else if f.target.entity == EntityKind::Cylinder && !input.points.is_empty() {
                let c = cylinder(&input.points, Method::LeastSquares, input.axis_hint.or(tp.direction))?;
                fitted_size = Some(c.diameter_mm);
                (c.axis_ends.to_vec(), serde_json::to_value(&c).unwrap_or_default())
            } else {
                return Err("position needs axis_points (derived centres) or, for a cylinder, surface points".into());
            };
            if f.modifiers.iter().any(|m| matches!(m, Modifier::Projected { .. })) {
                warnings.push("projected zone: pass axis_points at the projected height, the fitted axis is not extended".into());
            }
            if f.datums.iter().any(|d| d.material != MaterialCondition::Rfs) {
                warnings.push("datum shift (MMB or LMB datums) is not credited: the verdict is conservative".into());
            }
            let v = position_value(&derived, tp.point, tp.direction, f.zone)?;
            let n = if input.axis_points.is_empty() { input.points.len() } else { derived.len() };
            (v, n, fitv)
        }
        Symbol::SurfaceProfile => {
            let t = f.tolerance_mm;
            let centre = f
                .modifiers
                .iter()
                .find_map(|m| if let Modifier::Unequal { outer_mm } = m { Some(outer_mm - t / 2.0) } else { None })
                .unwrap_or(0.0);
            let best = f.datums.is_empty();
            if best {
                warnings.push("profile without datums: the surface was best fitted (small rigid motion) before judging form".into());
            }
            let p = profile(&input.points, &input.nominal, input.method, best, centre)?;
            (p.value_mm, input.points.len(), serde_json::to_value(&p).unwrap_or_default())
        }
        s => {
            return Err(format!(
                "evaluating {} on points is not built in yet (flatness, cylindricity, position and profile of a surface are)",
                s.name()
            ));
        }
    };

    // Bonus.
    let mut b: Option<Bonus> = None;
    if f.material != MaterialCondition::Rfs {
        let dim = f
            .size_dimension
            .as_deref()
            .and_then(|id| model.dimension(id))
            .ok_or("the frame's size dimension is missing")?;
        let lim = dim.limits()?.ok_or("the size dimension is basic")?;
        let actual = match (input.actual_size_mm, fitted_size) {
            (Some(a), _) => a,
            (None, Some(fs)) => {
                warnings.push("actual size taken from the least-squares diameter (an approximation of the actual mating envelope)".into());
                fs
            }
            (None, None) => return Err("MMC or LMC needs actual_size_mm (the measured size of the feature)".into()),
        };
        let bo = bonus(f.material, f.target.internal, lim, actual);
        if !bo.size_ok {
            warnings.push(format!(
                "actual size {actual:.4} mm is outside the size limits [{:.4}, {:.4}]: the feature is nonconforming for size",
                lim.0, lim.1
            ));
        }
        b = Some(bo);
    }
    let allowed = f.tolerance_mm + b.as_ref().map_or(0.0, |x| x.bonus_mm);
    let verdict = judge_upper(value, allowed, u, k, rule);
    let big_u = k * u;
    let capability = if big_u > 0.0 { allowed / (2.0 * big_u) } else { f64::MAX };
    let note = match verdict {
        Verdict::Conforming => "the whole coverage interval lies inside the zone".to_string(),
        Verdict::Nonconforming => "the whole coverage interval lies outside the zone".to_string(),
        Verdict::Indeterminate if capability < 1.0 => format!(
            "the zone ({allowed:.4} mm) is under twice the expanded uncertainty ({:.4} mm): this measurement cannot prove conformity, use a finer instrument",
            2.0 * big_u
        ),
        Verdict::Indeterminate => "the coverage interval straddles the zone limit".to_string(),
    };
    let characteristic = InspectCharacteristic {
        id: f.id.clone(),
        kind: inspect_kind(f.symbol).to_string(),
        target: InspectAnchor {
            kind: anchor_kind(f.target.entity).to_string(),
            body: input.body.clone().unwrap_or_else(|| "part".to_string()),
            persistent_name: f.target.persistent_name.clone(),
        },
        nominal: 0.0,
        lower: -allowed,
        upper: allowed,
        measured: InspectMeasured {
            value,
            unit: "mm".to_string(),
            uncertainty: (u > 0.0).then(|| InspectUncertainty {
                standard: u,
                k,
                evaluation: "b".to_string(),
            }),
        },
        instrument: input.instrument.clone().unwrap_or_else(|| "cmm".to_string()),
        verdict,
    };
    Ok(Evaluation {
        frame_id: f.id.clone(),
        symbol: f.symbol,
        target: f.target.clone(),
        method: input.method,
        points: npts,
        value_mm: value,
        tolerance_mm: f.tolerance_mm,
        bonus: b,
        allowed_mm: allowed,
        u_mm: u,
        k,
        expanded_mm: big_u,
        interval_mm: [value - big_u, value + big_u],
        decision_rule: rule,
        verdict,
        capability: if capability == f64::MAX { 1e9 } else { capability },
        note,
        fit,
        warnings,
        characteristic,
    })
}
