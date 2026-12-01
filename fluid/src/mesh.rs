//! Triangle mesh geometry for the fluid engine: STL, BVH, inside test, wall distance (VF-49).
//!
//! A [`Mesh`] holds welded vertices, consistently oriented triangles (flipped at load when the
//! signed volume is negative) and a bounding volume hierarchy over the triangles. It answers:
//!
//! - inside tests by the generalised winding number (Jacobson, Kavan and Sorkine-Hornung 2013),
//!   with the far-field dipole approximation of Barill et al. (2018) on BVH clusters for large
//!   meshes and the exact sum for small ones, threshold 1/2, so small gaps and overlapping
//!   shells still give a sensible solid;
//! - closest ray hits (Moller and Trumbore 1997) through the BVH, which give the wall distance
//!   `q` of the interpolated bounce-back;
//! - voxelisation of the mesh under a rigid transform (rotation, translation, uniform scale) on
//!   the solver's grid, fast enough to redo every step for a moving body.
//!
//! Voxelisation works row by row along x. The transformed triangles are binned by the rows
//! (cell centres in y and z) their projection covers; each row collects the signed crossings
//! of its line with the triangles (point in projected triangle with a symbolic tie-break, so a
//! line through a shared edge or vertex is counted exactly once), sorts them by x and sweeps
//! the cells, a cell being solid when the running crossing count (the winding number of a
//! closed mesh) is at least 1. A row whose count does not come back to zero has crossed a gap
//! or a non-manifold patch; its cells then fall back to the generalised winding number one by
//! one. A watertight mesh never takes the fallback, a leaky one pays only for the rows that
//! see a leak.

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::EngineError;

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// Rigid transform with uniform scale: `world = R (scale * local) + translation`, `R` the unit
/// quaternion `rotation = [w, x, y, z]`. In JSON, `rotation` (quaternion) or `axis` with
/// `angle_deg` (right-handed), `translation` and `scale`, all optional (identity by default).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "TransformSpec", into = "TransformSpec")]
pub struct Transform {
    pub rotation: [f64; 4],
    pub translation: V3,
    pub scale: f64,
}

#[derive(Serialize, Deserialize)]
struct TransformSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rotation: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    axis: Option<V3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    angle_deg: Option<f64>,
    #[serde(default)]
    translation: V3,
    #[serde(default = "one")]
    scale: f64,
}

fn one() -> f64 {
    1.0
}

impl From<TransformSpec> for Transform {
    fn from(s: TransformSpec) -> Transform {
        let mut t = match (s.rotation, s.axis) {
            (Some(q), _) => Transform {
                rotation: q,
                ..Transform::IDENTITY
            },
            (None, Some(a)) => {
                Transform::from_axis_angle(a, s.angle_deg.unwrap_or(0.0).to_radians())
            }
            (None, None) => Transform::IDENTITY,
        };
        t.translation = s.translation;
        t.scale = s.scale;
        t.normalized()
    }
}

impl From<Transform> for TransformSpec {
    fn from(t: Transform) -> TransformSpec {
        TransformSpec {
            rotation: Some(t.rotation),
            axis: None,
            angle_deg: None,
            translation: t.translation,
            scale: t.scale,
        }
    }
}

impl Default for Transform {
    fn default() -> Transform {
        Transform::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        rotation: [1.0, 0.0, 0.0, 0.0],
        translation: [0.0; 3],
        scale: 1.0,
    };

    /// Rotation by `angle` radians about `axis` (any length; a zero axis gives the identity).
    pub fn from_axis_angle(axis: V3, angle: f64) -> Transform {
        let n = norm(axis);
        if n == 0.0 || angle == 0.0 {
            return Transform::IDENTITY;
        }
        let (s, c) = (0.5 * angle).sin_cos();
        Transform {
            rotation: [c, s * axis[0] / n, s * axis[1] / n, s * axis[2] / n],
            ..Transform::IDENTITY
        }
    }

    /// Same transform with a unit quaternion (a zero quaternion becomes the identity).
    pub fn normalized(mut self) -> Transform {
        let q = self.rotation;
        let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        self.rotation = if n > 0.0 && n.is_finite() {
            q.map(|v| v / n)
        } else {
            [1.0, 0.0, 0.0, 0.0]
        };
        self
    }

