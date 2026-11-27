//! Acceleration structures: a uniform grid of triangles (closest point, ray hits) and a uniform
//! grid of points (radius and nearest queries). Same idea as the triangle grid of
//! `generative/src/solid/checks.rs`, written again here so this crate stands alone.

use std::collections::HashMap;

use crate::geom::{V3, add, cross, dot, dist2, scale, sub};
use crate::mesh::{Aabb, Mesh};

type Cell = [i32; 3];

fn cell_of(p: V3, origin: V3, inv: f64) -> Cell {
    [
        ((p[0] - origin[0]) * inv).floor() as i32,
        ((p[1] - origin[1]) * inv).floor() as i32,
        ((p[2] - origin[2]) * inv).floor() as i32,
    ]
}

/// Where on a triangle the closest point fell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    Face,
    Edge,
    Vertex,
}

/// Closest point on a triangle (Ericson, Real-Time Collision Detection, 5.1.5), with its
/// barycentric feature.
pub fn closest_on_triangle(p: V3, a: V3, b: V3, c: V3) -> (V3, Feature) {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, Feature::Vertex);
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, Feature::Vertex);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (add(a, scale(ab, v)), Feature::Edge);
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, Feature::Vertex);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (add(a, scale(ac, w)), Feature::Edge);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (add(b, scale(sub(c, b), w)), Feature::Edge);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (add(a, add(scale(ab, v), scale(ac, w))), Feature::Face)
}

/// Möller-Trumbore ray / triangle intersection: distance along the ray, if positive.
pub fn ray_triangle(o: V3, d: V3, a: V3, b: V3, c: V3) -> Option<f64> {
    let e1 = sub(b, a);
    let e2 = sub(c, a);
    let h = cross(d, e2);
    let det = dot(e1, h);
    if det.abs() < 1e-14 {
        return None;
    }
    let f = 1.0 / det;
    let s = sub(o, a);
    let u = f * dot(s, h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = f * dot(d, q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * dot(e2, q);
    (t > 1e-9).then_some(t)
}

/// A closest-point answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub point: V3,
    pub distance: f64,
    pub triangle: u32,
    pub feature: Feature,
}

/// Uniform grid over the triangles of a mesh.
pub struct TriGrid<'m> {
    pub mesh: &'m Mesh,
    origin: V3,
    cell: f64,
    inv: f64,
    cells: HashMap<Cell, Vec<u32>>,
    normals: Vec<V3>,
    bounds: Aabb,
}

