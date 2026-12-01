//! Triangle mesh in millimetres, with the operations the scan commands need: bounds, normals,
//! area weighted surface samples, plane slicing and transforms.

use serde::Serialize;

use crate::geom::{Rng, V3, Xform};

/// Indexed triangle mesh. `normals`, when present, has one unit normal per vertex.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<V3>,
    pub triangles: Vec<[u32; 3]>,
    pub normals: Option<Vec<V3>>,
}

/// Axis aligned bounds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bounds {
    pub min: V3,
    pub max: V3,
}

impl Bounds {
    pub fn size(&self) -> V3 {
        self.max - self.min
    }
    pub fn diagonal(&self) -> f64 {
        self.size().norm()
    }
    pub fn center(&self) -> V3 {
        (self.min + self.max) / 2.0
    }
}

/// One oriented point on the surface, with the triangle it came from (`u32::MAX` for a point
/// cloud vertex).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub p: V3,
    pub n: V3,
    pub tri: u32,
}

impl Mesh {
    pub fn new(positions: Vec<V3>, triangles: Vec<[u32; 3]>) -> Self {
        Mesh { positions, triangles, normals: None }
    }

    pub fn bounds(&self) -> Bounds {
        let mut lo = V3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut hi = -lo;
        for &p in &self.positions {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        if self.positions.is_empty() {
            lo = V3::ZERO;
            hi = V3::ZERO;
        }
        Bounds { min: lo, max: hi }
    }

    /// Checks indices and finite coordinates.
    pub fn check(&self) -> Result<(), String> {
        if self.positions.is_empty() {
            return Err("mesh has no vertices".into());
        }
        if let Some(i) = self.positions.iter().position(|p| !p.is_finite()) {
            return Err(format!("vertex {i} has a non finite coordinate"));
        }
        let n = self.positions.len() as u32;
        if let Some(t) = self.triangles.iter().position(|t| t.iter().any(|&i| i >= n)) {
            return Err(format!("triangle {t} points past the {n} vertices"));
        }
        if let Some(nr) = &self.normals
            && nr.len() != self.positions.len()
        {
            return Err("normal count differs from vertex count".into());
        }
        Ok(())
    }

    pub fn tri(&self, t: usize) -> (V3, V3, V3) {
        let [a, b, c] = self.triangles[t];
        (self.positions[a as usize], self.positions[b as usize], self.positions[c as usize])
    }

    /// Unnormalised face normal (length = twice the area).
    pub fn face_cross(&self, t: usize) -> V3 {
        let (a, b, c) = self.tri(t);
        (b - a).cross(c - a)
    }

    pub fn area(&self) -> f64 {
        (0..self.triangles.len()).map(|t| self.face_cross(t).norm() / 2.0).sum()
    }

    /// Area weighted vertex normals.
    pub fn compute_normals(&mut self) {
        let mut acc = vec![V3::ZERO; self.positions.len()];
        for t in 0..self.triangles.len() {
            let n = self.face_cross(t);
            for &i in &self.triangles[t] {
                acc[i as usize] += n;
            }
        }
        self.normals = Some(acc.into_iter().map(V3::normalized).collect());
    }

    /// Apply a similarity transform to positions and normals.
    pub fn transform(&mut self, x: &Xform) {
        for p in &mut self.positions {
            *p = x.point(*p);
        }
        if let Some(ns) = &mut self.normals {
            for n in ns {
                *n = x.dir(*n);
            }
        }
    }

    /// Median edge length, a natural length scale of the mesh.
    pub fn median_edge(&self) -> f64 {
        let mut e: Vec<f64> = self
            .triangles
            .iter()
            .take(20_000)
            .flat_map(|t| {
                let p = |i: u32| self.positions[i as usize];
                [p(t[0]).dist(p(t[1])), p(t[1]).dist(p(t[2])), p(t[2]).dist(p(t[0]))]
            })
            .filter(|l| *l > 0.0)
            .collect();
        if e.is_empty() {
            return 0.0;
        }
        let mid = e.len() / 2;
        e.select_nth_unstable_by(mid, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        e[mid]
    }

    /// About `count` oriented points spread over the surface by area (deterministic for a
    /// seed). On a coarse mesh (fewer triangles than samples) a triangle that draws no sample
    /// keeps its centroid, so thin features are kept. A mesh without triangles (a point cloud)
    /// returns its vertices with their normals.
    pub fn sample_surface(&self, count: usize, seed: u64) -> Vec<Sample> {
        if self.triangles.is_empty() {
            let ns = self.normals.clone().unwrap_or_default();
            return self
                .positions
                .iter()
                .enumerate()
                .filter_map(|(i, &p)| ns.get(i).map(|&n| Sample { p, n, tri: u32::MAX }))
                .collect();
        }
        let total = self.area();
        if total <= 0.0 {
            return Vec::new();
        }
        let mut rng = Rng::new(seed);
        let density = count as f64 / total;
        let mut out = Vec::with_capacity(count + self.triangles.len());
        for t in 0..self.triangles.len() {
            let (a, b, c) = self.tri(t);
            let cr = (b - a).cross(c - a);
            let area = cr.norm() / 2.0;
            if area <= 0.0 {
                continue;
            }
            let n = cr.normalized();
            let want = area * density;
            let mut k = want.floor() as usize;
            if rng.f64() < want - k as f64 {
                k += 1;
            }
            if k == 0 && want < 1.0 && self.triangles.len() < count {
                // Keep a centroid for tiny triangles only when the mesh is coarse.
                out.push(Sample { p: (a + b + c) / 3.0, n, tri: t as u32 });
                continue;
            }
            for _ in 0..k {
                let (mut u, mut v) = (rng.f64(), rng.f64());
                if u + v > 1.0 {
                    u = 1.0 - u;
                    v = 1.0 - v;
                }
                out.push(Sample { p: a + (b - a) * u + (c - a) * v, n, tri: t as u32 });
            }
        }
        out
    }

    /// Intersection of the mesh with a plane: one segment per crossed triangle.
    pub fn slice(&self, origin: V3, normal: V3) -> Vec<(V3, V3)> {
        let n = normal.normalized();
        let d: Vec<f64> = self.positions.iter().map(|&p| (p - origin).dot(n)).collect();
        // Nudge vertices lying exactly on the plane so every crossing is a clean edge cut.
        let scale = self.bounds().diagonal().max(1e-9) * 1e-9;
        let d: Vec<f64> = d.into_iter().map(|x| if x.abs() < scale { scale } else { x }).collect();
        let mut segs = Vec::new();
        for t in &self.triangles {
            let idx = [t[0] as usize, t[1] as usize, t[2] as usize];
            let mut pts = Vec::with_capacity(2);
            for k in 0..3 {
                let (i, j) = (idx[k], idx[(k + 1) % 3]);
                let (di, dj) = (d[i], d[j]);
                if (di < 0.0) != (dj < 0.0) {
                    let s = di / (di - dj);
                    pts.push(self.positions[i] + (self.positions[j] - self.positions[i]) * s);
                }
            }
            if pts.len() == 2 {
                segs.push((pts[0], pts[1]));
            }
        }
        segs
    }

    /// Append another mesh.
    pub fn append(&mut self, other: &Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.triangles
            .extend(other.triangles.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
        self.normals = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad() -> Mesh {
        Mesh::new(
            vec![V3::new(0.0, 0.0, 0.0), V3::new(10.0, 0.0, 0.0), V3::new(10.0, 10.0, 0.0), V3::new(0.0, 10.0, 0.0)],
            vec![[0, 1, 2], [0, 2, 3]],
        )
    }

    #[test]
    fn area_and_samples() {
        let m = quad();
        assert!((m.area() - 100.0).abs() < 1e-9);
        let s = m.sample_surface(1000, 1);
        assert!(s.len() > 900 && s.len() < 1100);
        assert!(s.iter().all(|x| x.p.z.abs() < 1e-12 && (x.n.z - 1.0).abs() < 1e-12));
    }

    #[test]
    fn slice_crosses_quad() {
        let segs = quad().slice(V3::new(5.0, 0.0, 0.0), V3::X);
        assert_eq!(segs.len(), 2);
    }
}
