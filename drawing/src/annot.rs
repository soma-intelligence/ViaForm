//! Annotations: hole callouts read from the hole features, centre marks, centrelines and notes.
//! Each one names its edges by persistent reference, like a dimension; one whose edge is gone
//! keeps its last text and is drawn on the orphan layer until it is reattached or deleted.

use serde_json::{Value, json};
use solidcraft_engine::Session;

use crate::dims::{Frame, Part, TEXT_H, arrow, format_value, label, parts_width, path};
use crate::engine::Draw;
use crate::engine::params::{f64_opt, get, point, str_req};
use crate::error::{DrawError, Result};
use crate::model::{Annot, Ref, Sheet};
use crate::refs::{EdgeGeom, Resolved, resolve};
use crate::scene::{Anchor, Item, Layer, Owner, Scene, Seg};
use crate::source::BodySet;
use crate::symbols::Symbol;

/// How far centre lines and centre marks run past the outline (mm on paper).
const OVERSHOOT: f64 = 2.0;
/// The horizontal shoulder of a callout leader, under its text (mm).
const SHOULDER: f64 = 3.0;

pub fn id_of(a: &Annot) -> &str {
    match a {
        Annot::CenterMark { id, .. } | Annot::Centerline { id, .. } | Annot::HoleCallout { id, .. } | Annot::Text { id, .. } => id,
    }
}

fn view_of(a: &Annot) -> Option<&str> {
    match a {
        Annot::CenterMark { view, .. } | Annot::Centerline { view, .. } | Annot::HoleCallout { view, .. } => Some(view),
        Annot::Text { .. } => None,
    }
}

fn refs_of_annot(a: &Annot) -> Vec<&Ref> {
    match a {
        Annot::CenterMark { refs, .. } | Annot::Centerline { refs, .. } => refs.iter().collect(),
        Annot::HoleCallout { r, .. } => vec![r],
        Annot::Text { .. } => vec![],
    }
}

/// The feature ids a persistent name mentions (`F12:...` gives 12), in order.
fn feature_ids(name: &str) -> Vec<u64> {
    let b = name.as_bytes();
    let mut out = Vec::new();
    for i in 0..b.len() {
        if b[i] != b'F' || (i > 0 && b[i - 1].is_ascii_alphanumeric()) {
            continue;
        }
        let digits: String = name[i + 1..].chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty()
            && b.get(i + 1 + digits.len()) == Some(&b':')
            && let Ok(id) = digits.parse()
        {
            out.push(id);
        }
    }
    out
}

/// A circle reference resolved to its centre and radius, checked round in the view.
struct Round {
    body: usize,
    edge: usize,
    centre: [f64; 3],
    radius: f64,
}

fn round_of(r: &Ref, set: &BodySet, f: &Frame, what: &str) -> Result<Round> {
    match resolve(r, set) {
        Resolved::Orphan { why } => Err(DrawError::not_found(why)),
        Resolved::Found { body, edge, geom: EdgeGeom::Circle { centre, normal, radius, .. }, .. } => {
            let d = [f.hv.d.x, f.hv.d.y, f.hv.d.z];
            let c = (normal[0] * d[0] + normal[1] * d[1] + normal[2] * d[2]).abs();
            if c < 1.0 - 1e-6 {
                return Err(DrawError::params(format!("{what}: pick the circle where it shows round")));
            }
            Ok(Round { body, edge, centre, radius })
        }
        Resolved::Found { .. } => Err(DrawError::params(format!("{what}: pick a circular edge"))),
    }
}

/// How many holes of feature `feature` the body shows with radius `r`: full circles named by the
/// feature, counted once per axis.
fn holes_drilled(set: &BodySet, body: usize, feature: u64, r: f64) -> usize {
    let b = &set.bodies[body];
    let mut axes: Vec<[f64; 3]> = Vec::new();
    for (i, name) in b.edge_names.iter().enumerate() {
        if !feature_ids(name).contains(&feature) {
            continue;
        }
        if let Ok(EdgeGeom::Circle { centre, normal, radius, full: true, .. }) = crate::refs::edge_geom(&b.record, i) {
            if (radius - r).abs() > 1e-6 {
                continue;
            }
            let k = centre[0] * normal[0] + centre[1] * normal[1] + centre[2] * normal[2];
            let foot = [centre[0] - k * normal[0], centre[1] - k * normal[1], centre[2] - k * normal[2]];
            if !axes.iter().any(|a| (0..3).map(|j| (a[j] - foot[j]).powi(2)).sum::<f64>().sqrt() < 1e-6) {
                axes.push(foot);
            }
        }
    }
    axes.len().max(1)
}

