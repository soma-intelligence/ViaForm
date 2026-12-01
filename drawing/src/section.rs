//! Section views: the bodies cut through the exact solid (a plane for a straight section line, a
//! prism for a stepped one), drawn like any view, with the faces lying on the cut hatched.

use std::sync::Arc;

use solidcore_record::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_engine::geom::hlr::View as HView;
use solidcraft_engine::geom::prelude::*;
use solidcraft_engine::kernel::{self, BoolOp, MeshTolerance};

use crate::error::{DrawError, Result};
use crate::model::{Projection, View};
use crate::scene::Seg;
use crate::source::{BodySet, BodySrc};
use crate::views;

/// Default hatch pitch on paper (mm).
pub const HATCH_PITCH: f64 = 2.5;

/// What a section view cuts: the parent's frame, the section line in the parent's screen frame
/// (model mm) and the direction of sight (the material kept lies ahead of the line).
#[derive(Clone, Debug)]
pub struct Cut {
    /// The parent view's frame.
    pub parent: HView,
    /// The section line, parent screen coordinates (model mm).
    pub line: Vec<[f64; 2]>,
    /// The direction of sight of the section view, perpendicular to the first segment.
    pub sight: Vec3,
    /// The section view's frame.
    pub view: HView,
}

fn v2(a: [f64; 2]) -> Vec2 {
    Vec2::new(a[0], a[1])
}

/// The cut of section view `v` whose parent is `parent` (drawn at `parent_factor`): the line is
/// stored in sheet paper mm, mapped through the parent's centre and scale to the parent screen.
pub fn cut_of(v: &View, parent: &View, parent_factor: f64, set: &BodySet, projection: Projection) -> Result<Cut> {
    let def = v.section.as_ref().ok_or_else(|| DrawError::params(format!("view {} is not a section view", v.id)))?;
    let hv = views::view_basis(&parent.orientation)?;
    let bodies = views::view_bodies(parent, set)?;
    let b = views::screen_box(set, &bodies, &hv).ok_or_else(|| DrawError::geometry("the parent view shows no body"))?;
    let centre = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    let to_screen = |q: [f64; 2]| [(q[0] - parent.at[0]) / parent_factor + centre[0], (q[1] - parent.at[1]) / parent_factor + centre[1]];
    let line: Vec<[f64; 2]> = def.line.iter().map(|q| to_screen(*q)).collect();
    check_line(&line)?;
    let (a, c) = (line[0], line[1]);
    let u = [c[0] - a[0], c[1] - a[1]];
    let ul = u[0].hypot(u[1]);
    let mut n = [-u[1] / ul, u[0] / ul];
    // Toward the section view on paper: first angle looks toward it, third angle away.
    let mid = [(def.line[0][0] + def.line[1][0]) / 2.0, (def.line[0][1] + def.line[1][1]) / 2.0];
    let toward = [v.at[0] - mid[0], v.at[1] - mid[1]];
    if n[0] * toward[0] + n[1] * toward[1] < 0.0 {
        n = [-n[0], -n[1]];
    }
    let place = n;
    let mut s = match projection {
        Projection::First => n,
        Projection::Third => [-n[0], -n[1]],
    };
    if def.flip {
        s = [-s[0], -s[1]];
    }
    let sight = hv.x * s[0] + hv.y * s[1];
    let view = if place[0].abs() >= place[1].abs() { HView::new(sight, hv.y) } else { HView::new(sight, hv.x.cross(sight)) }
        .map_err(|e| DrawError::geometry(format!("section view: {e}")))?;
    Ok(Cut { parent: hv, line, sight, view })
}

/// A section line: two or more points, segments longer than 1 µm, never turning back along the
/// first segment.
pub fn check_line(line: &[[f64; 2]]) -> Result<()> {
    if line.len() < 2 {
        return Err(DrawError::params("a section line needs two points or more"));
    }
    let u0 = [line[1][0] - line[0][0], line[1][1] - line[0][1]];
    let l0 = u0[0].hypot(u0[1]);
    for (i, w) in line.windows(2).enumerate() {
        let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
        if d[0].hypot(d[1]) < 1e-6 {
            return Err(DrawError::params(format!("segment {} of the section line has no length", i + 1)));
        }
        if (d[0] * u0[0] + d[1] * u0[1]) / l0 < -1e-6 {
            return Err(DrawError::params(format!("segment {} of the section line turns back on the line", i + 1)));
        }
    }
    Ok(())
}

/// A point of the parent screen at depth 0, in the model.
fn model_of(hv: &HView, s: [f64; 2]) -> Vec3 {
    hv.x * s[0] + hv.y * s[1]
}