impl<'m> TriGrid<'m> {
    pub fn new(mesh: &'m Mesh) -> Self {
        let bounds = mesh.bbox();
        let n = mesh.triangles.len().max(1) as f64;
        // Cell edge so that a cell holds a few triangles on average for a surface.
        let area = mesh.area().max(1e-12);
        let mut cell = (2.0 * area / n).sqrt() * 1.5;
        let diag = bounds.diagonal().max(1e-9);
        cell = cell.clamp(diag / 512.0, diag / 2.0).max(1e-6);
        let origin = bounds.min;
        let inv = 1.0 / cell;
        let mut cells: HashMap<Cell, Vec<u32>> = HashMap::new();
        for t in 0..mesh.triangles.len() {
            let tri = mesh.tri(t);
            let b = Aabb::of(&tri);
            let lo = cell_of(b.min, origin, inv);
            let hi = cell_of(b.max, origin, inv);
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        cells.entry([x, y, z]).or_default().push(t as u32);
                    }
                }
            }
        }
        let normals = (0..mesh.triangles.len()).map(|t| mesh.face_normal(t)).collect();
        TriGrid {
            mesh,
            origin,
            cell,
            inv,
            cells,
            normals,
            bounds,
        }
    }

    pub fn normal(&self, t: u32) -> V3 {
        self.normals[t as usize]
    }

    /// Distance from `p` to the grid's bounding box (0 inside).
    fn box_distance(&self, p: V3) -> f64 {
        let mut d2 = 0.0;
        for i in 0..3 {
            let v = if p[i] < self.bounds.min[i] {
                self.bounds.min[i] - p[i]
            } else if p[i] > self.bounds.max[i] {
                p[i] - self.bounds.max[i]
            } else {
                0.0
            };
            d2 += v * v;
        }
        d2.sqrt()
    }

    /// Closest point on the mesh within `max_distance`, searching shells of cells outward.
    pub fn closest(&self, p: V3, max_distance: f64) -> Option<Hit> {
        if self.mesh.triangles.is_empty() || self.box_distance(p) > max_distance {
            return None;
        }
        let c = cell_of(p, self.origin, self.inv);
        let mut best: Option<Hit> = None;
        let mut best_d2 = max_distance * max_distance;
        let max_ring = ((max_distance * self.inv).ceil() as i32 + 1).min(4096);
        // Rings beyond the farthest cell of the box hold nothing; rings nearer than the box
        // (Chebyshev distance at least the Euclidean one over sqrt 3) hold nothing either.
        let blo = cell_of(self.bounds.min, self.origin, self.inv);
        let bhi = cell_of(self.bounds.max, self.origin, self.inv);
        let far_ring = (0..3)
            .map(|i| (c[i] - blo[i]).abs().max((c[i] - bhi[i]).abs()))
            .max()
            .unwrap_or(0)
            + 1;
        let lo_ring = ((self.box_distance(p) * self.inv / 3f64.sqrt()).floor() as i32 - 1).max(0);
        for ring in lo_ring..=max_ring.min(far_ring) {
            let reach = (ring as f64 - 1.0).max(0.0) * self.cell;
            if best.is_some() && reach * reach > best_d2 {
                break;
            }
            if reach > max_distance {
                break;
            }
            for x in -ring..=ring {
                for y in -ring..=ring {
                    for z in -ring..=ring {
                        if x.abs() != ring && y.abs() != ring && z.abs() != ring {
                            continue;
                        }
                        let Some(list) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) else {
                            continue;
                        };
                        for &t in list {
                            let [a, b, cc] = self.mesh.tri(t as usize);
                            let (q, feature) = closest_on_triangle(p, a, b, cc);
                            let d2 = dist2(p, q);
                            if d2 < best_d2 {
                                best_d2 = d2;
                                best = Some(Hit {
                                    point: q,
                                    distance: d2.sqrt(),
                                    triangle: t,
                                    feature,
                                });
                            }
                        }
                    }
                }
            }
        }
        best
    }

    /// First hit along a ray (unit `d`) within `max_t`, ignoring the triangles in `skip`.
    pub fn ray(&self, o: V3, d: V3, max_t: f64, skip: &[u32]) -> Option<(f64, u32)> {
        let step = self.cell * 0.5;
        let mut best: Option<(f64, u32)> = None;
        let mut seen: Vec<u32> = Vec::new();
        let mut t = 0.0;
        let mut last: Option<Cell> = None;
        while t <= max_t + self.cell {
            let p = add(o, scale(d, t));
            let c = cell_of(p, self.origin, self.inv);
            if last != Some(c) {
                last = Some(c);
                // Check the cell and its neighbours (a step can skip a corner).
                for x in -1..=1 {
                    for y in -1..=1 {
                        for z in -1..=1 {
                            if let Some(list) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) {
                                for &tri in list {
                                    if skip.contains(&tri) || seen.contains(&tri) {
                                        continue;
                                    }
                                    seen.push(tri);
                                    let [a, b, cc] = self.mesh.tri(tri as usize);
                                    if let Some(h) = ray_triangle(o, d, a, b, cc)
                                        && h <= max_t
                                        && best.is_none_or(|(bt, _)| h < bt)
                                    {
                                        best = Some((h, tri));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some((bt, _)) = best
                    && bt < t - self.cell * 2.0
                {
                    break;
                }
            }
            if !self.bounds.inflate(self.cell).contains(p) && t > 0.0 {
                // Left the box for good once moving away from it.
                let ahead = add(p, scale(d, self.cell));
                if self.box_distance(ahead) > self.box_distance(p) {
                    break;
                }
            }
            t += step;
        }
        best
    }
}

/// Uniform grid over points.
pub struct PointGrid<'p> {
    pub points: &'p [V3],
    origin: V3,
    cell: f64,
    inv: f64,
    cells: HashMap<Cell, Vec<u32>>,
    lo: Cell,
    hi: Cell,
}

impl<'p> PointGrid<'p> {
    pub fn new(points: &'p [V3], cell: f64) -> Self {
        let b = Aabb::of(points);
        let origin = if points.is_empty() { [0.0; 3] } else { b.min };
        let cell = cell.max(1e-6);
        let inv = 1.0 / cell;
        let mut cells: HashMap<Cell, Vec<u32>> = HashMap::new();
        for (i, p) in points.iter().enumerate() {
            cells
                .entry(cell_of(*p, origin, inv))
                .or_default()
                .push(i as u32);
        }
        let lo = cell_of(b.min, origin, inv);
        let hi = cell_of(b.max, origin, inv);
        PointGrid {
            points,
            origin,
            cell,
            inv,
            cells,
            lo,
            hi,
        }
    }

    /// A cell size giving about `per_cell` points per cell on a surface sampled like this one.
    pub fn surface_cell(points: &[V3], per_cell: f64) -> f64 {
        let b = Aabb::of(points);
        let s = b.size();
        let area = (2.0 * (s[0] * s[1] + s[1] * s[2] + s[0] * s[2])).max(1e-9);
        (area * per_cell / points.len().max(1) as f64).sqrt().max(1e-4)
    }

    /// Indices of points within `r` of `p`.
    pub fn within(&self, p: V3, r: f64) -> Vec<u32> {
        let mut out = Vec::new();
        let lo = cell_of(sub(p, [r; 3]), self.origin, self.inv);
        let hi = cell_of(add(p, [r; 3]), self.origin, self.inv);
        let r2 = r * r;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if let Some(list) = self.cells.get(&[x, y, z]) {
                        out.extend(
                            list.iter()
                                .copied()
                                .filter(|&i| dist2(self.points[i as usize], p) <= r2),
                        );
                    }
                }
            }
        }
        out
    }

    /// Nearest point within `max_distance`.
    pub fn nearest(&self, p: V3, max_distance: f64) -> Option<(u32, f64)> {
        let c = cell_of(p, self.origin, self.inv);
        let mut best: Option<(u32, f64)> = None;
        let mut best_d2 = max_distance * max_distance;
        if self.points.is_empty() {
            return None;
        }
        let max_ring = (max_distance * self.inv).ceil() as i32 + 1;
        let far_ring = (0..3)
            .map(|i| (c[i] - self.lo[i]).abs().max((c[i] - self.hi[i]).abs()))
            .max()
            .unwrap_or(0)
            + 1;
        for ring in 0..=max_ring.min(far_ring) {
            let reach = (ring as f64 - 1.0).max(0.0) * self.cell;
            if best.is_some() && reach * reach > best_d2 {
                break;
            }
            for x in -ring..=ring {
                for y in -ring..=ring {
                    for z in -ring..=ring {
                        if x.abs() != ring && y.abs() != ring && z.abs() != ring {
                            continue;
                        }
                        if let Some(list) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) {
                            for &i in list {
                                let d2 = dist2(self.points[i as usize], p);
                                if d2 <= best_d2 {
                                    best_d2 = d2;
                                    best = Some((i, d2.sqrt()));
                                }
                            }
                        }
                    }
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::box_mesh;

    #[test]
    fn closest_on_box_matches_brute_force() {
        let m = box_mesh([0.0, 0.0, 0.0], [10.0, 5.0, 2.0]).refined(1.0, 4);
        let g = TriGrid::new(&m);
        let mut rng = crate::geom::Rng::new(3);
        for _ in 0..300 {
            let p = [
                rng.uniform() * 16.0 - 3.0,
                rng.uniform() * 11.0 - 3.0,
                rng.uniform() * 8.0 - 3.0,
            ];
            let h = g.closest(p, 100.0).unwrap();
            let brute = (0..m.triangles.len())
                .map(|t| {
                    let [a, b, c] = m.tri(t);
                    dist2(p, closest_on_triangle(p, a, b, c).0).sqrt()
                })
                .fold(f64::INFINITY, f64::min);
            assert!((h.distance - brute).abs() < 1e-9, "{} vs {brute}", h.distance);
        }
        assert!(g.closest([50.0, 0.0, 0.0], 5.0).is_none());
    }

    #[test]
    fn ray_hits_far_wall() {
        let m = box_mesh([0.0, 0.0, 0.0], [10.0, 5.0, 2.0]).refined(1.0, 4);
        let g = TriGrid::new(&m);
        let (t, _) = g.ray([1.0, 2.5, 1.0], [1.0, 0.0, 0.0], 100.0, &[]).unwrap();
        assert!((t - 9.0).abs() < 1e-9);
        assert!(g.ray([1.0, 2.5, 1.0], [0.0, 0.0, 1.0], 0.5, &[]).is_none());
    }

    #[test]
    fn point_grid_queries() {
        let pts: Vec<V3> = (0..1000).map(|i| [(i % 10) as f64, (i / 10 % 10) as f64, (i / 100) as f64]).collect();
        let g = PointGrid::new(&pts, 1.5);
        assert_eq!(g.within([5.0, 5.0, 5.0], 1.01).len(), 7);
        let (i, d) = g.nearest([5.2, 5.1, 4.9], 3.0).unwrap();
        assert_eq!(pts[i as usize], [5.0, 5.0, 5.0]);
        assert!(d < 0.3);
    }
}
