//! Measurements before and after smoothing, for the judges: volume, mass, area, thinnest wall,
//! triangle quality, watertightness, and the gap between the raw and the smoothed surface.

use serde::{Deserialize, Serialize};

use crate::mesh::{Mesh, Topology, cross, dot, norm, normalize, scale, sub, tri_area};

/// Share of the surface (by area) allowed under the reported thinnest wall: the wall 99 % of
/// the sampled surface reaches, as `generative::solid::MeshChecks::min_wall_mm`.
pub const WALL_PERCENTILE: f64 = 0.01;
/// Triangles under this quality are poor.
pub const POOR_QUALITY: f64 = 0.3;
/// Most triangles cast for the wall measurement; larger meshes are sampled evenly.
const WALL_SAMPLES: usize = 200_000;
/// Most buckets in a triangle index.
const MAX_CELLS: f64 = 2_000_000.0;

/// Triangle shape: `4√3·area / (sum of squared edges)`, 1 for equilateral, 0 for a sliver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Quality {
    pub min: f64,
    pub mean: f64,
    /// Share of triangles under [`POOR_QUALITY`].
    pub poor_share: f64,
}

/// One mesh, measured.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    pub vertices: usize,
    pub triangles: usize,
    pub volume_mm3: f64,
    pub mass_g: f64,
    pub area_mm2: f64,
    /// Wall thickness 99 % of the surface reaches (inward ray from each triangle), mm.
    pub min_thickness_mm: Option<f64>,
    /// Thinnest single ray, mm.
    pub min_thickness_abs_mm: Option<f64>,
    pub quality: Quality,
    pub topology: Topology,
    pub bounds_min: [f64; 3],
    pub bounds_max: [f64; 3],
}

/// What smoothing cost, raw to smoothed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    /// (after - before) / before, percent.
    pub volume_change_pct: f64,
    pub mass_change_g: f64,
    pub area_change_pct: f64,
    /// Largest distance from a vertex of either surface to the other surface (symmetric
    /// Hausdorff over the vertices), mm. Level 2 measures from the cleaned solid (islands
    /// dropped, pinholes filled; see `Cleanup`), level 1 from the raw mesh.
    pub max_deviation_mm: f64,
    /// Mean of those distances, mm.
    pub mean_deviation_mm: f64,
    /// After minus before, mm.
    pub min_thickness_change_mm: Option<f64>,
    /// The smoothed mesh is watertight.
    pub watertight: bool,
}

/// Measures `mesh` for a material of `density_g_mm3`.
pub fn metrics(mesh: &Mesh, density_g_mm3: f64) -> Metrics {
    let volume = mesh.volume();
    let (lo, hi) = mesh.bounds();
    let (wall, wall_abs) = thickness(mesh);
    Metrics {
        vertices: mesh.positions.len(),
        triangles: mesh.triangles.len(),
        volume_mm3: volume,
        mass_g: volume * density_g_mm3,
        area_mm2: mesh.area(),
        min_thickness_mm: wall,
        min_thickness_abs_mm: wall_abs,
        quality: quality(mesh),
        topology: mesh.topology(),
        bounds_min: lo,
        bounds_max: hi,
    }
}

/// The cost of going from `before` to `after`; the deviation is measured from `reference` (the
/// raw mesh, or at level 2 the cleaned solid's surface) to `smoothed`.
pub fn cost(reference: &Mesh, smoothed: &Mesh, before: &Metrics, after: &Metrics) -> Cost {
    let pct = |a: f64, b: f64| if b.abs() > 0.0 { 100.0 * (a - b) / b.abs() } else { 0.0 };
    let (max_dev, mean_dev) = deviation(reference, smoothed);
    Cost {
        volume_change_pct: pct(after.volume_mm3, before.volume_mm3),
        mass_change_g: after.mass_g - before.mass_g,
        area_change_pct: pct(after.area_mm2, before.area_mm2),
        max_deviation_mm: max_dev,
        mean_deviation_mm: mean_dev,
        min_thickness_change_mm: match (after.min_thickness_mm, before.min_thickness_mm) {
            (Some(a), Some(b)) => Some(a - b),
            _ => None,
        },
        watertight: after.topology.watertight,
    }
}