    /// Rotation matrix, rows.
    pub fn matrix(&self) -> [V3; 3] {
        let [w, x, y, z] = self.rotation;
        [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - w * z),
                2.0 * (x * z + w * y),
            ],
            [
                2.0 * (x * y + w * z),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - w * x),
            ],
            [
                2.0 * (x * z - w * y),
                2.0 * (y * z + w * x),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ]
    }

    /// Local point to world.
    pub fn apply(&self, p: V3) -> V3 {
        let m = self.matrix();
        let s = scale(p, self.scale);
        add([dot(m[0], s), dot(m[1], s), dot(m[2], s)], self.translation)
    }

    /// World point to local.
    pub fn inverse_apply(&self, p: V3) -> V3 {
        let m = self.matrix();
        let d = sub(p, self.translation);
        let r = [
            m[0][0] * d[0] + m[1][0] * d[1] + m[2][0] * d[2],
            m[0][1] * d[0] + m[1][1] * d[1] + m[2][1] * d[2],
            m[0][2] * d[0] + m[1][2] * d[1] + m[2][2] * d[2],
        ];
        scale(r, 1.0 / self.scale)
    }

    /// World direction to local, scaled so that a ray keeps its parameter `t`.
    pub fn inverse_direction(&self, d: V3) -> V3 {
        let m = self.matrix();
        let r = [
            m[0][0] * d[0] + m[1][0] * d[1] + m[2][0] * d[2],
            m[0][1] * d[0] + m[1][1] * d[1] + m[2][1] * d[2],
            m[0][2] * d[0] + m[1][2] * d[1] + m[2][2] * d[2],
        ];
        scale(r, 1.0 / self.scale)
    }

    /// The inverse transform.
    pub fn inverse(&self) -> Transform {
        let [w, x, y, z] = self.rotation;
        let mut t = Transform {
            rotation: [w, -x, -y, -z],
            translation: [0.0; 3],
            scale: 1.0 / self.scale,
        };
        t.translation = scale(t.apply(self.translation), -1.0);
        t
    }

    /// `self` after `first`: `(self.then_after(first)).apply(p) == self.apply(first.apply(p))`.
    pub fn then_after(&self, first: &Transform) -> Transform {
        let [a0, a1, a2, a3] = self.rotation;
        let [b0, b1, b2, b3] = first.rotation;
        let q = [
            a0 * b0 - a1 * b1 - a2 * b2 - a3 * b3,
            a0 * b1 + a1 * b0 + a2 * b3 - a3 * b2,
            a0 * b2 - a1 * b3 + a2 * b0 + a3 * b1,
            a0 * b3 + a1 * b2 - a2 * b1 + a3 * b0,
        ];
        Transform {
            rotation: q,
            translation: self.apply(first.translation),
            scale: self.scale * first.scale,
        }
        .normalized()
    }

    fn check(&self) -> Result<(), EngineError> {
        if !(self.scale > 0.0 && self.scale.is_finite())
            || self
                .rotation
                .iter()
                .chain(&self.translation)
                .any(|v| !v.is_finite())
        {
            return Err(EngineError::new(
                "bad_transform",
                "a mesh transform needs a positive finite scale and finite values",
            ));
        }
        Ok(())
    }
}

/// Edge counts of a mesh after welding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct EdgeReport {
    /// Edges used by one triangle only (holes, gaps).
    pub boundary: usize,
    /// Edges used by more than two triangles, or twice in the same direction (flipped faces).
    pub non_manifold: usize,
}

impl EdgeReport {
    /// Closed, consistently oriented two-manifold.
    pub fn watertight(&self) -> bool {
        self.boundary == 0 && self.non_manifold == 0
    }
}

#[derive(Clone, Debug)]
struct Node {
    min: V3,
    max: V3,
    /// Leaf: first triangle and count. Internal: `start` is the right child, `count` 0; the left
    /// child follows the node.
    start: u32,
    count: u32,
    /// Area-weighted normal sum (twice the vector area) and area-weighted centroid, for the
    /// far-field winding number, and the radius of the node's triangles about that centroid.
    normal: V3,
    center: V3,
    radius: f64,
    area: f64,
}

/// Indexed triangle mesh with a BVH. Coordinates in any length unit (the grid's, once
/// transformed).
#[derive(Clone, Debug)]
pub struct Mesh {
    vertices: Vec<V3>,
    /// Triangles in load order (after welding, dropping degenerate ones and flipping), so a
    /// mesh saved and loaded again has the same triangle list.
    triangles: Vec<[u32; 3]>,
    /// The same triangles in BVH leaf order (node ranges index into this list).
    leaf: Vec<[u32; 3]>,
    nodes: Vec<Node>,
    min: V3,
    max: V3,
    flipped: bool,
}

const LEAF: usize = 4;
/// Exact winding number sum below this many triangles.
const EXACT_BELOW: usize = 256;
/// Far-field acceptance: a cluster is approximated when the query is farther than `BETA` times
/// its radius from its centroid (Barill et al. use 2 with a higher order expansion; the first
/// order term here needs a little more).
const BETA: f64 = 3.0;

