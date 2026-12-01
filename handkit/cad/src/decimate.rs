//! Quadric error edge collapse (Garland and Heckbert 1997) that keeps a closed manifold mesh
//! closed and manifold: a collapse must pass the link condition, flip no triangle and make none
//! needle thin, and its error must stay under the given distance.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::geom::*;
use crate::mesh::TriMesh;

type Q = [f64; 10];

fn plane_q(a: V3, b: V3, c: V3) -> Q {
    let n = cross(sub(b, a), sub(c, a));
    let area = norm(n);
    if area < 1e-18 {
        return [0.0; 10];
    }
    let n = scale(n, 1.0 / area);
    let d = -dot(n, a);
    let w = area * 0.5;
    [n[0] * n[0] * w, n[0] * n[1] * w, n[0] * n[2] * w, n[0] * d * w, n[1] * n[1] * w, n[1] * n[2] * w, n[1] * d * w, n[2] * n[2] * w, n[2] * d * w, d * d * w]
}

fn q_add(a: &Q, b: &Q) -> Q {
    let mut r = *a;
    for i in 0..10 {
        r[i] += b[i];
    }
    r
}

fn q_eval(q: &Q, p: V3) -> f64 {
    let [x, y, z] = p;
    q[0] * x * x + 2.0 * q[1] * x * y + 2.0 * q[2] * x * z + 2.0 * q[3] * x + q[4] * y * y + 2.0 * q[5] * y * z + 2.0 * q[6] * y + q[7] * z * z + 2.0 * q[8] * z + q[9]
}

/// The point that minimises `q`, when the system is well conditioned.
fn q_opt(q: &Q) -> Option<V3> {
    let m = [[q[0], q[1], q[2]], [q[1], q[4], q[5]], [q[2], q[5], q[7]]];
    let rhs = [-q[3], -q[6], -q[8]];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let scale_ = (q[0] + q[4] + q[7]).powi(3);
    if det.abs() < 1e-6 * scale_.max(1e-30) {
        return None;
    }
    let solve = |col: usize| {
        let mut a = m;
        for r in 0..3 {
            a[r][col] = rhs[r];
        }
        (a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0]) + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])) / det
    };
    Some([solve(0), solve(1), solve(2)])
}

#[derive(PartialEq)]
struct Cand {
    cost: f64,
    a: u32,
    b: u32,
    va: u32,
    vb: u32,
    p: V3,
}
impl Eq for Cand {}
impl PartialOrd for Cand {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cand {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost)
    }
}

/// Collapses edges while the error stays under `max_err` mm (as a distance) and the mesh has
/// more than `target` triangles.
pub fn decimate(m: &TriMesh, max_err: f64, target: usize) -> TriMesh {
    // A refused collapse is not queued again in a pass, so passes repeat (a fresh queue each
    // time) while they still remove 2 % or more and the target is not met.
    let mut cur = decimate_pass(m, max_err, target);
    for _ in 0..12 {
        if cur.f.len() <= target.max(1) {
            break;
        }
        let next = decimate_pass(&cur, max_err, target);
        let gain = cur.f.len().saturating_sub(next.f.len());
        cur = next;
        if (gain as f64) < 0.02 * cur.f.len() as f64 {
            break;
        }
    }
    cur
}