/// The callout lines of a circle: from its hole feature when it has one, else its diameter.
pub fn callout_parts(r: &Ref, set: &BodySet, f: &Frame) -> Result<Vec<Vec<Part>>> {
    let c = round_of(r, set, f, "hole callout")?;
    let fmt = |v: f64| format_value(v, 2);
    let name = &set.bodies[c.body].edge_names[c.edge];
    let hole = feature_ids(name).iter().rev().find_map(|id| set.holes.iter().find(|h| h.feature == *id));
    let Some(h) = hole else { return Ok(vec![vec![Part::Sym(Symbol::Diameter), Part::Text(fmt(2.0 * c.radius))]]) };
    let count = h.points.max(holes_drilled(set, c.body, h.feature, c.radius));
    let prefix = if count > 1 { vec![Part::Text(format!("{count}x "))] } else { vec![] };
    let dia = if h.diameter > 0.0 { h.diameter } else { 2.0 * c.radius };
    let depth = |d: Option<f64>| match d {
        None => vec![Part::Text(" THRU".into())],
        Some(d) => vec![Part::Text(" ".into()), Part::Sym(Symbol::Depth), Part::Text(fmt(d))],
    };
    let mut drill = vec![Part::Sym(Symbol::Diameter), Part::Text(fmt(dia))];
    drill.extend(depth(h.depth));
    let mut lines = Vec::new();
    if let Some(t) = &h.thread {
        let mut first = prefix.clone();
        first.push(Part::Text(t.clone()));
        if let Some(td) = h.thread_depth {
            first.extend([Part::Text(" ".into()), Part::Sym(Symbol::Depth), Part::Text(fmt(td))]);
        }
        lines.push(first);
        lines.push(drill);
    } else {
        let mut first = prefix;
        first.extend(drill);
        lines.push(first);
    }
    match (h.kind.as_str(), h.cb, h.cs) {
        ("counterbore", Some((d, depth)), _) => {
            lines.push(vec![Part::Sym(Symbol::Counterbore), Part::Sym(Symbol::Diameter), Part::Text(format!("{} ", fmt(d))), Part::Sym(Symbol::Depth), Part::Text(fmt(depth))]);
        }
        ("countersink", _, Some((d, angle))) => {
            lines.push(vec![Part::Sym(Symbol::Countersink), Part::Sym(Symbol::Diameter), Part::Text(format!("{} x {}", fmt(d), fmt(angle))), Part::Sym(Symbol::Degree)]);
        }
        _ => {}
    }
    Ok(lines)
}

/// One callout line as plain text, glyphs written as `[diameter]`, `[depth]`, `[cbore]`,
/// `[csink]`, `[square]`, `°` and `±` (the answer of `annot.hole_callout`, kept as the last text).
pub fn flat(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|p| match p {
            Part::Text(t) => t.clone(),
            Part::Sym(Symbol::Diameter) => "[diameter]".into(),
            Part::Sym(Symbol::Depth) => "[depth]".into(),
            Part::Sym(Symbol::Counterbore) => "[cbore]".into(),
            Part::Sym(Symbol::Countersink) => "[csink]".into(),
            Part::Sym(Symbol::Square) => "[square]".into(),
            Part::Sym(Symbol::Degree) => "°".into(),
            Part::Sym(Symbol::PlusMinus) => "±".into(),
        })
        .collect()
}

/// The parts back from a flat line.
fn unflat(s: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut rest = s;
    let marks = [("[diameter]", Symbol::Diameter), ("[depth]", Symbol::Depth), ("[cbore]", Symbol::Counterbore), ("[csink]", Symbol::Countersink), ("[square]", Symbol::Square), ("°", Symbol::Degree), ("±", Symbol::PlusMinus)];
    while !rest.is_empty() {
        let next = marks.iter().filter_map(|(m, sym)| rest.find(m).map(|i| (i, *m, *sym))).min_by_key(|x| x.0);
        match next {
            Some((i, m, sym)) => {
                if i > 0 {
                    out.push(Part::Text(rest[..i].to_string()));
                }
                out.push(Part::Sym(sym));
                rest = &rest[i + m.len()..];
            }
            None => {
                out.push(Part::Text(rest.to_string()));
                rest = "";
            }
        }
    }
    out
}

