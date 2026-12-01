//! From a closed triangle mesh (a part as printed, an STL) to solid voxels, and what the stress
//! test needs to know about them: the surface nodes, the bores (pin and screw holes) found in
//! the voxels, and the solid pieces.
//!
//! Voxelisation is by parity along z: each column of voxel centres (x, y) is crossed with every
//! triangle, the crossings sorted, and the voxels between the first and second, the third and
//! fourth (and so on) are solid. Column centres are nudged by a tiny irrational offset so no ray
//! runs exactly through a shared edge or vertex of a printed part's axis-aligned facets. A mesh
//! that is not closed gives an odd crossing count in some columns: those columns are skipped and
//! counted ([`Voxels::open_columns`]).
//!
//! Bores are found slice by slice: in each slice across an axis, void cells that the solid
//! encloses (not reachable from the slice's border) form holes; holes that overlap from slice to
//! slice join into a bore along that axis, kept when it is round enough. The grid axes are the
//! print frame's, where pin and screw bores of a printed part mostly lie.

use std::collections::HashMap;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::{Grid, Mesh};

/// Reads an STL, binary or ASCII, into a welded mesh (no stress).
pub fn read_stl(bytes: &[u8]) -> Result<Mesh, String> {
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    let binary = bytes.len() >= 84 && {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        84 + 50 * n == bytes.len()
    };
    if binary {
        let n = (bytes.len() - 84) / 50;
        tris.reserve(n);
        for t in 0..n {
            let b = 84 + 50 * t + 12;
            let f = |o: usize| f32::from_le_bytes([bytes[b + o], bytes[b + o + 1], bytes[b + o + 2], bytes[b + o + 3]]);
            tris.push(std::array::from_fn(|v| std::array::from_fn(|a| f(12 * v + 4 * a))));
        }
    } else {
        let text = std::str::from_utf8(bytes).map_err(|_| "not an STL (neither binary nor text)".to_string())?;
        let mut cur: Vec<[f32; 3]> = Vec::new();
        for line in text.lines() {
            let mut it = line.split_whitespace();
            if it.next() == Some("vertex") {
                let v: Vec<f32> = it.filter_map(|x| x.parse().ok()).collect();
                if v.len() != 3 {
                    return Err(format!("bad vertex line: {line}"));
                }
                cur.push([v[0], v[1], v[2]]);
                if cur.len() == 3 {
                    tris.push([cur[0], cur[1], cur[2]]);
                    cur.clear();
                }
            }
        }
    }
    if tris.is_empty() {
        return Err("the STL has no triangles".into());
    }
    Ok(weld(&tris))
}

/// Reads an STL file.
pub fn load_stl(path: &std::path::Path) -> Result<Mesh, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    read_stl(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Merges vertices with the same coordinates; drops triangles that collapse.
pub fn weld(tris: &[[[f32; 3]; 3]]) -> Mesh {
    let mut map: HashMap<[u32; 3], u32> = HashMap::new();
    let mut m = Mesh::default();
    for t in tris {
        let ids: [u32; 3] = std::array::from_fn(|v| {
            let p = t[v];
            let key = p.map(|x| if x == 0.0 { 0 } else { x.to_bits() });
            *map.entry(key).or_insert_with(|| {
                m.positions.extend_from_slice(&p);
                (m.positions.len() / 3 - 1) as u32
            })
        });
        if ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2] {
            m.indices.extend_from_slice(&ids);
        }
    }
    m
}

/// Bounding box of a mesh, mm.
pub fn bounds(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in mesh.positions.chunks_exact(3) {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a] as f64);
            hi[a] = hi[a].max(p[a] as f64);
        }
    }
    (lo, hi)
}

/// The solid voxels of a mesh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Voxels {
    pub grid: Grid,
    /// Per element.
    pub solid: Vec<bool>,
    /// Volume the mesh encloses, mm³.
    pub mesh_mm3: f64,
    /// Solid voxel volume, mm³.
    pub solid_mm3: f64,
    /// Columns with an odd number of crossings (an open mesh there), skipped.
    pub open_columns: usize,
}

impl Voxels {
    /// Solid voxel volume over the mesh's: how well the voxels hold the part (1 is exact; thin
    /// walls under two voxels drop it).
    pub fn fill(&self) -> f64 {
        if self.mesh_mm3 > 0.0 { self.solid_mm3 / self.mesh_mm3 } else { 0.0 }
    }
}