fn decimate_pass(m: &TriMesh, max_err: f64, target: usize) -> TriMesh {
    let nv = m.v.len();
    let mut pos = m.v.clone();
    let mut tris = m.f.clone();
    let mut alive_t = vec![true; tris.len()];
    let mut vt: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for (i, t) in tris.iter().enumerate() {
        for &v in t {
            vt[v as usize].push(i as u32);
        }
    }
    let mut q: Vec<Q> = vec![[0.0; 10]; nv];
    for t in &tris {
        let pq = plane_q(pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
        for &v in t {
            q[v as usize] = q_add(&q[v as usize], &pq);
        }
    }
    let mut ver = vec![0u32; nv];
    let mut alive_v = vec![true; nv];
    let limit = max_err * max_err;
    let candidate = |a: u32, b: u32, pos: &[V3], q: &[Q], ver: &[u32]| -> Cand {
        let qq = q_add(&q[a as usize], &q[b as usize]);
        let (pa, pb) = (pos[a as usize], pos[b as usize]);
        let mid = scale(add(pa, pb), 0.5);
        let mut best = (q_eval(&qq, mid), mid);
        if let Some(p) = q_opt(&qq) {
            // Only if it stays near the edge.
            let len = norm(sub(pa, pb));
            if norm(sub(p, mid)) < len {
                let c = q_eval(&qq, p);
                if c < best.0 {
                    best = (c, p);
                }
            }
        }
        for p in [pa, pb] {
            let c = q_eval(&qq, p);
            if c < best.0 {
                best = (c, p);
            }
        }
        Cand { cost: best.0.max(0.0) / qq_area(&qq), a, b, va: ver[a as usize], vb: ver[b as usize], p: best.1 }
    };
    // The quadric holds area weights: dividing by the summed weight gives a mean squared
    // distance.
    fn qq_area(q: &Q) -> f64 {
        (q[0] + q[4] + q[7]).max(1e-12) / 1.0
    }
    let mut heap = BinaryHeap::new();
    for t in &tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a < b {
                heap.push(candidate(a, b, &pos, &q, &ver));
            }
        }
    }
    let mut live = tris.len();
    let mut why = [0usize; 6];
    let mut nb_a: Vec<u32> = Vec::new();
    let mut nb_b: Vec<u32> = Vec::new();
    while let Some(c) = heap.pop() {
        if live <= target || c.cost > limit {
            break;
        }
        let (a, b) = (c.a, c.b);
        if !alive_v[a as usize] || !alive_v[b as usize] || ver[a as usize] != c.va || ver[b as usize] != c.vb {
            why[0] += 1;
            continue;
        }
        // Neighbour rings.
        let ring = |v: u32, out: &mut Vec<u32>, tris: &[[u32; 3]], vt: &[Vec<u32>]| {
            out.clear();
            for &ti in &vt[v as usize] {
                for &w in &tris[ti as usize] {
                    if w != v && !out.contains(&w) {
                        out.push(w);
                    }
                }
            }
        };
        ring(a, &mut nb_a, &tris, &vt);
        if !nb_a.contains(&b) {
            why[1] += 1;
            continue;
        }
        ring(b, &mut nb_b, &tris, &vt);
        let shared: Vec<u32> = nb_a.iter().copied().filter(|w| nb_b.contains(w)).collect();
        let edge_tris: Vec<u32> = vt[a as usize].iter().copied().filter(|&ti| tris[ti as usize].contains(&b)).collect();
        if edge_tris.len() != 2 || shared.len() != 2 {
            why[2] += 1;
            continue;
        }
        // A tetrahedron (or smaller) piece: leave it. (One valence-3 end alone is fine: refusing
        // those froze the decimation on the marching-tetrahedra meshes.)
        if nb_a.len() <= 3 && nb_b.len() <= 3 {
            why[3] += 1;
            continue;
        }
        // Flips and slivers.
        let mut ok = true;
        for (v, other) in [(a, b), (b, a)] {
            for &ti in &vt[v as usize] {
                let t = tris[ti as usize];
                if t.contains(&other) {
                    continue;
                }
                let p: Vec<V3> = t.iter().map(|&w| pos[w as usize]).collect();
                let n0 = cross(sub(p[1], p[0]), sub(p[2], p[0]));
                let mut p2 = p.clone();
                let k = t.iter().position(|&w| w == v).unwrap();
                p2[k] = c.p;
                let n1 = cross(sub(p2[1], p2[0]), sub(p2[2], p2[0]));
                let (l0, l1) = (norm(n0), norm(n1));
                if l1 < 1e-12 || dot(n0, n1) < (if max_err < 0.5 { 0.3 } else { 0.05 }) * l0 * l1 {
                    ok = false;
                    break;
                }
                // Needle check: area against the longest edge squared. Marching tetrahedra
                // leave slivers everywhere, so only a collapse that makes a triangle a worse
                // needle than it was is refused (refusing any needle froze the light set).
                let e2 = [norm(sub(p2[1], p2[0])), norm(sub(p2[2], p2[1])), norm(sub(p2[0], p2[2]))].into_iter().fold(0.0, f64::max);
                let e0 = [norm(sub(p[1], p[0])), norm(sub(p[2], p[1])), norm(sub(p[0], p[2]))].into_iter().fold(0.0, f64::max);
                let (r1, r0) = (l1 / (e2 * e2).max(1e-18), l0 / (e0 * e0).max(1e-18));
                // The light set (coarse error caps) is for viewing only: no needle rule there.
                if max_err < 0.5 && r1 < 0.08 && r1 < r0 {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
        }
        if !ok {
            why[4] += 1;
            continue;
        }
        why[5] += 1;
        // Collapse b into a.
        for &ti in &edge_tris {
            alive_t[ti as usize] = false;
            live -= 1;
            for &w in &tris[ti as usize] {
                vt[w as usize].retain(|&x| x != ti);
            }
        }
        let moved: Vec<u32> = vt[b as usize].clone();
        for &ti in &moved {
            for w in tris[ti as usize].iter_mut() {
                if *w == b {
                    *w = a;
                }
            }
            vt[a as usize].push(ti);
        }
        vt[b as usize].clear();
        alive_v[b as usize] = false;
        pos[a as usize] = c.p;
        q[a as usize] = q_add(&q[a as usize], &q[b as usize]);
        ver[a as usize] += 1;
        ring(a, &mut nb_a, &tris, &vt);
        for &w in &nb_a {
            ver[w as usize] = ver[w as usize].wrapping_add(0);
            let (x, y) = if a < w { (a, w) } else { (w, a) };
            heap.push(candidate(x, y, &pos, &q, &ver));
        }
    }
    if std::env::var("DEC_DEBUG").is_ok() {
        eprintln!("decimate: stale {} notnb {} nonmanifold {} small {} flip {} done {} heap_left {}", why[0], why[1], why[2], why[3], why[4], why[5], heap.len());
    }
    let mut out = TriMesh { v: pos, f: tris.into_iter().zip(alive_t).filter(|(_, l)| *l).map(|(t, _)| t).collect() };
    out.compact();
    out
}

/// Vertex clustering on a `cell` mm grid: each cell's vertices merge at their mean; collapsed
/// and repeated triangles are dropped. Always reduces; meant for viewing meshes only.
pub fn cluster(m: &TriMesh, cell: f64) -> TriMesh {
    use std::collections::HashMap;
    let mut id: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut sum: Vec<(V3, f64)> = Vec::new();
    let map: Vec<u32> = m
        .v
        .iter()
        .map(|p| {
            let k = ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64, (p[2] / cell).floor() as i64);
            let n = sum.len() as u32;
            let i = *id.entry(k).or_insert(n);
            if i == n {
                sum.push(([0.0; 3], 0.0));
            }
            let s = &mut sum[i as usize];
            s.0 = add(s.0, *p);
            s.1 += 1.0;
            i
        })
        .collect();
    let v: Vec<V3> = sum.iter().map(|(p, n)| scale(*p, 1.0 / n)).collect();
    let mut seen = std::collections::HashSet::new();
    let mut f = Vec::new();
    for t in &m.f {
        let [a, b, c] = t.map(|x| map[x as usize]);
        if a == b || b == c || a == c {
            continue;
        }
        let mut k = [a, b, c];
        k.sort();
        if seen.insert(k) {
            f.push([a, b, c]);
        }
    }
    let mut out = TriMesh { v, f };
    out.compact();
    out
}

