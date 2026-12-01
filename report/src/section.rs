//! Automatic section views: plane slices of the visible parts as closed loops in plane
//! coordinates, station picking along an axis and the long axis of an assembly.
//!
//! Each triangle that crosses the plane gives one segment. Segment end points are computed from
//! the crossed edge with its two vertices in a canonical order, so the two triangles sharing an
//! edge produce bit-identical points and chaining is exact; leftover open chains are joined or
//! closed within a small tolerance, or dropped, and counted.

use crate::math::{M4, V3};
use crate::model::Project;
use rayon::prelude::*;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct SectionPart {
    pub part: usize,
    /// Closed rings in plane coordinates (mm), without the repeated first point. Outer rings
    /// run counter-clockwise, holes clockwise (seen from the normal), largest first.
    pub loops: Vec<Vec<(f64, f64)>>,
    /// Net area by the even-odd rule (mm2).
    pub area_mm2: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Section {
    /// In-plane axes; u x v = normal.
    pub u: V3,
    pub v: V3,
    pub origin: V3,
    pub normal: V3,
    pub parts: Vec<SectionPart>,
    /// Chains that did not close on their own (closed within tolerance, or dropped).
    pub open_chains: usize,
}

impl Section {
    pub fn total_area(&self) -> f64 {
        self.parts.iter().map(|p| p.area_mm2).sum()
    }
    /// World position of a plane point.
    pub fn to_world(&self, p: (f64, f64)) -> V3 {
        self.origin + self.u * p.0 + self.v * p.1
    }
}

/// In-plane axes for a normal: u follows the world axis least aligned with the normal (X first
/// on ties), v = normal x u. For a Z normal this gives u = X, v = Y.
pub fn plane_axes(normal: V3) -> (V3, V3) {
    let n = normal.norm();
    let cands = [V3::X, V3::Y, V3::Z];
    let mut best = cands[0];
    let mut bd = f64::INFINITY;
    for c in cands {
        let d = c.dot(n).abs();
        if d < bd - 1e-12 {
            bd = d;
            best = c;
        }
    }
    let u = (best - n * best.dot(n)).norm();
    (u, n.cross(u))
}

/// Affine map local point -> scalar for a part: value = a . p + b.
fn lin(m: &M4, axis: V3, origin: V3) -> [f64; 4] {
    [m.dir(V3::X).dot(axis), m.dir(V3::Y).dot(axis), m.dir(V3::Z).dot(axis), (m.trans() - origin).dot(axis)]
}

#[inline]
fn ev(l: &[f64; 4], p: [f32; 3]) -> f64 {
    l[0] * p[0] as f64 + l[1] * p[1] as f64 + l[2] * p[2] as f64 + l[3]
}

fn crosses(project: &Project, m: &M4, pi: usize, ln: &[f64; 4]) -> bool {
    let bb = project.meshes[project.parts[pi].mesh].aabb();
    if bb.is_empty() {
        return false;
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for c in bb.corners() {
        let d = ln[0] * c.x + ln[1] * c.y + ln[2] * c.z + ln[3];
        lo = lo.min(d);
        hi = hi.max(d);
    }
    let _ = m;
    lo <= 0.0 && hi >= 0.0
}

/// Slices the visible parts (all when `visible` is empty) with a plane.
pub fn slice(project: &Project, mats: &[M4], visible: &[bool], plane_point: V3, normal: V3) -> Section {
    let n = normal.norm();
    let (u, v) = plane_axes(n);
    let idx: Vec<usize> = (0..project.parts.len())
        .filter(|&i| visible.get(i).copied().unwrap_or(true))
        .filter(|&i| crosses(project, &mats[i], i, &lin(&mats[i], n, plane_point)))
        .collect();
    let res: Vec<(SectionPart, usize)> = idx
        .par_iter()
        .map(|&pi| slice_part(project, &mats[pi], pi, plane_point, n, u, v))
        .filter(|(sp, _)| !sp.loops.is_empty())
        .collect();
    let open = res.iter().map(|r| r.1).sum();
    Section { u, v, origin: plane_point, normal: n, parts: res.into_iter().map(|r| r.0).collect(), open_chains: open }
}

fn slice_part(project: &Project, m: &M4, pi: usize, o: V3, n: V3, u: V3, v: V3) -> (SectionPart, usize) {
    let mesh = &project.meshes[project.parts[pi].mesh];
    let (ln, lu, lv) = (lin(m, n, o), lin(m, u, o), lin(m, v, o));
    let size = mesh.aabb().size().len().max(1e-9);
    let eps = size * 1e-12;
    // Signed distances per vertex; points exactly on the plane count as above it.
    let d: Vec<f64> = mesh
        .positions
        .par_iter()
        .map(|p| {
            let x = ev(&ln, *p);
            if x.abs() <= eps { eps } else { x }
        })
        .collect();
    let pos = &mesh.positions;
    let point = |a: u32, b: u32| -> (f64, f64) {
        // Canonical order by coordinates so shared edges give identical bits.
        let (pa, pb) = (pos[a as usize], pos[b as usize]);
        let (a, b) = if (pa[0], pa[1], pa[2]) <= (pb[0], pb[1], pb[2]) { (a, b) } else { (b, a) };
        let (pa, pb) = (pos[a as usize], pos[b as usize]);
        let (da, db) = (d[a as usize], d[b as usize]);
        let t = da / (da - db);
        let p = [
            pa[0] as f64 + (pb[0] as f64 - pa[0] as f64) * t,
            pa[1] as f64 + (pb[1] as f64 - pa[1] as f64) * t,
            pa[2] as f64 + (pb[2] as f64 - pa[2] as f64) * t,
        ];
        let e = |l: &[f64; 4]| l[0] * p[0] + l[1] * p[1] + l[2] * p[2] + l[3];
        (e(&lu), e(&lv))
    };
    let segs: Vec<((f64, f64), (f64, f64))> = mesh
        .triangles
        .par_chunks(1 << 14)
        .flat_map_iter(|ch| {
            let mut out = Vec::new();
            for t in ch {
                let s = [d[t[0] as usize] > 0.0, d[t[1] as usize] > 0.0, d[t[2] as usize] > 0.0];
                if s[0] == s[1] && s[1] == s[2] {
                    continue;
                }
                let mut pts = [(0.0, 0.0); 2];
                let mut k = 0;
                for e in 0..3 {
                    let (a, b) = (e, (e + 1) % 3);
                    if s[a] != s[b] {
                        pts[k] = point(t[a], t[b]);
                        k += 1;
                    }
                }
                if pts[0] != pts[1] {
                    out.push((pts[0], pts[1]));
                }
            }
            out
        })
        .collect();
    let (mut loops, open) = chain(&segs, size * 1e-6);
    let area = even_odd(&mut loops);
    (SectionPart { part: pi, loops, area_mm2: area }, open)
}

type P2 = (f64, f64);

fn key(p: P2) -> (u64, u64) {
    (p.0.to_bits(), p.1.to_bits())
}

fn dist(a: P2, b: P2) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Chains segments into closed loops. Returns the loops and the number of open chains met.
fn chain(segs: &[(P2, P2)], tol: f64) -> (Vec<Vec<P2>>, usize) {
    let mut at: HashMap<(u64, u64), Vec<u32>> = HashMap::with_capacity(segs.len() * 2);
    for (i, s) in segs.iter().enumerate() {
        at.entry(key(s.0)).or_default().push(i as u32);
        at.entry(key(s.1)).or_default().push(i as u32);
    }
    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();
    let mut open: Vec<Vec<P2>> = Vec::new();
    // Walks from point `cur` along unused segments, appending points.
    let walk = |start: usize, from: P2, used: &mut Vec<bool>, pts: &mut Vec<P2>| -> bool {
        let mut cur = from;
        let first = pts[0];
        let _ = start;
        loop {
            if key(cur) == key(first) && pts.len() > 2 {
                return true;
            }
            let next = at.get(&key(cur)).and_then(|v| v.iter().copied().find(|&j| !used[j as usize]));
            let Some(j) = next else { return false };
            used[j as usize] = true;
            let s = segs[j as usize];
            let other = if key(s.0) == key(cur) { s.1 } else { s.0 };
            if key(other) != key(first) {
                pts.push(other);
            }
            cur = other;
            if key(cur) == key(first) {
                return true;
            }
        }
    };
    for i in 0..segs.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut pts = vec![segs[i].0, segs[i].1];
        let closed = walk(i, segs[i].1, &mut used, &mut pts);
        if closed {
            loops.push(pts);
            continue;
        }
        // Extend backwards from the first point.
        let mut back = vec![segs[i].0];
        let _ = walk(i, segs[i].0, &mut used, &mut back);
        back.reverse();
        back.pop();
        back.extend(pts);
        open.push(back);
    }
    let n_open = open.len();
    // Join open chains whose ends meet within tolerance.
    let mut changed = true;
    while changed {
        changed = false;
        'outer: for a in 0..open.len() {
            for b in 0..open.len() {
                if a == b {
                    continue;
                }
                let (ae, bs, be) = (*open[a].last().unwrap(), open[b][0], *open[b].last().unwrap());
                if dist(ae, bs) <= tol {
                    let mut tail = open.remove(b);
                    let a2 = if b < a { a - 1 } else { a };
                    tail.remove(0);
                    open[a2].extend(tail);
                    changed = true;
                    break 'outer;
                }
                if dist(ae, be) <= tol {
                    let mut tail = open.remove(b);
                    let a2 = if b < a { a - 1 } else { a };
                    tail.reverse();
                    tail.remove(0);
                    open[a2].extend(tail);
                    changed = true;
                    break 'outer;
                }
            }
        }
    }
    for mut c in open {
        if c.len() < 3 {
            continue;
        }
        let gap = dist(c[0], *c.last().unwrap());
        let per: f64 = c.windows(2).map(|w| dist(w[0], w[1])).sum();
        if gap <= tol {
            c.pop();
            loops.push(c);
        } else if gap <= 0.1 * per {
            loops.push(c);
        }
    }
    (loops, n_open)
}

