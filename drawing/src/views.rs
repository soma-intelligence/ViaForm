//! Views: where each looks from, its scale, first and third angle projection, and its lines on
//! paper. View lines are kept in the view's own paper frame (its centre at the origin), so moving
//! a view moves its lines without computing them again.

use std::str::FromStr;

use solidcore_record::Vec3;
use solidcraft_engine::geom::drawing_view::{NamedView, Scale};
use solidcraft_engine::geom::hlr::{Prepared, View as HView};
use solidcraft_engine::geom::prelude::*;

use crate::error::{DrawError, Result};
use crate::model::{Named, Orientation3, Projection, View};
use crate::scene::{Layer, Seg, bbox_union};
use crate::source::BodySet;

/// A scale written `paper:model`, such as `"1:2"`.
pub fn parse_scale(text: &str) -> Result<Scale> {
    Scale::from_str(text).map_err(|e| DrawError::params(format!("scale \"{text}\": {}", e.0)))
}

fn v3(a: [f64; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

fn named(n: Named) -> NamedView {
    match n {
        Named::Front => NamedView::Front,
        Named::Back => NamedView::Back,
        Named::Top => NamedView::Top,
        Named::Bottom => NamedView::Bottom,
        Named::Left => NamedView::Left,
        Named::Right => NamedView::Right,
        Named::IsoFrontRight => NamedView::IsoFrontRight,
        Named::IsoFrontLeft => NamedView::IsoFrontLeft,
        Named::IsoBackRight => NamedView::IsoBackRight,
        Named::IsoBackLeft => NamedView::IsoBackLeft,
    }
}

const ALL_NAMED: [Named; 10] = [
    Named::Front,
    Named::Back,
    Named::Top,
    Named::Bottom,
    Named::Left,
    Named::Right,
    Named::IsoFrontRight,
    Named::IsoFrontLeft,
    Named::IsoBackRight,
    Named::IsoBackLeft,
];

/// The orthographic view looking from `o`: paper x and y, and the direction of sight.
pub fn view_basis(o: &Orientation3) -> Result<HView> {
    match o {
        Orientation3::Named(n) => {
            let b = named(*n).basis();
            let d = b.y.cross(b.x);
            Ok(HView { x: b.x, y: b.y, d })
        }
        Orientation3::Dir { dir, up } => HView::new(v3(*dir), v3(*up)).map_err(|e| DrawError::params(format!("orientation: {e}"))),
    }
}

/// The named orientation with this direction of sight and paper x, else the direction itself.
pub fn orientation_of(v: &HView) -> Orientation3 {
    for n in ALL_NAMED {
        if let Ok(b) = view_basis(&Orientation3::Named(n))
            && b.d.dist(v.d) < 1e-9
            && b.x.dist(v.x) < 1e-9
        {
            return Orientation3::Named(n);
        }
    }
    Orientation3::Dir { dir: [v.d.x, v.d.y, v.d.z], up: [v.y.x, v.y.y, v.y.z] }
}

/// Where a projected view sits around its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir4 {
    Above,
    Below,
    Left,
    Right,
    /// An isometric view of the corner toward `(sx, sy)` on paper.
    Diagonal(f64, f64),
}

/// The direction from a parent at `from` to a child at `to`: orthographic within 30 degrees of
/// the paper axes, diagonal otherwise.
pub fn placement_dir(from: [f64; 2], to: [f64; 2]) -> Result<Dir4> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    if dx.hypot(dy) < 1.0 {
        return Err(DrawError::params("place the projected view away from its parent"));
    }
    let a = dy.atan2(dx).to_degrees();
    let near = |t: f64| ((a - t + 540.0) % 360.0 - 180.0).abs() <= 30.0;
    Ok(if near(0.0) {
        Dir4::Right
    } else if near(180.0) {
        Dir4::Left
    } else if near(90.0) {
        Dir4::Above
    } else if near(-90.0) {
        Dir4::Below
    } else {
        Dir4::Diagonal(dx.signum(), dy.signum())
    })
}

/// The orientation of a view placed `dir` of a parent looking from `parent`. Third angle puts the
/// view from a side on that side; first angle puts it opposite.
pub fn projected_orientation(parent: &Orientation3, dir: Dir4, p: Projection) -> Result<Orientation3> {
    let b = view_basis(parent)?;
    let sign = match p {
        Projection::First => 1.0,
        Projection::Third => -1.0,
    };
    let v = match dir {
        Dir4::Left | Dir4::Right => {
            let w = if dir == Dir4::Right { b.x } else { -b.x };
            HView::new(w * sign, b.y)
        }
        Dir4::Above | Dir4::Below => {
            let w = if dir == Dir4::Above { b.y } else { -b.y };
            let d = w * sign;
            HView::new(d, b.x.cross(d))
        }
        Dir4::Diagonal(sx, sy) => {
            // From the corner toward (sx, sy) on paper and toward the viewer.
            let d = b.d - b.x * sx - b.y * sy;
            HView::new(d, b.y)
        }
    }
    .map_err(|e| DrawError::geometry(format!("projected view: {e}")))?;
    Ok(orientation_of(&v))
}