/// The planes the cut leaves faces on: one per segment (origin on the segment, normal in the
/// screen plane, perpendicular to it).
fn cut_planes(cut: &Cut) -> Vec<(Vec3, Vec3)> {
    cut.line
        .windows(2)
        .filter_map(|w| {
            let u = model_of(&cut.parent, [w[1][0] - w[0][0], w[1][1] - w[0][1]]);
            let n = u.cross(cut.parent.d).normalized()?;
            Some((model_of(&cut.parent, w[0]), n))
        })
        .collect()
}

/// The bodies of `bodies` cut by `cut`: a straight line keeps the half space ahead of it; a
/// stepped line keeps the prism closed far ahead of the polyline. Bodies the cut leaves nothing
/// of are dropped. Answers the new set (same names) and, per new body, the faces lying on the cut.
pub fn section_bodies(set: &BodySet, bodies: &[usize], cut: &Cut) -> Result<(BodySet, Vec<Vec<usize>>)> {
    let mut out = BodySet { revision: set.revision, ..BodySet::default() };
    let mut faces = Vec::new();
    let planes = cut_planes(cut);
    let tool = if cut.line.len() > 2 { Some(prism(set, bodies, cut)?) } else { None };
    for &i in bodies {
        let b = &set.bodies[i];
        let kept = match &tool {
            None => {
                let (o, n) = planes[0];
                let x = n.any_perp();
                let plane = Plane { origin: o, x, y: n.cross(x) };
                kernel::half_space(&b.body, &plane, true).map_err(|e| DrawError::geometry(format!("section of \"{}\": {e}", b.name)))?.0
            }
            Some(t) => kernel::boolean(&b.body, t, BoolOp::Intersect).map_err(|e| DrawError::geometry(format!("section of \"{}\": {e}", b.name)))?,
        };
        let Some(kept) = kept else { continue };
        let on_cut = faces_on(&kept, &planes, b.body.size().max(1.0));
        let size = kept.size();
        let mesh = kept.mesh(&MeshTolerance::display_of(size)).map_err(|e| DrawError::geometry(format!("section of \"{}\": {e}", b.name)))?;
        let index = out.bodies.len();
        out.bodies.push(BodySrc {
            name: b.name.clone(),
            record: kept.record().clone(),
            edge_names: Vec::new(),
            exact_names: false,
            mesh: Arc::new(mesh),
            placement: solidcraft_engine::geom::hlr::Placement { body: index, ..b.placement },
            body: kept,
            visible: true,
        });
        faces.push(on_cut);
    }
    if faces.iter().all(Vec::is_empty) {
        return Err(DrawError::geometry("the section line does not cross the part"));
    }
    Ok((out, faces))
}

/// The prism a stepped line keeps: the polyline extended far at both ends and closed far ahead
/// (along the sight), extruded through the bodies along the parent's direction of sight.
fn prism(set: &BodySet, bodies: &[usize], cut: &Cut) -> Result<kernel::Body> {
    let reach = bodies.iter().map(|i| set.bodies[*i].body.size()).fold(1.0, f64::max) * 4.0
        + cut.line.iter().map(|p| p[0].hypot(p[1])).fold(0.0, f64::max) * 2.0;
    let s = [cut.sight.dot(cut.parent.x), cut.sight.dot(cut.parent.y)];
    let unit = |a: [f64; 2], b: [f64; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0].hypot(d[1]);
        [d[0] / l, d[1] / l]
    };
    let n = cut.line.len();
    let u0 = unit(cut.line[0], cut.line[1]);
    let un = unit(cut.line[n - 2], cut.line[n - 1]);
    let start = [cut.line[0][0] - u0[0] * reach, cut.line[0][1] - u0[1] * reach];
    let end = [cut.line[n - 1][0] + un[0] * reach, cut.line[n - 1][1] + un[1] * reach];
    let mut pts = vec![start];
    pts.extend(cut.line.iter().copied());
    pts.push(end);
    pts.push([end[0] + s[0] * reach, end[1] + s[1] * reach]);
    pts.push([start[0] + s[0] * reach, start[1] + s[1] * reach]);
    // Counter-clockwise for the region.
    let area: f64 = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
    if area < 0.0 {
        pts.reverse();
    }
    let plane = Plane { origin: Vec3::ZERO, x: cut.parent.x, y: cut.parent.y };
    let region = Region2 { outer: Loop2::polygon(&pts.iter().map(|p| v2(*p)).collect::<Vec<_>>()), holes: vec![] };
    kernel::extrude(&plane, std::slice::from_ref(&region), -reach, reach)
        .map_err(|e| DrawError::geometry(format!("stepped section: {e}")))?
        .pop()
        .ok_or_else(|| DrawError::geometry("stepped section: no prism"))
}

