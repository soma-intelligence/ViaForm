//! Deterministic software renderer for technical line art.
//!
//! Every visible triangle is scan converted on a supersampled grid with an exact integer edge
//! test (watertight, top-left fill rule) into a 64 bit z-buffer that packs depth and triangle
//! index, so triangles can be rasterized in parallel with an atomic minimum. Lines are then found
//! in screen space from depth jumps (silhouettes), part id changes (part boundaries) and normal
//! creases, widened with a small exact distance transform, shaded over a light grey fill and box
//! filtered down to the output size.
//!
//! Parts whose fill alpha is below 1 are drawn in a second pass with their own z-buffer and laid
//! over the opaque pass only where they are in front, so internal parts show through translucent
//! shells (x-ray and ghosted views).

use crate::camera::{Camera, Projection};
use crate::image::Image;
use crate::math::{M4, V3};
use crate::model::Project;
use rayon::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Per-part drawing style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub visible: bool,
    /// Fill colour, straight RGBA in 0..1. Alpha below 1 draws the part ghosted (x-ray pass).
    pub fill: [f32; 4],
    /// Line colour, straight RGBA in 0..1.
    pub line: [f32; 4],
    /// Multiplies the silhouette and inner line widths.
    pub line_weight: f32,
    /// Free grouping tag for callers; the renderer does not use it.
    pub layer: u8,
}

impl Default for Style {
    fn default() -> Self {
        Style { visible: true, fill: [1.0, 1.0, 1.0, 1.0], line: [0.0, 0.0, 0.0, 1.0], line_weight: 1.0, layer: 0 }
    }
}

impl Style {
    pub const HIDDEN: Style = Style { visible: false, fill: [0.0; 4], line: [0.0; 4], line_weight: 0.0, layer: 0 };
    /// A translucent style for shells drawn over internal parts.
    pub fn ghost(alpha: f32) -> Style {
        Style { fill: [1.0, 1.0, 1.0, alpha], line: [0.0, 0.0, 0.0, 0.6], ..Style::default() }
    }
    /// The same style with another fill colour (alpha kept).
    pub fn tinted(mut self, rgb: [f32; 3]) -> Style {
        self.fill[0] = rgb[0];
        self.fill[1] = rgb[1];
        self.fill[2] = rgb[2];
        self
    }
}

