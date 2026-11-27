//! Marching tetrahedra: the zero level of a field sampled on a lattice, as a closed mesh.
//!
//! Each lattice cube is cut into the six tetrahedra of the Kuhn split along its main diagonal,
//! the same way in every cube, so neighbouring cubes agree on every shared face. The surface is
//! the level set of the piecewise linear field on that split: closed, manifold and consistently
//! oriented by construction, where plain marching cubes needs ambiguity tables to be so.

use std::collections::HashMap;

use crate::grid::Dims;
use crate::mesh::{Mesh, cross, dot, sub};

/// Crossings stay this share of an edge away from its ends, so no two vertices meet even when
/// a sample sits exactly on the level.
const T_MIN: f64 = 0.01;

/// Corner offsets of a cube, bit 0 x, bit 1 y, bit 2 z.
const CORNER: [[usize; 3]; 8] = [[0, 0, 0], [1, 0, 0], [0, 1, 0], [1, 1, 0], [0, 0, 1], [1, 0, 1], [0, 1, 1], [1, 1, 1]];

/// The six Kuhn tetrahedra, as cube corners.
const TETS: [[usize; 4]; 6] = [[0, 1, 3, 7], [0, 1, 5, 7], [0, 2, 3, 7], [0, 2, 6, 7], [0, 4, 5, 7], [0, 4, 6, 7]];

/// The surface `values < 0` (inside) against `values ≥ 0`, for samples on a lattice of `d.n`
/// points spaced `h`, point 0 at `origin`. Normals point to the positive side. The caller pads
/// the lattice with positive samples for a closed surface.
pub(crate) fn tetra_surface(d: Dims, origin: [f64; 3], h: f64, values: &[f64]) -> Mesh {
    let [nx, ny, nz] = d.n;
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    if nx < 2 || ny < 2 || nz < 2 {
        return Mesh::default();
    }
    let point = |v: usize| {
        let p = d.ijk(v);
        [origin[0] + p[0] as f64 * h, origin[1] + p[1] as f64 * h, origin[2] + p[2] as f64 * h]
    };
    let mut on_edge: HashMap<(usize, usize), u32> = HashMap::new();
    let mut vertex = |a: usize, b: usize, positions: &mut Vec<[f64; 3]>| -> u32 {
        let key = if a < b { (a, b) } else { (b, a) };
        *on_edge.entry(key).or_insert_with(|| {
            let (fa, fb) = (values[key.0], values[key.1]);
            let t = (fa / (fa - fb)).clamp(T_MIN, 1.0 - T_MIN);
            let (pa, pb) = (point(key.0), point(key.1));
            positions.push(std::array::from_fn(|k| pa[k] + t * (pb[k] - pa[k])));
            (positions.len() - 1) as u32
        })
    };
    let emit = |tri: [u32; 3], toward: [f64; 3], positions: &[[f64; 3]], triangles: &mut Vec<[u32; 3]>| {
        let [a, b, c] = tri.map(|i| positions[i as usize]);
        let n = cross(sub(b, a), sub(c, a));
        triangles.push(if dot(n, toward) < 0.0 { [tri[0], tri[2], tri[1]] } else { tri });
    };
    for k in 0..nz - 1 {
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let corner = CORNER.map(|o| d.idx(i + o[0], j + o[1], k + o[2]));
                let inside = corner.map(|c| values[c] < 0.0);
                if inside.iter().all(|&x| x) || inside.iter().all(|&x| !x) {
                    continue;
                }
                for tet in TETS {
                    let v = tet.map(|c| corner[c]);
                    let ins: Vec<usize> = v.iter().copied().filter(|&x| values[x] < 0.0).collect();
                    let outs: Vec<usize> = v.iter().copied().filter(|&x| values[x] >= 0.0).collect();
                    let centre = |s: &[usize]| {
                        let mut c = [0.0; 3];
                        for &x in s {
                            let p = point(x);
                            for a in 0..3 {
                                c[a] += p[a] / s.len() as f64;
                            }
                        }
                        c
                    };
                    match ins.len() {
                        1 | 3 => {
                            let (lone, rest, toward) = if ins.len() == 1 {
                                (ins[0], outs.clone(), sub(centre(&outs), point(ins[0])))
                            } else {
                                (outs[0], ins.clone(), sub(point(outs[0]), centre(&ins)))
                            };
                            let tri = [vertex(lone, rest[0], &mut positions), vertex(lone, rest[1], &mut positions), vertex(lone, rest[2], &mut positions)];
                            emit(tri, toward, &positions, &mut triangles);
                        }
                        2 => {
                            let (a, b, c, e) = (ins[0], ins[1], outs[0], outs[1]);
                            let toward = sub(centre(&outs), centre(&ins));
                            let q = [vertex(a, c, &mut positions), vertex(a, e, &mut positions), vertex(b, e, &mut positions), vertex(b, c, &mut positions)];
                            emit([q[0], q[1], q[2]], toward, &positions, &mut triangles);
                            emit([q[0], q[2], q[3]], toward, &positions, &mut triangles);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Mesh { positions, triangles }
}
