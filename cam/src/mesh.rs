//! Triangle meshes and the drop cutter: the lowest tool position over a point that touches the
//! mesh without going into it.

use crate::geom::{P2, P3};
use crate::tool::{Tool, ToolKind};
use crate::{invalid, Result};
use serde::{Deserialize, Serialize};

/// A triangle mesh, mm.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    pub fn validate(&self) -> Result<()> {
        if self.triangles.is_empty() {
            return invalid("mesh has no triangles");
        }
        if self.vertices.iter().any(|v| !v.is_finite()) {
            return invalid("mesh has a non-finite vertex");
        }
        let n = self.vertices.len() as u32;
        if self.triangles.iter().flatten().any(|&i| i >= n) {
            return invalid("mesh triangle index out of range");
        }
        Ok(())
    }

    pub fn bbox(&self) -> (P3, P3) {
        let mut lo = P3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut hi = P3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for v in &self.vertices {
            lo = P3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
            hi = P3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
        }
        (lo, hi)
    }

    fn corners(&self, t: usize) -> [P3; 3] {
        let [a, b, c] = self.triangles[t];
        [
            self.vertices[a as usize],
            self.vertices[b as usize],
            self.vertices[c as usize],
        ]
    }

    /// A height field `z = f(x, y)` over a rectangle as a mesh of `nx` by `ny` cells.
    pub fn height_field(
        f: impl Fn(f64, f64) -> f64,
        min: P2,
        max: P2,
        nx: usize,
        ny: usize,
    ) -> Mesh {
        let (nx, ny) = (nx.max(1), ny.max(1));
        let mut vertices = Vec::with_capacity((nx + 1) * (ny + 1));
        for j in 0..=ny {
            for i in 0..=nx {
                let x = min.x + (max.x - min.x) * i as f64 / nx as f64;
                let y = min.y + (max.y - min.y) * j as f64 / ny as f64;
                vertices.push(P3::new(x, y, f(x, y)));
            }
        }
        let id = |i: usize, j: usize| (j * (nx + 1) + i) as u32;
        let mut triangles = Vec::with_capacity(nx * ny * 2);
        for j in 0..ny {
            for i in 0..nx {
                triangles.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
                triangles.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
            }
        }
        Mesh {
            vertices,
            triangles,
        }
    }

    /// A UV sphere with vertices on the sphere, `seg` around and `seg / 2` rings.
    pub fn sphere(c: P3, r: f64, seg: usize) -> Mesh {
        let seg = seg.max(6);
        let rings = seg / 2;
        let mut vertices = vec![P3::new(c.x, c.y, c.z + r)];
        for k in 1..rings {
            let th = std::f64::consts::PI * k as f64 / rings as f64;
            for i in 0..seg {
                let ph = std::f64::consts::TAU * i as f64 / seg as f64;
                vertices.push(P3::new(
                    c.x + r * th.sin() * ph.cos(),
                    c.y + r * th.sin() * ph.sin(),
                    c.z + r * th.cos(),
                ));
            }
        }
        vertices.push(P3::new(c.x, c.y, c.z - r));
        let bottom = (vertices.len() - 1) as u32;
        let ring = |k: usize, i: usize| (1 + (k - 1) * seg + i % seg) as u32;
        let mut triangles = Vec::new();
        for i in 0..seg {
            triangles.push([0, ring(1, i), ring(1, i + 1)]);
        }
        for k in 1..rings - 1 {
            for i in 0..seg {
                triangles.push([ring(k, i), ring(k + 1, i), ring(k + 1, i + 1)]);
                triangles.push([ring(k, i), ring(k + 1, i + 1), ring(k, i + 1)]);
            }
        }
        for i in 0..seg {
            triangles.push([bottom, ring(rings - 1, i + 1), ring(rings - 1, i)]);
        }
        Mesh {
            vertices,
            triangles,
        }
    }

    /// Area of the triangles a 3-axis tool from +Z cannot reach because they face down by more
    /// than `tolerance` degrees (the undercut rule of the generative `tool_access` check).
    pub fn undercut_area(&self, tolerance: f64) -> f64 {
        let lean = -tolerance.clamp(0.0, 89.0).to_radians().sin();
        (0..self.triangles.len())
            .map(|t| {
                let [a, b, c] = self.corners(t);
                let n = (b - a).cross(c - a);
                let l = n.len();
                if l > 0.0 && n.z / l < lean {
                    l * 0.5
                } else {
                    0.0
                }
            })
            .sum()
    }
}

