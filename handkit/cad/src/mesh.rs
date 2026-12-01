//! Triangle meshes: surfacing a signed distance shape (marching tetrahedra on a Kuhn split of
//! the grid, so the surface is closed and manifold by construction), mass properties, checks.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use rayon::prelude::*;

use crate::geom::*;
use crate::sdf::Shape;

#[derive(Clone, Debug, Default)]
pub struct TriMesh {
    pub v: Vec<V3>,
    pub f: Vec<[u32; 3]>,
}

/// A fast hasher for integer keys.
#[derive(Default)]
pub struct Fx(u64);
impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(5) ^ *b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}
pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

/// Surfaces `shape` at grid step `h` (mm). The grid covers the shape's box plus two cells.
pub fn surface(shape: &Shape, h: f64) -> TriMesh {
    surface_open(shape, h, 0.0)
}

/// Squared Euclidean distance transform along one axis (Felzenszwalb and Huttenlocher): `f`
/// holds 0 at the seeds and a large value elsewhere, in cells squared.
fn edt_1d(f: &mut [f64], v: &mut [usize], z: &mut [f64], d: &mut [f64]) {
    let n = f.len();
    let x = |q: usize, p: usize, f: &[f64]| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let mut s = x(q, v[k], f);
        while s <= z[k] {
            k -= 1;
            s = x(q, v[k], f);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k];
        d[q] = (q as f64 - p as f64).powi(2) + f[p];
    }
    f.copy_from_slice(&d[..n]);
}

/// Squared distance (cells) of every grid point to the nearest seed (`seed[i]`), 3D.
fn edt_3d(seed: &[bool], n: [usize; 3]) -> Vec<f64> {
    let [nx, ny, nz] = n;
    let big = 1e20f64;
    let mut g: Vec<f64> = seed.iter().map(|&s| if s { 0.0 } else { big }).collect();
    let m = nx.max(ny).max(nz);
    g.par_chunks_mut(nx).for_each(|line| {
        let (mut v, mut z, mut d) = (vec![0usize; m], vec![0f64; m + 1], vec![0f64; m]);
        edt_1d(line, &mut v, &mut z, &mut d);
    });
    for axis in [1usize, 2usize] {
        let (stride, len) = if axis == 1 { (nx, ny) } else { (nx * ny, nz) };
        let others: Vec<usize> = if axis == 1 { (0..nz).flat_map(|k| (0..nx).map(move |i| i + nx * ny * k)).collect() } else { (0..nx * ny).collect() };
        let cols: Vec<(usize, Vec<f64>)> = others
            .par_iter()
            .map(|&base| {
                let mut line: Vec<f64> = (0..len).map(|t| g[base + t * stride]).collect();
                let (mut v, mut z, mut d) = (vec![0usize; m], vec![0f64; m + 1], vec![0f64; m]);
                edt_1d(&mut line, &mut v, &mut z, &mut d);
                (base, line)
            })
            .collect();
        for (base, line) in cols {
            for (t, x) in line.into_iter().enumerate() {
                g[base + t * stride] = x;
            }
        }
    }
    g
}

/// Morphological opening of the sampled field by a ball of radius `r` mm: material that a
/// ball of radius `r` cannot reach from inside (fins, slivers and webs thinner than 2 r left
/// between sweeps) becomes outside; everything else keeps its field.
fn open_field(field: &mut [f32], n: [usize; 3], h: f64, r: f64) {
    let rc2 = (r / h).powi(2);
    let outside: Vec<bool> = field.iter().map(|&v| v >= 0.0).collect();
    let d_out = edt_3d(&outside, n);
    let core: Vec<bool> = d_out.iter().zip(&outside).map(|(&d, &o)| !o && d > rc2).collect();
    let d_core = edt_3d(&core, n);
    let cut = 0.5 * h as f32;
    field.par_iter_mut().zip(d_core.par_iter()).for_each(|(v, &d)| {
        if *v < 0.0 && d > rc2 {
            *v = cut;
        }
    });
}