pub fn quality(mesh: &Mesh) -> Quality {
    if mesh.triangles.is_empty() {
        return Quality::default();
    }
    let mut min = f64::INFINITY;
    let mut sum = 0.0;
    let mut poor = 0;
    for t in 0..mesh.triangles.len() {
        let [a, b, c] = mesh.tri(t);
        let l2 = dot(sub(b, a), sub(b, a)) + dot(sub(c, b), sub(c, b)) + dot(sub(a, c), sub(a, c));
        let q = if l2 > 0.0 { (4.0 * 3f64.sqrt() * tri_area([a, b, c]) / l2).min(1.0) } else { 0.0 };
        min = min.min(q);
        sum += q;
        if q < POOR_QUALITY {
            poor += 1;
        }
    }
    let n = mesh.triangles.len() as f64;
    Quality { min, mean: sum / n, poor_share: poor as f64 / n }
}

/// Wall thickness per triangle: from the triangle's centre, a ray into the material along the
/// inward normal to the first surface it meets, mm. `None` for a triangle with no area, a ray
/// that never came back, or a triangle skipped on a mesh over 200 000 triangles (sampled evenly).
pub fn wall_map(mesh: &Mesh) -> Vec<Option<f64>> {
    let n = mesh.triangles.len();
    let mut out = vec![None; n];
    if n == 0 {
        return out;
    }
    let index = TriIndex::new(mesh);
    let eps = 1e-7 * index.diag.max(1e-9);
    let stride = n.div_ceil(WALL_SAMPLES).max(1);
    for t in (0..n).step_by(stride) {
        let [a, b, c] = mesh.tri(t);
        let f = cross(sub(b, a), sub(c, a));
        if norm(f) <= 0.0 {
            continue;
        }
        let dir = scale(normalize(f), -1.0);
        let origin: [f64; 3] = std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0 + dir[k] * eps);
        out[t] = index.ray(origin, dir, 2.0 * index.diag + 1.0, t).map(|d| d + eps);
    }
    out
}

/// The wall 99 % of the surface reaches (area-weighted 1st percentile of [`wall_map`]) and the
/// smallest ray, or `None` when no ray came back.
pub fn thickness(mesh: &Mesh) -> (Option<f64>, Option<f64>) {
    let map = wall_map(mesh);
    let mut samples: Vec<(f64, f64)> = map.iter().enumerate().filter_map(|(t, w)| w.map(|w| (w, tri_area(mesh.tri(t))))).collect();
    if samples.is_empty() {
        return (None, None);
    }
    samples.sort_by(|x, y| x.0.total_cmp(&y.0));
    let total: f64 = samples.iter().map(|s| s.1).sum();
    let mut acc = 0.0;
    let mut wall = samples[samples.len() - 1].0;
    for &(d, a) in &samples {
        acc += a;
        if acc >= WALL_PERCENTILE * total {
            wall = d;
            break;
        }
    }
    (Some(wall), Some(samples[0].0))
}

/// Symmetric distance between two surfaces, over their vertices: (max, mean).
pub fn deviation(a: &Mesh, b: &Mesh) -> (f64, f64) {
    if a.triangles.is_empty() || b.triangles.is_empty() {
        return (0.0, 0.0);
    }
    let (ia, ib) = (TriIndex::new(a), TriIndex::new(b));
    let mut max = 0.0f64;
    let mut sum = 0.0;
    let mut count = 0usize;
    for p in &a.positions {
        let d = ib.nearest(*p);
        max = max.max(d);
        sum += d;
        count += 1;
    }
    for p in &b.positions {
        let d = ia.nearest(*p);
        max = max.max(d);
        sum += d;
        count += 1;
    }
    (max, sum / count.max(1) as f64)
}