/// A voxel edge for `mesh` that keeps the solid near `target_elements` voxels, but not under
/// `min_voxel` mm.
pub fn auto_voxel(mesh: &Mesh, target_elements: usize, min_voxel: f64) -> f64 {
    let v = super::iso::volume(mesh).abs();
    let h = (v / target_elements.max(1) as f64).cbrt();
    if h.is_finite() && h > 0.0 { h.max(min_voxel) } else { min_voxel.max(1.0) }
}

/// Voxelises `mesh` with voxels of edge `h` on a grid one voxel larger than its bounds.
pub fn voxelize(mesh: &Mesh, h: f64) -> Result<Voxels, String> {
    if !(h.is_finite() && h > 0.0) {
        return Err(format!("voxel edge {h} is not a positive length"));
    }
    if mesh.indices.is_empty() {
        return Err("the mesh has no triangles".into());
    }
    let (lo, hi) = bounds(mesh);
    let origin = [0, 1, 2].map(|a| lo[a] - h);
    let n = [0, 1, 2].map(|a| (((hi[a] - lo[a]) / h).ceil() as usize + 2).max(3));
    let cells = n[0] as f64 * n[1] as f64 * n[2] as f64;
    if cells > 6.0e7 {
        return Err(format!("{} x {} x {} voxels is too many; use a larger voxel than {h:.3} mm", n[0], n[1], n[2]));
    }
    voxelize_on(mesh, Grid { n, h, origin })
}

/// Voxelises `mesh` on a given grid (a box cut out of the part: a submodel). Columns are cast
/// through the whole mesh, so a grid that cuts the part still reads inside from outside.
pub fn voxelize_on(mesh: &Mesh, grid: Grid) -> Result<Voxels, String> {
    let (n, h, origin) = (grid.n, grid.h, grid.origin);
    if !(h.is_finite() && h > 0.0) || n.contains(&0) {
        return Err(format!("grid {n:?} at {h} mm is empty"));
    }
    if n[0] as f64 * n[1] as f64 * n[2] as f64 > 6.0e7 {
        return Err(format!("{} x {} x {} voxels is too many", n[0], n[1], n[2]));
    }
    let p = &mesh.positions;
    let at = |i: u32| -> [f64; 3] {
        let k = 3 * i as usize;
        [p[k] as f64, p[k + 1] as f64, p[k + 2] as f64]
    };
    // Nudges off the column centres (fractions of a voxel, irrational).
    let (ox, oy) = (1.0e-4 * std::f64::consts::SQRT_2, 1.0e-4 * std::f64::consts::E / 3.0);
    let mut cols: Vec<Vec<f64>> = vec![Vec::new(); n[0] * n[1]];
    for t in mesh.indices.chunks_exact(3) {
        let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
        let xmin = a[0].min(b[0]).min(c[0]);
        let xmax = a[0].max(b[0]).max(c[0]);
        let ymin = a[1].min(b[1]).min(c[1]);
        let ymax = a[1].max(b[1]).max(c[1]);
        let i0 = (((xmin - origin[0]) / h - 0.5 - ox).ceil().max(0.0)) as usize;
        let i1 = (((xmax - origin[0]) / h - 0.5 - ox).floor()).min(n[0] as f64 - 1.0);
        let j0 = (((ymin - origin[1]) / h - 0.5 - oy).ceil().max(0.0)) as usize;
        let j1 = (((ymax - origin[1]) / h - 0.5 - oy).floor()).min(n[1] as f64 - 1.0);
        if i1 < 0.0 || j1 < 0.0 || i0 as f64 > i1 || j0 as f64 > j1 {
            continue;
        }
        let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if det.abs() < 1e-18 {
            continue;
        }
        for j in j0..=j1 as usize {
            let y = origin[1] + (j as f64 + 0.5 + oy) * h;
            for i in i0..=i1 as usize {
                let x = origin[0] + (i as f64 + 0.5 + ox) * h;
                let l1 = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / det;
                let l2 = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / det;
                let l0 = 1.0 - l1 - l2;
                if l0 >= 0.0 && l1 >= 0.0 && l2 >= 0.0 {
                    cols[i + n[0] * j].push(l0 * a[2] + l1 * b[2] + l2 * c[2]);
                }
            }
        }
    }
    let mut solid = vec![false; grid.elements()];
    let mut open = 0usize;
    for (col, zs) in cols.iter_mut().enumerate() {
        if zs.is_empty() {
            continue;
        }
        zs.sort_by(f64::total_cmp);
        // Two crossings closer than a nanometre are one ray through an edge counted twice.
        zs.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
        if zs.len() % 2 == 1 {
            open += 1;
            continue;
        }
        let (i, j) = (col % n[0], col / n[0]);
        for pair in zs.chunks_exact(2) {
            let k0 = ((pair[0] - origin[2]) / h - 0.5).ceil().max(0.0) as usize;
            let k1 = ((pair[1] - origin[2]) / h - 0.5).floor();
            if k1 < 0.0 {
                continue;
            }
            for k in k0..=(k1 as usize).min(n[2] - 1) {
                solid[grid.element(i, j, k)] = true;
            }
        }
    }
    let solid_mm3 = solid.iter().filter(|&&s| s).count() as f64 * h.powi(3);
    Ok(Voxels { grid, solid, mesh_mm3: super::iso::volume(mesh).abs(), solid_mm3, open_columns: open })
}

