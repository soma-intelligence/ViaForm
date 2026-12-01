//! Bounding volume hierarchy over a mesh's triangles: nearest point, ray casts, inside test and
//! triangle-triangle overlap between two meshes (with a relative transform).

use crate::math::{v3, Aabb, M4, V3};
use crate::mesh::Mesh;

#[derive(Clone, Debug)]
struct Node {
    bb: Aabb,
    /// Leaf: start..start+count in `order`; inner: left = start, right = count.
    start: u32,
    count: u32,
    leaf: bool,
}

#[derive(Clone, Debug)]
pub struct Bvh {
    tris: Vec<[V3; 3]>,
    order: Vec<u32>,
    nodes: Vec<Node>,
}

const LEAF: usize = 6;

fn tri_bb(t: &[V3; 3]) -> Aabb {
    let mut b = Aabb::EMPTY;
    for p in t {
        b.add(*p);
    }
    b
}

impl Bvh {
    pub fn new(mesh: &Mesh) -> Bvh {
        Bvh::from_tris((0..mesh.triangles.len()).map(|i| mesh.tri(i)).collect())
    }
    pub fn from_tris(tris: Vec<[V3; 3]>) -> Bvh {
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let cent: Vec<V3> = tris.iter().map(|t| (t[0] + t[1] + t[2]) / 3.0).collect();
        let bbs: Vec<Aabb> = tris.iter().map(tri_bb).collect();
        let mut nodes = Vec::with_capacity(tris.len() / 2 + 1);
        nodes.push(Node { bb: Aabb::EMPTY, start: 0, count: 0, leaf: true });
        let mut stack = vec![(0usize, 0usize, tris.len())];
        while let Some((ni, s, e)) = stack.pop() {
            let mut bb = Aabb::EMPTY;
            let mut cb = Aabb::EMPTY;
            for &i in &order[s..e] {
                bb = bb.union(&bbs[i as usize]);
                cb.add(cent[i as usize]);
            }
            if e - s <= LEAF {
                nodes[ni] = Node { bb, start: s as u32, count: (e - s) as u32, leaf: true };
                continue;
            }
            let sz = cb.size();
            let ax = if sz.x >= sz.y && sz.x >= sz.z { 0 } else if sz.y >= sz.z { 1 } else { 2 };
            let mid = (s + e) / 2;
            order[s..e].select_nth_unstable_by(mid - s, |a, b| cent[*a as usize][ax].partial_cmp(&cent[*b as usize][ax]).unwrap_or(std::cmp::Ordering::Equal));
            let l = nodes.len();
            nodes.push(Node { bb: Aabb::EMPTY, start: 0, count: 0, leaf: true });
            nodes.push(Node { bb: Aabb::EMPTY, start: 0, count: 0, leaf: true });
            nodes[ni] = Node { bb, start: l as u32, count: (l + 1) as u32, leaf: false };
            stack.push((l, s, mid));
            stack.push((l + 1, mid, e));
        }
        Bvh { tris, order, nodes }
    }
    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
    pub fn aabb(&self) -> Aabb {
        self.nodes.first().map(|n| n.bb).unwrap_or(Aabb::EMPTY)
    }
    pub fn triangle(&self, i: usize) -> [V3; 3] {
        self.tris[i]
    }

    /// Nearest surface point to p within max_dist: (point, distance, triangle index).
    pub fn nearest(&self, p: V3, max_dist: f64) -> Option<(V3, f64, usize)> {
        if self.tris.is_empty() {
            return None;
        }
        let mut best = (V3::ZERO, max_dist, usize::MAX);
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni];
            if box_dist(&n.bb, p) > best.1 {
                continue;
            }
            if n.leaf {
                for &ti in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    let q = closest_on_tri(p, &self.tris[ti as usize]);
                    let d = (q - p).len();
                    if d < best.1 {
                        best = (q, d, ti as usize);
                    }
                }
            } else {
                let (a, b) = (n.start as usize, n.count as usize);
                let (da, db) = (box_dist(&self.nodes[a].bb, p), box_dist(&self.nodes[b].bb, p));
                if da < db {
                    stack.push(b);
                    stack.push(a);
                } else {
                    stack.push(a);
                    stack.push(b);
                }
            }
        }
        if best.2 == usize::MAX { None } else { Some(best) }
    }

    /// First hit along a ray (dir need not be unit): (t, triangle index), t in units of dir.
    pub fn ray(&self, o: V3, d: V3, tmax: f64) -> Option<(f64, usize)> {
        let mut best: Option<(f64, usize)> = None;
        let mut tm = tmax;
        let inv = v3(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni];
            if !ray_box(&n.bb, o, inv, tm) {
                continue;
            }
            if n.leaf {
                for &ti in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    if let Some(t) = ray_tri(o, d, &self.tris[ti as usize]) {
                        if t > 1e-9 && t < tm {
                            tm = t;
                            best = Some((t, ti as usize));
                        }
                    }
                }
            } else {
                stack.push(n.start as usize);
                stack.push(n.count as usize);
            }
        }
        best
    }

    /// Number of crossings along a ray (for the inside test).
    pub fn crossings(&self, o: V3, d: V3) -> usize {
        let inv = v3(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let mut n_hit = 0;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni];
            if !ray_box(&n.bb, o, inv, f64::INFINITY) {
                continue;
            }
            if n.leaf {
                for &ti in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    if let Some(t) = ray_tri(o, d, &self.tris[ti as usize]) {
                        if t > 0.0 {
                            n_hit += 1;
                        }
                    }
                }
            } else {
                stack.push(n.start as usize);
                stack.push(n.count as usize);
            }
        }
        n_hit
    }

    /// Inside a closed mesh: majority vote of three skew rays' parity.
    pub fn inside(&self, p: V3) -> bool {
        if !self.aabb().overlaps(&Aabb { lo: p, hi: p }, 0.0) {
            return false;
        }
        let dirs = [v3(0.5773, 0.5774, 0.5775), v3(-0.6121, 0.3122, 0.7266), v3(0.2113, -0.8723, -0.4410)];
        let odd = dirs.iter().filter(|d| self.crossings(p, **d) % 2 == 1).count();
        odd >= 2
    }

    /// Pairs of overlapping triangles between self and other placed by `m` (other's frame to
    /// self's frame). Stops after `limit` pairs.
    pub fn overlaps(&self, other: &Bvh, m: &M4, limit: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        if self.tris.is_empty() || other.tris.is_empty() {
            return out;
        }
        let mut stack = vec![(0usize, 0usize)];
        while let Some((a, b)) = stack.pop() {
            let na = &self.nodes[a];
            let nb = &other.nodes[b];
            if !na.bb.overlaps(&nb.bb.transformed(m), 0.0) {
                continue;
            }
            match (na.leaf, nb.leaf) {
                (true, true) => {
                    for &ta in &self.order[na.start as usize..(na.start + na.count) as usize] {
                        let t1 = &self.tris[ta as usize];
                        for &tb in &other.order[nb.start as usize..(nb.start + nb.count) as usize] {
                            let s = &other.tris[tb as usize];
                            let t2 = [m.pt(s[0]), m.pt(s[1]), m.pt(s[2])];
                            if tri_tri(t1, &t2) {
                                out.push((ta as usize, tb as usize));
                                if out.len() >= limit {
                                    return out;
                                }
                            }
                        }
                    }
                }
                (false, true) => {
                    stack.push((na.start as usize, b));
                    stack.push((na.count as usize, b));
                }
                (true, false) => {
                    stack.push((a, nb.start as usize));
                    stack.push((a, nb.count as usize));
                }
                (false, false) => {
                    let sa = na.bb.size().len2();
                    let sb = nb.bb.size().len2();
                    if sa >= sb {
                        stack.push((na.start as usize, b));
                        stack.push((na.count as usize, b));
                    } else {
                        stack.push((a, nb.start as usize));
                        stack.push((a, nb.count as usize));
                    }
                }
            }
        }
        out
    }
}