impl Mesh {
    /// Mesh from vertices and triangles (indices into `vertices`). Vertices closer than 1e-9 of
    /// the bounding box diagonal are welded, degenerate triangles dropped, and the orientation
    /// flipped when the signed volume is negative (inward normals).
    pub fn from_indexed(vertices: Vec<V3>, triangles: Vec<[u32; 3]>) -> Result<Mesh, EngineError> {
        if let Some(t) = triangles
            .iter()
            .find(|t| t.iter().any(|&i| i as usize >= vertices.len()))
        {
            return Err(EngineError::new(
                "bad_mesh",
                format!("triangle {t:?} refers to a missing vertex"),
            ));
        }
        if vertices.iter().flatten().any(|v| !v.is_finite()) {
            return Err(EngineError::new("bad_mesh", "mesh vertices must be finite"));
        }
        let (vertices, remap) = weld(&vertices);
        let mut tris: Vec<[u32; 3]> = triangles
            .iter()
            .map(|t| t.map(|i| remap[i as usize]))
            .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
            .collect();
        if tris.is_empty() {
            return Err(EngineError::new("bad_mesh", "the mesh has no triangles"));
        }
        let vol: f64 = tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| vertices[i as usize]);
                dot(a, cross(b, c)) / 6.0
            })
            .sum();
        let flipped = vol < 0.0;
        if flipped {
            for t in &mut tris {
                t.swap(1, 2);
            }
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for v in &vertices {
            for a in 0..3 {
                min[a] = min[a].min(v[a]);
                max[a] = max[a].max(v[a]);
            }
        }
        let mut mesh = Mesh {
            vertices,
            leaf: tris.clone(),
            triangles: tris,
            nodes: Vec::new(),
            min,
            max,
            flipped,
        };
        mesh.build_bvh();
        Ok(mesh)
    }

    /// Mesh from STL bytes, binary or ASCII.
    pub fn from_stl_bytes(bytes: &[u8]) -> Result<Mesh, EngineError> {
        let soup = if is_binary_stl(bytes) {
            parse_binary(bytes)?
        } else {
            parse_ascii(bytes)?
        };
        let n = soup.len();
        let tris = (0..n as u32)
            .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
            .collect();
        Mesh::from_indexed(soup.into_iter().flatten().collect(), tris)
    }

    /// Mesh from an STL file.
    pub fn from_stl_path(path: impl AsRef<Path>) -> Result<Mesh, EngineError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| {
            EngineError::new("bad_mesh", format!("cannot read {}: {e}", path.display()))
        })?;
        Mesh::from_stl_bytes(&bytes)
    }

    /// Welded vertices.
    pub fn vertices(&self) -> &[V3] {
        &self.vertices
    }

    /// Triangles (outward orientation), in the order they were given (STL file order, or the
    /// order of `from_indexed`) minus the degenerate ones, so loading is order-preserving and a
    /// reload of a saved mesh gives the same list.
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Whether the input had inward normals and was flipped.
    pub fn was_flipped(&self) -> bool {
        self.flipped
    }

    /// Bounding box in the mesh's own frame.
    pub fn bbox(&self) -> (V3, V3) {
        (self.min, self.max)
    }

    /// Bounding box of the transformed mesh (of its transformed vertices).
    pub fn bbox_transformed(&self, tf: &Transform) -> (V3, V3) {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for v in &self.vertices {
            let w = tf.apply(*v);
            for a in 0..3 {
                min[a] = min[a].min(w[a]);
                max[a] = max[a].max(w[a]);
            }
        }
        (min, max)
    }

    /// Signed volume (positive once oriented). Equals the enclosed volume of a closed mesh.
    pub fn signed_volume(&self) -> f64 {
        self.leaf
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.vertices[i as usize]);
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }

    /// Surface area.
    pub fn area(&self) -> f64 {
        self.leaf
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.vertices[i as usize]);
                0.5 * norm(cross(sub(b, a), sub(c, a)))
            })
            .sum()
    }

    /// Boundary and non-manifold edge counts.
    pub fn edge_report(&self) -> EdgeReport {
        // Per undirected edge: uses in each direction.
        let mut edges: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        for t in &self.triangles {
            for e in 0..3 {
                let (a, b) = (t[e], t[(e + 1) % 3]);
                let entry = edges.entry((a.min(b), a.max(b))).or_default();
                if a < b {
                    entry.0 += 1;
                } else {
                    entry.1 += 1;
                }
            }
        }
        let mut r = EdgeReport::default();
        for (f, b) in edges.values() {
            match (f, b) {
                (1, 1) => {}
                (1, 0) | (0, 1) => r.boundary += 1,
                _ => r.non_manifold += 1,
            }
        }
        r
    }

    /// Triangle `i` of the BVH leaf order.
    fn tri(&self, i: usize) -> [V3; 3] {
        self.leaf[i].map(|v| self.vertices[v as usize])
    }

    fn build_bvh(&mut self) {
        let n = self.leaf.len();
        let cent: Vec<V3> = (0..n)
            .map(|i| {
                let [a, b, c] = self.tri(i);
                scale(add(add(a, b), c), 1.0 / 3.0)
            })
            .collect();
        let mut order: Vec<u32> = (0..n as u32).collect();
        let mut nodes = Vec::with_capacity(2 * n / LEAF + 1);
        build(&mut nodes, &mut order, 0, &cent);
        self.leaf = order.iter().map(|&i| self.leaf[i as usize]).collect();
        // Bounds and far-field moments bottom-up (children follow parents, so reverse order).
        for k in (0..nodes.len()).rev() {
            let (start, count) = (nodes[k].start as usize, nodes[k].count as usize);
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            let mut nsum = [0.0; 3];
            let mut csum = [0.0; 3];
            let mut asum = 0.0;
            if count > 0 {
                for i in start..start + count {
                    let [a, b, c] = self.tri(i);
                    for v in [a, b, c] {
                        for ax in 0..3 {
                            min[ax] = min[ax].min(v[ax]);
                            max[ax] = max[ax].max(v[ax]);
                        }
                    }
                    let nv = cross(sub(b, a), sub(c, a));
                    let ar = 0.5 * norm(nv);
                    nsum = add(nsum, scale(nv, 0.5));
                    csum = add(csum, scale(add(add(a, b), c), ar / 3.0));
                    asum += ar;
                }
            } else {
                for child in [k + 1, start] {
                    let ch = &nodes[child];
                    for ax in 0..3 {
                        min[ax] = min[ax].min(ch.min[ax]);
                        max[ax] = max[ax].max(ch.max[ax]);
                    }
                    nsum = add(nsum, ch.normal);
                    csum = add(csum, scale(ch.center, ch.area));
                    asum += ch.area;
                }
            }
            let center = if asum > 0.0 {
                scale(csum, 1.0 / asum)
            } else {
                scale(add(min, max), 0.5)
            };
            // Radius: farthest bounding box corner from the centre (bounds every triangle).
            let mut r2: f64 = 0.0;
            for c in 0..8 {
                let p = [
                    if c & 1 == 0 { min[0] } else { max[0] },
                    if c & 2 == 0 { min[1] } else { max[1] },
                    if c & 4 == 0 { min[2] } else { max[2] },
                ];
                r2 = r2.max(dot(sub(p, center), sub(p, center)));
            }
            let node = &mut nodes[k];
            node.min = min;
            node.max = max;
            node.normal = nsum;
            node.center = center;
            node.radius = r2.sqrt();
            node.area = asum;
        }
        self.nodes = nodes;
    }

    /// Generalised winding number at `p` (mesh frame): 1 inside a closed mesh, 0 outside,
    /// fractional near holes. Exact sum below 256 triangles, BVH far-field approximation above.
    pub fn winding_number(&self, p: V3) -> f64 {
        if self.leaf.len() < EXACT_BELOW {
            return self.winding_number_exact(p);
        }
        let mut stack = [0u32; 64];
        let mut sp = 1;
        let mut omega = 0.0;
        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            let r = sub(node.center, p);
            let d2 = dot(r, r);
            if d2 > BETA * BETA * node.radius * node.radius {
                // Dipole: solid angle of a small oriented patch of vector area N at distance r.
                omega += dot(node.normal, r) / (d2 * d2.sqrt());
                continue;
            }
            if node.count > 0 {
                for i in node.start as usize..(node.start + node.count) as usize {
                    omega += solid_angle(self.tri(i), p);
                }
            } else {
                let k = stack[sp] as usize;
                stack[sp] = node.start;
                stack[sp + 1] = (k + 1) as u32;
                sp += 2;
            }
        }
        omega / (4.0 * std::f64::consts::PI)
    }

    /// Exact generalised winding number (sum over every triangle).
    pub fn winding_number_exact(&self, p: V3) -> f64 {
        let s: f64 = (0..self.leaf.len())
            .map(|i| solid_angle(self.tri(i), p))
            .sum();
        s / (4.0 * std::f64::consts::PI)
    }

    /// Inside test (mesh frame): winding number at least 1/2.
    pub fn contains(&self, p: V3) -> bool {
        (0..3).all(|a| p[a] >= self.min[a] && p[a] <= self.max[a]) && self.winding_number(p) >= 0.5
    }

    /// Inside test for the transformed mesh (world point).
    pub fn contains_transformed(&self, tf: &Transform, p: V3) -> bool {
        self.contains(tf.inverse_apply(p))
    }

    /// First `t >= 0` at which the ray `p + t d` meets a triangle (either side), mesh frame.
    pub fn ray_hit(&self, p: V3, d: V3) -> Option<f64> {
        self.ray_hit_within(p, d, f64::INFINITY)
    }

    /// Same as [`Mesh::ray_hit`], ignoring hits beyond `t_max`.
    pub fn ray_hit_within(&self, p: V3, d: V3, t_max: f64) -> Option<f64> {
        let inv = d.map(|v| 1.0 / v);
        let mut best = t_max;
        let mut found = false;
        let mut stack = [0u32; 64];
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let k = stack[sp] as usize;
            let node = &self.nodes[k];
            if !slab(node.min, node.max, p, inv, best) {
                continue;
            }
            if node.count > 0 {
                for i in node.start as usize..(node.start + node.count) as usize {
                    if let Some(t) = ray_triangle(self.tri(i), p, d)
                        && t <= best
                    {
                        best = t;
                        found = true;
                    }
                }
            } else {
                stack[sp] = node.start;
                stack[sp + 1] = (k + 1) as u32;
                sp += 2;
            }
        }
        found.then_some(best)
    }

    /// Ray hit for the transformed mesh: world ray, same parameter `t`.
    pub fn ray_hit_transformed(&self, tf: &Transform, p: V3, d: V3) -> Option<f64> {
        self.ray_hit(tf.inverse_apply(p), tf.inverse_direction(d))
    }

    /// Solid mask of the transformed mesh on `dims` cells of edge `h`, corner at `origin`, same
    /// cell-centre rule and index order as [`crate::geometry::voxelize`].
    pub fn voxelize_transformed(
        &self,
        tf: &Transform,
        dims: [usize; 3],
        h: f64,
        origin: V3,
    ) -> Vec<bool> {
        let mut out = vec![false; dims[0] * dims[1] * dims[2]];
        self.voxelize_into(tf, dims, h, origin, &mut out);
        out
    }

    /// Marks the cells inside the transformed mesh solid in `out` (leaves the others alone, so
    /// several bodies can share one mask). `out.len()` must be `nx * ny * nz`.
    pub fn voxelize_into(
        &self,
        tf: &Transform,
        dims: [usize; 3],
        h: f64,
        origin: V3,
        out: &mut [bool],
    ) {
        let [nx, ny, nz] = dims;
        assert_eq!(out.len(), nx * ny * nz, "mask length does not match dims");
        if nx == 0 || ny == 0 || nz == 0 || tf.check().is_err() || h.is_nan() || h <= 0.0 {
            return;
        }
        let world: Vec<V3> = self.vertices.par_iter().map(|v| tf.apply(*v)).collect();
        let (wmin, wmax) = world.iter().fold(
            ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
            |(mut lo, mut hi), v| {
                for a in 0..3 {
                    lo[a] = lo[a].min(v[a]);
                    hi[a] = hi[a].max(v[a]);
                }
                (lo, hi)
            },
        );
        // Cell index range whose centres lie in [lo, hi] along an axis.
        let range = |a: usize, lo: f64, hi: f64, n: usize| -> Option<(usize, usize)> {
            let first = ((lo - origin[a]) / h - 0.5).ceil().max(0.0);
            let last = ((hi - origin[a]) / h - 0.5).floor().min(n as f64 - 1.0);
            (first <= last).then_some((first as usize, last as usize))
        };
        let (Some((j0, j1)), Some((k0, k1)), Some((i0, i1))) = (
            range(1, wmin[1], wmax[1], ny),
            range(2, wmin[2], wmax[2], nz),
            range(0, wmin[0], wmax[0], nx),
        ) else {
            return;
        };
        let (rj, rk) = (j1 - j0 + 1, k1 - k0 + 1);
        // Bin the triangles by the rows (j, k) their yz bounding box covers (CSR layout).
        let spans: Vec<Option<(usize, usize, usize, usize)>> = self
            .leaf
            .par_iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| world[i as usize]);
                let ylo = a[1].min(b[1]).min(c[1]);
                let yhi = a[1].max(b[1]).max(c[1]);
                let zlo = a[2].min(b[2]).min(c[2]);
                let zhi = a[2].max(b[2]).max(c[2]);
                let (ja, jb) = range(1, ylo, yhi, ny)?;
                let (ka, kb) = range(2, zlo, zhi, nz)?;
                Some((ja, jb, ka, kb))
            })
            .collect();
        let mut start = vec![0u32; rj * rk + 1];
        for (ja, jb, ka, kb) in spans.iter().flatten() {
            for k in *ka..=*kb {
                for j in *ja..=*jb {
                    start[(k - k0) * rj + (j - j0) + 1] += 1;
                }
            }
        }
        for r in 0..rj * rk {
            start[r + 1] += start[r];
        }
        let mut fill = start.clone();
        let mut bins = vec![0u32; start[rj * rk] as usize];
        for (t, s) in spans.iter().enumerate() {
            if let Some((ja, jb, ka, kb)) = s {
                for k in *ka..=*kb {
                    for j in *ja..=*jb {
                        let r = (k - k0) * rj + (j - j0);
                        bins[fill[r] as usize] = t as u32;
                        fill[r] += 1;
                    }
                }
            }
        }
        let inv = tf.inverse();
        out.par_chunks_mut(nx * ny)
            .enumerate()
            .filter(|(k, _)| (k0..=k1).contains(k))
            .for_each(|(k, plane)| {
                let z = origin[2] + (k as f64 + 0.5) * h;
                let mut hits: Vec<(f64, i32)> = Vec::new();
                for j in j0..=j1 {
                    let y = origin[1] + (j as f64 + 0.5) * h;
                    let r = (k - k0) * rj + (j - j0);
                    hits.clear();
                    for &t in &bins[start[r] as usize..start[r + 1] as usize] {
                        let tri = self.leaf[t as usize];
                        if let Some(hit) = row_crossing(tri, &world, y, z) {
                            hits.push(hit);
                        }
                    }
                    if hits.is_empty() {
                        continue;
                    }
                    let row = &mut plane[j * nx..(j + 1) * nx];
                    if hits.iter().map(|h| h.1).sum::<i32>() != 0 {
                        // The line went through a gap: winding number cell by cell.
                        for (i, cell) in row.iter_mut().enumerate().take(i1 + 1).skip(i0) {
                            let p = [origin[0] + (i as f64 + 0.5) * h, y, z];
                            if self.winding_number(inv.apply(p)) >= 0.5 {
                                *cell = true;
                            }
                        }
                        continue;
                    }
                    hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                    let mut w = 0;
                    let mut next = 0;
                    for (i, cell) in row.iter_mut().enumerate().take(i1 + 1).skip(i0) {
                        let x = origin[0] + (i as f64 + 0.5) * h;
                        while next < hits.len() && hits[next].0 < x {
                            w += hits[next].1;
                            next += 1;
                        }
                        if w >= 1 {
                            *cell = true;
                        }
                    }
                }
            });
    }
}