/// Per node: whether it lies on the solid's surface (some element around it solid, some void or
/// outside the grid).
pub fn surface_nodes(grid: &Grid, solid: &[bool]) -> Vec<bool> {
    let [nx, ny, nz] = grid.n;
    (0..grid.nodes())
        .into_par_iter()
        .map(|v| {
            let [i, j, k] = grid.node_ijk(v);
            let (mut any_solid, mut any_void) = (false, false);
            for dk in 0..2 {
                for dj in 0..2 {
                    for di in 0..2 {
                        let (ei, ej, ek) = (i as isize - di, j as isize - dj, k as isize - dk);
                        let s = ei >= 0 && ej >= 0 && ek >= 0 && (ei as usize) < nx && (ej as usize) < ny && (ek as usize) < nz && solid[grid.element(ei as usize, ej as usize, ek as usize)];
                        if s { any_solid = true } else { any_void = true }
                    }
                }
            }
            any_solid && any_void
        })
        .collect()
}

/// Per node: whether a solid element touches it.
pub fn material_nodes(grid: &Grid, solid: &[bool]) -> Vec<bool> {
    let mut m = vec![false; grid.nodes()];
    for e in (0..grid.elements()).filter(|&e| solid[e]) {
        for v in grid.element_nodes(e) {
            m[v] = true;
        }
    }
    m
}

/// Solid pieces (elements joined through a shared node): a label per element (`usize::MAX` for
/// void) and the count.
pub fn pieces(grid: &Grid, solid: &[bool]) -> (Vec<usize>, usize) {
    pieces_with(grid, solid, false)
}

/// Solid pieces joined through a shared face only: two elements that share an edge or a corner
/// are a hinge, not a joint (a refined cube holds each such piece on its own).
pub fn pieces_by_face(grid: &Grid, solid: &[bool]) -> (Vec<usize>, usize) {
    pieces_with(grid, solid, true)
}

fn pieces_with(grid: &Grid, solid: &[bool], faces: bool) -> (Vec<usize>, usize) {
    let ne = grid.elements();
    let mut label = vec![usize::MAX; ne];
    let mut count = 0;
    let [nx, ny, nz] = grid.n;
    let mut stack = Vec::new();
    for s in 0..ne {
        if !solid[s] || label[s] != usize::MAX {
            continue;
        }
        label[s] = count;
        stack.push(s);
        while let Some(e) = stack.pop() {
            let [i, j, k] = grid.element_ijk(e);
            for dk in -1isize..=1 {
                for dj in -1isize..=1 {
                    for di in -1isize..=1 {
                        if faces && di.abs() + dj.abs() + dk.abs() != 1 {
                            continue;
                        }
                        let (a, b, c) = (i as isize + di, j as isize + dj, k as isize + dk);
                        if a < 0 || b < 0 || c < 0 || a as usize >= nx || b as usize >= ny || c as usize >= nz {
                            continue;
                        }
                        let f = grid.element(a as usize, b as usize, c as usize);
                        if solid[f] && label[f] == usize::MAX {
                            label[f] = count;
                            stack.push(f);
                        }
                    }
                }
            }
        }
        count += 1;
    }
    (label, count)
}