fn box_dist(b: &Aabb, p: V3) -> f64 {
    let dx = (b.lo.x - p.x).max(0.0).max(p.x - b.hi.x);
    let dy = (b.lo.y - p.y).max(0.0).max(p.y - b.hi.y);
    let dz = (b.lo.z - p.z).max(0.0).max(p.z - b.hi.z);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn ray_box(b: &Aabb, o: V3, inv: V3, tmax: f64) -> bool {
    let mut t0 = 0.0f64;
    let mut t1 = tmax;
    for k in 0..3 {
        let (lo, hi, oo, iv) = (b.lo[k], b.hi[k], o[k], inv[k]);
        let (mut a, mut c) = ((lo - oo) * iv, (hi - oo) * iv);
        if a.is_nan() || c.is_nan() {
            if oo < lo || oo > hi {
                return false;
            }
            continue;
        }
        if a > c {
            std::mem::swap(&mut a, &mut c);
        }
        t0 = t0.max(a);
        t1 = t1.min(c);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// Moller-Trumbore.
pub fn ray_tri(o: V3, d: V3, t: &[V3; 3]) -> Option<f64> {
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-18 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    Some(e2.dot(q) * inv)
}

/// Closest point on a triangle (Ericson, Real-Time Collision Detection 5.1.5).
pub fn closest_on_tri(p: V3, t: &[V3; 3]) -> V3 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let den = 1.0 / (va + vb + vc);
    a + ab * (vb * den) + ac * (vc * den)
}

/// Triangle-triangle intersection: does any edge of one cross the other (covers all
/// non-coplanar cases; coplanar touching is treated as no overlap).
pub fn tri_tri(a: &[V3; 3], b: &[V3; 3]) -> bool {
    let seg = |p: V3, q: V3, t: &[V3; 3]| -> bool {
        let d = q - p;
        match ray_tri(p, d, t) {
            Some(s) => s > 0.0 && s < 1.0,
            None => false,
        }
    };
    for k in 0..3 {
        if seg(a[k], a[(k + 1) % 3], b) || seg(b[k], b[(k + 1) % 3], a) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_and_inside() {
        let m = Mesh::cuboid(V3::ZERO, v3(10.0, 10.0, 10.0));
        let b = Bvh::new(&m);
        let (_, d, _) = b.nearest(v3(5.0, 5.0, 13.0), 1e9).unwrap();
        assert!((d - 3.0).abs() < 1e-9);
        assert!(b.inside(v3(5.0, 5.0, 5.0)));
        assert!(!b.inside(v3(5.0, 5.0, 15.0)));
        let (t, _) = b.ray(v3(5.0, 5.0, 20.0), v3(0.0, 0.0, -1.0), 1e9).unwrap();
        assert!((t - 10.0).abs() < 1e-9);
    }
    #[test]
    fn overlap_pairs() {
        let a = Bvh::new(&Mesh::cuboid(V3::ZERO, v3(10.0, 10.0, 10.0)));
        let b = Bvh::new(&Mesh::cuboid(V3::ZERO, v3(10.0, 10.0, 10.0)));
        assert!(!a.overlaps(&b, &M4::translation(v3(5.0, 3.0, 2.0)), 10).is_empty());
        assert!(a.overlaps(&b, &M4::translation(v3(10.5, 0.0, 0.0)), 10).is_empty());
    }
}