/// A line of a view on paper, in the view's own frame (its centre at the origin).
#[derive(Clone, Debug, PartialEq)]
pub struct Line2 {
    pub layer: Layer,
    pub segs: Vec<Seg>,
    /// Index of the body in the body set.
    pub body: usize,
    /// The record edge, when the line is one (not a silhouette or hatch).
    pub edge: Option<usize>,
}

/// One view's lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewLines {
    pub view: String,
    pub lines: Vec<Line2>,
    /// Model-to-paper map: paper = (screen - centre) * factor.
    pub centre: [f64; 2],
    pub factor: f64,
}

impl ViewLines {
    /// The bounding box of the lines in the view frame.
    pub fn bbox(&self) -> Option<[f64; 4]> {
        let mut b: Option<[f64; 4]> = None;
        for l in &self.lines {
            for s in &l.segs {
                let sb = s.bbox();
                b = Some(b.map_or(sb, |x| bbox_union(x, sb)));
            }
        }
        b
    }
}

/// Why view `v` cannot be drawn from `set`: the bodies it (or, for a section or detail view
/// without its own list, its parent) names that the design no longer has. None when it can.
pub fn orphaned_by(v: &View, parent: Option<&ParentCtx>, set: &BodySet) -> Option<String> {
    let names = match (v.kind, parent) {
        (crate::model::ViewKind::Section | crate::model::ViewKind::Detail, Some(p)) if v.bodies.is_empty() => &p.view.bodies,
        _ => &v.bodies,
    };
    let gone: Vec<String> = names.iter().filter(|n| set.index(n).is_none()).map(|n| format!("\"{n}\"")).collect();
    match gone.as_slice() {
        [] => None,
        [one] => Some(format!("body {one} is gone from the design")),
        many => Some(format!("bodies {} are gone from the design", many.join(", "))),
    }
}

/// The bodies of a view: its own list, or every visible body.
pub fn view_bodies(v: &View, set: &BodySet) -> Result<Vec<usize>> {
    if v.bodies.is_empty() {
        return Ok((0..set.bodies.len()).filter(|i| set.bodies[*i].visible).collect());
    }
    v.bodies.iter().map(|n| set.index(n).ok_or_else(|| DrawError::not_found(format!("no body named \"{n}\" in the design")))).collect()
}

/// The screen box `[x0, y0, x1, y1]` of the bodies seen through `hv` (model mm).
pub fn screen_box(set: &BodySet, bodies: &[usize], hv: &HView) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    for &i in bodies {
        for p in &set.bodies[i].mesh.positions {
            let s = hv.screen(*p);
            let sb = [s[0], s[1], s[0], s[1]];
            b = Some(b.map_or(sb, |x| bbox_union(x, sb)));
        }
    }
    b
}

/// What a view's lines need from its parent: the parent view and the factor it is drawn at.
#[derive(Clone, Debug)]
pub struct ParentCtx {
    pub view: View,
    pub factor: f64,
    pub projection: Projection,
}

/// The lines of view `v` at `scale`, from the bodies prepared for hidden lines. Section views
/// cut the bodies first (and need their parent).
pub fn compute_view(v: &View, parent: Option<&ParentCtx>, set: &BodySet, prepared: &[Prepared], scale: &Scale, cancel: &dyn Fn() -> bool) -> Result<ViewLines> {
    let mut out = compute_raw(v, parent, set, prepared, scale, cancel)?;
    if let Some(b) = &v.partial {
        let poly: Vec<[f64; 2]> = b.iter().map(|q| [q[0] - v.at[0], q[1] - v.at[1]]).collect();
        out.lines = crate::detail::clip_to_polygon(&out.lines, &poly);
        let n = poly.len();
        let segs = (0..n).map(|i| Seg::Line(poly[i], poly[(i + 1) % n])).collect();
        out.lines.push(Line2 { layer: Layer::Dim, segs, body: 0, edge: None });
    }
    Ok(out)
}