fn signed_area(l: &[P2]) -> f64 {
    let mut a = 0.0;
    for i in 0..l.len() {
        let (p, q) = (l[i], l[(i + 1) % l.len()]);
        a += p.0 * q.1 - q.0 * p.1;
    }
    a * 0.5
}

fn inside(l: &[P2], p: P2) -> bool {
    let mut c = false;
    let mut j = l.len() - 1;
    for i in 0..l.len() {
        let (a, b) = (l[i], l[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            c = !c;
        }
        j = i;
    }
    c
}

/// Orients loops by nesting depth (outer CCW, holes CW), sorts them by size and returns the
/// even-odd net area.
fn even_odd(loops: &mut Vec<Vec<P2>>) -> f64 {
    loops.retain(|l| l.len() >= 3 && signed_area(l).abs() > 1e-12);
    let bbs: Vec<(P2, P2)> = loops
        .iter()
        .map(|l| {
            l.iter().fold(((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), p| {
                ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1)))
            })
        })
        .collect();
    let depth: Vec<usize> = (0..loops.len())
        .into_par_iter()
        .map(|i| {
            let l = &loops[i];
            let p = ((l[0].0 + l[1].0) * 0.5, (l[0].1 + l[1].1) * 0.5);
            (0..loops.len())
                .filter(|&j| {
                    j != i
                        && p.0 >= bbs[j].0.0
                        && p.0 <= bbs[j].1.0
                        && p.1 >= bbs[j].0.1
                        && p.1 <= bbs[j].1.1
                        && inside(&loops[j], p)
                })
                .count()
        })
        .collect();
    let mut net = 0.0;
    for (i, l) in loops.iter_mut().enumerate() {
        let a = signed_area(l);
        let hole = depth[i] % 2 == 1;
        if (a < 0.0) != hole {
            l.reverse();
        }
        net += if hole { -a.abs() } else { a.abs() };
    }
    let mut order: Vec<usize> = (0..loops.len()).collect();
    let areas: Vec<f64> = loops.iter().map(|l| signed_area(l).abs()).collect();
    order.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]).then(a.cmp(&b)));
    let sorted: Vec<Vec<P2>> = order.iter().map(|&i| std::mem::take(&mut loops[i])).collect();
    *loops = sorted;
    net
}