/// The planar faces of `body` lying on one of `planes` (within a millionth of the size).
fn faces_on(body: &kernel::Body, planes: &[(Vec3, Vec3)], size: f64) -> Vec<usize> {
    let tol = size * 1e-6;
    (0..body.record().faces.len())
        .filter(|&f| {
            body.planar_face(f).is_some_and(|p| {
                let Some(fnrm) = p.x.cross(p.y).normalized() else { return false };
                planes.iter().any(|(o, n)| fnrm.dot(*n).abs() > 1.0 - 1e-9 && (p.origin - *o).dot(*n).abs() < tol)
            })
        })
        .collect()
}

/// The outline edges of mesh faces `faces` of `body` seen through `hv`, on paper around `centre`
/// at `factor`: triangle edges used once within those faces.
pub fn face_outline(body: &BodySrc, faces: &[usize], hv: &HView, centre: [f64; 2], factor: f64) -> Vec<([f64; 2], [f64; 2])> {
    let m = &body.mesh;
    let mut count: std::collections::HashMap<(u32, u32), (u32, u32, usize)> = std::collections::HashMap::new();
    for (ti, t) in m.triangles.iter().enumerate() {
        if !faces.contains(&(m.tri_face[ti] as usize)) {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            count.entry((a.min(b), a.max(b))).and_modify(|e| e.2 += 1).or_insert((a, b, 1));
        }
    }
    let paper = |i: u32| {
        let p = m.positions[i as usize];
        [(p.dot(hv.x) - centre[0]) * factor, (p.dot(hv.y) - centre[1]) * factor]
    };
    let mut out: Vec<([f64; 2], [f64; 2])> = count.values().filter(|e| e.2 == 1).map(|e| (paper(e.0), paper(e.1))).collect();
    out.sort_by(|x, y| x.0[0].total_cmp(&y.0[0]).then(x.0[1].total_cmp(&y.0[1])));
    out
}

/// Hatch lines at `angle_deg` and `pitch_mm` inside the regions bounded by `loops` (each loop
/// closed back to its first point), clipped even-odd.
pub fn hatch(loops: &[Vec<[f64; 2]>], angle_deg: f64, pitch_mm: f64) -> Vec<Seg> {
    let mut edges = Vec::new();
    for l in loops.iter().filter(|l| l.len() >= 2) {
        for i in 0..l.len() {
            edges.push((l[i], l[(i + 1) % l.len()]));
        }
    }
    hatch_edges(&edges, angle_deg, pitch_mm)
}

/// [`hatch`] over loose boundary edges.
pub fn hatch_edges(edges: &[([f64; 2], [f64; 2])], angle_deg: f64, pitch_mm: f64) -> Vec<Seg> {
    if edges.is_empty() || pitch_mm <= 0.0 {
        return Vec::new();
    }
    let (sn, cs) = angle_deg.to_radians().sin_cos();
    // Line direction (cs, sn); offset along the normal (-sn, cs).
    let off = |p: [f64; 2]| -sn * p[0] + cs * p[1];
    let along = |p: [f64; 2]| cs * p[0] + sn * p[1];
    let (lo, hi) = edges.iter().flat_map(|e| [off(e.0), off(e.1)]).fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let mut out = Vec::new();
    let mut k = (lo / pitch_mm).floor() as i64;
    while (k as f64) * pitch_mm <= hi {
        let c = k as f64 * pitch_mm + 1e-9;
        let mut ts: Vec<f64> = Vec::new();
        for (a, b) in edges {
            let (oa, ob) = (off(*a), off(*b));
            if (oa < c) != (ob < c) {
                let t = (c - oa) / (ob - oa);
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                ts.push(along(p));
            }
        }
        ts.sort_by(f64::total_cmp);
        for pair in ts.chunks_exact(2) {
            if pair[1] - pair[0] > 1e-6 {
                let at = |s: f64| [cs * s - sn * c, sn * s + cs * c];
                out.push(Seg::Line(at(pair[0]), at(pair[1])));
            }
        }
        k += 1;
    }
    out
}