/// A detail view: the parent's lines computed again at the detail's scale (so the precision
/// stays in paper mm), clipped to the circle, the circle drawn thin. The detail's frame has the
/// circle's centre at its origin.
fn detail_view(v: &View, p: &ParentCtx, set: &BodySet, prepared: &[Prepared], scale: &Scale, cancel: &dyn Fn() -> bool) -> Result<ViewLines> {
    let def = v.detail.as_ref().ok_or_else(|| DrawError::params(format!("view {} is not a detail view", v.id)))?;
    if matches!(p.view.kind, crate::model::ViewKind::Section | crate::model::ViewKind::Detail) {
        return Err(DrawError::params("a detail of a section or detail view is not available yet: detail the base or a projected view"));
    }
    let pl = compute_view(&p.view, None, set, prepared, scale, cancel)?;
    let k = scale.factor() / p.factor;
    let q = [(def.centre[0] - p.view.at[0]) * k, (def.centre[1] - p.view.at[1]) * k];
    let r = def.radius_mm * k;
    let mut lines: Vec<Line2> = crate::detail::clip_to_circle(&pl.lines, q, r)
        .into_iter()
        .map(|l| Line2 { segs: l.segs.iter().map(|g| g.moved([-q[0], -q[1]])).collect(), ..l })
        .collect();
    lines.push(Line2 { layer: Layer::Dim, segs: vec![crate::scene::circle([0.0, 0.0], r)], body: 0, edge: None });
    let f = scale.factor();
    Ok(ViewLines { view: v.id.clone(), lines, centre: [pl.centre[0] + q[0] / f, pl.centre[1] + q[1] / f], factor: f })
}

fn compute_raw(v: &View, parent: Option<&ParentCtx>, set: &BodySet, prepared: &[Prepared], scale: &Scale, cancel: &dyn Fn() -> bool) -> Result<ViewLines> {
    if v.kind == crate::model::ViewKind::Detail {
        let p = parent.ok_or_else(|| DrawError::not_found(format!("the parent of detail view {} is gone", v.id)))?;
        return detail_view(v, p, set, prepared, scale, cancel);
    }
    if v.kind == crate::model::ViewKind::Section {
        let p = parent.ok_or_else(|| DrawError::not_found(format!("the parent of section view {} is gone", v.id)))?;
        return section_view(v, p, set, scale, cancel);
    }
    let hv = view_basis(&v.orientation)?;
    let bodies = view_bodies(v, set)?;
    let Some(b) = screen_box(set, &bodies, &hv) else {
        return Ok(ViewLines { view: v.id.clone(), lines: Vec::new(), centre: [0.0, 0.0], factor: scale.factor() });
    };
    let centre = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    let factor = scale.factor();
    let lines = crate::hidden::view_lines(set, prepared, &bodies, &hv, &v.style, centre, factor, cancel)?;
    Ok(ViewLines { view: v.id.clone(), lines, centre, factor })
}

/// A section view: the parent's bodies cut, their lines, and the cut faces hatched (45 degrees,
/// then 135 for the next body, so bodies side by side read apart).
fn section_view(v: &View, p: &ParentCtx, set: &BodySet, scale: &Scale, cancel: &dyn Fn() -> bool) -> Result<ViewLines> {
    let cut = crate::section::cut_of(v, &p.view, p.factor, set, p.projection)?;
    let names = if v.bodies.is_empty() { &p.view.bodies } else { &v.bodies };
    let shown = View { bodies: names.clone(), ..v.clone() };
    let bodies = view_bodies(&shown, set)?;
    let (cut_set, faces) = crate::section::section_bodies(set, &bodies, &cut)?;
    if cancel() {
        return Err(DrawError::cancelled());
    }
    let prepared = crate::hidden::prepare(&cut_set, cancel)?;
    let all: Vec<usize> = (0..cut_set.bodies.len()).collect();
    let hv = cut.view;
    let factor = scale.factor();
    let Some(b) = screen_box(&cut_set, &all, &hv) else {
        return Ok(ViewLines { view: v.id.clone(), lines: Vec::new(), centre: [0.0, 0.0], factor });
    };
    let centre = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    let original = |k: usize| set.index(&cut_set.bodies[k].name).unwrap_or(k);
    let mut lines: Vec<Line2> = crate::hidden::view_lines(&cut_set, &prepared, &all, &hv, &v.style, centre, factor, cancel)?
        .into_iter()
        .map(|l| Line2 { body: original(l.body), edge: None, ..l })
        .collect();
    let pitch = v.section.as_ref().and_then(|s| s.pitch_mm).unwrap_or(crate::section::HATCH_PITCH);
    for (k, f) in faces.iter().enumerate() {
        if f.is_empty() {
            continue;
        }
        let edges = crate::section::face_outline(&cut_set.bodies[k], f, &hv, centre, factor);
        let angle = if original(k) % 2 == 0 { 45.0 } else { 135.0 };
        let segs = crate::section::hatch_edges(&edges, angle, pitch);
        if !segs.is_empty() {
            lines.push(Line2 { layer: Layer::Hatch, segs, body: original(k), edge: None });
        }
    }
    Ok(ViewLines { view: v.id.clone(), lines, centre, factor })
}
