//! Hidden lines: SolidCraft's exact orthographic hidden lines (`geom::hlr`) for the bodies of a
//! view, turned into paper lines with their line types.

use solidcore_record::{Seg2, Vec2};
use solidcraft_engine::geom::hlr::{self, HlrError, Options, Prepared, Source, View as HView, Visibility};
use solidcraft_engine::geom::prelude::*;

use crate::error::{DrawError, Result};
use crate::model::ViewStyle;
use crate::scene::{Layer, Seg};
use crate::source::BodySet;
use crate::views::Line2;

/// Chord tolerance on paper (mm).
pub const PAPER_TOL: f64 = 0.01;

/// Hidden-line options used for every view.
pub fn options() -> Options {
    Options { tangent_edges: true, ..Options::default() }
}

fn hlr_err(e: HlrError) -> DrawError {
    match e {
        HlrError::Cancelled => DrawError::cancelled(),
        e => DrawError::geometry(e.to_string()),
    }
}

/// Prepares every body of the set once (per design revision).
pub fn prepare(set: &BodySet, cancel: &dyn Fn() -> bool) -> Result<Vec<Prepared>> {
    let opts = options();
    set.bodies
        .iter()
        .map(|b| {
            hlr::prepare_cancellable(&b.record, &opts, cancel).map_err(|e| match hlr_err(e) {
                e if e.code == crate::error::codes::CANCELLED => e,
                e => DrawError::geometry(format!("body \"{}\": {}", b.name, e.message)),
            })
        })
        .collect()
}

/// A screen curve (model mm) on paper: `(p - centre) * factor`. Lines and circular arcs stay
/// exact; other curves become chords within [`PAPER_TOL`].
pub fn seg_to_paper(s: &Seg2, centre: [f64; 2], factor: f64, out: &mut Vec<Seg>) {
    let m = |p: Vec2| [(p.x - centre[0]) * factor, (p.y - centre[1]) * factor];
    match *s {
        Seg2::Line { a, b } => out.push(Seg::Line(m(a), m(b))),
        Seg2::Arc { center, radius, start, sweep } => {
            let (a0, a1) = if sweep >= 0.0 { (start, start + sweep) } else { (start + sweep, start) };
            out.push(Seg::Arc { c: m(center), r: radius * factor, a0: a0.to_degrees(), a1: a1.to_degrees() });
        }
        Seg2::Cubic { p0, p1, p2, p3 } => out.push(Seg::Cubic(m(p0), m(p1), m(p2), m(p3))),
        _ => {
            let pts = s.polyline(PAPER_TOL / factor.max(1e-9));
            for w in pts.windows(2) {
                out.push(Seg::Line(m(w[0]), m(w[1])));
            }
        }
    }
}

/// Triangles of the view's bodies in the view frame (screen x, screen y, depth along the sight),
/// bucketed on a screen grid, for rays toward the viewer.
pub struct MeshRays {
    tris: Vec<([[f64; 3]; 3], usize)>,
    origin: [f64; 2],
    cell: f64,
    nx: usize,
    ny: usize,
    grid: Vec<Vec<u32>>,
}

