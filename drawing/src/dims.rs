//! Dimensions: measured on the exact edges their references name, laid out per ISO 129-1
//! (extension lines with a 1 mm gap and 2 mm overshoot, filled arrows 3 by 1 mm, text 3.5 mm
//! high above the dimension line, outside when it does not fit between the arrows). A dimension
//! whose edge is gone keeps its last value and is drawn on the orphan layer.

use solidcore_record::Vec3;
use solidcraft_engine::geom::hlr::View as HView;
use solidcraft_engine::geom::prelude::*;

use crate::error::{DrawError, Result};
use crate::font::text_width;
pub use crate::model::{Dim, DimKind, Orient, Tol};
use crate::refs::{EdgeGeom, Resolved, resolve};
use crate::scene::{Anchor, CAP_OF_EM, Item, Layer, Owner, Seg};
use crate::source::BodySet;
use crate::symbols::{self, Symbol};

/// Dimension text height (mm).
pub const TEXT_H: f64 = 3.5;
const ARROW_L: f64 = 3.0;
const ARROW_W: f64 = 1.0;
const GAP: f64 = 1.0;
const OVER: f64 = 2.0;

/// Where a view's model points land on the sheet.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub hv: HView,
    pub at: [f64; 2],
    pub centre: [f64; 2],
    pub factor: f64,
}

impl Frame {
    pub fn screen(&self, p: [f64; 3]) -> [f64; 2] {
        let v = Vec3::new(p[0], p[1], p[2]);
        [v.dot(self.hv.x), v.dot(self.hv.y)]
    }
    pub fn paper(&self, p: [f64; 3]) -> [f64; 2] {
        let s = self.screen(p);
        [(s[0] - self.centre[0]) * self.factor + self.at[0], (s[1] - self.centre[1]) * self.factor + self.at[1]]
    }
}

/// What a dimension measures and where, on paper.
#[derive(Clone, Debug, PartialEq)]
pub enum Geo {
    /// Points in order (linear and aligned: two; ordinate: origin first; chain: in order).
    Points(Vec<[f64; 2]>),
    /// Two lines (paper), for an angle.
    Lines([[f64; 2]; 2], [[f64; 2]; 2]),
    /// A circle seen round: centre and radius on paper.
    Circle([f64; 2], f64),
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    /// The first value (model mm or degrees).
    pub value: f64,
    pub values: Vec<f64>,
    /// Why the dimension is orphan (its values are then the last ones).
    pub orphan: Option<String>,
    /// For ordinate and chain: which values are orphan.
    pub orphan_parts: Vec<bool>,
    /// False when an edge was found through a name worked out from geometry.
    pub verified: bool,
    pub geo: Geo,
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}
fn len(a: [f64; 2]) -> f64 {
    a[0].hypot(a[1])
}

/// The paper point a reference stands for: the named point, else the middle of a line seen
/// end on or the centre of a circle.
fn ref_point(g: &EdgeGeom, p: Option<crate::model::RefPoint>, f: &Frame) -> [f64; 2] {
    f.paper(g.point(p))
}

