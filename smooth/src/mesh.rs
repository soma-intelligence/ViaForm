//! Indexed triangle meshes: volume, area, shells and topology checks.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::SmoothError;

/// A triangle mesh, world mm. Triangles wind counter-clockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    pub fn new(positions: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Self {
        Self { positions, triangles }
    }

    /// From the generative engine's flat layout (`generative::solid::Mesh`: xyz per vertex as
    /// `f32`, three indices per triangle).
    pub fn from_flat(positions: &[f32], indices: &[u32]) -> Self {
        Self {
            positions: positions.as_chunks::<3>().0.iter().map(|p| p.map(|x| x as f64)).collect(),
            triangles: indices.as_chunks::<3>().0.to_vec(),
        }
    }

    /// Back to the flat layout.
    pub fn to_flat(&self) -> (Vec<f32>, Vec<u32>) {
        (self.positions.iter().flat_map(|p| p.map(|x| x as f32)).collect(), self.triangles.iter().flatten().copied().collect())
    }

    /// Every index names a vertex and every coordinate is a number.
    pub fn validate(&self) -> Result<(), SmoothError> {
        let n = self.positions.len();
        if n > u32::MAX as usize {
            return Err(SmoothError::Input("too many vertices".into()));
        }
        if let Some(t) = self.triangles.iter().find(|t| t.iter().any(|&i| i as usize >= n)) {
            return Err(SmoothError::Input(format!("triangle {t:?} names a missing vertex ({n} vertices)")));
        }
        if self.positions.iter().flatten().any(|x| !x.is_finite()) {
            return Err(SmoothError::Input("a vertex coordinate is not a number".into()));
        }
        Ok(())
    }

    pub fn tri(&self, t: usize) -> [[f64; 3]; 3] {
        self.triangles[t].map(|i| self.positions[i as usize])
    }

    /// Enclosed volume, mm³ (signed: negative when the mesh is inside out).
    pub fn volume(&self) -> f64 {
        (0..self.triangles.len()).map(|t| signed_volume(self.tri(t))).sum()
    }

    pub fn area(&self) -> f64 {
        (0..self.triangles.len()).map(|t| tri_area(self.tri(t))).sum()
    }

    /// Bounding box; zeros for an empty mesh.
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        if self.positions.is_empty() {
            return ([0.0; 3], [0.0; 3]);
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in &self.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        (lo, hi)
    }

    /// Triangles grouped by connected shell (sharing a vertex).
    pub fn shells(&self) -> Vec<Vec<usize>> {
        let mut uf = UnionFind::new(self.positions.len());
        for t in &self.triangles {
            uf.union(t[0] as usize, t[1] as usize);
            uf.union(t[0] as usize, t[2] as usize);
        }
        let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, t) in self.triangles.iter().enumerate() {
            groups.entry(uf.find(t[0] as usize)).or_default().push(i);
        }
        let mut out: Vec<Vec<usize>> = groups.into_values().collect();
        out.sort_by_key(|g| g[0]);
        out
    }

    /// Keeps the triangles flagged in `keep` and drops the vertices no triangle uses any more.
    pub fn retain_triangles(&mut self, keep: &[bool]) {
        let tris: Vec<[u32; 3]> = self.triangles.iter().zip(keep).filter(|(_, k)| **k).map(|(t, _)| *t).collect();
        self.triangles = tris;
        self.compact();
    }

    /// Drops unused vertices; answers the old-to-new index map.
    pub fn compact(&mut self) -> Vec<Option<u32>> {
        let mut map = vec![None; self.positions.len()];
        let mut pos = Vec::new();
        for t in &mut self.triangles {
            for i in t.iter_mut() {
                let old = *i as usize;
                let new = *map[old].get_or_insert_with(|| {
                    pos.push(self.positions[old]);
                    (pos.len() - 1) as u32
                });
                *i = new;
            }
        }
        self.positions = pos;
        map
    }

    /// Per-vertex gradient of the enclosed volume (a third of the area-weighted normal): moving
    /// vertex `i` by `d` changes the volume by `g[i]·d` to first order.
    pub fn volume_gradients(&self) -> Vec<[f64; 3]> {
        let mut g = vec![[0.0; 3]; self.positions.len()];
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.positions[i as usize]);
            let f = cross(sub(b, a), sub(c, a));
            for &v in t {
                for k in 0..3 {
                    g[v as usize][k] += f[k] / 6.0;
                }
            }
        }
        g
    }

    /// Area-weighted unit vertex normals.
    pub fn vertex_normals(&self) -> Vec<[f64; 3]> {
        self.volume_gradients().into_iter().map(normalize).collect()
    }

    /// Unique undirected edges.
    pub fn edges(&self) -> Vec<[u32; 2]> {
        let mut e: Vec<[u32; 2]> = self.triangles.iter().flat_map(|t| [0, 1, 2].map(|k| sorted(t[k], t[(k + 1) % 3]))).collect();
        e.sort_unstable();
        e.dedup();
        e
    }

    pub fn topology(&self) -> Topology {
        topology(self)
    }
}