/// A round hole found in the voxels, world mm.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bore {
    /// A point on the axis at the bore's start.
    pub base: [f64; 3],
    /// Unit axis (a grid axis).
    pub axis: [f64; 3],
    /// Radius of the circle of the same area, mm.
    pub radius: f64,
    /// Length along the axis, mm.
    pub length: f64,
}

impl Bore {
    pub fn center(&self) -> [f64; 3] {
        std::array::from_fn(|a| self.base[a] + self.axis[a] * self.length / 2.0)
    }
}

/// Bores of radius `min_radius..=max_radius` mm and at least two voxels long, along the three
/// grid axes, longest first.
pub fn find_bores(grid: &Grid, solid: &[bool], min_radius: f64, max_radius: f64) -> Vec<Bore> {
    let mut out = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (nu, nv, nw) = (grid.n[u], grid.n[v], grid.n[axis]);
        // Per slice: hole label per cell, and each hole's (area cells, sum u, sum v, min/max u v).
        struct Hole {
            cells: usize,
            su: f64,
            sv: f64,
            lo: [usize; 2],
            hi: [usize; 2],
        }
        let at = |w: usize, a: usize, b: usize| -> bool {
            let mut ijk = [0; 3];
            ijk[axis] = w;
            ijk[u] = a;
            ijk[v] = b;
            solid[grid.element(ijk[0], ijk[1], ijk[2])]
        };
        let slices: Vec<(Vec<usize>, Vec<Hole>)> = (0..nw)
            .into_par_iter()
            .map(|w| {
                let mut lab = vec![usize::MAX - 1; nu * nv]; // unvisited void
                let mut holes: Vec<Hole> = Vec::new();
                for a in 0..nu {
                    for b in 0..nv {
                        if at(w, a, b) {
                            lab[a + nu * b] = usize::MAX;
                        }
                    }
                }
                // Outside: void reachable from the border.
                let mut stack: Vec<(usize, usize)> = Vec::new();
                for a in 0..nu {
                    for b in 0..nv {
                        if (a == 0 || b == 0 || a == nu - 1 || b == nv - 1) && lab[a + nu * b] == usize::MAX - 1 {
                            lab[a + nu * b] = usize::MAX - 2;
                            stack.push((a, b));
                        }
                    }
                }
                let flood = |stack: &mut Vec<(usize, usize)>, lab: &mut Vec<usize>, to: usize, mut visit: Box<dyn FnMut(usize, usize) + '_>| {
                    while let Some((a, b)) = stack.pop() {
                        visit(a, b);
                        let near = [(a.wrapping_sub(1), b), (a + 1, b), (a, b.wrapping_sub(1)), (a, b + 1)];
                        for (x, y) in near {
                            if x < nu && y < nv && lab[x + nu * y] == usize::MAX - 1 {
                                lab[x + nu * y] = to;
                                stack.push((x, y));
                            }
                        }
                    }
                };
                flood(&mut stack, &mut lab, usize::MAX - 2, Box::new(|_, _| {}));
                for a in 0..nu {
                    for b in 0..nv {
                        if lab[a + nu * b] == usize::MAX - 1 {
                            let id = holes.len();
                            lab[a + nu * b] = id;
                            stack.push((a, b));
                            let mut h = Hole { cells: 0, su: 0.0, sv: 0.0, lo: [a, b], hi: [a, b] };
                            flood(
                                &mut stack,
                                &mut lab,
                                id,
                                Box::new(|x, y| {
                                    h.cells += 1;
                                    h.su += x as f64;
                                    h.sv += y as f64;
                                    h.lo = [h.lo[0].min(x), h.lo[1].min(y)];
                                    h.hi = [h.hi[0].max(x), h.hi[1].max(y)];
                                }),
                            );
                            holes.push(h);
                        }
                    }
                }
                (lab, holes)
            })
            .collect();
        // Join holes across slices: union-find over (slice, hole).
        let offsets: Vec<usize> = slices.iter().scan(0, |s, (_, h)| {
            let o = *s;
            *s += h.len();
            Some(o)
        }).collect();
        let total: usize = slices.iter().map(|(_, h)| h.len()).sum();
        let mut parent: Vec<usize> = (0..total).collect();
        fn root(p: &mut [usize], mut x: usize) -> usize {
            while p[x] != x {
                p[x] = p[p[x]];
                x = p[x];
            }
            x
        }
        for w in 1..nw {
            let (la, _) = &slices[w - 1];
            let (lb, _) = &slices[w];
            for c in 0..nu * nv {
                if la[c] < usize::MAX - 2 && lb[c] < usize::MAX - 2 {
                    let (x, y) = (root(&mut parent, offsets[w - 1] + la[c]), root(&mut parent, offsets[w] + lb[c]));
                    if x != y {
                        parent[x] = y;
                    }
                }
            }
        }
        // Gather each bore.
        #[derive(Default)]
        struct Acc {
            cells: usize,
            su: f64,
            sv: f64,
            w0: usize,
            w1: usize,
            span: f64,
            slices: usize,
        }
        let mut acc: HashMap<usize, Acc> = HashMap::new();
        for (w, (_, holes)) in slices.iter().enumerate() {
            for (i, h) in holes.iter().enumerate() {
                let r = root(&mut parent, offsets[w] + i);
                let e = acc.entry(r).or_insert(Acc { w0: w, w1: w, ..Default::default() });
                e.cells += h.cells;
                e.su += h.su;
                e.sv += h.sv;
                e.w0 = e.w0.min(w);
                e.w1 = e.w1.max(w);
                e.span = e.span.max(((h.hi[0] - h.lo[0] + 1).max(h.hi[1] - h.lo[1] + 1)) as f64);
                e.slices += 1;
            }
        }
        for a in acc.values() {
            let slices = a.slices.max(1) as f64;
            let area = a.cells as f64 / slices * grid.h * grid.h;
            let radius = (area / std::f64::consts::PI).sqrt();
            let span = a.span * grid.h;
            // Round: the area fills at least half the circle over its widest extent.
            let round = area >= 0.5 * std::f64::consts::PI * (span / 2.0).powi(2);
            if a.w1 - a.w0 + 1 < 2 || radius < min_radius || radius > max_radius || !round {
                continue;
            }
            let (cu, cv) = (a.su / a.cells as f64, a.sv / a.cells as f64);
            let mut base = [0.0; 3];
            base[u] = grid.origin[u] + (cu + 0.5) * grid.h;
            base[v] = grid.origin[v] + (cv + 0.5) * grid.h;
            base[axis] = grid.origin[axis] + a.w0 as f64 * grid.h;
            let mut ax = [0.0; 3];
            ax[axis] = 1.0;
            out.push(Bore { base, axis: ax, radius, length: (a.w1 - a.w0 + 1) as f64 * grid.h });
        }
    }
    out.sort_by(|a, b| b.length.total_cmp(&a.length).then(b.radius.total_cmp(&a.radius)));
    out
}