impl MeshRays {
    pub fn new(set: &BodySet, bodies: &[usize], hv: &HView) -> MeshRays {
        let mut tris = Vec::new();
        for &b in bodies {
            let m = &set.bodies[b].mesh;
            let p: Vec<[f64; 3]> = m.positions.iter().map(|v| [v.dot(hv.x), v.dot(hv.y), v.dot(hv.d)]).collect();
            for t in &m.triangles {
                tris.push(([p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]], b));
            }
        }
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for (t, _) in &tris {
            for q in t {
                for k in 0..2 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
        }
        if tris.is_empty() {
            return MeshRays { tris, origin: [0.0; 2], cell: 1.0, nx: 1, ny: 1, grid: vec![Vec::new()] };
        }
        let (w, h) = ((hi[0] - lo[0]).max(1e-6), (hi[1] - lo[1]).max(1e-6));
        let cell = ((w * h / tris.len() as f64).sqrt() * 2.0).max(w.max(h) / 512.0);
        let (nx, ny) = (((w / cell).ceil() as usize).max(1), ((h / cell).ceil() as usize).max(1));
        let mut grid = vec![Vec::new(); nx * ny];
        for (i, (t, _)) in tris.iter().enumerate() {
            let (x0, x1) = (t.iter().map(|q| q[0]).fold(f64::MAX, f64::min), t.iter().map(|q| q[0]).fold(f64::MIN, f64::max));
            let (y0, y1) = (t.iter().map(|q| q[1]).fold(f64::MAX, f64::min), t.iter().map(|q| q[1]).fold(f64::MIN, f64::max));
            let c = |v: f64, o: f64, n: usize| (((v - o) / cell).floor().max(0.0) as usize).min(n - 1);
            for gy in c(y0, lo[1], ny)..=c(y1, lo[1], ny) {
                for gx in c(x0, lo[0], nx)..=c(x1, lo[0], nx) {
                    grid[gy * nx + gx].push(i as u32);
                }
            }
        }
        MeshRays { tris, origin: lo, cell, nx, ny, grid }
    }

    fn cell_of(&self, s: [f64; 2]) -> Option<&Vec<u32>> {
        let gx = ((s[0] - self.origin[0]) / self.cell).floor();
        let gy = ((s[1] - self.origin[1]) / self.cell).floor();
        if gx < 0.0 || gy < 0.0 || gx as usize >= self.nx || gy as usize >= self.ny {
            return None;
        }
        self.grid.get(gy as usize * self.nx + gx as usize)
    }

    /// Depths of every triangle under screen point `s`, with its body.
    fn depths(&self, s: [f64; 2], mut f: impl FnMut(f64, usize)) {
        let Some(c) = self.cell_of(s) else { return };
        for &i in c {
            let (t, b) = &self.tris[i as usize];
            let (a, bb, cc) = (t[0], t[1], t[2]);
            let det = (bb[1] - cc[1]) * (a[0] - cc[0]) + (cc[0] - bb[0]) * (a[1] - cc[1]);
            if det.abs() < 1e-18 {
                continue;
            }
            let l0 = ((bb[1] - cc[1]) * (s[0] - cc[0]) + (cc[0] - bb[0]) * (s[1] - cc[1])) / det;
            let l1 = ((cc[1] - a[1]) * (s[0] - cc[0]) + (a[0] - cc[0]) * (s[1] - cc[1])) / det;
            let l2 = 1.0 - l0 - l1;
            let e = -1e-9;
            if l0 >= e && l1 >= e && l2 >= e {
                f(l0 * a[2] + l1 * bb[2] + l2 * cc[2], *b);
            }
        }
    }

    /// True when something lies in front of the point at screen `s` and depth `z` by more than `eps`.
    pub fn occluded(&self, s: [f64; 2], z: f64, eps: f64) -> bool {
        let mut hit = false;
        self.depths(s, |d, _| hit |= d < z - eps);
        hit
    }

    /// The depth of `body`'s surface nearest the viewer at or around screen `s` (within `reach`).
    pub fn front_of(&self, s: [f64; 2], body: usize, reach: f64) -> Option<f64> {
        let mut best: Option<f64> = None;
        for (dx, dy) in [(0.0, 0.0), (reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach)] {
            self.depths([s[0] + dx, s[1] + dy], |d, b| {
                if b == body {
                    best = Some(best.map_or(d, |x: f64| x.min(d)));
                }
            });
            if best.is_some() {
                break;
            }
        }
        best
    }