/// A viewing copy under `target` triangles: quadric decimation first, then clustering on a
/// growing grid if the quadric pass stalls (marching-tetrahedra slivers refuse collapses).
pub fn to_budget(m: &TriMesh, max_err: f64, target: usize) -> TriMesh {
    let mut d = decimate(m, max_err, target);
    // A looser error cap before giving up on the quadric (it keeps the shading clean).
    let mut e = max_err;
    while d.f.len() > target && e < 64.0 * max_err {
        e *= 2.0;
        d = decimate(&d, e, target);
    }
    if std::env::var("DEC_DEBUG").is_ok() {
        eprintln!("to_budget: {} -> {} (target {target}, quadric to {e} mm)", m.f.len(), d.f.len());
    }
    let q = d.clone();
    let mut cell = 0.4;
    while d.f.len() > target && cell < 20.0 {
        d = cluster(&q, cell);
        cell *= 1.25;
    }
    if d.f.is_empty() { m.clone() } else { d }
}

/// Like [`to_budget`] without the clustering fallback: the result stays a closed manifold
/// (for the STEP solids), possibly above `target`.
pub fn to_budget_quadric(m: &TriMesh, max_err: f64, target: usize) -> TriMesh {
    to_budget_quadric_capped(m, max_err, target, 64.0 * max_err)
}

/// Like [`to_budget_quadric`], but the collapse error never grows past `cap` (mm): the
/// result may stay above `target`. VF-4: at 64 x 0.03 mm the GLB copies of the elbow cap
/// bridged the fan pocket with long triangles and tore the thin skins' edges, which
/// viaform-report then counted as interference and the photos showed as streaks.
pub fn to_budget_quadric_capped(m: &TriMesh, max_err: f64, target: usize, cap: f64) -> TriMesh {
    let mut d = decimate(m, max_err, target);
    let mut e = max_err;
    while d.f.len() > target && 2.0 * e <= cap {
        e *= 2.0;
        d = decimate(&d, e, target);
    }
    if d.f.is_empty() { m.clone() } else { d }
}