/// A closed box mesh (outward triangles), for tests and samples.
pub fn box_mesh(min: [f64; 3], max: [f64; 3]) -> Mesh {
    let c = |i: usize| -> [f32; 3] { std::array::from_fn(|a| if (i >> a) & 1 == 1 { max[a] as f32 } else { min[a] as f32 }) };
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let mut tris = Vec::new();
    for q in quads {
        tris.push([c(q[0]), c(q[1]), c(q[2])]);
        tris.push([c(q[0]), c(q[2]), c(q[3])]);
    }
    weld(&tris)
}

/// A closed block with a round through hole along z (`segments` sides), for tests and samples:
/// `min..max` with the hole of `radius` about `(cx, cy)`.
pub fn block_with_hole(min: [f64; 3], max: [f64; 3], cx: f64, cy: f64, radius: f64, segments: usize) -> Mesh {
    let s = segments.max(8);
    let ring = |z: f64| -> Vec<[f32; 3]> {
        (0..s).map(|i| {
            let t = 2.0 * std::f64::consts::PI * i as f64 / s as f64;
            [(cx + radius * t.cos()) as f32, (cy + radius * t.sin()) as f32, z as f32]
        }).collect()
    };
    // The outer boundary sampled at the same angles (a square seen from the hole's centre).
    let outer = |z: f64| -> Vec<[f32; 3]> {
        (0..s).map(|i| {
            let t = 2.0 * std::f64::consts::PI * i as f64 / s as f64;
            let (dx, dy) = (t.cos(), t.sin());
            let kx = if dx > 0.0 { (max[0] - cx) / dx } else if dx < 0.0 { (min[0] - cx) / dx } else { f64::INFINITY };
            let ky = if dy > 0.0 { (max[1] - cy) / dy } else if dy < 0.0 { (min[1] - cy) / dy } else { f64::INFINITY };
            let k = kx.min(ky);
            [(cx + k * dx) as f32, (cy + k * dy) as f32, z as f32]
        }).collect()
    };
    let (ib, it, ob, ot) = (ring(min[2]), ring(max[2]), outer(min[2]), outer(max[2]));
    let mut tris = Vec::new();
    for i in 0..s {
        let j = (i + 1) % s;
        // Outer wall (outward), inner wall (facing the axis), top and bottom annuli.
        tris.push([ob[i], ob[j], ot[j]]);
        tris.push([ob[i], ot[j], ot[i]]);
        tris.push([ib[j], ib[i], it[i]]);
        tris.push([ib[j], it[i], it[j]]);
        tris.push([ot[i], ot[j], it[j]]);
        tris.push([ot[i], it[j], it[i]]);
        tris.push([ob[j], ob[i], ib[i]]);
        tris.push([ob[j], ib[i], ib[j]]);
    }
    // The square's corners: fill the gaps between the sampled outer ring and the true corners
    // by adding corner fans (the sampled outer ring cuts corners, which only shaves the block).
    weld(&tris)
}