/// Measures `d` in the bodies of `set` seen through `f`. Values are model mm (paper divided by
/// the view's factor) or degrees.
pub fn measure(d: &Dim, set: &BodySet, f: &Frame) -> Result<Measured> {
    let mut found = Vec::new();
    let mut why = None;
    let mut parts = Vec::new();
    let mut verified = true;
    for r in &d.refs {
        match resolve(r, set) {
            Resolved::Found { geom, verified: v, .. } => {
                verified &= v;
                parts.push(false);
                found.push(Some((geom, r.point)));
            }
            Resolved::Orphan { why: w } => {
                why.get_or_insert(w);
                parts.push(true);
                found.push(None);
            }
        }
    }
    let last = d.last.clone().unwrap_or_default();
    let orphan_all = |why: String, geo: Geo| Measured { value: last.first().copied().unwrap_or(0.0), values: last.clone(), orphan: Some(why), orphan_parts: vec![true; d.refs.len()], verified, geo };
    let multi = matches!(d.kind, DimKind::Ordinate | DimKind::Chain);
    if let Some(w) = why.clone()
        && !multi
    {
        return Ok(orphan_all(w, Geo::None));
    }
    let k = 1.0 / f.factor;
    match d.kind {
        DimKind::Linear | DimKind::Aligned => {
            let pts: Vec<[f64; 2]> = match found.as_slice() {
                [Some((EdgeGeom::Line { a, b }, None))] => vec![f.paper(*a), f.paper(*b)],
                [Some((g1, p1)), Some((g2, p2))] => {
                    // Two parallel lines on paper: measure between them, at the first's middle.
                    let q1 = ref_point(g1, *p1, f);
                    let mut q2 = ref_point(g2, *p2, f);
                    if let (EdgeGeom::Line { a: a1, b: b1 }, EdgeGeom::Line { a: a2, b: b2 }, None, None) = (g1, g2, p1, p2) {
                        let (u, w) = (sub(f.paper(*b1), f.paper(*a1)), sub(f.paper(*b2), f.paper(*a2)));
                        if len(u) > 1e-9 && len(w) > 1e-9 && (u[0] * w[1] - u[1] * w[0]).abs() / (len(u) * len(w)) < 1e-9 {
                            let s = f.paper(*a2);
                            let t = ((q1[0] - s[0]) * w[0] + (q1[1] - s[1]) * w[1]) / (len(w) * len(w));
                            q2 = [s[0] + w[0] * t, s[1] + w[1] * t];
                        }
                    }
                    vec![q1, q2]
                }
                _ => return Err(DrawError::params("a linear dimension needs one line edge or two references")),
            };
            let dv = sub(pts[1], pts[0]);
            let value = match (d.kind, orient_of(d, &pts)) {
                (DimKind::Aligned, _) | (_, Orient::Aligned) => len(dv) * k,
                (_, Orient::Horizontal) => dv[0].abs() * k,
                (_, Orient::Vertical) => dv[1].abs() * k,
            };
            Ok(Measured { value, values: vec![value], orphan: None, orphan_parts: parts, verified, geo: Geo::Points(pts) })
        }
        DimKind::Angular => {
            let lines: Vec<[[f64; 2]; 2]> = found
                .iter()
                .filter_map(|x| match x {
                    Some((EdgeGeom::Line { a, b }, _)) => Some([f.paper(*a), f.paper(*b)]),
                    _ => None,
                })
                .collect();
            if lines.len() != 2 {
                return Err(DrawError::params("an angle needs two line edges"));
            }
            let (c, s1, s2) = angle_sector(lines[0], lines[1], d.at).ok_or_else(|| DrawError::params("the two edges are parallel on this view: no angle"))?;
            let _ = c;
            let value = (s1[0] * s2[0] + s1[1] * s2[1]).clamp(-1.0, 1.0).acos().to_degrees();
            Ok(Measured { value, values: vec![value], orphan: None, orphan_parts: parts, verified, geo: Geo::Lines(lines[0], lines[1]) })
        }
        DimKind::Radius | DimKind::Diameter => {
            let Some(Some((EdgeGeom::Circle { centre, normal, radius, .. }, _))) = found.first() else {
                return Err(DrawError::params("a radius or diameter needs a circular edge"));
            };
            let n = Vec3::new(normal[0], normal[1], normal[2]);
            if n.dot(f.hv.d).abs() < 1.0 - 1e-6 {
                return Err(DrawError::params("pick the circle where it shows round"));
            }
            let value = if d.kind == DimKind::Diameter { 2.0 * radius } else { *radius };
            Ok(Measured { value, values: vec![value], orphan: None, orphan_parts: parts, verified, geo: Geo::Circle(f.paper(*centre), radius * f.factor) })
        }
        DimKind::Ordinate | DimKind::Chain => {
            let pts: Vec<Option<[f64; 2]>> = found.iter().map(|x| x.as_ref().map(|(g, p)| ref_point(g, *p, f))).collect();
            if pts.len() < 2 {
                return Err(DrawError::params("ordinate and chain dimensions need two references or more"));
            }
            let o = match pts[0] {
                Some(p) => p,
                None => return Ok(orphan_all(why.unwrap_or_default(), Geo::None)),
            };
            let along = |a: [f64; 2], b: [f64; 2]| match orient_of(d, &[a, b]) {
                Orient::Vertical => (b[1] - a[1]).abs(),
                _ => (b[0] - a[0]).abs(),
            };
            let mut values = Vec::new();
            let mut geo = Vec::new();
            let n = pts.len();
            for i in 1..n {
                let (a, b) = if d.kind == DimKind::Ordinate { (Some(o), pts[i]) } else { (pts[i - 1], pts[i]) };
                let lastv = last.get(i - 1).copied().unwrap_or(0.0);
                values.push(match (a, b) {
                    (Some(a), Some(b)) => along(a, b) * k,
                    _ => lastv,
                });
            }
            for p in &pts {
                geo.push(p.unwrap_or(o));
            }
            let orphan_parts: Vec<bool> = if d.kind == DimKind::Ordinate {
                (1..n).map(|i| parts[i] || parts[0]).collect()
            } else {
                (1..n).map(|i| parts[i] || parts[i - 1]).collect()
            };
            Ok(Measured { value: values[0], values, orphan: why, orphan_parts, verified, geo: Geo::Points(geo) })
        }
    }
}