    /// Depth bounds of the scene, for the ray tolerance.
    pub fn depth_span(&self) -> f64 {
        let (lo, hi) = self.tris.iter().flat_map(|(t, _)| t.iter().map(|q| q[2])).fold((f64::MAX, f64::MIN), |(a, b), z| (a.min(z), b.max(z)));
        (hi - lo).max(0.0)
    }
}

/// Splits an uncertain piece into chunks of at most 0.5 paper mm and settles each against the
/// mesh: hidden when a triangle lies in front of its midpoint by more than `eps` (model mm).
/// Answers runs of (visible?, screen polyline).
fn settle(
    piece: &hlr::Piece,
    source: Source,
    body: usize,
    set: &BodySet,
    hv: &HView,
    rays: &MeshRays,
    factor: f64,
    eps: f64,
) -> Vec<(bool, Vec<[f64; 2]>)> {
    // Points along the piece with their depth (None for silhouettes, found on the mesh).
    let mut pts: Vec<([f64; 2], Option<f64>)> = Vec::new();
    let step = 0.125 / factor; // screen mm per sample: four samples per 0.5 paper mm chunk
    match source {
        Source::Edge { edge, .. } => {
            let rec = &set.bodies[body].record;
            let [t0, t1] = piece.t;
            let screen_len: f64 = piece.geometry.iter().map(|g| poly_len(&g.polyline(PAPER_TOL / factor.max(1e-9)))).sum();
            let n = ((screen_len / step).ceil() as usize).clamp(4, 20_000);
            for i in 0..=n {
                let t = t0 + (t1 - t0) * i as f64 / n as f64;
                if let Some(p) = crate::source::edge_point(rec, edge, t) {
                    let v = solidcore_record::Vec3::new(p[0], p[1], p[2]);
                    pts.push(([v.dot(hv.x), v.dot(hv.y)], Some(v.dot(hv.d))));
                }
            }
        }
        Source::Silhouette { .. } => {
            for g in &piece.geometry {
                let line = g.polyline(PAPER_TOL / factor.max(1e-9));
                for w in line.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let l = (b.x - a.x).hypot(b.y - a.y);
                    let n = ((l / step).ceil() as usize).max(1);
                    for i in 0..n {
                        let f = i as f64 / n as f64;
                        pts.push(([a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f], None));
                    }
                }
                if let Some(last) = line.last() {
                    pts.push(([last.x, last.y], None));
                }
            }
        }
    }
    if pts.len() < 2 {
        return Vec::new();
    }
    let reach = 0.25 / factor;
    let mut runs: Vec<(bool, Vec<[f64; 2]>)> = Vec::new();
    for i in (0..pts.len() - 1).step_by(4) {
        let chunk = &pts[i..(i + 5).min(pts.len())];
        let mid = chunk[chunk.len() / 2];
        let z = mid.1.or_else(|| rays.front_of(mid.0, body, reach));
        let visible = z.is_none_or(|z| !rays.occluded(mid.0, z, eps));
        match runs.last_mut() {
            Some((v, line)) if *v == visible => line.extend(chunk.iter().skip(1).map(|p| p.0)),
            _ => runs.push((visible, chunk.iter().map(|p| p.0).collect())),
        }
    }
    runs
}

fn poly_len(p: &[Vec2]) -> f64 {
    p.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum()
}

fn to_paper(line: &[[f64; 2]], centre: [f64; 2], factor: f64) -> Vec<Seg> {
    let m = |p: [f64; 2]| [(p[0] - centre[0]) * factor, (p[1] - centre[1]) * factor];
    line.windows(2).filter(|w| w[0] != w[1]).map(|w| Seg::Line(m(w[0]), m(w[1]))).collect()
}

