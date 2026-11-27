//! Triangle meshes and point clouds in millimetres, design frame (Z up).

use std::collections::{BTreeMap, HashMap};

use crate::geom::{self, Rng, V3, add, cross, dot, norm, normalize, scale, sub};

/// An indexed triangle mesh. `regions` names groups of triangles (a face of the design by its
/// persistent name, `F2:bottom`, or an OBJ group).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<V3>,
    pub triangles: Vec<[u32; 3]>,
    pub regions: BTreeMap<String, Vec<u32>>,
}

/// Points with optional normals (a scan without faces).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cloud {
    pub points: Vec<V3>,
    pub normals: Option<Vec<V3>>,
}

/// Axis-aligned box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: V3,
    pub max: V3,
}

impl Aabb {
    pub fn empty() -> Self {
        Aabb {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        }
    }
    pub fn of(points: &[V3]) -> Self {
        let mut b = Aabb::empty();
        for p in points {
            b.grow(*p);
        }
        b
    }
    pub fn grow(&mut self, p: V3) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(p[i]);
            self.max[i] = self.max[i].max(p[i]);
        }
    }
    pub fn size(&self) -> V3 {
        if self.min[0] > self.max[0] {
            return [0.0; 3];
        }
        sub(self.max, self.min)
    }
    pub fn center(&self) -> V3 {
        scale(add(self.min, self.max), 0.5)
    }
    pub fn diagonal(&self) -> f64 {
        norm(self.size())
    }
    pub fn inflate(&self, d: f64) -> Aabb {
        Aabb {
            min: sub(self.min, [d; 3]),
            max: add(self.max, [d; 3]),
        }
    }
    pub fn contains(&self, p: V3) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }
}

impl Mesh {
    pub fn new(vertices: Vec<V3>, triangles: Vec<[u32; 3]>) -> Self {
        Mesh {
            vertices,
            triangles,
            regions: BTreeMap::new(),
        }
    }

    pub fn bbox(&self) -> Aabb {
        Aabb::of(&self.vertices)
    }

    pub fn tri(&self, t: usize) -> [V3; 3] {
        let [a, b, c] = self.triangles[t];
        [
            self.vertices[a as usize],
            self.vertices[b as usize],
            self.vertices[c as usize],
        ]
    }

    /// Unnormalised face normal (twice the area, outward for counter-clockwise faces).
    pub fn face_cross(&self, t: usize) -> V3 {
        let [a, b, c] = self.tri(t);
        cross(sub(b, a), sub(c, a))
    }

    pub fn face_normal(&self, t: usize) -> V3 {
        normalize(self.face_cross(t)).unwrap_or([0.0, 0.0, 1.0])
    }

    pub fn area(&self) -> f64 {
        (0..self.triangles.len())
            .map(|t| 0.5 * norm(self.face_cross(t)))
            .sum()
    }