/// The orientation of a linear dimension: its own, else horizontal when the points are farther
/// apart across than up.
fn orient_of(d: &Dim, pts: &[[f64; 2]]) -> Orient {
    if let Some(o) = d.orient {
        return o;
    }
    let dv = sub(pts[pts.len() - 1], pts[0]);
    if d.kind == DimKind::Aligned {
        return Orient::Aligned;
    }
    // Placed beside the points: vertical; above or below them: horizontal.
    let (lo, hi) = (pts.iter().map(|p| p[1]).fold(f64::MAX, f64::min), pts.iter().map(|p| p[1]).fold(f64::MIN, f64::max));
    if dv[0].abs() < 1e-9 || (d.at[1] >= lo && d.at[1] <= hi && dv[1].abs() > 1e-9) { Orient::Vertical } else { Orient::Horizontal }
}

/// The vertex of two paper lines and the unit directions bounding the sector that holds `at`.
fn angle_sector(l1: [[f64; 2]; 2], l2: [[f64; 2]; 2], at: [f64; 2]) -> Option<([f64; 2], [f64; 2], [f64; 2])> {
    let (p, r) = (l1[0], sub(l1[1], l1[0]));
    let (q, s) = (l2[0], sub(l2[1], l2[0]));
    let den = r[0] * s[1] - r[1] * s[0];
    if den.abs() < 1e-12 * len(r) * len(s) {
        return None;
    }
    let t = ((q[0] - p[0]) * s[1] - (q[1] - p[1]) * s[0]) / den;
    let c = [p[0] + r[0] * t, p[1] + r[1] * t];
    let (u, w) = ([r[0] / len(r), r[1] / len(r)], [s[0] / len(s), s[1] / len(s)]);
    let m = sub(at, c);
    let mut best = None;
    for su in [1.0, -1.0] {
        for sw in [1.0, -1.0] {
            let (a, b) = ([u[0] * su, u[1] * su], [w[0] * sw, w[1] * sw]);
            let ang = |x: [f64; 2], y: [f64; 2]| (x[0] * y[0] + x[1] * y[1]).clamp(-1.0, 1.0).acos();
            let whole = ang(a, b);
            if (ang(a, m) + ang(m, b) - whole).abs() < 1e-9 {
                best = Some((c, a, b));
            }
        }
    }
    best.or(Some((c, u, w)))
}

/// A number per ISO 129: at most `decimals` places, trailing zeros dropped, a decimal point.
pub fn format_value(v: f64, decimals: u8) -> String {
    let mut s = format!("{:.*}", decimals as usize, v);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" { "0".into() } else { s }
}

/// A piece of dimension text: words or a symbol glyph.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    Sym(Symbol),
}

pub fn parts_width(parts: &[Part], h: f64) -> f64 {
    parts.iter().map(|p| match p {
        Part::Text(t) => text_width(t, h),
        Part::Sym(s) => symbols::width(*s, h),
    }).sum()
}

