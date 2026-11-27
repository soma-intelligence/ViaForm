//! `scan.to_solid`, strategy `primitives`: a JSON description of a prismatic solid
//! (`viaform.scan.solid/1`) that the SolidCraft engine can replay later. It lists the bounded
//! primitives and a stack of extrusions of fitted sections along the part's prismatic
//! direction, and reports how far the scan lies from that solid.

use serde::Serialize;

use crate::deviation::{Deviation, summarize};
use crate::geom::{P2, V3, dist_to_polygon_boundary, point_in_polygon, polygon_area};
use crate::ransac::{Kind, Primitive};
use crate::scan::Scan;
use crate::section::{Curve, PlaneFrame, section};

pub const SOLID_SCHEMA: &str = "viaform.scan.solid/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopRole {
    Outer,
    Hole,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SketchLoop {
    pub role: LoopRole,
    pub curves: Vec<Curve>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sketch {
    pub plane: PlaneFrame,
    pub loops: Vec<SketchLoop>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    NewBody,
    Join,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Extrude {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub operation: Operation,
    pub sketch: Sketch,
    /// Along the sketch normal, from the sketch plane.
    pub distance_mm: f64,
    /// Level of the sketch plane along `direction`, from the lowest cap.
    pub from_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SolidDescription {
    pub schema: &'static str,
    pub units: &'static str,
    pub strategy: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<V3>,
    /// Bounded primitives (plane outlines, cylinders between caps, spheres).
    pub primitives: Vec<Primitive>,
    pub features: Vec<Extrude>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deviation: Option<Deviation>,
    /// Share of the surface explained by primitives compatible with the direction.
    pub prismatic_coverage: f64,
    /// Why no solid was built (the primitives stay usable as references).
    pub refused: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// One extruded level: from, to, sketch loops, and their polygons for the deviation.
type Slab = (f64, f64, Vec<SketchLoop>, Vec<Vec<P2>>);

/// Options of [`to_solid`].
#[derive(Debug, Clone, PartialEq)]
pub struct SolidOptions {
    /// Section fitting tolerance; default from the scan noise.
    pub tolerance_mm: Option<f64>,
    /// Least share of the surface the prismatic primitives must explain.
    pub min_coverage: f64,
    /// Parallel or perpendicular within this angle.
    pub angle_deg: f64,
}

impl Default for SolidOptions {
    fn default() -> Self {
        SolidOptions { tolerance_mm: None, min_coverage: 0.8, angle_deg: 3.0 }
    }
}

/// Section tolerance used when none is given: six surface sigmas, at least 0.05 mm.
pub fn default_section_tolerance(scan: &Scan) -> f64 {
    (6.0 * scan.sigma_mm).max(0.05)
}

fn refuse(prims: Vec<Primitive>, cov: f64, reason: String) -> SolidDescription {
    SolidDescription {
        schema: SOLID_SCHEMA,
        units: "mm",
        strategy: "primitives",
        direction: None,
        primitives: prims,
        features: Vec::new(),
        deviation: None,
        prismatic_coverage: cov,
        refused: Some(reason),
        warnings: Vec::new(),
    }
}

/// Build the description. Refuses (with the reason) a part that is not a stack of prisms.
pub fn to_solid(scan: &Scan, opt: &SolidOptions) -> Result<SolidDescription, String> {
    let seg = scan.segmentation.as_ref().ok_or("scan.to_solid needs fitted primitives (run scan.fit first)")?;
    let prims = seg.fit.primitives.clone();
    let total = seg.fit.points.len().max(1) as f64;
    let par = opt.angle_deg.to_radians().cos();
    let perp = opt.angle_deg.to_radians().sin();
    let compatible = |p: &Primitive, d: V3| match p.kind {
        Kind::Plane => {
            let c = p.axis.dot(d).abs();
            c > par || c < perp
        }
        Kind::Cylinder => p.axis.dot(d).abs() > par,
        Kind::Sphere => false,
    };
    // Candidate directions: plane normals and cylinder axes.
    let mut dirs: Vec<V3> = Vec::new();
    for p in prims.iter().filter(|p| p.kind != Kind::Sphere) {
        if !dirs.iter().any(|d| d.dot(p.axis).abs() > par) {
            dirs.push(p.axis);
        }
    }
    let mut best: Option<(V3, f64, f64)> = None;
    for &d in &dirs {
        let support: usize = prims.iter().filter(|p| compatible(p, d)).map(|p| p.support).sum();
        let cap_area: f64 = prims
            .iter()
            .filter(|p| p.kind == Kind::Plane && p.axis.dot(d).abs() > par)
            .map(Primitive::area_mm2)
            .sum();
        let key = (support as f64 / total, cap_area);
        if best.is_none_or(|b| key.0 > b.1 + 1e-9 || ((key.0 - b.1).abs() <= 1e-9 && key.1 > b.2)) {
            best = Some((d, key.0, key.1));
        }
    }
    let Some((mut d, cov, _)) = best else {
        return Ok(refuse(prims, 0.0, "no plane or cylinder found: nothing to extrude".into()));
    };
    if cov < opt.min_coverage {
        return Ok(refuse(
            prims,
            cov,
            format!(
                "not prismatic: only {:.0} % of the surface fits planes and cylinders parallel or square to one direction (need {:.0} %)",
                cov * 100.0,
                opt.min_coverage * 100.0
            ),
        ));
    }
    // Point the direction so most of the part lies above the lowest cap, with a tidy sign.
    if d.dot(V3::Z) < -1e-9 || (d.z.abs() < 1e-9 && d.dot(V3::X) + d.dot(V3::Y) < 0.0) {
        d = -d;
    }
    let tol = opt.tolerance_mm.unwrap_or_else(|| default_section_tolerance(scan));
    let level_tol = (seg.fit.tolerance_mm * 2.0).max(tol);
    let heights: Vec<f64> = seg.fit.points.iter().map(|s| s.p.dot(d)).collect();
    let hmin = heights.iter().copied().fold(f64::INFINITY, f64::min);
    let hmax = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    // Cap plane heights, plus the extreme samples; a cluster keeps the fitted cap value when it
    // has one (the extreme samples are noisy).
    let mut levels: Vec<(f64, bool)> = prims
        .iter()
        .filter(|p| p.kind == Kind::Plane && p.axis.dot(d).abs() > par)
        .map(|p| (p.origin.dot(d), true))
        .collect();
    levels.push((hmin, false));
    levels.push((hmax, false));
    levels.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut clusters: Vec<Vec<(f64, bool)>> = Vec::new();
    for l in levels {
        match clusters.last_mut() {
            Some(c) if l.0 - c[c.len() - 1].0 <= level_tol => c.push(l),
            _ => clusters.push(vec![l]),
        }
    }
    let lv: Vec<f64> = clusters
        .iter()
        .map(|c| {
            let caps: Vec<f64> = c.iter().filter(|l| l.1).map(|l| l.0).collect();
            if caps.is_empty() { c[0].0 } else { caps.iter().sum::<f64>() / caps.len() as f64 }
        })
        .collect();
    let u = prims
        .iter()
        .find(|p| p.kind == Kind::Plane && p.axis.dot(d).abs() > par)
        .map(|p| (p.u_axis - d * p.u_axis.dot(d)).normalized())
        .filter(|u| u.norm() > 0.5)
        .unwrap_or_else(|| d.any_perpendicular());
    let base = PlaneFrame { origin: d * lv[0], normal: d, u, v: d.cross(u) };
    let mut slabs: Vec<Slab> = Vec::new();
    let mut warnings = Vec::new();
    for w in lv.windows(2) {
        let (h0, h1) = (w[0], w[1]);
        if h1 - h0 <= 2.0 * level_tol {
            continue;
        }
        let mid = base.offset((h0 + h1) / 2.0 - lv[0]);
        let sec = section(&scan.mesh, &mid, tol);
        if sec.profiles.is_empty() {
            warnings.push(format!("nothing between {:.3} and {:.3} mm", h0 - lv[0], h1 - lv[0]));
            continue;
        }
        if let Some(p) = sec.profiles.iter().find(|p| !p.closed) {
            return Ok(refuse(
                prims,
                cov,
                format!(
                    "the section at {:.3} mm does not close (an open cut of {} points): the scan has holes there",
                    (h0 + h1) / 2.0 - lv[0],
                    p.points
                ),
            ));
        }
        let polys: Vec<Vec<P2>> = sec
            .profiles
            .iter()
            .map(|p| p.curves.iter().flat_map(|c| { let mut v = c.polyline(tol * 0.1); v.pop(); v }).collect::<Vec<P2>>())
            .map(|v| if v.is_empty() { vec![] } else { v })
            .collect();
        let loops: Vec<SketchLoop> = sec
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let probe = p.polyline.first().copied().unwrap_or([0.0, 0.0]);
                let depth = polys.iter().enumerate().filter(|(j, q)| *j != i && q.len() >= 3 && point_in_polygon(probe, q)).count();
                let role = if depth % 2 == 0 { LoopRole::Outer } else { LoopRole::Hole };
                // Outer loops counter clockwise, holes clockwise, as the engine expects.
                let ccw = polygon_area(&p.polyline) > 0.0;
                let curves = if (role == LoopRole::Outer) == ccw { p.curves.clone() } else { reverse(&p.curves) };
                SketchLoop { role, curves }
            })
            .collect();
        // Same section as the slab below: extend it.
        if let Some(last) = slabs.last_mut()
            && (last.1 - h0).abs() <= 2.0 * level_tol
            && same_loops(&last.2, &loops, tol * 2.0)
        {
            last.1 = h1;
            continue;
        }
        slabs.push((h0, h1, loops, polys));
    }
    if slabs.is_empty() {
        return Ok(refuse(prims, cov, "no closed section along the prismatic direction".into()));
    }
    let features: Vec<Extrude> = slabs
        .iter()
        .enumerate()
        .map(|(i, (h0, h1, loops, _))| Extrude {
            id: format!("extrude{}", i + 1),
            kind: "extrude",
            operation: if i == 0 { Operation::NewBody } else { Operation::Join },
            sketch: Sketch { plane: base.offset(h0 - lv[0]), loops: loops.clone() },
            distance_mm: h1 - h0,
            from_mm: h0 - lv[0],
        })
        .collect();
    // Deviation of the scan from the stack of prisms.
    let step = (scan.samples.len() / 20_000).max(1);
    let dists: Vec<f64> = scan
        .samples
        .iter()
        .step_by(step)
        .map(|s| {
            let h = s.p.dot(d);
            let q = base.to2(s.p);
            slabs
                .iter()
                .map(|(h0, h1, _, polys)| prism_distance(q, h, *h0, *h1, polys).abs())
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    Ok(SolidDescription {
        schema: SOLID_SCHEMA,
        units: "mm",
        strategy: "primitives",
        direction: Some(d),
        primitives: prims,
        features,
        deviation: Some(summarize(&dists, tol)),
        prismatic_coverage: cov,
        refused: None,
        warnings,
    })
}

/// Signed distance to a prism (loops with even-odd fill, between h0 and h1), negative inside.
fn prism_distance(q: P2, h: f64, h0: f64, h1: f64, loops: &[Vec<P2>]) -> f64 {
    let inside = loops.iter().filter(|l| l.len() >= 3 && point_in_polygon(q, l)).count() % 2 == 1;
    let b = loops.iter().filter(|l| l.len() >= 2).map(|l| dist_to_polygon_boundary(q, l)).fold(f64::INFINITY, f64::min);
    if inside && h >= h0 && h <= h1 {
        -(b.min(h - h0).min(h1 - h))
    } else {
        let dx = if inside { 0.0 } else { b };
        let dh = (h0 - h).max(h - h1).max(0.0);
        (dx * dx + dh * dh).sqrt()
    }
}

fn reverse(curves: &[Curve]) -> Vec<Curve> {
    curves
        .iter()
        .rev()
        .map(|c| match c {
            Curve::Line { start, end } => Curve::Line { start: *end, end: *start },
            Curve::Arc { center, radius, start, end, ccw } => {
                Curve::Arc { center: *center, radius: *radius, start: *end, end: *start, ccw: !ccw }
            }
            Curve::Circle { .. } => c.clone(),
        })
        .collect()
}

fn same_loops(a: &[SketchLoop], b: &[SketchLoop], tol: f64) -> bool {
    if a.len() != b.len() {
        return false;
    }
    // Every curve of every loop in `a` has a close twin in `b` (sample points on it).
    let pts = |l: &SketchLoop| l.curves.iter().flat_map(|c| c.polyline(tol)).collect::<Vec<P2>>();
    a.iter().all(|la| {
        b.iter().any(|lb| {
            la.role == lb.role
                && pts(la).iter().all(|&q| lb.curves.iter().map(|c| c.distance(q)).fold(f64::INFINITY, f64::min) < tol)
                && pts(lb).iter().all(|&q| la.curves.iter().map(|c| c.distance(q)).fold(f64::INFINITY, f64::min) < tol)
        })
    })
}