/// A callout drawn: arrow on the circle pointing at its centre, leader to `at`, shoulder, text.
fn callout_items(centre: [f64; 2], radius: f64, at: [f64; 2], lines: &[Vec<Part>], layer: Layer, owner: &Owner, out: &mut Vec<Item>) {
    let d = [at[0] - centre[0], at[1] - centre[1]];
    let l = d[0].hypot(d[1]);
    let u = if l < 1e-9 { [std::f64::consts::FRAC_1_SQRT_2; 2] } else { [d[0] / l, d[1] / l] };
    let tip = [centre[0] + u[0] * radius, centre[1] + u[1] * radius];
    out.push(arrow(tip, [-u[0], -u[1]], layer, owner));
    let right = u[0] >= 0.0;
    let w = lines.iter().map(|p| parts_width(p, TEXT_H)).fold(0.0, f64::max);
    let end = [at[0] + if right { SHOULDER } else { -SHOULDER }, at[1]];
    out.push(path(layer, vec![Seg::Line(tip, at), Seg::Line(at, end)], owner));
    let x = if right { end[0] + 1.0 } else { end[0] - 1.0 - w };
    for (i, parts) in lines.iter().enumerate() {
        let y = at[1] + 1.0 - i as f64 * TEXT_H * 1.6;
        out.extend(label(parts, [x, y], TEXT_H, 0.0, Anchor::BottomLeft, layer, owner));
    }
}

/// What an annotation draws and whether its edges are gone (the reason).
fn layout(d: &Draw, set: Option<&BodySet>, a: &Annot) -> (Vec<Item>, Option<String>) {
    let owner = Owner::Annot(id_of(a).to_string());
    let mut out = Vec::new();
    if let Annot::Text { at, text, height, .. } = a {
        out.push(Item::Text { layer: Layer::Text, at: *at, height: *height, angle_deg: 0.0, anchor: Anchor::BottomLeft, text: text.clone(), owner });
        return (out, None);
    }
    let frame = view_of(a).map(|v| d.frame(v));
    let (set, f) = match (set, frame) {
        (Some(s), Some(Ok(f))) => (s, f),
        (_, Some(Err(e))) => return (out, Some(e.message)),
        _ => return (out, Some("the design has not been read yet: update the drawing".into())),
    };
    match a {
        Annot::HoleCallout { r, at, last, .. } => match (callout_parts(r, set, &f), round_of(r, set, &f, "hole callout")) {
            (Ok(lines), Ok(c)) => {
                callout_items(f.paper(c.centre), c.radius * f.factor, *at, &lines, Layer::Dim, &owner, &mut out);
                (out, None)
            }
            (Err(e), _) | (_, Err(e)) => {
                // Gone: the last text at its place, red, with a short leader stub.
                let lines: Vec<Vec<Part>> = last.as_deref().unwrap_or("?").split('\n').map(unflat).collect();
                let centre = [at[0] - 6.0, at[1] - 6.0];
                callout_items(centre, 0.0, *at, &lines, Layer::Orphan, &owner, &mut out);
                (out, Some(e.message))
            }
        },
        Annot::CenterMark { refs, .. } => {
            let mut why = None;
            for r in refs {
                match round_of(r, set, &f, "centre mark") {
                    Ok(c) => {
                        let p = f.paper(c.centre);
                        let k = c.radius * f.factor + OVERSHOOT;
                        out.push(path(Layer::Center, vec![Seg::Line([p[0] - k, p[1]], [p[0] + k, p[1]])], &owner));
                        out.push(path(Layer::Center, vec![Seg::Line([p[0], p[1] - k], [p[0], p[1] + k])], &owner));
                    }
                    Err(e) => why = Some(e.message),
                }
            }
            (out, why)
        }
        Annot::Centerline { refs, .. } => match centerline(refs, set, &f) {
            Ok((a, b)) => {
                out.push(path(Layer::Center, vec![Seg::Line(a, b)], &owner));
                (out, None)
            }
            Err(e) => (out, Some(e.message)),
        },
        Annot::Text { .. } => (out, None),
    }
}