/// Items of `parts` laid along `angle_deg` from `at`, anchored by `anchor`.
pub fn label(parts: &[Part], at: [f64; 2], h: f64, angle_deg: f64, anchor: Anchor, layer: Layer, owner: &Owner) -> Vec<Item> {
    let mut merged: Vec<Part> = Vec::new();
    for p in parts {
        match (merged.last_mut(), p) {
            (Some(Part::Text(a)), Part::Text(b)) => a.push_str(b),
            _ => merged.push(p.clone()),
        }
    }
    let parts = &merged[..];
    let w = parts_width(parts, h);
    let (fx, fy) = anchor.fractions();
    let (sn, cs) = angle_deg.to_radians().sin_cos();
    let rot = |x: f64, y: f64| [at[0] + x * cs - y * sn, at[1] + x * sn + y * cs];
    let (x0, y0) = (-fx * w, -fy * h * CAP_OF_EM);
    let mut x = x0;
    let mut out = Vec::new();
    for p in parts {
        match p {
            Part::Text(t) => {
                out.push(Item::Text { layer, at: rot(x, y0), height: h, angle_deg, anchor: Anchor::BottomLeft, text: t.clone(), owner: owner.clone() });
                x += text_width(t, h);
            }
            Part::Sym(s) => {
                let segs = symbols::glyph(*s, [0.0, 0.0], h)
                    .into_iter()
                    .map(|g| rotate_seg(&g, x, y0, &rot, angle_deg))
                    .collect();
                out.push(Item::Path { layer, segs, closed: false, owner: owner.clone() });
                x += symbols::width(*s, h);
            }
        }
    }
    out
}

fn rotate_seg(g: &Seg, dx: f64, dy: f64, rot: &dyn Fn(f64, f64) -> [f64; 2], angle: f64) -> Seg {
    let m = |p: [f64; 2]| rot(p[0] + dx, p[1] + dy);
    match *g {
        Seg::Line(a, b) => Seg::Line(m(a), m(b)),
        Seg::Arc { c, r, a0, a1 } => Seg::Arc { c: m(c), r, a0: a0 + angle, a1: a1 + angle },
        Seg::Cubic(a, b, c, d) => Seg::Cubic(m(a), m(b), m(c), m(d)),
    }
}

/// The value text of `d`: its override (`<>` stands for the value) or the number, with the
/// diameter or radius prefix and the degree sign, then the tolerance.
pub fn value_parts(d: &Dim, v: f64) -> (Vec<Part>, Vec<Part>) {
    let num = if d.kind == DimKind::Angular { format!("{}°", format_value(v, d.decimals.min(1))) } else { format_value(v, d.decimals) };
    let mut parts = Vec::new();
    match d.kind {
        DimKind::Diameter => parts.push(Part::Sym(Symbol::Diameter)),
        DimKind::Radius => parts.push(Part::Text("R".into())),
        _ => {}
    }
    match &d.text {
        Some(t) => parts.push(Part::Text(t.replace("<>", &num))),
        None => parts.push(Part::Text(num)),
    }
    let tol = d.tol.as_ref().map(|t| crate::tolerance::tol_parts(t, v)).unwrap_or_default();
    parts.extend(tol.0);
    (parts, tol.1)
}

pub(crate) fn arrow(tip: [f64; 2], dir: [f64; 2], layer: Layer, owner: &Owner) -> Item {
    let l = len(dir).max(1e-12);
    let u = [dir[0] / l, dir[1] / l];
    let base = [tip[0] - u[0] * ARROW_L, tip[1] - u[1] * ARROW_L];
    let w = [-u[1] * ARROW_W / 2.0, u[0] * ARROW_W / 2.0];
    Item::Fill { layer, rings: vec![vec![tip, [base[0] + w[0], base[1] + w[1]], [base[0] - w[0], base[1] - w[1]]]], owner: owner.clone() }
}

pub(crate) fn path(layer: Layer, segs: Vec<Seg>, owner: &Owner) -> Item {
    Item::Path { layer, segs, closed: false, owner: owner.clone() }
}