/// Bounds of a section in plane coordinates: (min, max). Zero box when empty.
pub fn bounds(section: &Section) -> ((f64, f64), (f64, f64)) {
    let (mut lo, mut hi) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    for p in &section.parts {
        for l in &p.loops {
            for q in l {
                lo = (lo.0.min(q.0), lo.1.min(q.1));
                hi = (hi.0.max(q.0), hi.1.max(q.1));
            }
        }
    }
    if lo.0.is_finite() { (lo, hi) } else { ((0.0, 0.0), (0.0, 0.0)) }
}

/// The principal axis of the visible parts' bounding box (+X, +Y or +Z, X first on ties).
pub fn longest_axis(project: &Project, mats: &[M4], visible: &[bool]) -> V3 {
    let s = project.bounds(mats, visible).size();
    if s.x >= s.y && s.x >= s.z {
        V3::X
    } else if s.y >= s.z {
        V3::Y
    } else {
        V3::Z
    }
}

/// Number of planes sampled by `area_profile` in `auto_stations`.
pub const PROFILE_SAMPLES: usize = 80;

/// Total cross-section area of the visible parts at `count` evenly spaced planes along `axis`.
/// Returns (positions along the axis, areas). Uses the signed area of the oriented cut segments
/// (Green's theorem), so it needs no chaining; each part's contribution is taken in absolute
/// value, which is exact for closed, consistently oriented meshes.
pub fn area_profile(project: &Project, mats: &[M4], visible: &[bool], axis: V3, count: usize) -> (Vec<f64>, Vec<f64>) {
    let ax = axis.norm();
    let vis: Vec<bool> = (0..project.parts.len()).map(|i| visible.get(i).copied().unwrap_or(true)).collect();
    let Some(e) = crate::raster::view_extents(project, mats, &vis, ax, ax, ax) else { return (Vec::new(), Vec::new()) };
    let (lo, hi) = (e[0], e[1]);
    let len = (hi - lo).max(1e-9);
    let n = count.max(1);
    let ts: Vec<f64> = (0..n).map(|k| lo + len * (k as f64 + 0.5) / n as f64).collect();
    let (u, v) = plane_axes(ax);
    let per_part: Vec<Vec<f64>> = (0..project.parts.len())
        .into_par_iter()
        .filter(|&i| vis[i])
        .map(|pi| {
            let m = &mats[pi];
            let mesh = &project.meshes[project.parts[pi].mesh];
            let (la, lu, lv) = (lin(m, ax, V3::ZERO), lin(m, u, V3::ZERO), lin(m, v, V3::ZERO));
            let lin3 = m.dir(V3::X).cross(m.dir(V3::Y)).dot(m.dir(V3::Z)).signum();
            let pts: Vec<[f64; 3]> = mesh.positions.iter().map(|p| [ev(&la, *p), ev(&lu, *p), ev(&lv, *p)]).collect();
            mesh.triangles
                .par_chunks(1 << 14)
                .map(|ch| {
                    let mut acc = vec![0f64; n];
                    for t in ch {
                        let q = [pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]];
                        let tmin = q[0][0].min(q[1][0]).min(q[2][0]);
                        let tmax = q[0][0].max(q[1][0]).max(q[2][0]);
                        // Planes k with ts[k] inside (tmin, tmax).
                        let k0 = (((tmin - lo) / len * n as f64 - 0.5).ceil().max(0.0)) as usize;
                        let k1 = ((((tmax - lo) / len * n as f64 - 0.5).floor()) as i64).min(n as i64 - 1);
                        if (k1 as i64) < k0 as i64 {
                            continue;
                        }
                        // Face normal in (axis, u, v) coordinates; (u, v, axis) is right handed.
                        let e1 = [q[1][0] - q[0][0], q[1][1] - q[0][1], q[1][2] - q[0][2]];
                        let e2 = [q[2][0] - q[0][0], q[2][1] - q[0][1], q[2][2] - q[0][2]];
                        // Components (a, u, v) of the cross product e1 x e2 in the (u, v, a) frame.
                        let nu = e1[2] * e2[0] - e1[0] * e2[2];
                        let nv = e1[0] * e2[1] - e1[1] * e2[0];
                        // Cut direction ax x N in the plane = (-nv, nu); for (a, u, v) cyclic order
                        // the frame (u, v, a) is right handed.
                        let dir = (-nv * lin3, nu * lin3);
                        for k in k0..=(k1 as usize) {
                            let t = ts[k];
                            let mut pts2 = [(0.0, 0.0); 2];
                            let mut c = 0;
                            for e in 0..3 {
                                let (a, b) = (q[e], q[(e + 1) % 3]);
                                let (da, db) = (a[0] - t, b[0] - t);
                                if (da > 0.0) != (db > 0.0) && c < 2 {
                                    let s = da / (da - db);
                                    pts2[c] = (a[1] + (b[1] - a[1]) * s, a[2] + (b[2] - a[2]) * s);
                                    c += 1;
                                }
                            }
                            if c < 2 {
                                continue;
                            }
                            let (mut p, mut r) = (pts2[0], pts2[1]);
                            if (r.0 - p.0) * dir.0 + (r.1 - p.1) * dir.1 < 0.0 {
                                std::mem::swap(&mut p, &mut r);
                            }
                            acc[k] += 0.5 * (p.0 * r.1 - r.0 * p.1);
                        }
                    }
                    acc
                })
                .reduce(|| vec![0f64; n], |mut a, b| {
                    for k in 0..n {
                        a[k] += b[k];
                    }
                    a
                })
        })
        .collect();
    let mut total = vec![0f64; n];
    for p in per_part {
        for k in 0..n {
            total[k] += p[k].abs();
        }
    }
    (ts, total)
}