/// Silhouettes of the faces the exact pass could not handle, from the mesh: edges between two
/// triangles of those faces that face opposite ways to the viewer. Screen polylines per body.
pub fn silhouettes_of_unsupported(set: &BodySet, scene: &[hlr::Placement], unsupported: &[hlr::Unsupported], hv: &HView) -> Vec<(usize, [f64; 2], [f64; 2])> {
    let mut out = Vec::new();
    for pl in scene.iter().enumerate().filter_map(|(i, p)| unsupported.iter().any(|u| u.placement == i).then_some(p)) {
        let body = pl.body;
        let faces: std::collections::BTreeSet<u32> =
            unsupported.iter().filter(|u| scene.get(u.placement).is_some_and(|q| q.body == body)).map(|u| u.face as u32).collect();
        let m = &set.bodies[body].mesh;
        let mut by_edge: std::collections::HashMap<(u32, u32), Vec<usize>> = std::collections::HashMap::new();
        for (ti, t) in m.triangles.iter().enumerate() {
            if !faces.contains(&m.tri_face[ti]) {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                by_edge.entry((a.min(b), a.max(b))).or_default().push(ti);
            }
        }
        let facing = |ti: usize| {
            let t = m.triangles[ti];
            let (a, b, c) = (m.positions[t[0] as usize], m.positions[t[1] as usize], m.positions[t[2] as usize]);
            (b - a).cross(c - a).dot(hv.d)
        };
        for ((a, b), ts) in by_edge {
            if ts.len() == 2 && facing(ts[0]) * facing(ts[1]) < 0.0 {
                let (pa, pb) = (m.positions[a as usize], m.positions[b as usize]);
                out.push((body, [pa.dot(hv.x), pa.dot(hv.y)], [pb.dot(hv.x), pb.dot(hv.y)]));
            }
        }
    }
    out.sort_by(|x, y| x.1[0].total_cmp(&y.1[0]).then(x.1[1].total_cmp(&y.1[1])));
    out
}