/// Wall distance function for [`crate::Solver::set_wall_distance`] from a transformed mesh on
/// a grid of edge `h` with its corner at `origin`, the mesh counterpart of
/// [`crate::geometry::wall_distance`].
pub fn wall_distance<'a>(
    mesh: &'a Mesh,
    tf: &Transform,
    h: f64,
    origin: V3,
) -> impl Fn(V3, V3) -> Option<f64> + 'a {
    let inv = tf.inverse();
    move |p, d| {
        let pp = [
            origin[0] + (p[0] + 0.5) * h,
            origin[1] + (p[1] + 0.5) * h,
            origin[2] + (p[2] + 0.5) * h,
        ];
        let dd = [d[0] * h, d[1] * h, d[2] * h];
        let lp = inv.apply(pp);
        let ld = sub(inv.apply(add(pp, dd)), lp);
        mesh.ray_hit_within(lp, ld, 1.0 + 1e-9)
    }
}

fn build(nodes: &mut Vec<Node>, order: &mut [u32], offset: usize, cent: &[V3]) -> usize {
    let k = nodes.len();
    nodes.push(Node {
        min: [0.0; 3],
        max: [0.0; 3],
        start: offset as u32,
        count: order.len() as u32,
        normal: [0.0; 3],
        center: [0.0; 3],
        radius: 0.0,
        area: 0.0,
    });
    if order.len() <= LEAF {
        return k;
    }
    // Median split along the widest axis of the centroids.
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &i in order.iter() {
        let c = cent[i as usize];
        for a in 0..3 {
            lo[a] = lo[a].min(c[a]);
            hi[a] = hi[a].max(c[a]);
        }
    }
    let axis = (0..3)
        .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
        .unwrap_or(0);
    let mid = order.len() / 2;
    order.select_nth_unstable_by(mid, |&a, &b| {
        cent[a as usize][axis].total_cmp(&cent[b as usize][axis])
    });
    let (left, right) = order.split_at_mut(mid);
    build(nodes, left, offset, cent);
    let r = build(nodes, right, offset + mid, cent);
    nodes[k].start = r as u32;
    nodes[k].count = 0;
    k
}