/// Picks `count` section stations along `axis` (positions t, plane point = axis * t) at well
/// separated maxima of the cross-section area, largest first, at least 15 % of the length apart,
/// returned sorted along the axis.
pub fn auto_stations(project: &Project, mats: &[M4], visible: &[bool], axis: V3, count: usize) -> Vec<f64> {
    if count == 0 {
        return Vec::new();
    }
    let (ts, a) = area_profile(project, mats, visible, axis, PROFILE_SAMPLES);
    let n = ts.len();
    if n == 0 {
        return Vec::new();
    }
    let len = (ts[n - 1] - ts[0]) * n as f64 / (n as f64 - 1.0).max(1.0);
    // Light smoothing.
    let sm: Vec<f64> = (0..n)
        .map(|k| {
            let l = a[k.saturating_sub(1)];
            let r = a[(k + 1).min(n - 1)];
            0.25 * l + 0.5 * a[k] + 0.25 * r
        })
        .collect();
    let is_max = |k: usize| sm[k] > 0.0 && (k == 0 || sm[k] >= sm[k - 1]) && (k + 1 == n || sm[k] >= sm[k + 1]);
    let by_area = |v: &mut Vec<usize>| v.sort_by(|&x, &y| sm[y].total_cmp(&sm[x]).then(x.cmp(&y)));
    let mut maxima: Vec<usize> = (0..n).filter(|&k| is_max(k)).collect();
    by_area(&mut maxima);
    let mut rest: Vec<usize> = (0..n).filter(|&k| sm[k] > 0.0 && !is_max(k)).collect();
    by_area(&mut rest);
    let min_gap = 0.15 * len;
    let mut pick: Vec<usize> = Vec::new();
    for k in maxima.into_iter().chain(rest) {
        if pick.len() >= count {
            break;
        }
        if pick.iter().all(|&p| (ts[p] - ts[k]).abs() >= min_gap - 1e-9) {
            pick.push(k);
        }
    }
    let mut out: Vec<f64> = pick.into_iter().map(|k| ts[k]).collect();
    out.sort_by(|a, b| a.total_cmp(b));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;
    use crate::mesh::Mesh;
    use crate::raster::tests::project_of;
    use std::f64::consts::PI;

    #[test]
    fn cylinder_section_area() {
        let p = project_of(vec![Mesh::cylinder(V3::ZERO, 20.0, -50.0, 50.0, 256)]);
        let mats = vec![M4::translation(v3(5.0, 0.0, 0.0))];
        let s = slice(&p, &mats, &[], v3(0.0, 0.0, 10.0), V3::Z);
        assert_eq!(s.parts.len(), 1);
        assert_eq!(s.parts[0].loops.len(), 1);
        assert_eq!(s.open_chains, 0);
        let a = s.parts[0].area_mm2;
        assert!((a / (PI * 400.0) - 1.0).abs() < 0.01, "{a}");
        let (lo, hi) = bounds(&s);
        assert!((lo.0 + 15.0).abs() < 0.01 && (hi.0 - 25.0).abs() < 0.01, "{lo:?} {hi:?}");
        // A slanted plane through a vertex ring still closes.
        let s2 = slice(&p, &mats, &[], v3(0.0, 0.0, -50.0), v3(0.0, 0.3, 1.0));
        assert_eq!(s2.parts[0].loops.len(), 1);
        // Area profile agrees.
        let (_, prof) = area_profile(&p, &mats, &[], V3::Z, 10);
        assert!(prof.iter().all(|x| (x / (PI * 400.0) - 1.0).abs() < 0.01), "{prof:?}");
    }

    #[test]
    fn tube_has_two_loops() {
        let mut m = Mesh::cylinder(V3::ZERO, 20.0, 0.0, 40.0, 200);
        let mut inner = Mesh::cylinder(V3::ZERO, 12.0, 0.0, 40.0, 200);
        for t in &mut inner.triangles {
            t.swap(1, 2);
        }
        m.append(&inner, &M4::IDENTITY);
        let p = project_of(vec![m]);
        let mats = vec![M4::IDENTITY];
        let s = slice(&p, &mats, &[], v3(0.0, 0.0, 20.0), V3::Z);
        assert_eq!(s.parts[0].loops.len(), 2);
        let ring = PI * (400.0 - 144.0);
        assert!((s.parts[0].area_mm2 / ring - 1.0).abs() < 0.01, "{}", s.parts[0].area_mm2);
        assert!(signed_area(&s.parts[0].loops[0]) > 0.0 && signed_area(&s.parts[0].loops[1]) < 0.0);
        let (_, prof) = area_profile(&p, &mats, &[], V3::Z, 4);
        assert!((prof[1] / ring - 1.0).abs() < 0.01, "{prof:?}");
    }

    #[test]
    fn dumbbell_stations() {
        let p = project_of(vec![
            Mesh::sphere(v3(0.0, 0.0, -100.0), 30.0, 48),
            Mesh::cylinder(V3::ZERO, 4.0, -100.0, 100.0, 32),
            Mesh::sphere(v3(0.0, 0.0, 100.0), 30.0, 48),
        ]);
        let mats = vec![M4::IDENTITY; 3];
        assert_eq!(longest_axis(&p, &mats, &[]), V3::Z);
        let st = auto_stations(&p, &mats, &[], V3::Z, 2);
        assert_eq!(st.len(), 2);
        assert!((st[0] + 100.0).abs() < 6.0 && (st[1] - 100.0).abs() < 6.0, "{st:?}");
    }
}