/// Distance from `p` to the surface of `mesh`.
pub fn distance_to(mesh: &Mesh, p: [f64; 3]) -> f64 {
    TriIndex::new(mesh).nearest(p)
}

/// A uniform grid of buckets over a mesh's triangles, for nearest-point and ray queries.
struct TriIndex<'a> {
    mesh: &'a Mesh,
    min: [f64; 3],
    cell: f64,
    n: [usize; 3],
    cells: Vec<Vec<u32>>,
    diag: f64,
}

impl<'a> TriIndex<'a> {
    fn new(mesh: &'a Mesh) -> Self {
        let (lo, hi) = mesh.bounds();
        let diag = norm(sub(hi, lo)).max(1e-9);
        let ext: [f64; 3] = std::array::from_fn(|a| (hi[a] - lo[a]).max(1e-3 * diag));
        // About two triangle sizes a cell, at most MAX_CELLS cells.
        let tris = mesh.triangles.len().max(1) as f64;
        let mut cell = (2.0 * (mesh.area() / tris).sqrt()).max(diag / 1000.0).max(1e-12);
        let count = |c: f64| ext.iter().map(|e| (e / c).ceil().max(1.0)).product::<f64>();
        while count(cell) > MAX_CELLS {
            cell *= 1.25;
        }
        let n = ext.map(|e| ((e / cell).ceil() as usize).max(1));
        let min = std::array::from_fn(|a| lo[a] - 1e-9 * diag);
        let mut cells = vec![Vec::new(); n[0] * n[1] * n[2]];
        let mut idx = Self { mesh, min, cell, n, cells: Vec::new(), diag };
        for (t, tri) in mesh.triangles.iter().enumerate() {
            let p = tri.map(|i| mesh.positions[i as usize]);
            let mut a = [0usize; 3];
            let mut b = [0usize; 3];
            for k in 0..3 {
                let (l, h) = (p[0][k].min(p[1][k]).min(p[2][k]), p[0][k].max(p[1][k]).max(p[2][k]));
                a[k] = idx.coord(l, k);
                b[k] = idx.coord(h, k);
            }
            for z in a[2]..=b[2] {
                for y in a[1]..=b[1] {
                    for x in a[0]..=b[0] {
                        cells[x + n[0] * (y + n[1] * z)].push(t as u32);
                    }
                }
            }
        }
        idx.cells = cells;
        idx
    }

    fn coord(&self, x: f64, axis: usize) -> usize {
        (((x - self.min[axis]) / self.cell).floor().max(0.0) as usize).min(self.n[axis] - 1)
    }

    fn bucket(&self, c: [usize; 3]) -> &[u32] {
        &self.cells[c[0] + self.n[0] * (c[1] + self.n[1] * c[2])]
    }

    /// Distance from `p` to the nearest triangle.
    fn nearest(&self, p: [f64; 3]) -> f64 {
        let c = [0, 1, 2].map(|a| self.coord(p[a], a) as isize);
        let mut best = f64::INFINITY;
        let reach = *self.n.iter().max().unwrap_or(&1) as isize;
        for r in 0..=reach {
            for z in (c[2] - r)..=(c[2] + r) {
                for y in (c[1] - r)..=(c[1] + r) {
                    for x in (c[0] - r)..=(c[0] + r) {
                        if (x - c[0]).abs().max((y - c[1]).abs()).max((z - c[2]).abs()) != r {
                            continue;
                        }
                        if x < 0 || y < 0 || z < 0 || x >= self.n[0] as isize || y >= self.n[1] as isize || z >= self.n[2] as isize {
                            continue;
                        }
                        for &t in self.bucket([x as usize, y as usize, z as usize]) {
                            best = best.min(point_triangle(p, self.mesh.tri(t as usize)));
                        }
                    }
                }
            }
            if best <= r as f64 * self.cell {
                break;
            }
        }
        best
    }

