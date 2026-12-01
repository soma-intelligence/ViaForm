//! Automatic orthographic views with automatic dimension data.
//!
//! All principal views of one call share one scale, like a drawing sheet. Every view carries
//! its overall dimensions, a few significant feature dimensions (largest links or parts) and,
//! when the project has joints, a chain of joint positions along its long axis. Dimension end
//! points are pixels in the view image; the sheet code draws the extension and dimension lines.

use crate::camera::Camera;
use crate::image::Image;
use crate::math::{M4, V3};
use crate::model::{Part, Project};
use crate::raster::{self, RenderOpts};
use rayon::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DimKind {
    /// Overall width or height of the visible parts.
    Overall,
    /// Extent of one link group or one part.
    Feature,
    /// Distance from the root joint to another joint along the view's long axis.
    Chain,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Dim {
    /// End points in image pixels (on the measured feature; the dimension line is drawn on `side`).
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub value_mm: f64,
    pub label: String,
    pub side: Side,
    pub kind: DimKind,
}

#[derive(Clone, Debug)]
pub struct View {
    pub name: String,
    pub camera: Camera,
    pub image: Image,
    pub px_per_mm: f64,
    /// Width and height of the visible parts in the view plane (mm, exact from vertices).
    pub extents_mm: (f64, f64),
    pub dims: Vec<Dim>,
    /// One visible pixel per visible part (for balloons and leaders), sorted by part.
    pub anchors: Vec<(usize, (f64, f64))>,
    /// Part id per pixel (-1 none) and depth (mm from the eye), as from raster::render.
    pub ids: Vec<i32>,
    pub depth: Vec<f32>,
}

/// Fraction of the image kept free on each side for dimensions.
const SHEET_MARGIN: f64 = 0.15;
/// Most feature dimensions per view, and most chain dimensions.
const MAX_FEATURE: usize = 4;
const MAX_CHAIN: usize = 6;

/// Exact extent of the parts selected by `filter` along `axis` (mm, from every vertex).
/// Returns (0, 0) when nothing matches.
pub fn measure_extent(project: &Project, mats: &[M4], filter: impl Fn(&Part) -> bool, axis: V3) -> (f64, f64) {
    let vis: Vec<bool> = project.parts.iter().map(|p| filter(p)).collect();
    let a = axis.norm();
    match raster::view_extents(project, mats, &vis, a, a, a) {
        Some(e) => (e[0], e[1]),
        None => (0.0, 0.0),
    }
}

/// Extremes of one part in view coordinates: for horizontal (k = 0) and vertical (k = 1) axes,
/// (lo value, point at lo), (hi value, point at hi). Points are (h, v) view coordinates in mm.
#[derive(Clone, Copy, Debug)]
struct Ext {
    lo: [f64; 2],
    hi: [f64; 2],
    plo: [(f64, f64); 2],
    phi: [(f64, f64); 2],
}

impl Ext {
    const EMPTY: Ext = Ext {
        lo: [f64::INFINITY; 2],
        hi: [f64::NEG_INFINITY; 2],
        plo: [(0.0, 0.0); 2],
        phi: [(0.0, 0.0); 2],
    };
    fn add_pt(&mut self, h: f64, v: f64) {
        let c = [h, v];
        for k in 0..2 {
            if c[k] < self.lo[k] {
                self.lo[k] = c[k];
                self.plo[k] = (h, v);
            }
            if c[k] > self.hi[k] {
                self.hi[k] = c[k];
                self.phi[k] = (h, v);
            }
        }
    }
    fn merge(mut self, o: &Ext) -> Ext {
        for k in 0..2 {
            if o.lo[k] < self.lo[k] {
                self.lo[k] = o.lo[k];
                self.plo[k] = o.plo[k];
            }
            if o.hi[k] > self.hi[k] {
                self.hi[k] = o.hi[k];
                self.phi[k] = o.phi[k];
            }
        }
        self
    }
    fn valid(&self) -> bool {
        self.lo[0].is_finite()
    }
}

fn part_ext(project: &Project, mats: &[M4], pi: usize, r: V3, u: V3) -> Ext {
    let mesh = &project.meshes[project.parts[pi].mesh];
    let m = &mats[pi];
    let row = |a: V3| [m.dir(V3::X).dot(a), m.dir(V3::Y).dot(a), m.dir(V3::Z).dot(a), m.trans().dot(a)];
    let (rr, ru) = (row(r), row(u));
    mesh.positions
        .par_chunks(1 << 15)
        .map(|ch| {
            let mut e = Ext::EMPTY;
            for p in ch {
                let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
                let h = rr[0] * x + rr[1] * y + rr[2] * z + rr[3];
                let v = ru[0] * x + ru[1] * y + ru[2] * z + ru[3];
                e.add_pt(h, v);
            }
            e
        })
        .reduce(|| Ext::EMPTY, |a, b| a.merge(&b))
}

fn is_axis_aligned(d: V3) -> bool {
    let a = d.norm().abs();
    a.max_elem() > 0.999
}

fn label(v: f64) -> String {
    format!("{v:.1}")
}

/// Renders the views and computes their dimensions. `specs` are (name, view direction from the
/// subject toward the viewer, up); empty means front, top, right and iso. Every view uses one
/// scale, chosen so the largest view fits its image minus a margin for dimensions.
pub fn principal_views(project: &Project, mats: &[M4], visible: &[bool], specs: &[(String, V3, V3)], w: u32, h: u32) -> Vec<View> {
    let specs: Vec<(String, V3, V3)> = if specs.is_empty() {
        ["front", "top", "right", "iso"]
            .iter()
            .filter_map(|n| Camera::view_dir(n).map(|(d, u)| (n.to_string(), d, u)))
            .collect()
    } else {
        specs.to_vec()
    };
    let vis: Vec<bool> = (0..project.parts.len()).map(|i| visible.get(i).copied().unwrap_or(true)).collect();
    // Per view: basis and per part extents.
    struct Prep {
        r: V3,
        u: V3,
        f: V3,
        parts: Vec<(usize, Ext)>,
        all: Ext,
        depth: (f64, f64),
    }
    let preps: Vec<Prep> = specs
        .iter()
        .map(|(_, d, up)| {
            let (r, u, f) = Camera::ortho(*d, *up, V3::ZERO, 1.0).basis();
            let parts: Vec<(usize, Ext)> = (0..project.parts.len())
                .into_par_iter()
                .filter(|&i| vis[i])
                .map(|i| (i, part_ext(project, mats, i, r, u)))
                .filter(|(_, e)| e.valid())
                .collect();
            let all = parts.iter().fold(Ext::EMPTY, |a, (_, e)| a.merge(e));
            let depth = raster::view_extents(project, mats, &vis, f, f, f).map(|e| (e[0], e[1])).unwrap_or((0.0, 0.0));
            Prep { r, u, f, parts, all, depth }
        })
        .collect();
    // One scale for the sheet.
    let (wf, hf) = (w as f64, h as f64);
    let fill = 1.0 - 2.0 * SHEET_MARGIN;
    let mut s = f64::INFINITY;
    for p in &preps {
        if p.all.valid() {
            let ex = (p.all.hi[0] - p.all.lo[0]).max(1e-6);
            let ey = (p.all.hi[1] - p.all.lo[1]).max(1e-6);
            s = s.min(wf * fill / ex).min(hf * fill / ey);
        }
    }
    if !s.is_finite() {
        s = 1.0;
    }
    let styles = raster::default_styles(project, &vis);
    let joints = joint_positions(project, mats, &vis);
    specs
        .iter()
        .zip(preps.iter())
        .map(|((name, dir, up), p)| {
            let (hm, vm) = if p.all.valid() { ((p.all.lo[0] + p.all.hi[0]) * 0.5, (p.all.lo[1] + p.all.hi[1]) * 0.5) } else { (0.0, 0.0) };
            let dm = (p.depth.0 + p.depth.1) * 0.5;
            let centre = p.r * hm + p.u * vm + p.f * dm;
            let mut camera = Camera::ortho(*dir, *up, centre, wf / s);
            if p.depth.1 - p.depth.0 > 5000.0 {
                camera.eye = (centre + dir.norm() * ((p.depth.1 - p.depth.0) * 2.0)).arr();
            }
            let out = raster::render(project, mats, &styles, &camera, w, h, &RenderOpts::default());
            // View coordinates (mm) to pixels.
            let to_px = |(a, b): (f64, f64)| (wf * 0.5 + (a - hm) * s, hf * 0.5 - (b - vm) * s);
            let extents_mm = if p.all.valid() { (p.all.hi[0] - p.all.lo[0], p.all.hi[1] - p.all.lo[1]) } else { (0.0, 0.0) };
            let dims = if p.all.valid() && is_axis_aligned(*dir) {
                view_dims(project, p.r, p.u, &p.parts, &p.all, &joints, &to_px)
            } else {
                Vec::new()
            };
            let anchors = anchors(&out.ids, w as usize, h as usize);
            View { name: name.clone(), camera, image: out.image, px_per_mm: s, extents_mm, dims, anchors, ids: out.ids, depth: out.depth }
        })
        .collect()
}

/// World position of each joint whose child link has a visible part (joint order kept).
fn joint_positions(project: &Project, mats: &[M4], vis: &[bool]) -> Vec<(usize, V3)> {
    if project.joints.is_empty() {
        return Vec::new();
    }
    let fk0 = project.fk(&BTreeMap::new());
    let mut out = Vec::new();
    for (ji, j) in project.joints.iter().enumerate() {
        // Current child frame from any part on the child link: mats = world * fk * fk0^-1 * home.
        let Some(pi) = project.parts.iter().position(|p| p.link == j.child) else { continue };
        let b = fk0.get(&j.child).copied().unwrap_or(M4::IDENTITY);
        let frame = mats[pi].mul(&project.parts[pi].home.inverse()).mul(&b);
        let shown = project.parts.iter().enumerate().any(|(i, p)| p.link == j.child && vis[i]);
        if shown {
            out.push((ji, frame.trans()));
        }
    }
    out
}

fn view_dims(
    project: &Project,
    r: V3,
    u: V3,
    parts: &[(usize, Ext)],
    all: &Ext,
    joints: &[(usize, V3)],
    to_px: &dyn Fn((f64, f64)) -> (f64, f64),
) -> Vec<Dim> {
    let mut dims = Vec::new();
    let size = [all.hi[0] - all.lo[0], all.hi[1] - all.lo[1]];
    // Overall: width below, height on the left.
    dims.push(Dim {
        a: to_px(all.plo[0]),
        b: to_px(all.phi[0]),
        value_mm: size[0],
        label: label(size[0]),
        side: Side::Bottom,
        kind: DimKind::Overall,
    });
    dims.push(Dim {
        a: to_px(all.plo[1]),
        b: to_px(all.phi[1]),
        value_mm: size[1],
        label: label(size[1]),
        side: Side::Left,
        kind: DimKind::Overall,
    });
    // Feature candidates: link groups when there are several links, plus single parts.
    let mut cands: Vec<(String, Ext)> = Vec::new();
    let mut by_link: BTreeMap<&str, Ext> = BTreeMap::new();
    for (pi, e) in parts {
        let l = project.parts[*pi].link.as_str();
        let g = by_link.entry(l).or_insert(Ext::EMPTY);
        *g = g.merge(e);
    }
    if by_link.len() > 1 {
        for (l, e) in &by_link {
            cands.push((format!("link {l}"), *e));
        }
    }
    for (pi, e) in parts {
        cands.push((project.parts[*pi].name.clone(), *e));
    }
    let mut pool: Vec<(f64, usize, String, Ext)> = Vec::new();
    for (n, e) in &cands {
        for k in 0..2 {
            pool.push((e.hi[k] - e.lo[k], k, n.clone(), *e));
        }
    }
    pool.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut taken: [Vec<f64>; 2] = [vec![size[0]], vec![size[1]]];
    let mut nf = 0;
    for (v, k, _, e) in pool {
        if nf >= MAX_FEATURE {
            break;
        }
        if v < 0.05 * size[k] || v > 0.97 * size[k] || taken[k].iter().any(|t| (t - v).abs() < 1.0) {
            continue;
        }
        taken[k].push(v);
        dims.push(Dim {
            a: to_px(e.plo[k]),
            b: to_px(e.phi[k]),
            value_mm: v,
            label: label(v),
            side: if k == 0 { Side::Top } else { Side::Right },
            kind: DimKind::Feature,
        });
        nf += 1;
    }
    // Joint chain along the long axis, from the root joint.
    if joints.len() >= 2 {
        let k = if size[0] >= size[1] { 0 } else { 1 };
        let ax = if k == 0 { r } else { u };
        let root = project.links.first().map(|s| s.as_str()).unwrap_or("");
        let ri = joints.iter().position(|(ji, _)| project.joints[*ji].parent == root).unwrap_or(0);
        let p0 = joints[ri].1;
        let mut ds: Vec<(f64, V3)> = joints
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != ri)
            .map(|(_, (_, p))| ((*p - p0).dot(ax).abs(), *p))
            .filter(|(d, _)| *d >= (0.03 * size[k]).max(1.0))
            .collect();
        ds.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut uniq: Vec<(f64, V3)> = Vec::new();
        for d in ds {
            if uniq.last().map_or(true, |l| d.0 - l.0 >= 2.0) {
                uniq.push(d);
            }
        }
        let pick: Vec<(f64, V3)> = if uniq.len() <= MAX_CHAIN {
            uniq
        } else {
            (0..MAX_CHAIN).map(|i| uniq[(i * (uniq.len() - 1) + (MAX_CHAIN - 1) / 2) / (MAX_CHAIN - 1)]).collect()
        };
        let vc = |p: V3| (p.dot(r), p.dot(u));
        for (d, p) in pick {
            dims.push(Dim {
                a: to_px(vc(p0)),
                b: to_px(vc(p)),
                value_mm: d,
                label: label(d),
                side: if k == 0 { Side::Top } else { Side::Right },
                kind: DimKind::Chain,
            });
        }
    }
    dims
}