/// The next section or detail letter after `used`: A, B, C ... skipping I, O and Q, then AA, AB.
pub fn next_letter(used: &[String]) -> String {
    let letters: Vec<char> = ('A'..='Z').filter(|c| !matches!(c, 'I' | 'O' | 'Q')).collect();
    let mut k = 0usize;
    loop {
        let name = if k < letters.len() { letters[k].to_string() } else { format!("{}{}", letters[k / letters.len() - 1], letters[k % letters.len()]) };
        if !used.contains(&name) {
            return name;
        }
        k += 1;
    }
}

/// The direction of sight of section view `v` on its parent's paper (unit), from the stored line.
pub fn sight_on_paper(v: &View, projection: Projection) -> Option<[f64; 2]> {
    let def = v.section.as_ref()?;
    let (a, c) = (*def.line.first()?, *def.line.get(1)?);
    let u = [c[0] - a[0], c[1] - a[1]];
    let l = u[0].hypot(u[1]);
    if l < 1e-9 {
        return None;
    }
    let mut n = [-u[1] / l, u[0] / l];
    let mid = [(a[0] + c[0]) / 2.0, (a[1] + c[1]) / 2.0];
    if n[0] * (v.at[0] - mid[0]) + n[1] * (v.at[1] - mid[1]) < 0.0 {
        n = [-n[0], -n[1]];
    }
    let mut s = match projection {
        Projection::First => n,
        Projection::Third => [-n[0], -n[1]],
    };
    if def.flip {
        s = [-s[0], -s[1]];
    }
    Some(s)
}

/// Length of the thick strokes at the ends and corners of a section line (ISO 128-40).
const THICK: f64 = 6.0;
const ARROW_LEN: f64 = 4.0;
const ARROW_HALF: f64 = 1.25;
pub const LETTER_H: f64 = 5.0;

/// The section line drawn on the parent: a thin chain line along it, thick strokes at its ends
/// and corners, arrows at its ends pointing along the sight, the letter beside each arrow; and
/// the "A-A" label under the section view (`view_bbox`, sheet paper mm).
pub fn decorate(sc: &mut crate::scene::Scene, v: &View, projection: Projection, view_bbox: [f64; 4]) {
    use crate::scene::{Anchor, Item, Layer, Owner};
    let Some(def) = &v.section else { return };
    let Some(s) = sight_on_paper(v, projection) else { return };
    let o = || Owner::View(v.id.clone());
    let line = &def.line;
    sc.path(Layer::Center, line.windows(2).map(|w| Seg::Line(w[0], w[1])).collect(), false, o());
    let unit = |a: [f64; 2], b: [f64; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0].hypot(d[1]).max(1e-9);
        [d[0] / l, d[1] / l]
    };
    let n = line.len();
    let ends = [(line[0], unit(line[0], line[1])), (line[n - 1], unit(line[n - 1], line[n - 2]))];
    for (p, inward) in ends {
        let q = [p[0] + inward[0] * THICK, p[1] + inward[1] * THICK];
        sc.path(Layer::Section, vec![Seg::Line(p, q)], false, o());
        // The arrow touches the outer end of the stroke, pointing along the sight.
        let tip = [p[0] + inward[0] * 1.0, p[1] + inward[1] * 1.0];
        let base = [tip[0] - s[0] * ARROW_LEN, tip[1] - s[1] * ARROW_LEN];
        let tail = [tip[0] - s[0] * (ARROW_LEN + 5.0), tip[1] - s[1] * (ARROW_LEN + 5.0)];
        sc.path(Layer::Dim, vec![Seg::Line(tail, base)], false, o());
        let w = [-s[1] * ARROW_HALF, s[0] * ARROW_HALF];
        sc.items.push(Item::Fill { layer: Layer::Dim, rings: vec![vec![tip, [base[0] + w[0], base[1] + w[1]], [base[0] - w[0], base[1] - w[1]]]], owner: o() });
        let at = [tail[0] - inward[0] * 2.5, tail[1] - inward[1] * 2.5];
        sc.text(Layer::Text, at, LETTER_H, Anchor::MiddleCentre, def.label.clone(), o());
    }
    for k in 1..n - 1 {
        let (a, b, c) = (line[k - 1], line[k], line[k + 1]);
        let (u, w) = (unit(b, a), unit(b, c));
        let h = THICK / 2.0;
        sc.path(Layer::Section, vec![Seg::Line([b[0] + u[0] * h, b[1] + u[1] * h], b), Seg::Line(b, [b[0] + w[0] * h, b[1] + w[1] * h])], false, o());
    }
    let label = format!("{0}-{0}", def.label);
    sc.text(Layer::Text, [(view_bbox[0] + view_bbox[2]) / 2.0, view_bbox[1] - 4.0], LETTER_H, Anchor::TopCentre, label, o());
}