/// Whether a mesh is a closed, orientable 2-manifold, and its shells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topology {
    /// Edges on one triangle only (holes in the surface).
    pub open_edges: usize,
    /// Edges on three or more triangles.
    pub nonmanifold_edges: usize,
    /// Edges on two triangles that run the same way along it (flipped neighbour).
    pub misoriented_edges: usize,
    /// Vertices whose triangles do not form one fan (two cones touching at a point).
    pub nonmanifold_vertices: usize,
    /// Triangles with a repeated vertex or no area.
    pub degenerate_triangles: usize,
    /// Connected shells; bodies enclose material, cavities enclose a void inside a body.
    pub shells: usize,
    pub bodies: usize,
    pub cavities: usize,
    /// Closed, manifold, consistently oriented, no degenerate triangle, not empty.
    pub watertight: bool,
}

fn topology(m: &Mesh) -> Topology {
    let mut directed: HashMap<(u32, u32), u32> = HashMap::with_capacity(3 * m.triangles.len());
    let (lo, hi) = m.bounds();
    let scale = dot(sub(hi, lo), sub(hi, lo)).max(1e-30);
    let mut degenerate = 0;
    for (i, t) in m.triangles.iter().enumerate() {
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || tri_area(m.tri(i)) <= 1e-14 * scale {
            degenerate += 1;
        }
        for k in 0..3 {
            *directed.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
        }
    }
    let (mut open, mut nonmanifold, mut misoriented) = (0, 0, 0);
    for (&(a, b), &n) in &directed {
        let back = directed.get(&(b, a)).copied().unwrap_or(0);
        if (a, b) > (b, a) && back > 0 {
            continue; // counted from the other side
        }
        match n + back {
            1 => open += 1,
            2 if n != 1 => misoriented += 1,
            2 => {}
            _ => nonmanifold += 1,
        }
    }
    // Vertex fans: the edges opposite a vertex must form one connected loop.
    let mut around: Vec<Vec<[u32; 2]>> = vec![Vec::new(); m.positions.len()];
    for t in &m.triangles {
        for k in 0..3 {
            around[t[k] as usize].push([t[(k + 1) % 3], t[(k + 2) % 3]]);
        }
    }
    let mut nonmanifold_vertices = 0;
    for link in &around {
        if link.len() < 2 {
            continue;
        }
        let mut ids: Vec<u32> = link.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        let mut uf = UnionFind::new(ids.len());
        for e in link {
            let a = ids.binary_search(&e[0]).unwrap_or(0);
            let b = ids.binary_search(&e[1]).unwrap_or(0);
            uf.union(a, b);
        }
        let roots = (0..ids.len()).filter(|&i| uf.find(i) == i).count();
        if roots > 1 {
            nonmanifold_vertices += 1;
        }
    }
    let shells = m.shells();
    let mut bodies = 0;
    let mut cavities = 0;
    for s in &shells {
        let v: f64 = s.iter().map(|&t| signed_volume(m.tri(t))).sum();
        if v >= 0.0 {
            bodies += 1;
        } else {
            cavities += 1;
        }
    }
    let watertight = !m.triangles.is_empty() && open == 0 && nonmanifold == 0 && misoriented == 0 && nonmanifold_vertices == 0 && degenerate == 0;
    Topology {
        open_edges: open,
        nonmanifold_edges: nonmanifold,
        misoriented_edges: misoriented,
        nonmanifold_vertices,
        degenerate_triangles: degenerate,
        shells: shells.len(),
        bodies,
        cavities,
        watertight,
    }
}