/// One dimension line between `p` and `q` (already on the line) with extension lines from the
/// part points `a` and `b`, the text centred above (outside past `q` when crowded).
#[allow(clippy::too_many_arguments)]
pub(crate) fn linear_items(a: [f64; 2], b: [f64; 2], p: [f64; 2], q: [f64; 2], parts: &[Part], stack: &[Part], layer: Layer, owner: &Owner, out: &mut Vec<Item>) {
    for (part, on) in [(a, p), (b, q)] {
        let d = sub(on, part);
        let l = len(d);
        if l > GAP {
            let u = [d[0] / l, d[1] / l];
            out.push(path(layer, vec![Seg::Line([part[0] + u[0] * GAP, part[1] + u[1] * GAP], [on[0] + u[0] * OVER, on[1] + u[1] * OVER])], owner));
        }
    }
    let dv = sub(q, p);
    let l = len(dv).max(1e-9);
    let u = [dv[0] / l, dv[1] / l];
    let mut angle = u[1].atan2(u[0]).to_degrees();
    // Text reads from the bottom or the right (ISO 129 method 1).
    let flip = !(-90.0 + 1e-6..=90.0 + 1e-6).contains(&angle);
    if flip {
        angle += 180.0;
    }
    let w = parts_width(parts, TEXT_H) + parts_width(stack, TEXT_H * 0.7);
    let fits = w + 2.0 * ARROW_L + 1.0 <= l;
    if fits {
        out.push(path(layer, vec![Seg::Line(p, q)], owner));
        out.push(arrow(p, [-u[0], -u[1]], layer, owner));
        out.push(arrow(q, u, layer, owner));
        let n = if flip { [u[1], -u[0]] } else { [-u[1], u[0]] };
        let mid = [(p[0] + q[0]) / 2.0 + n[0] * 1.0, (p[1] + q[1]) / 2.0 + n[1] * 1.0];
        let w_main = parts_width(parts, TEXT_H);
        let (sn, cs) = angle.to_radians().sin_cos();
        let start = [mid[0] - (w / 2.0) * cs, mid[1] - (w / 2.0) * sn];
        out.extend(label(parts, start, TEXT_H, angle, Anchor::BottomLeft, layer, owner));
        out.extend(stacked(stack, [start[0] + w_main * cs, start[1] + w_main * sn], angle, layer, owner));
    } else {
        // Arrows outside pointing in, the dimension line run on past `q` under the text.
        let ext = w + 2.0;
        out.push(path(layer, vec![Seg::Line([p[0] - u[0] * (ARROW_L + 2.0), p[1] - u[1] * (ARROW_L + 2.0)], [q[0] + u[0] * (ARROW_L + 2.0 + ext), q[1] + u[1] * (ARROW_L + 2.0 + ext)])], owner));
        out.push(arrow(p, u, layer, owner));
        out.push(arrow(q, [-u[0], -u[1]], layer, owner));
        let n = if flip { [u[1], -u[0]] } else { [-u[1], u[0]] };
        let start = [q[0] + u[0] * (ARROW_L + 3.0) + n[0], q[1] + u[1] * (ARROW_L + 3.0) + n[1]];
        let (sn, cs) = angle.to_radians().sin_cos();
        let start = if flip { [start[0] - w * cs, start[1] - w * sn] } else { start };
        let w_main = parts_width(parts, TEXT_H);
        out.extend(label(parts, start, TEXT_H, angle, Anchor::BottomLeft, layer, owner));
        out.extend(stacked(stack, [start[0] + w_main * cs, start[1] + w_main * sn], angle, layer, owner));
    }
}

/// Stacked deviations after the value: the upper over the lower, 0.7 times the text height.
fn stacked(stack: &[Part], at: [f64; 2], angle: f64, layer: Layer, owner: &Owner) -> Vec<Item> {
    let h = TEXT_H * 0.7;
    let (sn, cs) = angle.to_radians().sin_cos();
    let mut out = Vec::new();
    for (i, p) in stack.iter().enumerate().take(2) {
        let up = if i == 0 { TEXT_H * CAP_OF_EM - h * CAP_OF_EM } else { 0.0 };
        let o = [at[0] + 0.5 * cs - up * sn, at[1] + 0.5 * sn + up * cs];
        out.extend(label(std::slice::from_ref(p), o, h, angle, Anchor::BottomLeft, layer, owner));
    }
    out
}