/// Drop cutter over a mesh, with the triangles bucketed on an XY grid.
pub struct DropCutter {
    tris: Vec<[P3; 3]>,
    origin: P2,
    cell: f64,
    nx: usize,
    ny: usize,
    buckets: Vec<Vec<u32>>,
    /// Height returned where the tool touches nothing.
    pub floor: f64,
}

impl DropCutter {
    pub fn new(mesh: &Mesh, floor: f64) -> Result<DropCutter> {
        mesh.validate()?;
        let tris: Vec<[P3; 3]> = (0..mesh.triangles.len()).map(|t| mesh.corners(t)).collect();
        let (lo, hi) = mesh.bbox();
        let span = (hi.x - lo.x).max(hi.y - lo.y).max(1e-6);
        let cell = (span / (tris.len() as f64).sqrt().clamp(1.0, 256.0)).max(1e-3);
        let nx = ((hi.x - lo.x) / cell).floor() as usize + 1;
        let ny = ((hi.y - lo.y) / cell).floor() as usize + 1;
        let mut buckets = vec![Vec::new(); nx * ny];
        let origin = P2::new(lo.x, lo.y);
        for (t, c) in tris.iter().enumerate() {
            let x0 = c.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let x1 = c.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
            let y0 = c.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
            let y1 = c.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
            let (i0, j0) = (((x0 - lo.x) / cell) as usize, ((y0 - lo.y) / cell) as usize);
            let (i1, j1) = (
                (((x1 - lo.x) / cell) as usize).min(nx - 1),
                (((y1 - lo.y) / cell) as usize).min(ny - 1),
            );
            for j in j0..=j1 {
                for i in i0..=i1 {
                    buckets[j * nx + i].push(t as u32);
                }
            }
        }
        Ok(DropCutter {
            tris,
            origin,
            cell,
            nx,
            ny,
            buckets,
            floor,
        })
    }

    fn near(&self, x: f64, y: f64, r: f64, out: &mut Vec<u32>) {
        out.clear();
        let fx0 = ((x - r - self.origin.x) / self.cell).floor();
        let fx1 = ((x + r - self.origin.x) / self.cell).floor();
        let fy0 = ((y - r - self.origin.y) / self.cell).floor();
        let fy1 = ((y + r - self.origin.y) / self.cell).floor();
        if fx1 < 0.0 || fy1 < 0.0 || fx0 >= self.nx as f64 || fy0 >= self.ny as f64 {
            return;
        }
        let (i0, i1) = (fx0.max(0.0) as usize, (fx1 as usize).min(self.nx - 1));
        let (j0, j1) = (fy0.max(0.0) as usize, (fy1 as usize).min(self.ny - 1));
        for j in j0..=j1 {
            for i in i0..=i1 {
                out.extend_from_slice(&self.buckets[j * self.nx + i]);
            }
        }
        out.sort_unstable();
        out.dedup();
    }

    /// Tip height of `tool` over (x, y). Ball and flat end mills are exact; a bull nose is
    /// placed as a flat end mill of the same diameter (never into the mesh, a little high on
    /// slopes). Drills and chamfer mills are not supported.
    pub fn height(&self, tool: &Tool, x: f64, y: f64) -> Result<f64> {
        let r = tool.radius();
        let mut near = Vec::new();
        self.near(x, y, r, &mut near);
        let mut best = self.floor;
        match tool.kind {
            ToolKind::Ball => {
                for &t in &near {
                    best = best.max(ball_tri(&self.tris[t as usize], r, x, y));
                }
            }
            ToolKind::Flat | ToolKind::Bull { .. } => {
                for &t in &near {
                    best = best.max(flat_tri(&self.tris[t as usize], r, x, y));
                }
            }
            _ => {
                return invalid(format!(
                    "drop cutter needs a ball, flat or bull nose end mill, not {}",
                    tool.name
                ))
            }
        }
        Ok(best)
    }

    /// Highest point of the mesh right over (x, y) (`floor` when there is none).
    pub fn surface(&self, x: f64, y: f64) -> f64 {
        let mut near = Vec::new();
        self.near(x, y, 0.0, &mut near);
        let mut best = self.floor;
        for &t in &near {
            let c = &self.tris[t as usize];
            if let Some(z) = plane_z_inside(c, x, y) {
                best = best.max(z);
            }
        }
        best
    }
}