/// Signed crossing of the line `(y, z)` along +x with a world triangle: `(x, +1)` entering,
/// `(x, -1)` leaving. Point in projected triangle with exact edge functions per canonical edge
/// and a symbolic perturbation of the point (`y - delta`, `z + epsilon`) for ties, so a line
/// through a shared edge or vertex of a closed mesh counts exactly once.
fn row_crossing(tri: [u32; 3], world: &[V3], y: f64, z: f64) -> Option<(f64, i32)> {
    let v = tri.map(|i| world[i as usize]);
    let area =
        (v[1][1] - v[0][1]) * (v[2][2] - v[0][2]) - (v[1][2] - v[0][2]) * (v[2][1] - v[0][1]);
    if area == 0.0 {
        return None;
    }
    let pos = area > 0.0;
    let mut lam = [0.0; 3];
    for e in 0..3 {
        let (ia, ib) = (tri[e], tri[(e + 1) % 3]);
        let (a, b) = (v[e], v[(e + 1) % 3]);
        // Canonical order: by vertex position (y, then z, then index), so the two triangles
        // sharing an edge compute the same value with opposite signs.
        let forward = (a[1], a[2], ia) < (b[1], b[2], ib);
        let (p, q) = if forward { (a, b) } else { (b, a) };
        let ecan = (q[1] - p[1]) * (z - p[2]) - (q[2] - p[2]) * (y - p[1]);
        // A zero counts as positive: the perturbation direction (-delta, 1) gives
        // dy + delta dz > 0 for every canonical edge (dy > 0, or dy = 0 and dz > 0).
        let s_can = ecan > 0.0 || (ecan == 0.0 && (q[1] - p[1] > 0.0 || q[2] - p[2] > 0.0));
        let s = if forward { s_can } else { !s_can };
        if s != pos {
            return None;
        }
        // Barycentric weight of the vertex opposite this edge.
        lam[(e + 2) % 3] = if forward { ecan } else { -ecan };
    }
    let sum = lam[0] + lam[1] + lam[2];
    let x = if sum != 0.0 {
        (lam[0] * v[0][0] + lam[1] * v[1][0] + lam[2] * v[2][0]) / sum
    } else {
        (v[0][0] + v[1][0] + v[2][0]) / 3.0
    };
    // Outward normal with a positive x component: the +x ray leaves the solid there.
    Some((x, if pos { -1 } else { 1 }))
}