/// Moves the `movable` vertices along their normals so the enclosed volume reaches `target`,
/// no vertex further than `max_step` in all.
pub(crate) fn correct_volume(m: &mut Mesh, target: f64, movable: &[bool], max_step: f64) {
    let mut moved = 0.0f64;
    for _ in 0..6 {
        let v = m.volume();
        let g = m.volume_gradients();
        let denom: f64 = g.iter().zip(movable).filter(|(_, mv)| **mv).map(|(g, _)| norm(*g)).sum();
        if denom <= 0.0 {
            return;
        }
        let room = (max_step - moved.abs()).max(0.0);
        let step = ((target - v) / denom).clamp(-room, room);
        if step.abs() < 1e-12 * max_step.max(1e-12) {
            return;
        }
        for (i, p) in m.positions.iter_mut().enumerate() {
            if movable[i] {
                let n = normalize(g[i]);
                for k in 0..3 {
                    p[k] += step * n[k];
                }
            }
        }
        moved += step;
    }
}

pub(crate) struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    pub fn new(n: usize) -> Self {
        Self { parent: (0..n).collect() }
    }

    pub fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    pub fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[ra.max(rb)] = ra.min(rb);
        }
    }
}

pub(crate) fn sorted(a: u32, b: u32) -> [u32; 2] {
    if a < b { [a, b] } else { [b, a] }
}

pub(crate) fn signed_volume([a, b, c]: [[f64; 3]; 3]) -> f64 {
    dot(a, cross(b, c)) / 6.0
}

pub(crate) fn tri_area([a, b, c]: [[f64; 3]; 3]) -> f64 {
    0.5 * norm(cross(sub(b, a), sub(c, a)))
}

pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn normalize(a: [f64; 3]) -> [f64; 3] {
    let l = norm(a);
    if l > 0.0 { scale(a, 1.0 / l) } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tetra() -> Mesh {
        Mesh::new(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]])
    }

    #[test]
    fn tetra_volume_and_topology() {
        let m = tetra();
        assert!((m.volume() - 1.0 / 6.0).abs() < 1e-12);
        let t = m.topology();
        assert!(t.watertight, "{t:?}");
        assert_eq!((t.shells, t.bodies, t.cavities), (1, 1, 0));
    }

    #[test]
    fn open_and_flipped_are_caught() {
        let mut m = tetra();
        m.triangles.pop();
        let t = m.topology();
        assert_eq!(t.open_edges, 3);
        assert!(!t.watertight);
        let mut m = tetra();
        m.triangles[0] = [0, 1, 2];
        let t = m.topology();
        assert_eq!(t.misoriented_edges, 3);
        assert!(!t.watertight);
    }

    #[test]
    fn bowtie_vertex_is_nonmanifold() {
        let mut m = tetra();
        let other = tetra();
        let off = m.positions.len() as u32 - 1; // share vertex 3 with the second's vertex 0
        let shift = [0.0, 0.0, 1.0];
        for (i, p) in other.positions.iter().enumerate() {
            if i > 0 {
                m.positions.push([p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]]);
            }
        }
        for t in &other.triangles {
            m.triangles.push(t.map(|i| if i == 0 { 3 } else { off + i }));
        }
        let t = m.topology();
        assert_eq!(t.nonmanifold_vertices, 1, "{t:?}");
    }
}