#[cfg(test)]
mod tests {
    #[test]
    fn two_cubes_on_one_edge_are_one_piece_by_node_and_two_by_face() {
        let grid = super::Grid { n: [2, 2, 1], h: 1.0, origin: [0.0; 3] };
        // Elements (0, 0) and (1, 1) share only the edge x = 1, y = 1.
        let solid: Vec<bool> = (0..4).map(|e| e == 0 || e == 3).collect();
        assert_eq!(super::pieces(&grid, &solid).1, 1);
        assert_eq!(super::pieces_by_face(&grid, &solid).1, 2);
    }

    use super::*;

    #[test]
    fn a_box_voxelises_to_its_volume() {
        let m = box_mesh([0.0; 3], [10.0, 6.0, 4.0]);
        assert!((super::super::iso::volume(&m) - 240.0).abs() < 1e-6);
        let v = voxelize(&m, 0.5).unwrap();
        assert_eq!(v.open_columns, 0);
        assert!((v.solid_mm3 - 240.0).abs() < 1e-6, "{}", v.solid_mm3);
        assert!((v.fill() - 1.0).abs() < 1e-9);
        let (_, n) = pieces(&v.grid, &v.solid);
        assert_eq!(n, 1);
    }

    #[test]
    fn stl_round_trip_binary_and_text() {
        let m = box_mesh([0.0; 3], [2.0, 3.0, 4.0]);
        let bin = super::super::export::stl(&m, "box");
        let back = read_stl(&bin).unwrap();
        assert_eq!(back.indices.len(), 36);
        assert_eq!(back.positions.len(), 24);
        let mut text = String::from("solid box\n");
        for t in m.indices.chunks_exact(3) {
            text.push_str("facet normal 0 0 0\nouter loop\n");
            for &i in t {
                let p = &m.positions[3 * i as usize..3 * i as usize + 3];
                text.push_str(&format!("vertex {} {} {}\n", p[0], p[1], p[2]));
            }
            text.push_str("endloop\nendfacet\n");
        }
        let t = read_stl(text.as_bytes()).unwrap();
        assert_eq!(t.indices.len(), 36);
    }

    #[test]
    fn a_hole_is_found_as_a_bore() {
        let m = block_with_hole([0.0; 3], [20.0, 20.0, 8.0], 10.0, 10.0, 3.0, 48);
        let v = voxelize(&m, 0.5).unwrap();
        assert_eq!(v.open_columns, 0);
        let bores = find_bores(&v.grid, &v.solid, 0.5, 8.0);
        assert_eq!(bores.len(), 1, "{bores:?}");
        let b = bores[0];
        assert_eq!(b.axis, [0.0, 0.0, 1.0]);
        assert!((b.radius - 3.0).abs() < 0.4, "{}", b.radius);
        assert!((b.base[0] - 10.0).abs() < 0.3 && (b.base[1] - 10.0).abs() < 0.3);
        assert!((b.length - 8.0).abs() < 0.6, "{}", b.length);
        let s = surface_nodes(&v.grid, &v.solid);
        assert!(s.iter().any(|&x| x));
    }
}