/// Signed solid angle of a triangle seen from `p` (Van Oosterom and Strackee 1983).
fn solid_angle(t: [V3; 3], p: V3) -> f64 {
    let a = sub(t[0], p);
    let b = sub(t[1], p);
    let c = sub(t[2], p);
    let (la, lb, lc) = (norm(a), norm(b), norm(c));
    let num = dot(a, cross(b, c));
    let den = la * lb * lc + dot(a, b) * lc + dot(a, c) * lb + dot(b, c) * la;
    if num == 0.0 && den <= 0.0 {
        // On the triangle's plane (inside or on it): no contribution.
        return 0.0;
    }
    2.0 * num.atan2(den)
}

/// Ray and box slab test, `t` in [0, t_max].
fn slab(min: V3, max: V3, p: V3, inv: V3, t_max: f64) -> bool {
    let mut t0: f64 = 0.0;
    let mut t1 = t_max;
    for a in 0..3 {
        let u = (min[a] - p[a]) * inv[a];
        let v = (max[a] - p[a]) * inv[a];
        // NaN (0 times infinity: the ray lies in the slab's plane) keeps the interval.
        let (lo, hi) = if u <= v { (u, v) } else { (v, u) };
        if lo.is_nan() || hi.is_nan() {
            if p[a] < min[a] || p[a] > max[a] {
                return false;
            }
            continue;
        }
        t0 = t0.max(lo);
        t1 = t1.min(hi);
        if t0 > t1 * (1.0 + 4.0 * f64::EPSILON) + 1e-300 {
            return false;
        }
    }
    true
}