    /// Signed volume (positive for a closed outward-oriented mesh).
    pub fn volume(&self) -> f64 {
        (0..self.triangles.len())
            .map(|t| {
                let [a, b, c] = self.tri(t);
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }

    /// Angle-weighted vertex normals (zero-area faces ignored).
    pub fn vertex_normals(&self) -> Vec<V3> {
        let mut n = vec![[0.0; 3]; self.vertices.len()];
        for (t, tri) in self.triangles.iter().enumerate() {
            let Some(fnrm) = normalize(self.face_cross(t)) else {
                continue;
            };
            let p = self.tri(t);
            for k in 0..3 {
                let e1 = normalize(sub(p[(k + 1) % 3], p[k]));
                let e2 = normalize(sub(p[(k + 2) % 3], p[k]));
                let (Some(e1), Some(e2)) = (e1, e2) else {
                    continue;
                };
                let ang = dot(e1, e2).clamp(-1.0, 1.0).acos();
                let v = tri[k] as usize;
                n[v] = add(n[v], scale(fnrm, ang));
            }
        }
        n.into_iter()
            .map(|v| normalize(v).unwrap_or([0.0, 0.0, 1.0]))
            .collect()
    }

    /// Region of each triangle (index into the sorted region names), `None` when unnamed.
    pub fn triangle_regions(&self) -> (Vec<String>, Vec<Option<u32>>) {
        let names: Vec<String> = self.regions.keys().cloned().collect();
        let mut out = vec![None; self.triangles.len()];
        for (i, tris) in self.regions.values().enumerate() {
            for &t in tris {
                if let Some(slot) = out.get_mut(t as usize) {
                    *slot = Some(i as u32);
                }
            }
        }
        (names, out)
    }

    /// Vertices whose every adjacent triangle lies in `region`.
    pub fn region_interior_vertices(&self, region: &str) -> Vec<usize> {
        let Some(tris) = self.regions.get(region) else {
            return Vec::new();
        };
        let mut inside = vec![false; self.triangles.len()];
        for &t in tris {
            if let Some(s) = inside.get_mut(t as usize) {
                *s = true;
            }
        }
        let mut state = vec![0u8; self.vertices.len()]; // 1 inside only, 2 touched outside
        for (t, tri) in self.triangles.iter().enumerate() {
            for &v in tri {
                let s = &mut state[v as usize];
                if inside[t] {
                    if *s == 0 {
                        *s = 1;
                    }
                } else {
                    *s = 2;
                }
            }
        }
        (0..self.vertices.len()).filter(|&v| state[v] == 1).collect()
    }

    /// Merge vertices closer than `tol` (welds a triangle soup, as STL gives).
    pub fn weld(&mut self, tol: f64) {
        let inv = 1.0 / tol.max(1e-12);
        let mut map: HashMap<[i64; 3], u32> = HashMap::new();
        let mut verts = Vec::new();
        let mut remap = Vec::with_capacity(self.vertices.len());
        for p in &self.vertices {
            let key = [
                (p[0] * inv).round() as i64,
                (p[1] * inv).round() as i64,
                (p[2] * inv).round() as i64,
            ];
            let id = *map.entry(key).or_insert_with(|| {
                verts.push(*p);
                (verts.len() - 1) as u32
            });
            remap.push(id);
        }
        self.vertices = verts;
        let old_regions = std::mem::take(&mut self.regions);
        let mut keep = Vec::with_capacity(self.triangles.len());
        let mut new_index = vec![u32::MAX; self.triangles.len()];
        for (t, tri) in self.triangles.iter().enumerate() {
            let r = tri.map(|v| remap[v as usize]);
            if r[0] != r[1] && r[1] != r[2] && r[0] != r[2] {
                new_index[t] = keep.len() as u32;
                keep.push(r);
            }
        }
        self.triangles = keep;
        for (name, tris) in old_regions {
            let list: Vec<u32> = tris
                .iter()
                .filter_map(|&t| new_index.get(t as usize).copied())
                .filter(|&t| t != u32::MAX)
                .collect();
            self.regions.insert(name, list);
        }
    }

    /// One level of 1-to-4 midpoint subdivision. Regions follow their triangles.
    pub fn subdivide(&self) -> Mesh {
        let mut verts = self.vertices.clone();
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let mut midpoint = |a: u32, b: u32, verts: &mut Vec<V3>| -> u32 {
            let key = (a.min(b), a.max(b));
            *mid.entry(key).or_insert_with(|| {
                let p = scale(add(verts[a as usize], verts[b as usize]), 0.5);
                verts.push(p);
                (verts.len() - 1) as u32
            })
        };
        let mut tris = Vec::with_capacity(self.triangles.len() * 4);
        for &[a, b, c] in &self.triangles {
            let ab = midpoint(a, b, &mut verts);
            let bc = midpoint(b, c, &mut verts);
            let ca = midpoint(c, a, &mut verts);
            tris.extend_from_slice(&[[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        let regions = self
            .regions
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.iter().flat_map(|&t| (0..4).map(move |i| t * 4 + i)).collect(),
                )
            })
            .collect();
        Mesh {
            vertices: verts,
            triangles: tris,
            regions,
        }
    }

    /// Subdivide until no edge is longer than `max_edge` (at most `max_levels` levels).
    pub fn refined(&self, max_edge: f64, max_levels: usize) -> Mesh {
        let mut m = self.clone();
        for _ in 0..max_levels {
            let longest = m
                .triangles
                .iter()
                .flat_map(|t| {
                    let p = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
                    [geom::dist(p[0], p[1]), geom::dist(p[1], p[2]), geom::dist(p[2], p[0])]
                })
                .fold(0.0, f64::max);
            if longest <= max_edge {
                break;
            }
            m = m.subdivide();
        }
        m
    }

    /// Area-weighted random points on the surface, with the face normal and triangle of each.
    pub fn sample(&self, count: usize, seed: u64) -> Vec<(V3, V3, u32)> {
        let mut cdf = Vec::with_capacity(self.triangles.len());
        let mut acc = 0.0;
        for t in 0..self.triangles.len() {
            acc += 0.5 * norm(self.face_cross(t));
            cdf.push(acc);
        }
        if acc <= 0.0 {
            return Vec::new();
        }
        let mut rng = Rng::new(seed);
        (0..count)
            .map(|_| {
                let x = rng.uniform() * acc;
                let t = cdf.partition_point(|&c| c < x).min(cdf.len() - 1);
                let [a, b, c] = self.tri(t);
                let (mut u, mut v) = (rng.uniform(), rng.uniform());
                if u + v > 1.0 {
                    u = 1.0 - u;
                    v = 1.0 - v;
                }
                let p = add(a, add(scale(sub(b, a), u), scale(sub(c, a), v)));
                (p, self.face_normal(t), t as u32)
            })
            .collect()
    }

    /// Append another mesh (its regions keep their names, merged by name).
    pub fn append(&mut self, other: &Mesh) {
        let vo = self.vertices.len() as u32;
        let to = self.triangles.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.triangles
            .extend(other.triangles.iter().map(|t| t.map(|v| v + vo)));
        for (k, v) in &other.regions {
            self.regions
                .entry(k.clone())
                .or_default()
                .extend(v.iter().map(|t| t + to));
        }
    }

    pub fn transformed(&self, f: impl Fn(V3) -> V3) -> Mesh {
        Mesh {
            vertices: self.vertices.iter().map(|p| f(*p)).collect(),
            triangles: self.triangles.clone(),
            regions: self.regions.clone(),
        }
    }

    /// Area-weighted centroid of the surface.
    pub fn surface_centroid(&self) -> V3 {
        let mut c = [0.0; 3];
        let mut total = 0.0;
        for t in 0..self.triangles.len() {
            let [a, b, cc] = self.tri(t);
            let w = 0.5 * norm(self.face_cross(t));
            c = add(c, scale(add(a, add(b, cc)), w / 3.0));
            total += w;
        }
        if total > 0.0 {
            scale(c, 1.0 / total)
        } else {
            geom::centroid(&self.vertices)
        }
    }

    /// True when every edge is shared by exactly two triangles.
    pub fn is_closed(&self) -> bool {
        let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
        for t in &self.triangles {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        !edges.is_empty() && edges.values().all(|&c| c == 2)
    }
}

impl Cloud {
    pub fn bbox(&self) -> Aabb {
        Aabb::of(&self.points)
    }
}

/// An axis-aligned box mesh (outward faces) with regions `bottom`, `top`, `x-`, `x+`, `y-`, `y+`.
pub fn box_mesh(min: V3, max: V3) -> Mesh {
    let v = |i: usize| {
        [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ]
    };
    let vertices: Vec<V3> = (0..8).map(v).collect();
    // Each face as a quad, counter-clockwise seen from outside.
    let faces: [(&str, [u32; 4]); 6] = [
        ("bottom", [0, 2, 3, 1]),
        ("top", [4, 5, 7, 6]),
        ("x-", [0, 4, 6, 2]),
        ("x+", [1, 3, 7, 5]),
        ("y-", [0, 1, 5, 4]),
        ("y+", [2, 6, 7, 3]),
    ];
    let mut m = Mesh::new(vertices, Vec::new());
    for (name, [a, b, c, d]) in faces {
        let t0 = m.triangles.len() as u32;
        m.triangles.push([a, b, c]);
        m.triangles.push([a, c, d]);
        m.regions.insert(name.to_string(), vec![t0, t0 + 1]);
    }
    m
}

/// A UV sphere (outward faces).
pub fn sphere_mesh(center: V3, radius: f64, rings: usize, segments: usize) -> Mesh {
    let mut verts = vec![add(center, [0.0, 0.0, radius])];
    for i in 1..rings {
        let th = std::f64::consts::PI * i as f64 / rings as f64;
        for j in 0..segments {
            let ph = 2.0 * std::f64::consts::PI * j as f64 / segments as f64;
            verts.push(add(
                center,
                [
                    radius * th.sin() * ph.cos(),
                    radius * th.sin() * ph.sin(),
                    radius * th.cos(),
                ],
            ));
        }
    }
    verts.push(add(center, [0.0, 0.0, -radius]));
    let s = segments as u32;
    let ring = |i: usize, j: u32| 1 + (i as u32) * s + (j % s);
    let mut tris = Vec::new();
    for j in 0..s {
        tris.push([0, ring(0, j), ring(0, j + 1)]);
    }
    for i in 0..rings - 2 {
        for j in 0..s {
            let (a, b, c, d) = (ring(i, j), ring(i, j + 1), ring(i + 1, j), ring(i + 1, j + 1));
            tris.push([a, c, d]);
            tris.push([a, d, b]);
        }
    }
    let last = (verts.len() - 1) as u32;
    for j in 0..s {
        tris.push([last, ring(rings - 2, j + 1), ring(rings - 2, j)]);
    }
    Mesh::new(verts, tris)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_is_closed_with_right_volume() {
        let b = box_mesh([0.0, 0.0, 0.0], [2.0, 3.0, 4.0]);
        assert!(b.is_closed());
        assert!((b.volume() - 24.0).abs() < 1e-12);
        let s = b.subdivide().subdivide();
        assert!(s.is_closed());
        assert!((s.volume() - 24.0).abs() < 1e-9);
        assert_eq!(s.regions["top"].len(), 32);
        assert!(!s.region_interior_vertices("top").is_empty());
    }

    #[test]
    fn sphere_volume() {
        let s = sphere_mesh([1.0, 2.0, 3.0], 5.0, 48, 96);
        assert!(s.is_closed());
        let exact = 4.0 / 3.0 * std::f64::consts::PI * 125.0;
        assert!((s.volume() - exact).abs() / exact < 0.01);
    }
}