/// The items of `d` on the sheet, from its measure.
pub fn layout(d: &Dim, m: &Measured) -> Vec<Item> {
    let owner = Owner::Dim(d.id.clone());
    let layer = if m.orphan.is_some() && !matches!(d.kind, DimKind::Ordinate | DimKind::Chain) { Layer::Orphan } else { Layer::Dim };
    let mut out = Vec::new();
    match (&m.geo, d.kind) {
        (Geo::Points(pts), DimKind::Linear | DimKind::Aligned) if pts.len() == 2 => {
            let (a, b) = (pts[0], pts[1]);
            let (p, q) = match orient_of(d, pts) {
                Orient::Horizontal if d.kind == DimKind::Linear => ([a[0], d.at[1]], [b[0], d.at[1]]),
                Orient::Vertical if d.kind == DimKind::Linear => ([d.at[0], a[1]], [d.at[0], b[1]]),
                _ => {
                    let u = sub(b, a);
                    let l = len(u).max(1e-9);
                    let n = [-u[1] / l, u[0] / l];
                    let off = (d.at[0] - a[0]) * n[0] + (d.at[1] - a[1]) * n[1];
                    ([a[0] + n[0] * off, a[1] + n[1] * off], [b[0] + n[0] * off, b[1] + n[1] * off])
                }
            };
            let (parts, stack) = value_parts(d, m.value);
            linear_items(a, b, p, q, &parts, &stack, layer, &owner, &mut out);
        }
        (Geo::Lines(l1, l2), DimKind::Angular) => {
            if let Some((c, s1, s2)) = angle_sector(*l1, *l2, d.at) {
                let r = len(sub(d.at, c)).max(5.0);
                let (a1, a2) = (s1[1].atan2(s1[0]).to_degrees(), s2[1].atan2(s2[0]).to_degrees());
                let (mut lo, mut hi) = (a1, a2);
                if (hi - lo).rem_euclid(360.0) > 180.0 {
                    std::mem::swap(&mut lo, &mut hi);
                }
                let hi = lo + (hi - lo).rem_euclid(360.0);
                out.push(path(layer, vec![Seg::Arc { c, r, a0: lo, a1: hi }], &owner));
                let pt = |deg: f64| crate::scene::polar(c, r, deg);
                let tan = |deg: f64, s: f64| {
                    let t = deg.to_radians();
                    [-t.sin() * s, t.cos() * s]
                };
                out.push(arrow(pt(lo), tan(lo, -1.0), layer, &owner));
                out.push(arrow(pt(hi), tan(hi, 1.0), layer, &owner));
                let (parts, _) = value_parts(d, m.value);
                let mid = (lo + hi) / 2.0;
                out.extend(label(&parts, crate::scene::polar(c, r + 1.5, mid), TEXT_H, 0.0, Anchor::BottomCentre, layer, &owner));
            }
        }
        (Geo::Circle(c, r), DimKind::Radius | DimKind::Diameter) => {
            let dir = sub(d.at, *c);
            let l = len(dir).max(1e-9);
            let u = [dir[0] / l, dir[1] / l];
            let edge = [c[0] + u[0] * r, c[1] + u[1] * r];
            let from = if d.kind == DimKind::Diameter { [c[0] - u[0] * r, c[1] - u[1] * r] } else { *c };
            out.push(path(layer, vec![Seg::Line(from, d.at)], &owner));
            out.push(arrow(edge, u, layer, &owner));
            if d.kind == DimKind::Diameter {
                out.push(arrow(from, [-u[0], -u[1]], layer, &owner));
            }
            let (parts, stack) = value_parts(d, m.value);
            let w_main = parts_width(&parts, TEXT_H);
            let w_stack = stack.iter().map(|p| parts_width(std::slice::from_ref(p), TEXT_H * 0.7)).fold(0.0, f64::max);
            let w = w_main + if stack.is_empty() { 0.0 } else { w_stack + 0.5 };
            out.push(path(layer, vec![Seg::Line(d.at, [d.at[0] + u[0].signum() * (w + 1.0), d.at[1]])], &owner));
            // The text runs left to right from its start, on the side the leader goes.
            let x0 = if u[0] >= 0.0 { d.at[0] + 0.5 } else { d.at[0] - 0.5 - w };
            out.extend(label(&parts, [x0, d.at[1] + 0.8], TEXT_H, 0.0, Anchor::BottomLeft, layer, &owner));
            out.extend(stacked(&stack, [x0 + w_main, d.at[1] + 0.8], 0.0, layer, &owner));
        }
        (Geo::Points(pts), DimKind::Ordinate) => crate::dims_multi::ordinate(d, m, pts, &owner, &mut out),
        (Geo::Points(pts), DimKind::Chain) => crate::dims_multi::chain(d, m, pts, &owner, &mut out),
        _ => {
            // Orphan with no geometry: the last value as text at the dimension's place.
            let (parts, _) = value_parts(d, m.value);
            out.extend(label(&parts, d.at, TEXT_H, 0.0, Anchor::BottomCentre, layer, &owner));
        }
    }
    out
}