/// The centre line on paper between two references: two circles seen side on (centre to centre),
/// or two parallel lines (midway, over their common length); 2 mm past each end.
fn centerline(refs: &[Ref], set: &BodySet, f: &Frame) -> Result<([f64; 2], [f64; 2])> {
    if refs.len() != 2 {
        return Err(DrawError::params("centerline: give two edges"));
    }
    let mut g = Vec::new();
    for r in refs {
        match resolve(r, set) {
            Resolved::Found { geom, .. } => g.push(geom),
            Resolved::Orphan { why } => return Err(DrawError::not_found(why)),
        }
    }
    let ext = |a: [f64; 2], b: [f64; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0].hypot(d[1]).max(1e-12);
        let u = [d[0] / l, d[1] / l];
        ([a[0] - u[0] * OVERSHOOT, a[1] - u[1] * OVERSHOOT], [b[0] + u[0] * OVERSHOOT, b[1] + u[1] * OVERSHOOT])
    };
    match (&g[0], &g[1]) {
        (EdgeGeom::Circle { centre: c1, .. }, EdgeGeom::Circle { centre: c2, .. }) => {
            let (a, b) = (f.paper(*c1), f.paper(*c2));
            if (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6 {
                return Err(DrawError::params("centerline: the two circles share their centre in this view; pick them where the axis shows side on"));
            }
            Ok(ext(a, b))
        }
        (EdgeGeom::Line { a: a1, b: b1 }, EdgeGeom::Line { a: a2, b: b2 }) => {
            let (p1, q1, p2, q2) = (f.paper(*a1), f.paper(*b1), f.paper(*a2), f.paper(*b2));
            let d1 = [q1[0] - p1[0], q1[1] - p1[1]];
            let l1 = d1[0].hypot(d1[1]);
            let d2 = [q2[0] - p2[0], q2[1] - p2[1]];
            let l2 = d2[0].hypot(d2[1]);
            if l1 < 1e-9 || l2 < 1e-9 || (d1[0] * d2[1] - d1[1] * d2[0]).abs() / (l1 * l2) > 1e-6 {
                return Err(DrawError::params("centerline: the two lines are not parallel in this view"));
            }
            let u = [d1[0] / l1, d1[1] / l1];
            let t = |p: [f64; 2]| (p[0] - p1[0]) * u[0] + (p[1] - p1[1]) * u[1];
            let (s0, s1) = (0.0f64.max(t(p2).min(t(q2))), l1.min(t(p2).max(t(q2))));
            let (s0, s1) = if s1 > s0 { (s0, s1) } else { (0.0, l1) };
            // The offset of the second line from the first, halved.
            let n = [-u[1], u[0]];
            let off = ((p2[0] - p1[0]) * n[0] + (p2[1] - p1[1]) * n[1]) / 2.0;
            let at = |s: f64| [p1[0] + u[0] * s + n[0] * off, p1[1] + u[1] * s + n[1] * off];
            Ok(ext(at(s0), at(s1)))
        }
        _ => Err(DrawError::params("centerline: give two circles or two straight edges")),
    }
}

/// Draws the annotations of `sheet` into `sc`; orphans go to `sc.orphans`.
pub fn draw(d: &Draw, sheet: &Sheet, sc: &mut Scene) {
    let set = d.prep.as_ref().map(|p| p.set.clone());
    for a in &sheet.annots {
        let (items, why) = layout(d, set.as_deref(), a);
        if why.is_some() {
            sc.orphans.push(id_of(a).to_string());
        }
        sc.items.extend(items);
    }
}

/// Annotations whose edge is gone, or found only through a name worked out from geometry.
pub fn orphans(d: &Draw) -> Vec<Value> {
    let set = d.prep.as_ref().map(|p| p.set.clone());
    let mut out = Vec::new();
    for s in &d.doc.sheets {
        for a in &s.annots {
            let (_, why) = layout(d, set.as_deref(), a);
            let unverified = || {
                set.as_deref().is_some_and(|set| refs_of_annot(a).iter().any(|r| matches!(resolve(r, set), Resolved::Found { verified: false, .. })))
            };
            let why = why.or_else(|| unverified().then(|| "unverified name".to_string()));
            if let Some(why) = why {
                let last = if let Annot::HoleCallout { last, .. } = a { last.clone() } else { None };
                out.push(json!({"owner": format!("annot:{}", id_of(a)), "kind": "annot", "why": why, "last_value": last}));
            }
        }
    }
    out
}

/// One reference from `p[key]`, given the view.
fn one_ref(p: &Value, key: &str, view: &str) -> Result<Ref> {
    let mut r = get(p, key).cloned().ok_or_else(|| DrawError::params(format!("`{key}` is required: {{body, edge}}")))?;
    if r.get("view").is_none() {
        r["view"] = json!(view);
    }
    serde_json::from_value(r).map_err(|e| DrawError::params(format!("{key}: {e}")))
}