/// Barycentric coordinates of (x, y) in the triangle's XY projection.
fn bary(c: &[P3; 3], x: f64, y: f64) -> Option<(f64, f64, f64)> {
    let (a, b, d) = (c[0], c[1], c[2]);
    let den = (b.y - d.y) * (a.x - d.x) + (d.x - b.x) * (a.y - d.y);
    if den.abs() < 1e-14 {
        return None;
    }
    let l1 = ((b.y - d.y) * (x - d.x) + (d.x - b.x) * (y - d.y)) / den;
    let l2 = ((d.y - a.y) * (x - d.x) + (a.x - d.x) * (y - d.y)) / den;
    Some((l1, l2, 1.0 - l1 - l2))
}

fn plane_z_inside(c: &[P3; 3], x: f64, y: f64) -> Option<f64> {
    let (l1, l2, l3) = bary(c, x, y)?;
    let e = -1e-12;
    (l1 >= e && l2 >= e && l3 >= e).then(|| l1 * c[0].z + l2 * c[1].z + l3 * c[2].z)
}

fn unit_normal_up(c: &[P3; 3]) -> Option<P3> {
    let n = (c[1] - c[0]).cross(c[2] - c[0]);
    let l = n.len();
    if l <= 0.0 {
        return None;
    }
    let n = P3::new(n.x / l, n.y / l, n.z / l);
    Some(if n.z < 0.0 {
        P3::new(-n.x, -n.y, -n.z)
    } else {
        n
    })
}

/// Ball end mill against one triangle: facet, vertices and edges.
fn ball_tri(c: &[P3; 3], r: f64, x: f64, y: f64) -> f64 {
    let mut best = f64::NEG_INFINITY;
    let r2 = r * r;
    // Facet: centre = contact + r n.
    if let Some(n) = unit_normal_up(c) {
        if n.z > 1e-9 {
            let (cx, cy) = (x - r * n.x, y - r * n.y);
            if let Some(z) = plane_z_inside(c, cx, cy) {
                best = best.max(z + r * n.z - r);
            }
        }
    }
    for v in c {
        let d2 = (v.x - x).powi(2) + (v.y - y).powi(2);
        if d2 <= r2 {
            best = best.max(v.z + (r2 - d2).sqrt() - r);
        }
    }
    for k in 0..3 {
        let (a, b) = (c[k], c[(k + 1) % 3]);
        let ab = P2::new(b.x - a.x, b.y - a.y);
        let l = ab.len();
        if l < 1e-12 {
            continue;
        }
        let u = ab * (1.0 / l);
        let ap = P2::new(x - a.x, y - a.y);
        let uc = ap.dot(u);
        let d = ap.cross(u).abs();
        if d >= r {
            continue;
        }
        let s = (r2 - d * d).sqrt();
        let m = (b.z - a.z) / l;
        let q = (1.0 + m * m).sqrt();
        let uct = uc + s * m / q;
        if uct >= 0.0 && uct <= l {
            let zl = a.z + m * uc;
            best = best.max(zl + s * q - r);
        }
    }
    best
}

/// Flat end mill against one triangle: the highest point of the triangle over the disc.
fn flat_tri(c: &[P3; 3], r: f64, x: f64, y: f64) -> f64 {
    let mut best = f64::NEG_INFINITY;
    let r2 = r * r;
    for v in c {
        if (v.x - x).powi(2) + (v.y - y).powi(2) <= r2 {
            best = best.max(v.z);
        }
    }
    for k in 0..3 {
        let (a, b) = (c[k], c[(k + 1) % 3]);
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let fx = a.x - x;
        let fy = a.y - y;
        let qa = dx * dx + dy * dy;
        if qa < 1e-24 {
            continue;
        }
        let qb = 2.0 * (fx * dx + fy * dy);
        let qc = fx * fx + fy * fy - r2;
        let disc = qb * qb - 4.0 * qa * qc;
        if disc < 0.0 {
            continue;
        }
        let sq = disc.sqrt();
        for t in [(-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa)] {
            if (0.0..=1.0).contains(&t) {
                best = best.max(a.z + t * (b.z - a.z));
            }
        }
    }
    if let Some(n) = unit_normal_up(c) {
        if n.z > 1e-9 {
            let g = P2::new(-n.x / n.z, -n.y / n.z);
            let gl = g.len();
            let p = if gl > 1e-12 {
                P2::new(x, y) + g * (r / gl)
            } else {
                P2::new(x, y)
            };
            if let Some(z) = plane_z_inside(c, p.x, p.y) {
                best = best.max(z);
            }
        }
    }
    best
}