/// Default styles: every part in `visible` (all when empty) drawn opaque, white fill, black lines.
pub fn default_styles(project: &Project, visible: &[bool]) -> Vec<Style> {
    (0..project.parts.len())
        .map(|i| if visible.get(i).copied().unwrap_or(true) { Style::default() } else { Style::HIDDEN })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shading {
    /// Uniform fill colour.
    Flat,
    /// Lambert from a fixed light in camera space, kept light (0.80 to 0.97 of the fill colour).
    Soft,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderOpts {
    /// Samples per output pixel along each axis.
    pub supersample: u32,
    /// Angle between neighbouring face normals above which a crease line is drawn.
    pub crease_deg: f32,
    pub shading: Shading,
    /// Width (output pixels) of silhouette lines against the background.
    pub silhouette_px: f32,
    /// Width (output pixels) of every other line.
    pub inner_line_px: f32,
    /// None keeps the background transparent.
    pub background: Option<[u8; 4]>,
    /// Opacity factor for the lines of ghosted (translucent) parts.
    pub ghost_line_alpha: f32,
}

impl Default for RenderOpts {
    fn default() -> Self {
        RenderOpts {
            supersample: 3,
            crease_deg: 35.0,
            shading: Shading::Soft,
            silhouette_px: 2.0,
            inner_line_px: 1.0,
            background: None,
            ghost_line_alpha: 0.35,
        }
    }
}

pub struct RenderOut {
    /// Output image, straight RGBA.
    pub image: Image,
    /// Part index per output pixel (front-most surface of either pass), -1 for none.
    pub ids: Vec<i32>,
    /// Depth per output pixel along the view direction, same convention as Camera::project
    /// (distance in front of the eye, mm). f32::INFINITY for none.
    pub depth: Vec<f32>,
}

// ---------------------------------------------------------------- projection

/// Camera reduced to what the rasterizer needs.
#[derive(Clone, Copy, Debug)]
struct Proj {
    r: V3,
    u: V3,
    f: V3,
    eye: V3,
    persp: bool,
    /// Ortho: pixels per mm. Persp: focal length in pixels.
    s: f64,
    cx: f64,
    cy: f64,
    /// Ortho only: subtracted from the depth before it is stored (keeps f32 precision).
    dbase: f64,
}

impl Proj {
    fn new(cam: &Camera, w: u32, h: u32) -> Proj {
        let (r, u, f) = cam.basis();
        let (wf, hf) = (w as f64, h as f64);
        let (persp, s) = match cam.projection {
            Projection::Ortho { width_mm } => (false, wf / width_mm),
            Projection::Persp { lens_mm } => (true, lens_mm / 36.0 * wf),
        };
        Proj { r, u, f, eye: cam.eye(), persp, s, cx: wf * 0.5, cy: hf * 0.5, dbase: 0.0 }
    }
    /// Pixel coordinates and absolute depth.
    #[allow(dead_code)]
    fn screen(&self, p: V3) -> (f64, f64, f64) {
        let d = p - self.eye;
        let (x, y, z) = (d.dot(self.r), d.dot(self.u), d.dot(self.f));
        if self.persp {
            let zz = z.max(1e-9);
            (self.cx + x / zz * self.s, self.cy - y / zz * self.s, z)
        } else {
            (self.cx + x * self.s, self.cy - y * self.s, z)
        }
    }
    /// Size of one pixel in mm at a stored depth.
    fn px_mm(&self, stored_depth: f32) -> f32 {
        if self.persp { (stored_depth as f64 / self.s) as f32 } else { (1.0 / self.s) as f32 }
    }
    fn abs_depth(&self, stored: f32) -> f32 {
        if self.persp { stored } else { (stored as f64 + self.dbase) as f32 }
    }
}

/// Affine map local -> (x, y, depth) for one part, in f32 for the inner loops. For a perspective
/// camera it gives camera space (right, up, forward) instead and the divide happens per vertex.
fn part_affine(pr: &Proj, m: &M4) -> [[f32; 4]; 3] {
    let lin = |a: V3| -> [f64; 3] { [m.dir(V3::X).dot(a), m.dir(V3::Y).dot(a), m.dir(V3::Z).dot(a)] };
    let t = m.trans() - pr.eye;
    let rows: [(V3, f64, f64); 3] = if pr.persp {
        [(pr.r, 1.0, 0.0), (pr.u, 1.0, 0.0), (pr.f, 1.0, 0.0)]
    } else {
        [(pr.r, pr.s, pr.cx), (pr.u, -pr.s, pr.cy), (pr.f, 1.0, -pr.dbase)]
    };
    let mut out = [[0f32; 4]; 3];
    for (k, (axis, sc, off)) in rows.iter().enumerate() {
        let l = lin(*axis);
        out[k] = [(l[0] * sc) as f32, (l[1] * sc) as f32, (l[2] * sc) as f32, (t.dot(*axis) * sc + off) as f32];
    }
    out
}

/// Visible part indices from styles (or a bool mask).
fn visible_parts(project: &Project, visible: &[bool]) -> Vec<usize> {
    (0..project.parts.len()).filter(|&i| visible.get(i).copied().unwrap_or(true)).collect()
}

/// Exact extents of the visible parts' vertices along three world directions:
/// [lo_a, hi_a, lo_b, hi_b, lo_c, hi_c]. None when nothing is visible.
pub fn view_extents(project: &Project, mats: &[M4], visible: &[bool], a: V3, b: V3, c: V3) -> Option<[f64; 6]> {
    let parts = visible_parts(project, visible);
    let ex = parts
        .par_iter()
        .map(|&pi| {
            let mesh = &project.meshes[project.parts[pi].mesh];
            let m = &mats[pi];
            let axes = [a, b, c];
            let mut rows = [[0f64; 4]; 3];
            for k in 0..3 {
                let ax = axes[k];
                rows[k] = [m.dir(V3::X).dot(ax), m.dir(V3::Y).dot(ax), m.dir(V3::Z).dot(ax), m.trans().dot(ax)];
            }
            mesh.positions
                .par_chunks(1 << 16)
                .map(|ch| {
                    let mut e = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
                    for p in ch {
                        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
                        for k in 0..3 {
                            let r = &rows[k];
                            let v = r[0] * x + r[1] * y + r[2] * z + r[3];
                            e[2 * k] = e[2 * k].min(v);
                            e[2 * k + 1] = e[2 * k + 1].max(v);
                        }
                    }
                    e
                })
                .reduce(|| [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY], merge6)
        })
        .reduce(|| [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY], merge6);
    if ex[0].is_finite() { Some(ex) } else { None }
}

fn merge6(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [a[0].min(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].max(b[3]), a[4].min(b[4]), a[5].max(b[5])]
}

/// An orthographic camera centred on the visible parts and scaled so they fill the image minus a
/// margin (fraction of the image on each side). `view_dir` points from the subject toward the
/// viewer; `aspect` is image width over height.
pub fn fit_ortho(project: &Project, mats: &[M4], visible: &[bool], view_dir: V3, up: V3, aspect: f64, margin: f64) -> Camera {
    let (r, u, f) = Camera::ortho(view_dir, up, V3::ZERO, 1.0).basis();
    let Some(e) = view_extents(project, mats, visible, r, u, f) else {
        return Camera::ortho(view_dir, up, V3::ZERO, 100.0);
    };
    let (ex, ey) = ((e[1] - e[0]).max(1e-6), (e[3] - e[2]).max(1e-6));
    let fill = (1.0 - 2.0 * margin).max(0.05);
    let width_mm = (ex.max(ey * aspect)) / fill;
    let centre = r * ((e[0] + e[1]) * 0.5) + u * ((e[2] + e[3]) * 0.5) + f * ((e[4] + e[5]) * 0.5);
    let mut cam = Camera::ortho(view_dir, up, centre, width_mm);
    // Keep the eye well in front of the deepest scene.
    let depth = e[5] - e[4];
    if depth > 5000.0 {
        cam.eye = (centre + view_dir.norm() * (depth * 2.0)).arr();
    }
    cam
}

// ---------------------------------------------------------------- rasterization

const EMPTY: u64 = u64::MAX;
const SUB: i64 = 256; // subpixel steps per pixel
const MAX_COORD: f32 = 4.0e6; // pixels; beyond this a triangle is skipped

/// One rendered pass on the supersampled grid.
struct Layer {
    w: usize,
    h: usize,
    keys: Vec<AtomicU64>,
    /// Part index per sample, -1 for background.
    part: Vec<i32>,
    /// Packed camera space normal (x, y, z as i8, bit 24 = valid), toward the viewer.
    nrm: Vec<u32>,
    /// Bit 0: line pixel, bit 1: silhouette against background.
    mask: Vec<u8>,
    /// Horizontal offset to the nearest line pixel in the row (127 = none within reach).
    hd_all: Vec<i8>,
    hd_sil: Vec<i8>,
}

impl Layer {
    #[inline]
    fn depth(&self, i: usize) -> f32 {
        let k = self.keys[i].load(Ordering::Relaxed);
        if k == EMPTY { f32::INFINITY } else { f32::from_bits((k >> 32) as u32) }
    }
}

#[inline]
fn raster_tri(buf: &[AtomicU64], w: i64, h: i64, v: &[[f32; 3]; 3], payload: u32, persp: bool) {
    for p in v {
        if !(p[0].abs() < MAX_COORD && p[1].abs() < MAX_COORD) || !(p[2] > 0.0) {
            return;
        }
    }
    let fx = |x: f32| (x as f64 * SUB as f64).round() as i64;
    let (a, mut b, mut c) = ((fx(v[0][0]), fx(v[0][1])), (fx(v[1][0]), fx(v[1][1])), (fx(v[2][0]), fx(v[2][1])));
    let (za, mut zb, mut zc) = (v[0][2], v[1][2], v[2][2]);
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area == 0 {
        return;
    }
    if area < 0 {
        std::mem::swap(&mut b, &mut c);
        std::mem::swap(&mut zb, &mut zc);
    }
    let half = SUB / 2;
    let minx = a.0.min(b.0).min(c.0);
    let maxx = a.0.max(b.0).max(c.0);
    let miny = a.1.min(b.1).min(c.1);
    let maxy = a.1.max(b.1).max(c.1);
    // Sample x*SUB + half inside [min, max].
    let x0 = (minx - half + SUB - 1).div_euclid(SUB).max(0);
    let x1 = (maxx - half).div_euclid(SUB).min(w - 1);
    let y0 = (miny - half + SUB - 1).div_euclid(SUB).max(0);
    let y1 = (maxy - half).div_euclid(SUB).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    // Edge e(p) = (q.x-p0.x)*(p.y-p0.y) - (q.y-p0.y)*(p.x-p0.x) for edge p0 -> q.
    let edge = |p0: (i64, i64), q: (i64, i64)| {
        let dx = q.0 - p0.0;
        let dy = q.1 - p0.1;
        let owns = dy > 0 || (dy == 0 && dx > 0);
        (dx, dy, p0, if owns { 0i64 } else { -1i64 })
    };
    let es = [edge(b, c), edge(c, a), edge(a, b)];
    let sx = x0 * SUB + half;
    let sy = y0 * SUB + half;
    let mut row = [0i64; 3];
    let mut stepx = [0i64; 3];
    let mut stepy = [0i64; 3];
    for k in 0..3 {
        let (dx, dy, p0, bias) = es[k];
        row[k] = dx * (sy - p0.1) - dy * (sx - p0.0) + bias;
        stepx[k] = -dy * SUB;
        stepy[k] = dx * SUB;
    }
    // Depth plane (1/z for perspective) in pixel units.
    let (ia, ib, ic) = if persp { (1.0 / za, 1.0 / zb, 1.0 / zc) } else { (za, zb, zc) };
    let s = 1.0 / SUB as f64;
    let (ax, ay) = (a.0 as f64 * s, a.1 as f64 * s);
    let (bx, by) = (b.0 as f64 * s - ax, b.1 as f64 * s - ay);
    let (cx, cy) = (c.0 as f64 * s - ax, c.1 as f64 * s - ay);
    let ar = bx * cy - by * cx;
    let (db, dc) = ((ib - ia) as f64, (ic - ia) as f64);
    let dzdx = ((db * cy - dc * by) / ar) as f32;
    let dzdy = ((dc * bx - db * cx) / ar) as f32;
    let zlo = ia.min(ib).min(ic);
    let zhi = ia.max(ib).max(ic);
    let z_row0 = ia + dzdx * ((x0 as f64 + 0.5 - ax) as f32) + dzdy * ((y0 as f64 + 0.5 - ay) as f32);
    let wu = w as usize;
    for y in y0..=y1 {
        let mut e = row;
        let zr = z_row0 + dzdy * (y - y0) as f32;
        let base = y as usize * wu;
        for x in x0..=x1 {
            if (e[0] | e[1] | e[2]) >= 0 {
                let mut z = (zr + dzdx * (x - x0) as f32).clamp(zlo, zhi);
                if persp {
                    z = 1.0 / z;
                }
                let key = ((z.to_bits() as u64) << 32) | payload as u64;
                let cell = &buf[base + x as usize];
                if key < cell.load(Ordering::Relaxed) {
                    cell.fetch_min(key, Ordering::Relaxed);
                }
            }
            e[0] += stepx[0];
            e[1] += stepx[1];
            e[2] += stepx[2];
        }
        row[0] += stepy[0];
        row[1] += stepy[1];
        row[2] += stepy[2];
    }
}

fn pack_normal(n: [f32; 3]) -> u32 {
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if !(l > 0.0) {
        return 0;
    }
    let mut v = [n[0] / l, n[1] / l, n[2] / l];
    if v[2] < 0.0 {
        v = [-v[0], -v[1], -v[2]];
    }
    let q = |x: f32| ((x * 127.0).round() as i32).clamp(-127, 127) as i8 as u8 as u32;
    q(v[0]) | (q(v[1]) << 8) | (q(v[2]) << 16) | (1 << 24)
}

#[inline]
fn unpack_normal(p: u32) -> Option<[f32; 3]> {
    if p & (1 << 24) == 0 {
        return None;
    }
    let g = |s: u32| ((p >> s) & 0xff) as u8 as i8 as f32 / 127.0;
    Some([g(0), g(8), g(16)])
}

/// Rasterizes the given parts into a fresh layer and decodes part ids and normals.
fn render_layer(project: &Project, mats: &[M4], parts: &[usize], pr: &Proj, w: usize, h: usize) -> Layer {
    let n = w * h;
    let keys: Vec<AtomicU64> = (0..n).into_par_iter().map(|_| AtomicU64::new(EMPTY)).collect();
    // Triangle index offsets so a payload maps back to (part, triangle).
    let mut offsets = Vec::with_capacity(parts.len() + 1);
    let mut acc: u64 = 0;
    for &pi in parts {
        offsets.push(acc as u32);
        acc += project.meshes[project.parts[pi].mesh].triangles.len() as u64;
    }
    assert!(acc < u32::MAX as u64, "too many triangles for one render pass");
    let affines: Vec<[[f32; 4]; 3]> = parts.iter().map(|&pi| part_affine(pr, &mats[pi])).collect();
    let persp = pr.persp;
    let (pcx, pcy, ps) = (pr.cx as f32, pr.cy as f32, pr.s as f32);
    // Screen positions per part.
    let screens: Vec<Vec<[f32; 3]>> = parts
        .par_iter()
        .zip(affines.par_iter())
        .map(|(&pi, af)| {
            let mesh = &project.meshes[project.parts[pi].mesh];
            let mut out = vec![[0f32; 3]; mesh.positions.len()];
            out.par_chunks_mut(1 << 15).zip(mesh.positions.par_chunks(1 << 15)).for_each(|(o, src)| {
                for (d, p) in o.iter_mut().zip(src) {
                    let t = |r: &[f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
                    let (x, y, z) = (t(&af[0]), t(&af[1]), t(&af[2]));
                    *d = if persp {
                        let zz = z.max(1e-6);
                        [pcx + x / zz * ps, pcy - y / zz * ps, z]
                    } else {
                        [x, y, z]
                    };
                }
            });
            out
        })
        .collect();
    // Work items of bounded size over all parts.
    const CHUNK: usize = 8192;
    let mut items: Vec<(usize, usize, usize)> = Vec::new();
    for (li, &pi) in parts.iter().enumerate() {
        let nt = project.meshes[project.parts[pi].mesh].triangles.len();
        let mut s = 0;
        while s < nt {
            items.push((li, s, (s + CHUNK).min(nt)));
            s += CHUNK;
        }
    }
    let (wi, hi) = (w as i64, h as i64);
    items.par_iter().for_each(|&(li, s, e)| {
        let tris = &project.meshes[project.parts[parts[li]].mesh].triangles;
        let sc = &screens[li];
        let off = offsets[li];
        for t in s..e {
            let tri = tris[t];
            let v = [sc[tri[0] as usize], sc[tri[1] as usize], sc[tri[2] as usize]];
            raster_tri(&keys, wi, hi, &v, off + t as u32, persp);
        }
    });
    drop(screens);
    // Camera space rotation per part for normals: rows r, u, -f times the part's linear map.
    let rots: Vec<[[f32; 3]; 3]> = parts
        .iter()
        .map(|&pi| {
            let m = &mats[pi];
            let row = |a: V3| [m.dir(V3::X).dot(a) as f32, m.dir(V3::Y).dot(a) as f32, m.dir(V3::Z).dot(a) as f32];
            [row(pr.r), row(pr.u), row(-pr.f)]
        })
        .collect();
    let mut part = vec![-1i32; n];
    let mut nrm = vec![0u32; n];
    part.par_chunks_mut(w).zip(nrm.par_chunks_mut(w)).enumerate().for_each(|(y, (prow, nrow))| {
        for x in 0..w {
            let k = keys[y * w + x].load(Ordering::Relaxed);
            if k == EMPTY {
                continue;
            }
            let pl = (k & 0xffff_ffff) as u32;
            let li = offsets.partition_point(|&o| o <= pl) - 1;
            let pi = parts[li];
            let mesh = &project.meshes[project.parts[pi].mesh];
            let tri = mesh.triangles[(pl - offsets[li]) as usize];
            let (a, b, c) = (mesh.positions[tri[0] as usize], mesh.positions[tri[1] as usize], mesh.positions[tri[2] as usize]);
            let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let nl = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let r = &rots[li];
            let nc = [
                r[0][0] * nl[0] + r[0][1] * nl[1] + r[0][2] * nl[2],
                r[1][0] * nl[0] + r[1][1] * nl[1] + r[1][2] * nl[2],
                r[2][0] * nl[0] + r[2][1] * nl[1] + r[2][2] * nl[2],
            ];
            prow[x] = pi as i32;
            nrow[x] = pack_normal(nc);
        }
    });
    Layer { w, h, keys, part, nrm, mask: Vec::new(), hd_all: Vec::new(), hd_sil: Vec::new() }
}

/// Marks line pixels: depth jumps, part changes and creases. Only the nearer pixel of a pair is
/// marked so lines sit on the front object's outline.
fn find_edges(l: &mut Layer, pr: &Proj, crease_deg: f32) {
    let (w, h) = (l.w, l.h);
    let cos_c = crease_deg.to_radians().cos();
    let mut mask = vec![0u8; w * h];
    {
        let l = &*l;
        mask.par_chunks_mut(w).enumerate().for_each(|(y, mrow)| {
            for x in 0..w {
                let i = y * w + x;
                let p = l.part[i];
                if p < 0 {
                    continue;
                }
                let dp = l.depth(i);
                let np = unpack_normal(l.nrm[i]);
                let pxmm = pr.px_mm(dp);
                let mut m = 0u8;
                // (dx, dy, check crease)
                let nb: [(i64, i64, bool); 4] = [(1, 0, true), (0, 1, true), (-1, 0, false), (0, -1, false)];
                for (dx, dy, crease) in nb {
                    let (qx, qy) = (x as i64 + dx, y as i64 + dy);
                    if qx < 0 || qy < 0 || qx >= w as i64 || qy >= h as i64 {
                        continue;
                    }
                    let j = qy as usize * w + qx as usize;
                    let q = l.part[j];
                    if q < 0 {
                        m |= 3;
                        continue;
                    }
                    let dq = l.depth(j);
                    let nq = unpack_normal(l.nrm[j]);
                    let slope = |n: Option<[f32; 3]>| match n {
                        Some(n) => {
                            let t = if dx != 0 { n[0].abs() } else { n[1].abs() };
                            (t / n[2].max(0.02)).min(40.0)
                        }
                        None => 40.0,
                    };
                    let tol = pxmm * (1.0 + 2.0 * slope(np).max(slope(nq)));
                    let nearer = dp < dq || (dp == dq && p > q);
                    if (dq - dp).abs() > tol {
                        if nearer {
                            m |= 1;
                        }
                    } else if p != q {
                        if nearer {
                            m |= 1;
                        }
                    } else if crease {
                        if let (Some(a), Some(b)) = (np, nq) {
                            if a[0] * b[0] + a[1] * b[1] + a[2] * b[2] < cos_c {
                                m |= 1;
                            }
                        }
                    }
                }
                mrow[x] = m;
            }
        });
    }
    // Speckle filter: a real line is a chain, so a line pixel with fewer than three line
    // pixels in its 5 x 5 neighbourhood (itself included) is noise from tessellation.
    let mut clean = mask.clone();
    clean.par_chunks_mut(w).enumerate().for_each(|(y, crow)| {
        for x in 0..w {
            if mask[y * w + x] & 1 == 0 {
                continue;
            }
            let mut n = 0;
            for yy in y.saturating_sub(2)..=(y + 2).min(h - 1) {
                for xx in x.saturating_sub(2)..=(x + 2).min(w - 1) {
                    n += (mask[yy * w + xx] & 1) as u32;
                }
            }
            if n < 3 {
                crow[x] = 0;
            }
        }
    });
    l.mask = clean;
}

/// Per row, signed horizontal offset to the nearest line pixel within `reach`.
fn row_distances(l: &mut Layer, reach: i32) {
    let w = l.w;
    let mut hd_all = vec![127i8; w * l.h];
    let mut hd_sil = vec![127i8; w * l.h];
    let mask = &l.mask;
    let fill = |out: &mut [i8], mrow: &[u8], bit: u8| {
        let mut last: i64 = -1_000_000;
        for x in 0..w {
            if mrow[x] & bit != 0 {
                last = x as i64;
            }
            let d = x as i64 - last;
            if d <= reach as i64 {
                out[x] = -(d as i8);
            }
        }
        let mut next: i64 = 1_000_000;
        for x in (0..w).rev() {
            if mrow[x] & bit != 0 {
                next = x as i64;
            }
            let d = next - x as i64;
            if d <= reach as i64 && (out[x] == 127 || d < (out[x] as i64).abs()) {
                out[x] = d as i8;
            }
        }
    };
    hd_all.par_chunks_mut(w).zip(hd_sil.par_chunks_mut(w)).enumerate().for_each(|(y, (a, s))| {
        let mrow = &mask[y * w..(y + 1) * w];
        fill(a, mrow, 1);
        fill(s, mrow, 2);
    });
    l.hd_all = hd_all;
    l.hd_sil = hd_sil;
}

/// Nearest line pixel (squared distance, index) around sample (x, y).
#[inline]
fn nearest(hd: &[i8], w: usize, h: usize, x: usize, y: usize, reach: i32) -> Option<(i32, usize)> {
    let mut best: Option<(i32, usize)> = None;
    let y0 = (y as i64 - reach as i64).max(0) as usize;
    let y1 = (y + reach as usize).min(h - 1);
    for yy in y0..=y1 {
        let dx = hd[yy * w + x];
        if dx == 127 {
            continue;
        }
        let dy = yy as i32 - y as i32;
        let d2 = dx as i32 * dx as i32 + dy * dy;
        if best.map_or(true, |b| d2 < b.0) {
            best = Some((d2, yy * w + (x as i64 + dx as i64) as usize));
        }
    }
    best
}

struct ShadeCtx<'a> {
    styles: &'a [Style],
    r_sil: f32,
    r_in: f32,
    reach: i32,
    shading: Shading,
    line_alpha: f32,
}

/// Premultiplied colour and depth of one sample of a layer.
#[inline]
fn sample(l: &Layer, c: &ShadeCtx, x: usize, y: usize) -> ([f32; 4], f32) {
    let i = y * l.w + x;
    let p = l.part[i];
    let mut col = [0f32; 4];
    let mut depth = f32::INFINITY;
    if p >= 0 {
        let st = &c.styles[p as usize];
        let shade = match (c.shading, unpack_normal(l.nrm[i])) {
            (Shading::Soft, Some(n)) => {
                // Light from the upper left, toward the viewer.
                let lt = [-0.38f32, 0.55, 0.743];
                0.80 + 0.17 * (n[0] * lt[0] + n[1] * lt[1] + n[2] * lt[2]).max(0.0)
            }
            (Shading::Soft, None) => 0.9,
            (Shading::Flat, _) => 1.0,
        };
        let a = st.fill[3];
        col = [st.fill[0] * shade * a, st.fill[1] * shade * a, st.fill[2] * shade * a, a];
        depth = l.depth(i);
    }
    // Line coverage: silhouette first (wider), then any line.
    let mut line: Option<(usize, f32)> = None;
    if let Some((d2, e)) = nearest(&l.hd_sil, l.w, l.h, x, y, c.reach) {
        let st = &c.styles[l.part[e] as usize];
        let r = c.r_sil * st.line_weight;
        if (d2 as f32) <= r * r {
            line = Some((e, st.line[3]));
        }
    }
    if line.is_none() {
        if let Some((d2, e)) = nearest(&l.hd_all, l.w, l.h, x, y, c.reach) {
            let st = &c.styles[l.part[e] as usize];
            let r = c.r_in * st.line_weight;
            if (d2 as f32) <= r * r {
                line = Some((e, st.line[3]));
            }
        }
    }
    if let Some((e, la)) = line {
        let st = &c.styles[l.part[e] as usize];
        let la = la * c.line_alpha;
        let k = 1.0 - la;
        col = [st.line[0] * la + col[0] * k, st.line[1] * la + col[1] * k, st.line[2] * la + col[2] * k, la + col[3] * k];
        depth = depth.min(l.depth(e));
    }
    (col, depth)
}

/// Renders the parts with their styles. `styles` is indexed by part; parts without a style or
/// with `visible == false` are skipped.
pub fn render(project: &Project, mats: &[M4], styles: &[Style], cam: &Camera, width: u32, height: u32, opts: &RenderOpts) -> RenderOut {
    let ss = opts.supersample.max(1) as usize;
    let (ow, oh) = (width as usize, height as usize);
    let (w, h) = (ow * ss, oh * ss);
    let mut pr = Proj::new(cam, (ow * ss) as u32, (oh * ss) as u32);
    let mut opaque = Vec::new();
    let mut ghost = Vec::new();
    for (i, st) in styles.iter().enumerate().take(project.parts.len()) {
        if !st.visible {
            continue;
        }
        if st.fill[3] < 0.999 { ghost.push(i) } else { opaque.push(i) }
    }
    if !pr.persp {
        let vis: Vec<bool> = (0..project.parts.len()).map(|i| styles.get(i).is_some_and(|s| s.visible)).collect();
        if let Some(e) = view_extents(project, mats, &vis, pr.r, pr.u, pr.f) {
            pr.dbase = e[4] - 1.0;
        }
    }
    let max_w = styles.iter().filter(|s| s.visible).map(|s| s.line_weight).fold(1.0f32, f32::max);
    let r_sil = opts.silhouette_px * ss as f32 * 0.5;
    let r_in = opts.inner_line_px * ss as f32 * 0.5;
    let reach = ((r_sil.max(r_in) * max_w).ceil() as i32).clamp(1, 60);
    let build = |parts: &[usize]| -> Option<Layer> {
        if parts.is_empty() {
            return None;
        }
        let mut l = render_layer(project, mats, parts, &pr, w, h);
        find_edges(&mut l, &pr, opts.crease_deg);
        row_distances(&mut l, reach);
        Some(l)
    };
    let la = build(&opaque);
    let lb = build(&ghost);
    let ca = ShadeCtx { styles, r_sil, r_in, reach, shading: opts.shading, line_alpha: 1.0 };
    let cb = ShadeCtx { line_alpha: opts.ghost_line_alpha, ..ShadeCtx { styles, r_sil, r_in, reach, shading: opts.shading, line_alpha: 1.0 } };
    let mut rgba = vec![0u8; ow * oh * 4];
    let mut ids = vec![-1i32; ow * oh];
    let mut depth = vec![f32::INFINITY; ow * oh];
    let inv_n = 1.0 / (ss * ss) as f32;
    let bg = opts.background;
    rgba.par_chunks_mut(ow * 4)
        .zip(ids.par_chunks_mut(ow))
        .zip(depth.par_chunks_mut(ow))
        .enumerate()
        .for_each(|(oy, ((row, idrow), drow))| {
            for ox in 0..ow {
                let mut acc = [0f32; 4];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let (x, y) = (ox * ss + sx, oy * ss + sy);
                        let (a, da) = match &la {
                            Some(l) => sample(l, &ca, x, y),
                            None => ([0.0; 4], f32::INFINITY),
                        };
                        let c = match &lb {
                            Some(l) => {
                                let (b, db) = sample(l, &cb, x, y);
                                if db < da {
                                    let k = 1.0 - b[3];
                                    [b[0] + a[0] * k, b[1] + a[1] * k, b[2] + a[2] * k, b[3] + a[3] * k]
                                } else {
                                    a
                                }
                            }
                            None => a,
                        };
                        for k in 0..4 {
                            acc[k] += c[k];
                        }
                    }
                }
                let mut px = [0f32; 4];
                let al = acc[3] * inv_n;
                if acc[3] > 0.0 {
                    px = [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3], al];
                }
                if let Some(b) = bg {
                    let ba = b[3] as f32 / 255.0;
                    let oa = px[3] + ba * (1.0 - px[3]);
                    if oa > 0.0 {
                        for k in 0..3 {
                            px[k] = (px[k] * px[3] + b[k] as f32 / 255.0 * ba * (1.0 - px[3])) / oa;
                        }
                    }
                    px[3] = oa;
                }
                let o = ox * 4;
                for k in 0..4 {
                    row[o + k] = (px[k] * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                // Id and depth from the centre sample, front-most of both passes.
                let (cx, cy) = (ox * ss + ss / 2, oy * ss + ss / 2);
                let i = cy * w + cx;
                let mut best = (f32::INFINITY, -1i32);
                for l in [&la, &lb].into_iter().flatten() {
                    if l.part[i] >= 0 {
                        let d = l.depth(i);
                        if d < best.0 {
                            best = (d, l.part[i]);
                        }
                    }
                }
                idrow[ox] = best.1;
                drow[ox] = if best.1 >= 0 { pr.abs_depth(best.0) } else { f32::INFINITY };
            }
        });
    RenderOut { image: Image { w: width, h: height, rgba }, ids, depth }
}

// ---------------------------------------------------------------- overlays

/// Draws an anti-aliased polyline (round joins and caps) over an image rendered with `cam`.
/// With `depth_test = Some((depth, tol))` (the RenderOut depth of the same camera and size),
/// pieces behind a surface by more than `tol` mm are not drawn.
pub fn draw_polyline3d(img: &mut Image, cam: &Camera, pts: &[V3], width_px: f64, rgba: [u8; 4], depth_test: Option<(&[f32], f32)>) {
    if pts.is_empty() || img.w == 0 || img.h == 0 {
        return;
    }
    let (w, h) = (img.w as i64, img.h as i64);
    let sp: Vec<(f64, f64, f64)> = pts.iter().map(|p| cam.project(*p, img.w, img.h)).collect();
    let hw = width_px.max(0.1) * 0.5;
    let pad = hw + 1.5;
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in &sp {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    let bx0 = ((x0 - pad).floor() as i64).max(0);
    let by0 = ((y0 - pad).floor() as i64).max(0);
    let bx1 = ((x1 + pad).ceil() as i64).min(w - 1);
    let by1 = ((y1 + pad).ceil() as i64).min(h - 1);
    if bx0 > bx1 || by0 > by1 {
        return;
    }
    let bw = (bx1 - bx0 + 1) as usize;
    let bh = (by1 - by0 + 1) as usize;
    let mut cov = vec![0f32; bw * bh];
    let segs: Vec<((f64, f64, f64), (f64, f64, f64))> =
        if sp.len() == 1 { vec![(sp[0], sp[0])] } else { sp.windows(2).map(|s| (s[0], s[1])).collect() };
    for (a, b) in segs {
        let sx0 = ((a.0.min(b.0) - pad).floor() as i64).max(bx0);
        let sy0 = ((a.1.min(b.1) - pad).floor() as i64).max(by0);
        let sx1 = ((a.0.max(b.0) + pad).ceil() as i64).min(bx1);
        let sy1 = ((a.1.max(b.1) + pad).ceil() as i64).min(by1);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        for y in sy0..=sy1 {
            for x in sx0..=sx1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let t = if l2 > 0.0 { (((px - a.0) * dx + (py - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let (qx, qy) = (a.0 + dx * t - px, a.1 + dy * t - py);
                let d = (qx * qx + qy * qy).sqrt();
                let c = (hw + 0.5 - d).clamp(0.0, 1.0) as f32;
                if c <= 0.0 {
                    continue;
                }
                if let Some((db, tol)) = depth_test {
                    let z = a.2 + (b.2 - a.2) * t;
                    if let Some(&s) = db.get((y * w + x) as usize) {
                        if s.is_finite() && (z as f32) > s + tol {
                            continue;
                        }
                    }
                }
                let k = (y - by0) as usize * bw + (x - bx0) as usize;
                cov[k] = cov[k].max(c);
            }
        }
    }
    for y in 0..bh {
        for x in 0..bw {
            let c = cov[y * bw + x];
            if c > 0.0 {
                let a = (rgba[3] as f32 * c).round() as u8;
                img.blend(bx0 as u32 + x as u32, by0 as u32 + y as u32, [rgba[0], rgba[1], rgba[2], a]);
            }
        }
    }
}

/// Multi-exposure composite: frames laid over each other in order (later on top), each with
/// its opacity (1 when missing). All frames must share the first frame's size.
pub fn ghost_stack(frames: &[Image], opacities: &[f32]) -> Image {
    let Some(f0) = frames.first() else { return Image::default() };
    let (w, h) = (f0.w as usize, f0.h as usize);
    let mut acc = vec![0f32; w * h * 4]; // premultiplied
    for (k, f) in frames.iter().enumerate() {
        if f.w as usize != w || f.h as usize != h {
            continue;
        }
        let op = opacities.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        acc.par_chunks_mut(4).zip(f.rgba.par_chunks(4)).for_each(|(d, s)| {
            let a = s[3] as f32 / 255.0 * op;
            if a <= 0.0 {
                return;
            }
            let k = 1.0 - a;
            for c in 0..3 {
                d[c] = s[c] as f32 / 255.0 * a + d[c] * k;
            }
            d[3] = a + d[3] * k;
        });
    }
    let rgba: Vec<u8> = acc
        .par_chunks(4)
        .flat_map_iter(|d| {
            let a = d[3];
            let c = |v: f32| if a > 0.0 { (v / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
            [c(d[0]), c(d[1]), c(d[2]), (a * 255.0).round().clamp(0.0, 255.0) as u8]
        })
        .collect();
    Image { w: w as u32, h: h as u32, rgba }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::math::v3;
    use crate::mesh::Mesh;
    use crate::model::{Part, PartClass};

    pub(crate) fn part(name: &str, mesh: usize, link: &str) -> Part {
        Part {
            name: name.into(),
            mesh,
            home: M4::IDENTITY,
            link: link.into(),
            material: "PLA".into(),
            class: PartClass::classify(name, "PLA"),
            color: [0.8, 0.8, 0.8, 1.0],
            part_no: None,
            mass_g: None,
            print_pose: None,
            file: None,
        }
    }

    pub(crate) fn project_of(meshes: Vec<Mesh>) -> Project {
        let mut p = Project::default();
        p.links = vec!["base".into()];
        for (i, m) in meshes.into_iter().enumerate() {
            p.meshes.push(m);
            p.parts.push(part(&format!("part{i}"), i, "base"));
        }
        p
    }

    fn extents(ids: &[i32], w: usize, h: usize, id: i32) -> (usize, usize, usize, usize) {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if ids[y * w + x] == id {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        (x0, y0, x1, y1)
    }

    #[test]
    fn cube_ortho_extents() {
        let p = project_of(vec![Mesh::cuboid(v3(-50.0, -30.0, -20.0), v3(50.0, 30.0, 20.0))]);
        let mats = vec![M4::IDENTITY];
        let cam = Camera::ortho(v3(0.0, 0.0, 1.0), V3::Y, V3::ZERO, 200.0);
        let out = render(&p, &mats, &default_styles(&p, &[]), &cam, 400, 300, &RenderOpts::default());
        let (x0, y0, x1, y1) = extents(&out.ids, 400, 300, 0);
        // 2 px per mm: x from 100 to 300, y from 90 to 210 (pixel centres inside).
        assert!((x0 as i64 - 100).abs() <= 1 && (x1 as i64 - 299).abs() <= 1, "{x0} {x1}");
        assert!((y0 as i64 - 90).abs() <= 1 && (y1 as i64 - 209).abs() <= 1, "{y0} {y1}");
        // Depth of the top face: eye at 10000 above the centre, face at z = 20.
        let d = out.depth[150 * 400 + 200];
        assert!((d - 9980.0).abs() < 0.05, "{d}");
        // Silhouette is dark, the inside light, outside transparent.
        let px = out.image.get(100, 150);
        assert!(px[0] < 90 && px[3] > 200, "{px:?}");
        let inside = out.image.get(200, 150);
        assert!(inside[0] > 190 && inside[3] == 255, "{inside:?}");
        assert_eq!(out.image.get(20, 20)[3], 0);
        // fit_ortho frames the same cube.
        let cam2 = fit_ortho(&p, &mats, &[], V3::Z, V3::Y, 400.0 / 300.0, 0.1);
        let out2 = render(&p, &mats, &default_styles(&p, &[]), &cam2, 400, 300, &RenderOpts { supersample: 1, ..Default::default() });
        let (a0, _, a1, _) = extents(&out2.ids, 400, 300, 0);
        assert!((a1 - a0) as i64 >= 315 && (a1 - a0) as i64 <= 321, "{a0} {a1}");
    }

    #[test]
    fn ghost_shows_inner_part() {
        let p = project_of(vec![
            Mesh::cuboid(v3(-50.0, -50.0, -50.0), v3(50.0, 50.0, 50.0)),
            Mesh::cuboid(v3(-10.0, -10.0, -10.0), v3(10.0, 10.0, 10.0)),
        ]);
        let mats = vec![M4::IDENTITY; 2];
        let mut st = default_styles(&p, &[]);
        st[0] = Style::ghost(0.3);
        st[1] = Style::default().tinted([0.9, 0.2, 0.1]);
        let cam = Camera::ortho(V3::Z, V3::Y, V3::ZERO, 200.0);
        let out = render(&p, &mats, &st, &cam, 200, 200, &RenderOpts::default());
        let c = out.image.get(100, 100);
        assert!(c[0] > c[1] + 60, "inner red part should show through: {c:?}");
        assert_eq!(out.ids[100 * 200 + 100], 0, "front-most id is the shell");
    }

    #[test]
    fn polyline_and_stack() {
        let mut img = Image::new(50, 50, [255, 255, 255, 255]);
        let cam = Camera::ortho(V3::Z, V3::Y, V3::ZERO, 50.0);
        draw_polyline3d(&mut img, &cam, &[v3(-20.0, 0.0, 0.0), v3(20.0, 0.0, 0.0)], 3.0, [0, 0, 0, 255], None);
        assert!(img.get(25, 25)[0] < 30);
        assert!(img.get(25, 10)[0] > 250);
        let a = Image::new(4, 4, [255, 0, 0, 255]);
        let b = Image::new(4, 4, [0, 0, 255, 255]);
        let s = ghost_stack(&[a, b], &[1.0, 0.5]);
        let c = s.get(1, 1);
        assert!((c[0] as i32 - 128).abs() <= 2 && (c[2] as i32 - 128).abs() <= 2 && c[3] == 255, "{c:?}");
    }
}