    /// Nearest hit of the ray `o + s·dir` (`dir` unit) with `s` in `(0, smax]`, triangle `skip`
    /// left out.
    fn ray(&self, o: [f64; 3], dir: [f64; 3], smax: f64, skip: usize) -> Option<f64> {
        let mut c = [0, 1, 2].map(|a| self.coord(o[a], a) as isize);
        let step = dir.map(|d| if d > 0.0 { 1isize } else if d < 0.0 { -1 } else { 0 });
        let mut next = [0.0; 3];
        let mut delta = [f64::INFINITY; 3];
        for a in 0..3 {
            if step[a] != 0 {
                let edge = self.min[a] + (c[a] + if step[a] > 0 { 1 } else { 0 }) as f64 * self.cell;
                next[a] = (edge - o[a]) / dir[a];
                delta[a] = self.cell / dir[a].abs();
            } else {
                next[a] = f64::INFINITY;
            }
        }
        let mut best = f64::INFINITY;
        loop {
            for &t in self.bucket([c[0] as usize, c[1] as usize, c[2] as usize]) {
                if t as usize == skip {
                    continue;
                }
                if let Some(s) = ray_triangle(o, dir, self.mesh.tri(t as usize))
                    && s < best
                {
                    best = s;
                }
            }
            let a = if next[0] <= next[1] && next[0] <= next[2] {
                0
            } else if next[1] <= next[2] {
                1
            } else {
                2
            };
            if best <= next[a] || next[a] > smax || !next[a].is_finite() {
                break;
            }
            c[a] += step[a];
            if c[a] < 0 || c[a] >= self.n[a] as isize {
                break;
            }
            next[a] += delta[a];
        }
        (best <= smax).then_some(best)
    }
}

/// Möller and Trumbore, both sides; the distance along the ray when it is over 0.
fn ray_triangle(o: [f64; 3], d: [f64; 3], [a, b, c]: [[f64; 3]; 3]) -> Option<f64> {
    let e1 = sub(b, a);
    let e2 = sub(c, a);
    let p = cross(d, e2);
    let det = dot(e1, p);
    let scale_ = (dot(e1, e1) * dot(e2, e2)).sqrt();
    if det.abs() <= 1e-14 * scale_ {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, a);
    let u = dot(s, p) * inv;
    if !(-1e-12..=1.0 + 1e-12).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < -1e-12 || u + v > 1.0 + 1e-12 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (t > 0.0).then_some(t)
}

/// Distance from `p` to triangle `abc` (Ericson, closest point on a triangle).
fn point_triangle(p: [f64; 3], [a, b, c]: [[f64; 3]; 3]) -> f64 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return norm(ap);
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return norm(bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return norm(sub(p, [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]]));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return norm(cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return norm(sub(p, [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]]));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        return norm(sub(p, [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]]));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    norm(sub(p, [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(s: f64) -> Mesh {
        let p = vec![[0.0, 0.0, 0.0], [s, 0.0, 0.0], [s, s, 0.0], [0.0, s, 0.0], [0.0, 0.0, s], [s, 0.0, s], [s, s, s], [0.0, s, s]];
        let t = vec![[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7]];
        Mesh::new(p, t)
    }

    #[test]
    fn cube_measures() {
        let m = metrics(&cube(2.0), 1e-3);
        assert!((m.volume_mm3 - 8.0).abs() < 1e-9);
        assert!((m.mass_g - 8e-3).abs() < 1e-12);
        assert!((m.area_mm2 - 24.0).abs() < 1e-9);
        assert!(m.topology.watertight);
        let w = m.min_thickness_mm.unwrap();
        assert!((w - 2.0).abs() < 1e-6, "{w}");
    }

    #[test]
    fn point_distance() {
        let m = cube(1.0);
        assert!((distance_to(&m, [0.5, 0.5, 3.0]) - 2.0).abs() < 1e-12);
        assert!((distance_to(&m, [2.0, 2.0, 0.5]) - 2f64.sqrt()).abs() < 1e-12);
        assert!(distance_to(&m, [0.5, 0.5, 1.0]) < 1e-12);
    }
}
