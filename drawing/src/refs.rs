//! References: what a dimension, annotation or balloon points at, an edge of a body named by the
//! kernel's persistent edge name. Resolving one finds the edge in the bodies at the current
//! revision, or answers an orphan with the reason; it never falls back to a nearby edge.

use solidcore_record::brep::{Brep, Curve};

use crate::error::{DrawError, Result};
pub use crate::model::{Ref, RefPoint};
use crate::scene::Seg;
use crate::source::BodySet;

/// The exact geometry of an edge (model mm, world placed).
#[derive(Clone, Debug, PartialEq)]
pub enum EdgeGeom {
    Line { a: [f64; 3], b: [f64; 3] },
    Circle { centre: [f64; 3], normal: [f64; 3], radius: f64, a: [f64; 3], b: [f64; 3], full: bool },
    Other { points: Vec<[f64; 3]> },
}

impl EdgeGeom {
    /// The point a reference names on this edge: an end, the middle or the centre of a circle.
    pub fn point(&self, p: Option<RefPoint>) -> [f64; 3] {
        let mid = |a: [f64; 3], b: [f64; 3]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
        match (self, p) {
            (EdgeGeom::Circle { centre, .. }, None | Some(RefPoint::Centre)) => *centre,
            (EdgeGeom::Line { a, .. } | EdgeGeom::Circle { a, .. }, Some(RefPoint::Start)) => *a,
            (EdgeGeom::Line { b, .. } | EdgeGeom::Circle { b, .. }, Some(RefPoint::End)) => *b,
            (EdgeGeom::Line { a, b }, _) => mid(*a, *b),
            (EdgeGeom::Circle { a, b, .. }, Some(RefPoint::Mid)) => mid(*a, *b),
            (EdgeGeom::Other { points }, Some(RefPoint::Start)) => points.first().copied().unwrap_or_default(),
            (EdgeGeom::Other { points }, Some(RefPoint::End)) => points.last().copied().unwrap_or_default(),
            (EdgeGeom::Other { points }, _) => points.get(points.len() / 2).copied().unwrap_or_default(),
        }
    }
}

/// The geometry of record edge `index`: exact for lines and circles, sampled to 0.001 mm
/// otherwise.
pub fn edge_geom(rec: &Brep, index: usize) -> Result<EdgeGeom> {
    let e = rec.edges.get(index).ok_or_else(|| DrawError::not_found(format!("no edge {index} in the body")))?;
    let vp = |i: u32| rec.vertices.get(i as usize).map(|v| v.point).ok_or_else(|| DrawError::geometry("an edge names a missing vertex"));
    let (a, b) = (vp(e.vertices[0])?, vp(e.vertices[1])?);
    match &e.curve {
        Curve::Line { .. } => Ok(EdgeGeom::Line { a, b }),
        Curve::Circle { frame, radius } => {
            let (x, y) = (frame.x_axis, frame.y_axis);
            let n = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-300);
            Ok(EdgeGeom::Circle { centre: frame.origin, normal: [n[0] / l, n[1] / l, n[2] / l], radius: *radius, a, b, full: e.vertices[0] == e.vertices[1] })
        }
        _ => {
            let [t0, t1] = e.interval;
            let mut points = Vec::new();
            let n = 2048;
            let mut last: Option<[f64; 3]> = None;
            for i in 0..=n {
                let t = t0 + (t1 - t0) * i as f64 / n as f64;
                if let Some(p) = crate::source::edge_point(rec, index, t) {
                    if last.is_none_or(|q| (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f64>().sqrt() >= 0.001 || i == n) {
                        points.push(p);
                        last = Some(p);
                    }
                }
            }
            Ok(EdgeGeom::Other { points })
        }
    }
}

/// A reference resolved at the current revision.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    Found { body: usize, edge: usize, geom: EdgeGeom, verified: bool },
    Orphan { why: String },
}

/// Finds `r`'s edge by its exact persistent name. A name that is gone, or a split name (`~k`)
/// whose piece no longer exists, is an orphan; there is no nearest-edge guess.
pub fn resolve(r: &Ref, set: &BodySet) -> Resolved {
    let Some(bi) = set.index(&r.body) else { return Resolved::Orphan { why: format!("the body \"{}\" is gone", r.body) } };
    let b = &set.bodies[bi];
    let Some(ei) = b.edge_names.iter().position(|n| *n == r.edge) else {
        return Resolved::Orphan { why: format!("the edge {} is gone from \"{}\"", r.edge, r.body) };
    };
    match edge_geom(&b.record, ei) {
        Ok(geom) => Resolved::Found { body: bi, edge: ei, geom, verified: b.exact_names },
        Err(e) => Resolved::Orphan { why: e.message },
    }
}

/// The distance from `p` to a paper piece (sampled at 0.01 mm for arcs and cubics, exact for
/// lines).
pub fn distance_to_seg(p: [f64; 2], s: &Seg) -> f64 {
    let seg_dist = |a: [f64; 2], b: [f64; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let l2 = d[0] * d[0] + d[1] * d[1];
        let t = if l2 < 1e-24 { 0.0 } else { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) };
        (p[0] - a[0] - d[0] * t).hypot(p[1] - a[1] - d[1] * t)
    };
    match *s {
        Seg::Line(a, b) => seg_dist(a, b),
        _ => {
            let mut pts = Vec::new();
            s.sample(0.01, &mut pts);
            pts.windows(2).map(|w| seg_dist(w[0], w[1])).fold(f64::MAX, f64::min)
        }
    }
}

/// How an edge shows in a view: `line` (with its unit direction on paper), `circle` or `arc`
/// (seen round), `point` (a line seen end on) or `curve`.
pub fn shape_on_paper(g: &EdgeGeom, f: &crate::dims::Frame) -> (&'static str, Option<[f64; 2]>) {
    let unit = |a: [f64; 2], b: [f64; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0].hypot(d[1]);
        (l > 1e-9).then(|| [d[0] / l, d[1] / l])
    };
    match g {
        EdgeGeom::Line { a, b } => match unit(f.paper(*a), f.paper(*b)) {
            Some(u) => ("line", Some(u)),
            None => ("point", None),
        },
        EdgeGeom::Circle { centre, normal, full, .. } => {
            let d = [f.hv.d.x, f.hv.d.y, f.hv.d.z];
            let c = normal[0] * d[0] + normal[1] * d[1] + normal[2] * d[2];
            if c.abs() > 1.0 - 1e-6 {
                return (if *full { "circle" } else { "arc" }, None);
            }
            // Side on: a line across the circle, along normal x sight.
            let x = [normal[1] * d[2] - normal[2] * d[1], normal[2] * d[0] - normal[0] * d[2], normal[0] * d[1] - normal[1] * d[0]];
            let q = [centre[0] + x[0], centre[1] + x[1], centre[2] + x[2]];
            ("line", unit(f.paper(*centre), f.paper(q)))
        }
        EdgeGeom::Other { .. } => ("curve", None),
    }
}