/// As `surface`, then opened by a ball of radius `open` mm (0: as is).
pub fn surface_open(shape: &Shape, h: f64, open: f64) -> TriMesh {
    let b = shape.b.pad(2.0 * h);
    let size = b.size();
    let n = size.map(|s| (s / h).ceil() as usize + 1);
    let [nx, ny, nz] = n;
    let idx = |i: usize, j: usize, k: usize| i + nx * (j + ny * k);
    let pos = |i: usize, j: usize, k: usize| [b.min[0] + i as f64 * h, b.min[1] + j as f64 * h, b.min[2] + k as f64 * h];
    // Coarse pass: blocks of 4 cells whose corners all lie far from the surface on one side
    // are filled with that side's sign, the rest evaluated point by point.
    const B: usize = 4;
    let (cx, cy, cz) = ((nx - 1).div_ceil(B) + 1, (ny - 1).div_ceil(B) + 1, (nz - 1).div_ceil(B) + 1);
    let cidx = |i: usize, j: usize, k: usize| i + cx * (j + cy * k);
    let coarse: Vec<f64> = (0..cx * cy * cz)
        .into_par_iter()
        .map(|c| {
            let (i, j, k) = (c % cx, (c / cx) % cy, c / (cx * cy));
            shape.d(pos((i * B).min(nx - 1), (j * B).min(ny - 1), (k * B).min(nz - 1)))
        })
        .collect();
    let reach = 1.6 * (B as f64) * h * 3f64.sqrt() * 0.5 + h;
    let mut field = vec![0f32; nx * ny * nz];
    field.par_chunks_mut(nx * ny).enumerate().for_each(|(k, slab)| {
        let bk = (k / B).min(cz - 2);
        for j in 0..ny {
            let bj = (j / B).min(cy - 2);
            for i in 0..nx {
                let bi = (i / B).min(cx - 2);
                let mut uniform = true;
                let mut sign = 0.0;
                let mut least = f64::INFINITY;
                for c in 0..8 {
                    let v = coarse[cidx(bi + (c & 1), bj + ((c >> 1) & 1), bk + ((c >> 2) & 1))];
                    if c == 0 {
                        sign = v.signum();
                    } else if v.signum() != sign {
                        uniform = false;
                    }
                    least = least.min(v.abs());
                }
                let v = if uniform && least > reach { sign * least } else { shape.d(pos(i, j, k)) };
                let v = if v == 0.0 { 1e-7 } else { v };
                slab[i + nx * j] = v as f32;
            }
        }
    });
    if open > 0.0 {
        open_field(&mut field, [nx, ny, nz], h, open);
    }
    let n_pts = (nx * ny * nz) as u64;
    // Kuhn split: six tetrahedra per cube along the main diagonal, the same in every cube.
    const TETS: [[usize; 4]; 6] = [[0, 1, 3, 7], [0, 1, 5, 7], [0, 2, 3, 7], [0, 2, 6, 7], [0, 4, 5, 7], [0, 4, 6, 7]];
    let slabs: Vec<(Vec<[u64; 3]>, Vec<(u64, V3)>)> = (0..nz - 1)
        .into_par_iter()
        .map(|k| {
            let mut tris = Vec::new();
            let mut verts: Vec<(u64, V3)> = Vec::new();
            for j in 0..ny - 1 {
                for i in 0..nx - 1 {
                    let mut g = [0u64; 8];
                    let mut f = [0f64; 8];
                    let mut any_in = false;
                    let mut any_out = false;
                    for c in 0..8 {
                        let (a, bb, cc) = (i + (c & 1), j + ((c >> 1) & 1), k + ((c >> 2) & 1));
                        g[c] = idx(a, bb, cc) as u64;
                        f[c] = field[g[c] as usize] as f64;
                        if f[c] < 0.0 {
                            any_in = true;
                        } else {
                            any_out = true;
                        }
                    }
                    if !(any_in && any_out) {
                        continue;
                    }
                    let corner = |c: usize| pos(i + (c & 1), j + ((c >> 1) & 1), k + ((c >> 2) & 1));
                    let mut edge = |a: usize, b: usize, verts: &mut Vec<(u64, V3)>| -> u64 {
                        let (ga, gb) = (g[a], g[b]);
                        let key = ga.min(gb) * n_pts + ga.max(gb);
                        let t = (f[a] / (f[a] - f[b])).clamp(1e-4, 1.0 - 1e-4);
                        verts.push((key, lerp3(corner(a), corner(b), t)));
                        key
                    };
                    for t in TETS {
                        let ins: Vec<usize> = t.iter().copied().filter(|&c| f[c] < 0.0).collect();
                        let outs: Vec<usize> = t.iter().copied().filter(|&c| f[c] >= 0.0).collect();
                        if ins.is_empty() || outs.is_empty() {
                            continue;
                        }
                        let cin = scale(ins.iter().fold([0.0; 3], |s, &c| add(s, corner(c))), 1.0 / ins.len() as f64);
                        let cout = scale(outs.iter().fold([0.0; 3], |s, &c| add(s, corner(c))), 1.0 / outs.len() as f64);
                        let dir = sub(cout, cin);
                        let mut emit = |e: [(usize, usize); 3], verts: &mut Vec<(u64, V3)>, tris: &mut Vec<[u64; 3]>| {
                            let n0 = verts.len();
                            let ks = e.map(|(a, b)| edge(a, b, verts));
                            let (p0, p1, p2) = (verts[n0].1, verts[n0 + 1].1, verts[n0 + 2].1);
                            let nrm = cross(sub(p1, p0), sub(p2, p0));
                            if dot(nrm, dir) >= 0.0 { tris.push(ks) } else { tris.push([ks[0], ks[2], ks[1]]) }
                        };
                        match ins.len() {
                            1 => emit([(ins[0], outs[0]), (ins[0], outs[1]), (ins[0], outs[2])], &mut verts, &mut tris),
                            3 => emit([(outs[0], ins[0]), (outs[0], ins[1]), (outs[0], ins[2])], &mut verts, &mut tris),
                            _ => {
                                let (a, b, c, d) = (ins[0], ins[1], outs[0], outs[1]);
                                emit([(a, c), (a, d), (b, d)], &mut verts, &mut tris);
                                emit([(a, c), (b, d), (b, c)], &mut verts, &mut tris);
                            }
                        }
                    }
                }
            }
            (tris, verts)
        })
        .collect();
    let mut map: FxMap<u64, u32> = FxMap::default();
    let mut m = TriMesh::default();
    for (_, verts) in &slabs {
        for (k, p) in verts {
            map.entry(*k).or_insert_with(|| {
                m.v.push(*p);
                (m.v.len() - 1) as u32
            });
        }
    }
    for (tris, _) in &slabs {
        for t in tris {
            let f = t.map(|k| map[&k]);
            if f[0] != f[1] && f[1] != f[2] && f[0] != f[2] {
                m.f.push(f);
            }
        }
    }
    m
}