/// The lines of `bodies` seen through `hv`, on paper around `centre` at `factor`. Visible pieces
/// on `Visible` (tangent edges on `Tangent` when the style asks for them), hidden pieces on
/// `Hidden` when the style asks for them, uncertain pieces settled against the mesh, covered
/// pieces never drawn.
#[allow(clippy::too_many_arguments)]
pub fn view_lines(
    set: &BodySet,
    prepared: &[Prepared],
    bodies: &[usize],
    hv: &HView,
    style: &ViewStyle,
    centre: [f64; 2],
    factor: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Line2>> {
    let scene: Vec<hlr::Placement> = bodies.iter().map(|i| set.bodies[*i].placement).collect();
    if scene.is_empty() {
        return Ok(Vec::new());
    }
    let drawing = hlr::hidden_lines(prepared, &scene, hv, &options(), cancel).map_err(hlr_err)?;
    let mut rays: Option<MeshRays> = None;
    let mut eps = 0.0;
    let mut out = Vec::new();
    let hidden_layer = |tangent: bool| if tangent { Layer::Tangent } else { Layer::Visible };
    for line in &drawing.lines {
        let Some(p) = scene.get(line.placement) else { continue };
        let body = p.body;
        let (edge, tangent) = match line.source {
            Source::Edge { edge, tangent } => (Some(edge), tangent),
            Source::Silhouette { .. } => (None, false),
        };
        if tangent && !style.tangent {
            continue;
        }
        for piece in &line.pieces {
            if piece.covered {
                continue;
            }
            match piece.visibility {
                Visibility::Visible | Visibility::Hidden => {
                    let layer = if piece.visibility == Visibility::Visible {
                        hidden_layer(tangent)
                    } else if style.hidden && !tangent {
                        Layer::Hidden
                    } else {
                        continue;
                    };
                    let mut segs = Vec::new();
                    for g in &piece.geometry {
                        seg_to_paper(g, centre, factor, &mut segs);
                    }
                    if !segs.is_empty() {
                        out.push(Line2 { layer, segs, body, edge });
                    }
                }
                Visibility::Uncertain => {
                    if cancel() {
                        return Err(DrawError::cancelled());
                    }
                    let r = rays.get_or_insert_with(|| {
                        let r = MeshRays::new(set, bodies, hv);
                        eps = (0.01 / factor).max(2e-3 * r.depth_span()).max(1e-4);
                        r
                    });
                    for (visible, poly) in settle(piece, line.source, body, set, hv, r, factor, eps) {
                        let layer = if visible {
                            hidden_layer(tangent)
                        } else if style.hidden && !tangent {
                            Layer::Hidden
                        } else {
                            continue;
                        };
                        let segs = to_paper(&poly, centre, factor);
                        if !segs.is_empty() {
                            out.push(Line2 { layer, segs, body, edge });
                        }
                    }
                }
            }
        }
    }
    if !drawing.unsupported.is_empty() {
        let r = rays.get_or_insert_with(|| {
            let r = MeshRays::new(set, bodies, hv);
            eps = (0.01 / factor).max(2e-3 * r.depth_span()).max(1e-4);
            r
        });
        for (body, a, b) in silhouettes_of_unsupported(set, &scene, &drawing.unsupported, hv) {
            let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let z = r.front_of(mid, body, 0.25 / factor);
            let visible = z.is_none_or(|z| !r.occluded(mid, z, eps));
            let layer = if visible {
                Layer::Visible
            } else if style.hidden {
                Layer::Hidden
            } else {
                continue;
            };
            let segs = to_paper(&[a, b], centre, factor);
            if !segs.is_empty() {
                out.push(Line2 { layer, segs, body, edge: None });
            }
        }
    }
    if !set.threads.is_empty() {
        let r = rays.get_or_insert_with(|| {
            let r = MeshRays::new(set, bodies, hv);
            eps = (0.01 / factor).max(2e-3 * r.depth_span()).max(1e-4);
            r
        });
        out.extend(thread_lines(set, bodies, hv, style, centre, factor, r, eps));
    }
    Ok(out)
}

/// The diameter a cosmetic thread is drawn at (ISO 6410): the major diameter for an internal
/// thread (the hole edge is the minor one), the minor diameter `major - 1.0825 * pitch` (ISO
/// metric) for an external thread (the shaft edge is the major one).
pub fn thread_draw_diameter(major: f64, pitch: f64, internal: bool) -> f64 {
    if internal { major } else { major - 1.0825 * pitch }
}

/// Cosmetic threads of `bodies` on `Layer::Thread`: in a view along the axis, a thin
/// three-quarter arc (open in the upper right quarter) when the near end is seen; in a view
/// across the axis, two thin lines along the threaded length (left out when hidden and the style
/// hides hidden lines). Oblique views draw no thread.
#[allow(clippy::too_many_arguments)]
fn thread_lines(set: &BodySet, bodies: &[usize], hv: &HView, style: &ViewStyle, centre: [f64; 2], factor: f64, rays: &MeshRays, eps: f64) -> Vec<Line2> {
    use solidcore_record::Vec3;
    let mut out = Vec::new();
    let m = |p: [f64; 2]| [(p[0] - centre[0]) * factor, (p[1] - centre[1]) * factor];
    for t in &set.threads {
        let Some(body) = set.index(&t.body).filter(|b| bodies.contains(b)) else { continue };
        let a = Vec3::new(t.axis[0], t.axis[1], t.axis[2]);
        let o = Vec3::new(t.axis_point[0], t.axis_point[1], t.axis_point[2]);
        let (p0, p1) = (o + a * t.start, o + a * t.end);
        let r = thread_draw_diameter(t.major, t.pitch, t.internal) / 2.0;
        let along = a.dot(hv.d);
        let s = |p: Vec3| [p.dot(hv.x), p.dot(hv.y)];
        if along.abs() > 1.0 - 1e-6 {
            let near = if p0.dot(hv.d) <= p1.dot(hv.d) { p0 } else { p1 };
            let c = s(near);
            // Seen when nothing lies in front of the thread's ring at the near end.
            let ring = [c[0] - r, c[1]];
            if rays.occluded(ring, near.dot(hv.d), eps) && rays.occluded(c, near.dot(hv.d), eps) {
                continue;
            }
            out.push(Line2 { layer: Layer::Thread, segs: vec![Seg::Arc { c: m(c), r: r * factor, a0: 90.0, a1: 360.0 }], body, edge: None });
        } else if along.abs() < 1e-6 {
            let (sa, sb) = (s(p0), s(p1));
            let (dx, dy) = (sb[0] - sa[0], sb[1] - sa[1]);
            let l = dx.hypot(dy);
            if l < 1e-9 {
                continue;
            }
            let n = [-dy / l * r, dx / l * r];
            let mid = p0 + (p1 - p0) * 0.5;
            let hidden = rays.occluded([(sa[0] + sb[0]) / 2.0 + n[0], (sa[1] + sb[1]) / 2.0 + n[1]], mid.dot(hv.d), eps);
            if hidden && !style.hidden {
                continue;
            }
            for k in [1.0, -1.0] {
                let q0 = [sa[0] + n[0] * k, sa[1] + n[1] * k];
                let q1 = [sb[0] + n[0] * k, sb[1] + n[1] * k];
                out.push(Line2 { layer: Layer::Thread, segs: vec![Seg::Line(m(q0), m(q1))], body, edge: None });
            }
        }
    }
    out
}

/// The total drawn length (paper mm at 1:1) of a design's visible bodies seen from a named
/// orientation, from the mesh alone: every mesh edge polyline that is neither a seam nor a
/// tangent join, plus the mesh silhouettes.
/// A reference for the exact pass (visible plus hidden lines cover the same curves).
pub fn mesh_reference_length(cad: &solidcraft_engine::Session, orientation: &str) -> Result<f64> {
    let o: crate::model::Orientation3 = serde_json::from_value(serde_json::json!(orientation)).map_err(|e| DrawError::params(e.to_string()))?;
    let hv = crate::views::view_basis(&o)?;
    let set = crate::source::read(cad, &[], 0)?;
    let mut total = 0.0;
    for b in &set.bodies {
        let m = &b.mesh;
        for (i, e) in m.edges.iter().enumerate() {
            // Seams are never drawn; tangent joins only with the tangent style (off by default).
            if m.seams.get(i).copied().unwrap_or(false) || m.smooth_edges.get(i).copied().unwrap_or(false) {
                continue;
            }
            total += e.windows(2).map(|w| {
                let (a, c) = (w[0], w[1]);
                (a.dot(hv.x) - c.dot(hv.x)).hypot(a.dot(hv.y) - c.dot(hv.y))
            }).sum::<f64>();
        }
        // Silhouettes: triangle edges between front- and back-facing triangles inside one face.
        let mut by_edge: std::collections::HashMap<(u32, u32), Vec<usize>> = std::collections::HashMap::new();
        for (ti, t) in m.triangles.iter().enumerate() {
            for k in 0..3 {
                let (a, c) = (t[k], t[(k + 1) % 3]);
                by_edge.entry((a.min(c), a.max(c))).or_default().push(ti);
            }
        }
        let facing = |ti: usize| {
            let t = m.triangles[ti];
            let (a, c, d) = (m.positions[t[0] as usize], m.positions[t[1] as usize], m.positions[t[2] as usize]);
            (c - a).cross(d - a).dot(hv.d)
        };
        for ((a, c), ts) in by_edge {
            if ts.len() == 2 && m.tri_face[ts[0]] == m.tri_face[ts[1]] && facing(ts[0]) * facing(ts[1]) < 0.0 {
                let (pa, pc) = (m.positions[a as usize], m.positions[c as usize]);
                total += (pa.dot(hv.x) - pc.dot(hv.x)).hypot(pa.dot(hv.y) - pc.dot(hv.y));
            }
        }
    }
    Ok(total)
}