/// The `annot.*` commands.
pub(crate) fn call(d: &mut Draw, cad: Option<&mut Session>, op: &str, p: &Value) -> Result<Value> {
    if op == "annot.text" {
        let sheet = str_req(p, "sheet")?;
        let si = d.doc.sheets.iter().position(|s| s.id == sheet).ok_or_else(|| DrawError::not_found(format!("no sheet {sheet}")))?;
        let text = str_req(p, "text")?.to_string();
        if text.trim().is_empty() {
            return Err(DrawError::params("annot.text: the text is empty"));
        }
        let height = f64_opt(p, "height")?.unwrap_or(TEXT_H);
        if !(1.0..=50.0).contains(&height) {
            return Err(DrawError::params(format!("annot.text: height {height} mm is outside 1 to 50 mm")));
        }
        let id = d.doc.new_id("a");
        d.doc.sheets[si].annots.push(Annot::Text { id: id.clone(), at: point(p, "at")?, text, height });
        return Ok(json!({"annot": id}));
    }
    if op == "annot.delete" {
        let id = str_req(p, "annot")?.to_string();
        let mut found = false;
        for s in &mut d.doc.sheets {
            let n = s.annots.len();
            s.annots.retain(|a| id_of(a) != id);
            found |= s.annots.len() != n;
        }
        if !found {
            return Err(DrawError::not_found(format!("no annotation {id}")));
        }
        return Ok(json!({"deleted": id}));
    }
    let view = str_req(p, "view")?.to_string();
    let (si, _) = d.doc.find_view(&view)?;
    let cad = cad.ok_or_else(|| DrawError::params(format!("`{op}` needs the open design")))?;
    d.ensure_prep(cad)?;
    d.refresh(cad, None, false)?;
    let set = d.prep.as_ref().map(|p| p.set.clone()).ok_or_else(|| DrawError::not_found("the design has not been read yet"))?;
    let f = d.frame(&view)?;
    let id = d.doc.new_id("a");
    let (annot, answer) = match op {
        "annot.hole_callout" => {
            let r = one_ref(p, "ref", &view)?;
            let lines = callout_parts(&r, &set, &f)?;
            let flat_lines: Vec<String> = lines.iter().map(|l| flat(l)).collect();
            let a = Annot::HoleCallout { id: id.clone(), view, r, at: point(p, "at")?, last: Some(flat_lines.join("\n")) };
            (a, json!({"annot": id, "lines": flat_lines}))
        }
        "annot.center_mark" => {
            let refs = crate::engine::refs_of(p, &view)?;
            if refs.is_empty() {
                return Err(DrawError::params("annot.center_mark: give at least one circle"));
            }
            for r in &refs {
                round_of(r, &set, &f, "centre mark")?;
            }
            (Annot::CenterMark { id: id.clone(), view, refs }, json!({"annot": id}))
        }
        "annot.centerline" => {
            let refs = crate::engine::refs_of(p, &view)?;
            centerline(&refs, &set, &f)?;
            (Annot::Centerline { id: id.clone(), view, refs }, json!({"annot": id}))
        }
        _ => return Err(DrawError::params(format!("unknown command `{op}`"))),
    };
    d.doc.sheets[si].annots.push(annot);
    Ok(answer)
}

/// Keeps each callout's last text up to date after an update (an orphan keeps its old one).
pub fn remeasure(d: &mut Draw) {
    let Some(set) = d.prep.as_ref().map(|p| p.set.clone()) else { return };
    let mut fresh: Vec<(String, String)> = Vec::new();
    for s in &d.doc.sheets {
        for a in &s.annots {
            if let Annot::HoleCallout { id, view, r, .. } = a
                && let Ok(f) = d.frame(view)
                && let Ok(lines) = callout_parts(r, &set, &f)
            {
                fresh.push((id.clone(), lines.iter().map(|l| flat(l)).collect::<Vec<_>>().join("\n")));
            }
        }
    }
    for s in &mut d.doc.sheets {
        for a in &mut s.annots {
            if let Annot::HoleCallout { id, last, .. } = a
                && let Some((_, t)) = fresh.iter().find(|(i, _)| i == id)
            {
                *last = Some(t.clone());
            }
        }
    }
}