/// Moller-Trumbore ray and triangle intersection, both sides, edges included with a relative
/// tolerance so a ray through a shared edge cannot slip between the two triangles.
fn ray_triangle(t: [V3; 3], p: V3, d: V3) -> Option<f64> {
    const EPS: f64 = 1e-12;
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let pv = cross(d, e2);
    let det = dot(e1, pv);
    let scale_ = norm(e1) * norm(e2) * norm(d);
    if det.abs() <= 1e-14 * scale_ {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(p, t[0]);
    let u = dot(s, pv) * inv;
    if !(-EPS..=1.0 + EPS).contains(&u) {
        return None;
    }
    let qv = cross(s, e1);
    let v = dot(d, qv) * inv;
    if v < -EPS || u + v > 1.0 + EPS {
        return None;
    }
    let tt = dot(e2, qv) * inv;
    (tt >= -EPS).then_some(tt.max(0.0))
}

/// Welds vertices closer than 1e-9 of the bounding box diagonal (hash grid, 27 neighbours).
fn weld(v: &[V3]) -> (Vec<V3>, Vec<u32>) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in v {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let diag = if v.is_empty() { 0.0 } else { norm(sub(hi, lo)) };
    let tol = if diag > 0.0 { 1e-9 * diag } else { 1e-300 };
    let key = |p: V3| p.map(|x| (x / tol).floor() as i64);
    let mut grid: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut out: Vec<V3> = Vec::new();
    let mut remap = Vec::with_capacity(v.len());
    for p in v {
        let k = key(*p);
        let mut found = None;
        'search: for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if let Some(list) = grid.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                        for &i in list {
                            if norm(sub(out[i as usize], *p)) <= tol {
                                found = Some(i);
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
        let i = found.unwrap_or_else(|| {
            let i = out.len() as u32;
            out.push(*p);
            grid.entry(k).or_default().push(i);
            i
        });
        remap.push(i);
    }
    (out, remap)
}

fn is_binary_stl(b: &[u8]) -> bool {
    if b.len() < 84 {
        return false;
    }
    let n = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize;
    // Exact size wins: some binary files start their header with "solid".
    if n.checked_mul(50).and_then(|v| v.checked_add(84)) == Some(b.len()) {
        return true;
    }
    !b.trim_ascii_start().starts_with(b"solid")
}

fn parse_binary(b: &[u8]) -> Result<Vec<[V3; 3]>, EngineError> {
    let n = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize;
    if b.len() < 84 + 50 * n {
        return Err(EngineError::new(
            "bad_mesh",
            format!(
                "binary STL announces {n} triangles but is {} bytes",
                b.len()
            ),
        ));
    }
    let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as f64;
    Ok((0..n)
        .map(|t| {
            let o = 84 + 50 * t + 12;
            [0, 1, 2].map(|v| [f(o + 12 * v), f(o + 12 * v + 4), f(o + 12 * v + 8)])
        })
        .collect())
}

fn parse_ascii(b: &[u8]) -> Result<Vec<[V3; 3]>, EngineError> {
    let text = std::str::from_utf8(b)
        .map_err(|_| EngineError::new("bad_mesh", "the STL is neither binary nor ASCII text"))?;
    let mut verts: Vec<V3> = Vec::new();
    let mut words = text.split_ascii_whitespace();
    while let Some(w) = words.next() {
        if w.eq_ignore_ascii_case("vertex") {
            let mut p = [0.0; 3];
            for c in &mut p {
                *c = words
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .ok_or_else(|| EngineError::new("bad_mesh", "bad vertex line in ASCII STL"))?;
            }
            verts.push(p);
        }
    }
    if verts.is_empty() || !verts.len().is_multiple_of(3) {
        return Err(EngineError::new(
            "bad_mesh",
            format!(
                "ASCII STL has {} vertices, not a multiple of 3",
                verts.len()
            ),
        ));
    }
    Ok(verts.chunks(3).map(|c| [c[0], c[1], c[2]]).collect())
}

/// Binary STL bytes of a triangle soup (test and export helper).
pub fn to_binary_stl(mesh: &Mesh) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out.extend_from_slice(&(mesh.triangles.len() as u32).to_le_bytes());
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|v| mesh.vertices[v as usize]);
        let n = cross(sub(b, a), sub(c, a));
        let l = norm(n).max(1e-300);
        for v in [scale(n, 1.0 / l), a, b, c] {
            for x in v {
                out.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// A mesh shared by reference, with the file it came from. Serialised as `{"path": ...}` when
/// loaded from a file, otherwise inline as `{"vertices": [...], "triangles": [...]}`; also
/// accepts `{"stl_ascii": "solid ..."}`. Deserialising loads and indexes the mesh.
#[derive(Clone)]
pub struct MeshRef {
    pub mesh: std::sync::Arc<Mesh>,
    pub path: Option<String>,
}

impl MeshRef {
    pub fn new(mesh: Mesh) -> MeshRef {
        MeshRef {
            mesh: std::sync::Arc::new(mesh),
            path: None,
        }
    }

    pub fn from_path(path: &str) -> Result<MeshRef, EngineError> {
        Ok(MeshRef {
            mesh: std::sync::Arc::new(Mesh::from_stl_path(path)?),
            path: Some(path.to_string()),
        })
    }
}

impl std::fmt::Debug for MeshRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeshRef")
            .field("path", &self.path)
            .field("triangles", &self.mesh.triangles.len())
            .finish()
    }
}

impl PartialEq for MeshRef {
    fn eq(&self, other: &MeshRef) -> bool {
        std::sync::Arc::ptr_eq(&self.mesh, &other.mesh)
            || (self.path.is_some() && self.path == other.path)
            || (self.path.is_none()
                && other.path.is_none()
                && self.mesh.vertices == other.mesh.vertices
                && self.mesh.triangles == other.mesh.triangles)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum MeshSpec {
    Path {
        path: String,
    },
    Inline {
        vertices: Vec<V3>,
        triangles: Vec<[u32; 3]>,
    },
    Ascii {
        stl_ascii: String,
    },
}

impl Serialize for MeshRef {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.path {
            Some(p) => MeshSpec::Path { path: p.clone() }.serialize(s),
            None => MeshSpec::Inline {
                vertices: self.mesh.vertices.clone(),
                triangles: self.mesh.triangles.clone(),
            }
            .serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for MeshRef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<MeshRef, D::Error> {
        use serde::de::Error;
        let r = match MeshSpec::deserialize(d)? {
            MeshSpec::Path { path } => MeshRef::from_path(&path),
            MeshSpec::Inline {
                vertices,
                triangles,
            } => Mesh::from_indexed(vertices, triangles).map(MeshRef::new),
            MeshSpec::Ascii { stl_ascii } => {
                Mesh::from_stl_bytes(stl_ascii.as_bytes()).map(MeshRef::new)
            }
        };
        r.map_err(|e| D::Error::custom(e.message))
    }
}