impl TriMesh {
    pub fn append(&mut self, o: &TriMesh) {
        let base = self.v.len() as u32;
        self.v.extend_from_slice(&o.v);
        self.f.extend(o.f.iter().map(|t| t.map(|i| i + base)));
    }
    pub fn transformed(&self, pose: &Pose) -> TriMesh {
        TriMesh { v: self.v.iter().map(|p| pose.point(*p)).collect(), f: self.f.clone() }
    }
    pub fn bounds(&self) -> Aabb {
        let mut b = Aabb::empty();
        for p in &self.v {
            b.grow(*p);
        }
        b
    }
    /// Volume (mm3), centre of mass (mm) and inertia tensor about it (mm5, unit density):
    /// [ixx, iyy, izz, ixy, ixz, iyz].
    pub fn mass_properties(&self) -> (f64, V3, [f64; 6]) {
        let mut vol = 0.0;
        let mut c = [0.0; 3];
        let mut s = [0.0f64; 6]; // integrals of xx, yy, zz, xy, xz, yz
        for t in &self.f {
            let (a, b, d) = (self.v[t[0] as usize], self.v[t[1] as usize], self.v[t[2] as usize]);
            let v6 = dot(a, cross(b, d));
            vol += v6 / 6.0;
            for i in 0..3 {
                c[i] += v6 / 24.0 * (a[i] + b[i] + d[i]);
            }
            let sq = |i: usize, j: usize| v6 / 120.0 * (a[i] * a[j] + b[i] * b[j] + d[i] * d[j] + (a[i] + b[i] + d[i]) * (a[j] + b[j] + d[j]));
            s[0] += sq(0, 0);
            s[1] += sq(1, 1);
            s[2] += sq(2, 2);
            s[3] += sq(0, 1);
            s[4] += sq(0, 2);
            s[5] += sq(1, 2);
        }
        let com = if vol.abs() > 1e-12 { scale(c, 1.0 / vol) } else { [0.0; 3] };
        // About the origin, then shifted to the centre.
        let (xx, yy, zz) = (s[0] - vol * com[0] * com[0], s[1] - vol * com[1] * com[1], s[2] - vol * com[2] * com[2]);
        let (xy, xz, yz) = (s[3] - vol * com[0] * com[1], s[4] - vol * com[0] * com[2], s[5] - vol * com[1] * com[2]);
        (vol, com, [yy + zz, xx + zz, xx + yy, -xy, -xz, -yz])
    }
    pub fn volume(&self) -> f64 {
        self.mass_properties().0
    }
    pub fn area(&self) -> f64 {
        self.f.iter().map(|t| 0.5 * norm(cross(sub(self.v[t[1] as usize], self.v[t[0] as usize]), sub(self.v[t[2] as usize], self.v[t[0] as usize])))).sum()
    }
    /// Every edge used by exactly two triangles in opposite directions (closed, oriented,
    /// manifold edges), and every vertex's fan a single disc (manifold vertices).
    /// Debug: midpoints of the edges that are not shared by exactly two opposite triangles.
    pub fn bad_edge_points(&self) -> Vec<V3> {
        let mut edges: FxMap<u64, i32> = FxMap::default();
        let nv = self.v.len() as u64;
        for t in &self.f {
            for k in 0..3 {
                let (a, b) = (t[k] as u64, t[(k + 1) % 3] as u64);
                *edges.entry(a * nv + b).or_default() += 1;
            }
        }
        let mut out = Vec::new();
        for (&k, &c) in &edges {
            let (a, b) = (k / nv, k % nv);
            if c != 1 || edges.get(&(b * nv + a)).copied() != Some(1) {
                let (p, q) = (self.v[a as usize], self.v[b as usize]);
                out.push([0.5 * (p[0] + q[0]), 0.5 * (p[1] + q[1]), 0.5 * (p[2] + q[2])]);
            }
        }
        out
    }
    pub fn check_manifold(&self) -> (bool, usize, usize) {
        let mut edges: FxMap<u64, i32> = FxMap::default();
        let nv = self.v.len() as u64;
        for t in &self.f {
            for k in 0..3 {
                let (a, b) = (t[k] as u64, t[(k + 1) % 3] as u64);
                *edges.entry(a * nv + b).or_default() += 1;
            }
        }
        let mut bad_edges = 0;
        for (&k, &c) in &edges {
            let (a, b) = (k / nv, k % nv);
            if c != 1 || edges.get(&(b * nv + a)).copied() != Some(1) {
                bad_edges += 1;
            }
        }
        // Vertex fans: walk the triangles round each vertex.
        let mut around: Vec<Vec<u32>> = vec![Vec::new(); self.v.len()];
        for (i, t) in self.f.iter().enumerate() {
            for &v in t {
                around[v as usize].push(i as u32);
            }
        }
        let mut bad_vertices = 0;
        for (v, tris) in around.iter().enumerate() {
            if tris.is_empty() {
                continue;
            }
            // next vertex after v in each triangle -> the triangle
            let mut next: FxMap<u32, u32> = FxMap::default();
            for &ti in tris {
                let t = self.f[ti as usize];
                let k = t.iter().position(|&x| x as usize == v).unwrap();
                next.insert(t[(k + 1) % 3], t[(k + 2) % 3]);
            }
            let start = *next.keys().next().unwrap();
            let mut cur = start;
            let mut steps = 0;
            loop {
                match next.get(&cur) {
                    Some(&n) => {
                        cur = n;
                        steps += 1;
                        if cur == start || steps > tris.len() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            if steps != tris.len() || cur != start {
                bad_vertices += 1;
            }
        }
        (bad_edges == 0 && bad_vertices == 0, bad_edges, bad_vertices)
    }
    /// Connected pieces (by shared vertices).
    pub fn bodies(&self) -> usize {
        let mut parent: Vec<u32> = (0..self.v.len() as u32).collect();
        fn find(p: &mut [u32], mut x: u32) -> u32 {
            while p[x as usize] != x {
                p[x as usize] = p[p[x as usize] as usize];
                x = p[x as usize];
            }
            x
        }
        for t in &self.f {
            let a = find(&mut parent, t[0]);
            for &o in &t[1..] {
                let b = find(&mut parent, o);
                if a != b {
                    parent[b as usize] = a;
                }
            }
        }
        let mut roots = std::collections::HashSet::new();
        for t in &self.f {
            roots.insert(find(&mut parent, t[0]));
        }
        roots.len()
    }
    /// Each connected piece: signed volume (negative for a void's surface) and box centre.
    pub fn pieces(&self) -> Vec<(f64, V3)> {
        let mut parent: Vec<u32> = (0..self.v.len() as u32).collect();
        fn find(p: &mut [u32], mut x: u32) -> u32 {
            while p[x as usize] != x {
                p[x as usize] = p[p[x as usize] as usize];
                x = p[x as usize];
            }
            x
        }
        for t in &self.f {
            let a = find(&mut parent, t[0]);
            for &o in &t[1..] {
                let b = find(&mut parent, o);
                if a != b {
                    parent[b as usize] = a;
                }
            }
        }
        let mut acc: FxMap<u32, (f64, Aabb)> = FxMap::default();
        for t in &self.f {
            let r = find(&mut parent, t[0]);
            let (a, b, d) = (self.v[t[0] as usize], self.v[t[1] as usize], self.v[t[2] as usize]);
            let e = acc.entry(r).or_insert((0.0, Aabb::empty()));
            e.0 += dot(a, cross(b, d)) / 6.0;
            e.1.grow(a);
        }
        let mut v: Vec<(f64, V3)> = acc.values().map(|(vol, b)| (*vol, b.centre())).collect();
        v.sort_by(|a, b| b.0.abs().partial_cmp(&a.0.abs()).unwrap());
        v
    }
    /// Removes pieces whose volume is under `min_mm3` (crumbs the surfacing left).
    pub fn drop_crumbs(&mut self, min_mm3: f64) {
        let mut parent: Vec<u32> = (0..self.v.len() as u32).collect();
        fn find(p: &mut [u32], mut x: u32) -> u32 {
            while p[x as usize] != x {
                p[x as usize] = p[p[x as usize] as usize];
                x = p[x as usize];
            }
            x
        }
        for t in &self.f {
            let a = find(&mut parent, t[0]);
            for &o in &t[1..] {
                let b = find(&mut parent, o);
                if a != b {
                    parent[b as usize] = a;
                }
            }
        }
        let mut vol: FxMap<u32, f64> = FxMap::default();
        for t in &self.f {
            let r = find(&mut parent, t[0]);
            let (a, b, d) = (self.v[t[0] as usize], self.v[t[1] as usize], self.v[t[2] as usize]);
            *vol.entry(r).or_default() += dot(a, cross(b, d)) / 6.0;
        }
        let keep: Vec<bool> = self.f.iter().map(|t| vol[&find(&mut parent, t[0])] >= min_mm3).collect();
        let f: Vec<[u32; 3]> = self.f.iter().zip(&keep).filter(|(_, k)| **k).map(|(t, _)| *t).collect();
        self.f = f;
        self.compact();
    }
    /// Drops vertices no triangle uses.
    pub fn compact(&mut self) {
        let mut map = vec![u32::MAX; self.v.len()];
        let mut v = Vec::new();
        for t in &mut self.f {
            for i in t.iter_mut() {
                if map[*i as usize] == u32::MAX {
                    map[*i as usize] = v.len() as u32;
                    v.push(self.v[*i as usize]);
                }
                *i = map[*i as usize];
            }
        }
        self.v = v;
    }
    /// Area-weighted vertex normals.
    pub fn normals(&self) -> Vec<V3> {
        let mut n = vec![[0.0; 3]; self.v.len()];
        for t in &self.f {
            let (a, b, c) = (self.v[t[0] as usize], self.v[t[1] as usize], self.v[t[2] as usize]);
            let fn_ = cross(sub(b, a), sub(c, a));
            for &i in t {
                n[i as usize] = add(n[i as usize], fn_);
            }
        }
        n.into_iter().map(unit).collect()
    }
}