/// For each part seen in the id buffer, the visible pixel closest to the centroid of its pixels.
fn anchors(ids: &[i32], w: usize, h: usize) -> Vec<(usize, (f64, f64))> {
    let mut sum: BTreeMap<i32, (f64, f64, f64)> = BTreeMap::new();
    for y in 0..h {
        for x in 0..w {
            let id = ids[y * w + x];
            if id >= 0 {
                let e = sum.entry(id).or_insert((0.0, 0.0, 0.0));
                e.0 += x as f64;
                e.1 += y as f64;
                e.2 += 1.0;
            }
        }
    }
    let cent: BTreeMap<i32, (f64, f64)> = sum.iter().map(|(k, v)| (*k, (v.0 / v.2, v.1 / v.2))).collect();
    let mut best: BTreeMap<i32, (f64, usize, usize)> = BTreeMap::new();
    for y in 0..h {
        for x in 0..w {
            let id = ids[y * w + x];
            if id < 0 {
                continue;
            }
            let c = cent[&id];
            let d = (x as f64 - c.0).powi(2) + (y as f64 - c.1).powi(2);
            let e = best.entry(id).or_insert((f64::INFINITY, 0, 0));
            if d < e.0 {
                *e = (d, x, y);
            }
        }
    }
    best.into_iter().map(|(id, (_, x, y))| (id as usize, (x as f64 + 0.5, y as f64 + 0.5))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;
    use crate::mesh::Mesh;
    use crate::raster::tests::project_of;

    #[test]
    fn views_share_scale_and_measure() {
        let p = project_of(vec![
            Mesh::cuboid(v3(0.0, 0.0, 0.0), v3(200.0, 40.0, 60.0)),
            Mesh::cuboid(v3(20.0, 0.0, 60.0), v3(80.0, 40.0, 100.0)),
        ]);
        let mats = vec![M4::IDENTITY; 2];
        let views = principal_views(&p, &mats, &[], &[], 600, 400);
        assert_eq!(views.len(), 4);
        for v in &views {
            assert!((v.px_per_mm - views[0].px_per_mm).abs() < 1e-12);
        }
        // The scale is set by the view that is largest relative to its image (70 % fill).
        let s = views[0].px_per_mm;
        let fits: Vec<f64> = views.iter().map(|v| (v.extents_mm.0 * s / 420.0).max(v.extents_mm.1 * s / 280.0)).collect();
        assert!(fits.iter().all(|f| *f <= 1.0 + 1e-9) && fits.iter().any(|f| (*f - 1.0).abs() < 1e-9), "{fits:?}");
        let front = &views[0];
        assert!((front.extents_mm.0 - 200.0).abs() < 1e-4 && (front.extents_mm.1 - 100.0).abs() < 1e-4);
        let ov: Vec<&Dim> = front.dims.iter().filter(|d| d.kind == DimKind::Overall).collect();
        assert_eq!(ov.len(), 2);
        assert!((ov[0].value_mm - 200.0).abs() < 1e-4);
        assert!(((ov[0].b.0 - ov[0].a.0) - 200.0 * s).abs() < 1e-6);
        // The small block's 60 mm width shows up as a feature dimension.
        assert!(front.dims.iter().any(|d| d.kind == DimKind::Feature && (d.value_mm - 60.0).abs() < 1e-4));
        // Pixel extents of the silhouette agree with the vertex extents within a pixel.
        let (mut x0, mut x1) = (usize::MAX, 0);
        for y in 0..400 {
            for x in 0..600 {
                if front.ids[y * 600 + x] >= 0 {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                }
            }
        }
        assert!((((x1 + 1 - x0) as f64) - 200.0 * s).abs() <= 1.0, "{x0} {x1}");
        assert_eq!(front.anchors.len(), 2);
        assert!(views[3].dims.is_empty(), "no dimensions on the iso view");
        let (lo, hi) = measure_extent(&p, &mats, |pt| pt.name == "part1", V3::Z);
        assert!((lo - 60.0).abs() < 1e-4 && (hi - 100.0).abs() < 1e-4);
    }
}
