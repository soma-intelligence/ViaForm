//! Generic engineering checks on any project: static interference, mass properties, range of
//! motion sweeps, design for FDM printing, and contact truth of a recorded episode.
//!
//! Every check returns a `CheckResult` (status, one line summary, metrics and item rows as JSON)
//! so the dossier can print them without knowing what each check does. Geometry queries go
//! through one bounding volume hierarchy per mesh, built once and cached (`geometry`).
//!
//! Frames: part matrices may carry a uniform scale (meshes in metres placed in a millimetre
//! project). Each BVH is built in the mesh frame scaled to millimetres, and `Geo::rigid` gives the
//! matching rigid placement, so every distance below is in millimetres.

use crate::bvh::Bvh;
use crate::math::{v3, Aabb, M4, V3};
use crate::mesh::Mesh;
use crate::model::{density_g_cm3, Episode, PartClass, Project};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

// ---------------------------------------------------------------- result type

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Warn,
    Fail,
    Skipped,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct CheckResult {
    pub id: String,
    pub name: String,
    pub status: Status,
    pub summary: String,
    pub metrics: Value,
    pub items: Vec<Value>,
}

impl CheckResult {
    fn new(id: &str, name: &str) -> CheckResult {
        CheckResult { id: id.into(), name: name.into(), status: Status::Pass, summary: String::new(), metrics: json!({}), items: Vec::new() }
    }
    fn skipped(id: &str, name: &str, why: &str) -> CheckResult {
        CheckResult { status: Status::Skipped, summary: why.into(), ..CheckResult::new(id, name) }
    }
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}
fn arr3(p: V3) -> [f64; 3] {
    [r3(p.x), r3(p.y), r3(p.z)]
}

// ---------------------------------------------------------------- shared geometry

/// One BVH per (mesh, scale) in the mesh frame scaled to mm, shared by every check and the
/// assembly planner.
pub struct Geo {
    pub bvhs: Vec<Bvh>,
    /// Triangle count of each BVH (its triangles keep the mesh order).
    pub ntris: Vec<usize>,
    /// BVH index for each part.
    pub part_bvh: Vec<usize>,
    /// Uniform scale of each part's matrix (mesh units to mm).
    pub part_scale: Vec<f64>,
    pub build_s: f64,
}

impl Geo {
    pub fn bvh(&self, part: usize) -> &Bvh {
        &self.bvhs[self.part_bvh[part]]
    }
    pub fn ntri(&self, part: usize) -> usize {
        self.ntris[self.part_bvh[part]]
    }
    /// Rigid placement (scaled mesh frame to project frame) from a part matrix.
    pub fn rigid(&self, part: usize, m: &M4) -> M4 {
        m.mul(&M4::scale(1.0 / self.part_scale[part]))
    }
    pub fn rigids(&self, mats: &[M4]) -> Vec<M4> {
        mats.iter().enumerate().map(|(i, m)| self.rigid(i, m)).collect()
    }
    /// Triangle i of a part in its scaled mesh frame (mm).
    pub fn tri(&self, part: usize, i: usize) -> [V3; 3] {
        self.bvh(part).triangle(i)
    }
}

/// Uniform scale of an affine matrix (cube root of the absolute determinant).
pub fn matrix_scale(m: &M4) -> f64 {
    let a = &m.0;
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    let s = det.abs().cbrt();
    if s.is_finite() && s > 1e-12 { s } else { 1.0 }
}

fn geo_key(p: &Project) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p.meshes.len().hash(&mut h);
    p.parts.len().hash(&mut h);
    for m in &p.meshes {
        (m.positions.as_ptr() as usize).hash(&mut h);
        m.positions.len().hash(&mut h);
        m.triangles.len().hash(&mut h);
        // A spread of vertices and triangles, so a new project allocated at the same address
        // does not reuse stale trees.
        let np = m.positions.len();
        for k in 0..16.min(np) {
            for x in m.positions[k * np / 16.min(np)] {
                x.to_bits().hash(&mut h);
            }
        }
        let nt = m.triangles.len();
        for k in 0..16.min(nt) {
            m.triangles[k * nt / 16.min(nt)].hash(&mut h);
        }
    }
    for part in &p.parts {
        part.mesh.hash(&mut h);
        matrix_scale(&part.home).to_bits().hash(&mut h);
    }
    h.finish()
}

static GEO_CACHE: Mutex<Option<(u64, Arc<Geo>)>> = Mutex::new(None);

/// BVHs of a project, built once (in parallel) and cached for the last project seen.
pub fn geometry(p: &Project) -> Arc<Geo> {
    let key = geo_key(p);
    if let Some((k, g)) = GEO_CACHE.lock().unwrap().as_ref() {
        if *k == key {
            return g.clone();
        }
    }
    let t = Instant::now();
    // One BVH per distinct (mesh, scale).
    let mut keys: Vec<(usize, u64)> = Vec::new();
    let mut part_bvh = Vec::with_capacity(p.parts.len());
    let mut part_scale = Vec::with_capacity(p.parts.len());
    for part in &p.parts {
        let s = matrix_scale(&part.home);
        let k = (part.mesh, s.to_bits());
        let i = keys.iter().position(|x| *x == k).unwrap_or_else(|| {
            keys.push(k);
            keys.len() - 1
        });
        part_bvh.push(i);
        part_scale.push(s);
    }
    let bvhs: Vec<Bvh> = keys
        .par_iter()
        .map(|&(mi, sb)| {
            let s = f64::from_bits(sb);
            let m = &p.meshes[mi];
            let tris: Vec<[V3; 3]> = (0..m.triangles.len()).map(|i| {
                let [a, b, c] = m.tri(i);
                [a * s, b * s, c * s]
            }).collect();
            Bvh::from_tris(tris)
        })
        .collect();
    let ntris = keys.iter().map(|&(mi, _)| p.meshes[mi].triangles.len()).collect();
    let g = Arc::new(Geo { bvhs, ntris, part_bvh, part_scale, build_s: t.elapsed().as_secs_f64() });
    *GEO_CACHE.lock().unwrap() = Some((key, g.clone()));
    g
}

/// Frees the cached BVHs.
pub fn clear_geometry_cache() {
    *GEO_CACHE.lock().unwrap() = None;
}

/// Radical inverse (Halton sequence), for deterministic sampling.
pub fn halton(mut i: u64, b: u64) -> f64 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= b as f64;
        r += f * (i % b) as f64;
        i /= b;
    }
    r
}

/// Deterministic area-weighted surface samples (point, unit normal) over the given triangles.
pub fn area_samples(tris: &[[V3; 3]], n: usize) -> Vec<(V3, V3)> {
    let mut cum = Vec::with_capacity(tris.len());
    let mut tot = 0.0;
    for t in tris {
        tot += (t[1] - t[0]).cross(t[2] - t[0]).len() * 0.5;
        cum.push(tot);
    }
    if tris.is_empty() || tot <= 0.0 || n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|k| {
            let u = (k as f64 + 0.5) / n as f64 * tot;
            let i = cum.partition_point(|&c| c < u).min(tris.len() - 1);
            let t = &tris[i];
            let (mut a, mut b) = (halton(k as u64 + 1, 2), halton(k as u64 + 1, 3));
            if a + b > 1.0 {
                a = 1.0 - a;
                b = 1.0 - b;
            }
            let p = t[0] + (t[1] - t[0]) * a + (t[2] - t[0]) * b;
            (p, (t[1] - t[0]).cross(t[2] - t[0]).norm())
        })
        .collect()
}

/// Surface samples of a part (scaled mesh frame): every k-th vertex plus area samples, about n.
pub fn part_samples(g: &Geo, part: usize, n: usize) -> Vec<V3> {
    let nt = g.ntri(part);
    if nt == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n + 3);
    let stride = (nt / (n / 2).max(1)).max(1);
    for i in (0..nt).step_by(stride) {
        out.push(g.tri(part, i)[0]);
    }
    let tris: Vec<[V3; 3]> = (0..nt).map(|i| g.tri(part, i)).collect();
    out.extend(area_samples(&tris, n / 2).into_iter().map(|(p, _)| p));
    out
}

fn box_point_dist(b: &Aabb, p: V3) -> f64 {
    let dx = (b.lo.x - p.x).max(0.0).max(p.x - b.hi.x);
    let dy = (b.lo.y - p.y).max(0.0).max(p.y - b.hi.y);
    let dz = (b.lo.z - p.z).max(0.0).max(p.z - b.hi.z);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn intersect(a: &Aabb, b: &Aabb) -> Aabb {
    Aabb { lo: a.lo.max(b.lo), hi: a.hi.min(b.hi) }
}

fn link_adjacent(p: &Project, a: &str, b: &str) -> bool {
    p.joints.iter().any(|j| (j.parent == a && j.child == b) || (j.parent == b && j.child == a))
}

fn lc(s: &str) -> String {
    s.to_lowercase()
}

// ---------------------------------------------------------------- pair contact

struct PairContact {
    tri_pairs: usize,
    capped: bool,
    depth: f64,
    location: V3,
    inside_samples: usize,
}

/// Narrow phase between parts a and b placed by rigid matrices `ra`, `rb`: triangle pairs,
/// containment, and penetration depth from surface samples of each part inside the other.
fn pair_contact(g: &Geo, a: usize, b: usize, ra: &M4, rb: &M4, limit: usize, samples: usize) -> Option<PairContact> {
    let (ba, bb) = (g.bvh(a), g.bvh(b));
    if ba.is_empty() || bb.is_empty() {
        return None;
    }
    let (ia, ib) = (ra.inverse(), rb.inverse());
    let rel = ia.mul(rb);
    let tp = ba.overlaps(bb, &rel, limit);
    let wa = ba.aabb().transformed(ra);
    let wb = bb.aabb().transformed(rb);
    let region = intersect(&wa, &wb).inflate(1e-6);
    // Surface samples of x (in the overlap region) that lie inside y: (world point, depth).
    let probe = |x: usize, rx: &M4, ix: &M4, y: usize, iy: &M4, n: usize| -> Vec<(V3, f64)> {
        let bx = g.bvh(x);
        let by = g.bvh(y);
        let local_region = region.transformed(ix);
        let tris: Vec<[V3; 3]> = (0..g.ntri(x))
            .map(|i| bx.triangle(i))
            .filter(|t| {
                let mut tb = Aabb::EMPTY;
                for p in t {
                    tb.add(*p);
                }
                tb.overlaps(&local_region, 0.0)
            })
            .collect();
        if tris.is_empty() {
            return Vec::new();
        }
        let mut pts: Vec<V3> = Vec::with_capacity(n * 2);
        let stride = (tris.len() * 3 / n.max(1)).max(1);
        for k in (0..tris.len() * 3).step_by(stride) {
            pts.push(tris[k / 3][k % 3]);
        }
        pts.extend(area_samples(&tris, n).into_iter().map(|(p, _)| p));
        let to_y = iy.mul(rx);
        let ybox = by.aabb();
        let mut out = Vec::new();
        for p in pts {
            let w = rx.pt(p);
            if !region.overlaps(&Aabb { lo: w, hi: w }, 0.0) {
                continue;
            }
            let q = to_y.pt(p);
            if !ybox.overlaps(&Aabb { lo: q, hi: q }, 0.0) || !by.inside(q) {
                continue;
            }
            let d = by.nearest(q, f64::INFINITY).map(|x| x.1).unwrap_or(0.0);
            out.push((w, d));
        }
        out
    };
    if tp.is_empty() {
        // No crossing triangles: contact only if one part sits inside the other.
        let quick = |x: usize, rx: &M4, y: usize, iy: &M4| -> bool {
            let by = g.bvh(y);
            let bx = g.bvh(x);
            let to_y = iy.mul(rx);
            let n = g.ntri(x);
            (0..n.min(4)).any(|i| by.inside(to_y.pt(bx.triangle(i * (n / 4).max(1) % n.max(1))[0])))
        };
        if !quick(a, ra, b, &ib) && !quick(b, rb, a, &ia) {
            return None;
        }
    }
    let mut s = probe(a, ra, &ia, b, &ib, samples);
    s.extend(probe(b, rb, &ib, a, &ia, samples));
    if tp.is_empty() && s.is_empty() {
        return None;
    }
    let depth = s.iter().map(|x| x.1).fold(0.0, f64::max);
    let location = if !s.is_empty() {
        s.iter().fold(V3::ZERO, |acc, x| acc + x.0) / s.len() as f64
    } else {
        let mut c = V3::ZERO;
        for &(ta, _) in &tp {
            let t = ba.triangle(ta);
            c += ra.pt((t[0] + t[1] + t[2]) / 3.0);
        }
        c / tp.len() as f64
    };
    Some(PairContact { tri_pairs: tp.len(), capped: tp.len() >= limit, depth, location, inside_samples: s.len() })
}

fn allowed_pair(allow: &[(String, String)], a: &str, b: &str) -> bool {
    allow.iter().any(|(x, y)| (a.contains(x.as_str()) && b.contains(y.as_str())) || (a.contains(y.as_str()) && b.contains(x.as_str())))
}

// ---------------------------------------------------------------- 1. interference

/// Static interference between every pair of parts placed by `mats`. Overlaps no deeper than
/// `tol_mm` are touches or press fits (reported, not errors); deeper ones fail unless the pair
/// matches an `allow` name-substring pair.
pub fn interference(project: &Project, mats: &[M4], tol_mm: f64, allow: &[(String, String)]) -> CheckResult {
    let t0 = Instant::now();
    let mut r = CheckResult::new("interference", "Static interference");
    let n = project.parts.len();
    if n < 2 {
        return CheckResult::skipped("interference", "Static interference", "fewer than two parts");
    }
    let g = geometry(project);
    let rig = g.rigids(mats);
    let wb: Vec<Aabb> = (0..n).map(|i| g.bvh(i).aabb().transformed(&rig[i])).collect();
    let mut pairs = Vec::new();
    for i in 0..n {
        if g.bvh(i).is_empty() {
            continue;
        }
        for j in i + 1..n {
            if !g.bvh(j).is_empty() && wb[i].overlaps(&wb[j], 1e-6) {
                pairs.push((i, j));
            }
        }
    }
    let found: Vec<(usize, usize, PairContact)> = pairs
        .par_iter()
        .filter_map(|&(i, j)| pair_contact(&g, i, j, &rig[i], &rig[j], 50_000, 400).map(|c| (i, j, c)))
        .collect();
    let (mut touches, mut fails, mut allowed_n) = (0, 0, 0);
    let mut max_depth: f64 = 0.0;
    let mut rows: Vec<(f64, Value)> = Vec::new();
    for (i, j, c) in &found {
        let (pa, pb) = (&project.parts[*i], &project.parts[*j]);
        let allowed = allowed_pair(allow, &pa.name, &pb.name);
        let kind = if c.depth <= tol_mm { "touch" } else { "interference" };
        if kind == "touch" {
            touches += 1;
        } else if allowed {
            allowed_n += 1;
        } else {
            fails += 1;
        }
        max_depth = max_depth.max(c.depth);
        rows.push((
            c.depth,
            json!({
                "a": pa.name, "b": pb.name, "link_a": pa.link, "link_b": pb.link,
                "kind": kind, "allowed": allowed,
                "fail": kind == "interference" && !allowed,
                "depth_mm": r3(c.depth), "tri_pairs": c.tri_pairs, "tri_pairs_capped": c.capped,
                "inside_samples": c.inside_samples, "location": arr3(c.location),
            }),
        ));
    }
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    r.items = rows.into_iter().map(|x| x.1).collect();
    r.status = if fails > 0 { Status::Fail } else { Status::Pass };
    r.summary = format!(
        "{} part pairs in contact out of {} candidate pairs: {} touch or press fit within {} mm, {} interfering, {} of them allowed; deepest {:.2} mm",
        found.len(), pairs.len(), touches, tol_mm, fails + allowed_n, allowed_n, max_depth
    );
    r.metrics = json!({
        "parts": n, "candidate_pairs": pairs.len(), "contacts": found.len(), "touches": touches,
        "interferences": fails + allowed_n, "allowed": allowed_n, "failing": fails,
        "max_depth_mm": r3(max_depth), "tol_mm": tol_mm,
        "bvh_build_s": r3(g.build_s), "time_s": r3(t0.elapsed().as_secs_f64()),
    });
    r
}

// ---------------------------------------------------------------- 2. mass properties

#[derive(Clone, Debug, serde::Serialize)]
pub struct PartMass {
    pub part: usize,
    pub name: String,
    pub link: String,
    pub class: PartClass,
    pub material: String,
    pub density_g_cm3: f64,
    pub volume_mm3: f64,
    pub area_mm2: f64,
    /// Solid mass from the volume and the material density.
    pub mass_computed_g: f64,
    pub mass_declared_g: Option<f64>,
    /// Declared mass when given, else computed. Used for totals.
    pub mass_used_g: f64,
    /// Declared over computed.
    pub ratio: Option<f64>,
    /// Centre of mass in the project frame (mm).
    pub centroid: [f64; 3],
    /// Inertia about the centroid in the project frame (g mm2): xx, yy, zz, xy, yz, xz (tensor
    /// elements, products already negated).
    pub inertia_g_mm2: [f64; 6],
    pub open_edges: usize,
    pub inside_out: bool,
}

/// Edges not shared by exactly two triangles, after merging vertices at identical positions
/// (glTF splits vertices along hard edges, which is not an opening).
pub fn welded_open_edges(m: &Mesh) -> usize {
    let mut idx: Vec<u32> = (0..m.positions.len() as u32).collect();
    let key = |i: u32| {
        let p = m.positions[i as usize];
        (p[0].to_bits(), p[1].to_bits(), p[2].to_bits())
    };
    idx.sort_unstable_by_key(|&i| key(i));
    let mut id = vec![0u32; m.positions.len()];
    let mut cur = 0u32;
    for k in 0..idx.len() {
        if k > 0 && key(idx[k]) != key(idx[k - 1]) {
            cur += 1;
        }
        id[idx[k] as usize] = cur;
    }
    let mut edges: Vec<u64> = Vec::with_capacity(m.triangles.len() * 3);
    for t in &m.triangles {
        for k in 0..3 {
            let (a, b) = (id[t[k] as usize], id[t[(k + 1) % 3] as usize]);
            if a != b {
                edges.push(((a.min(b) as u64) << 32) | a.max(b) as u64);
            }
        }
    }
    edges.sort_unstable();
    let mut open = 0;
    let mut k = 0;
    while k < edges.len() {
        let mut e = k;
        while e < edges.len() && edges[e] == edges[k] {
            e += 1;
        }
        if e - k != 2 {
            open += 1;
        }
        k = e;
    }
    open
}

type Tensor = [[f64; 3]; 3];

fn tensor(i: &[f64; 6]) -> Tensor {
    [[i[0], i[3], i[5]], [i[3], i[1], i[4]], [i[5], i[4], i[2]]]
}
fn untensor(t: &Tensor) -> [f64; 6] {
    [t[0][0], t[1][1], t[2][2], t[0][1], t[1][2], t[0][2]]
}
fn rotate_tensor(m: &M4, t: &Tensor) -> Tensor {
    let s = matrix_scale(m);
    let r = |i: usize, j: usize| m.0[i][j] / s;
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let mut acc = 0.0;
            for k in 0..3 {
                for l in 0..3 {
                    acc += r(i, k) * t[k][l] * r(j, l);
                }
            }
            out[i][j] = acc;
        }
    }
    out
}
/// Adds a point mass m at offset d (parallel axis theorem) to a tensor.
fn parallel_axis(t: &mut Tensor, m: f64, d: V3) {
    let dd = d.len2();
    let a = d.arr();
    for i in 0..3 {
        for j in 0..3 {
            t[i][j] += m * (if i == j { dd } else { 0.0 } - a[i] * a[j]);
        }
    }
}

fn combine(rows: &[&PartMass]) -> (f64, V3, [f64; 6]) {
    let m: f64 = rows.iter().map(|r| r.mass_used_g).sum();
    if m <= 0.0 {
        return (0.0, V3::ZERO, [0.0; 6]);
    }
    let c = rows.iter().fold(V3::ZERO, |acc, r| acc + V3::from_slice(&r.centroid) * r.mass_used_g) / m;
    let mut t = [[0.0; 3]; 3];
    for r in rows {
        let ti = tensor(&r.inertia_g_mm2);
        for i in 0..3 {
            for j in 0..3 {
                t[i][j] += ti[i][j];
            }
        }
        parallel_axis(&mut t, r.mass_used_g, V3::from_slice(&r.centroid) - c);
    }
    (m, c, untensor(&t))
}

fn round6(a: [f64; 6]) -> [f64; 6] {
    a.map(|x| (x * 10.0).round() / 10.0)
}

/// Volume, mass, centre of mass and inertia of every part, of every link and of the whole
/// project, in the project frame given by `mats`.
pub fn mass_properties(project: &Project, mats: &[M4]) -> (CheckResult, Vec<PartMass>) {
    let t0 = Instant::now();
    let mut r = CheckResult::new("mass", "Mass properties");
    if project.parts.is_empty() {
        return (CheckResult::skipped("mass", "Mass properties", "no parts"), Vec::new());
    }
    let rows: Vec<PartMass> = project
        .parts
        .par_iter()
        .enumerate()
        .map(|(i, part)| {
            let mesh = &project.meshes[part.mesh];
            let mp = mesh.mass_props();
            let m = &mats[i];
            let s = matrix_scale(m);
            let inside_out = mp.volume < 0.0;
            let sign = if inside_out { -1.0 } else { 1.0 };
            let vol = mp.volume.abs() * s * s * s;
            let dens = density_g_cm3(&part.material);
            let mass_c = vol / 1000.0 * dens;
            let used = part.mass_g.filter(|x| *x > 0.0).unwrap_or(mass_c);
            let it = tensor(&mp.inertia.map(|x| x * sign * s.powi(5)));
            let rot = rotate_tensor(m, &it);
            let k = if mass_c > 0.0 { used / vol.max(1e-300) } else { 0.0 };
            let inertia = untensor(&rot).map(|x| x * k);
            PartMass {
                part: i,
                name: part.name.clone(),
                link: part.link.clone(),
                class: part.class,
                material: part.material.clone(),
                density_g_cm3: dens,
                volume_mm3: vol,
                area_mm2: mp.area * s * s,
                mass_computed_g: mass_c,
                mass_declared_g: part.mass_g,
                mass_used_g: used,
                ratio: part.mass_g.filter(|_| mass_c > 0.0).map(|d| d / mass_c),
                centroid: arr3(m.pt(mp.centroid)),
                inertia_g_mm2: inertia,
                open_edges: welded_open_edges(mesh),
                inside_out,
            }
        })
        .collect();
    let mut warn_parts = Vec::new();
    for p in &rows {
        let mut why = Vec::new();
        if p.open_edges > 0 {
            why.push(format!("open mesh ({} open edges)", p.open_edges));
        }
        if p.inside_out {
            why.push("negative volume (inside out)".to_string());
        }
        if let Some(q) = p.ratio {
            let printed = matches!(p.class, PartClass::Printed | PartClass::Soft);
            if !printed && (q - 1.0).abs() > 0.25 {
                why.push(format!("declared mass is {:.2} x the solid mass", q));
            }
        }
        if !why.is_empty() {
            warn_parts.push(json!({"part": p.name, "issue": why.join("; ")}));
        }
    }
    let all: Vec<&PartMass> = rows.iter().collect();
    let (mt, ct, it) = combine(&all);
    let mut links = Vec::new();
    for l in &project.links {
        let lr: Vec<&PartMass> = rows.iter().filter(|p| &p.link == l).collect();
        if lr.is_empty() {
            continue;
        }
        let (m, c, i) = combine(&lr);
        links.push(json!({"link": l, "parts": lr.len(), "mass_g": r3(m), "com": arr3(c), "inertia_g_mm2": round6(i)}));
    }
    let printed: Vec<&PartMass> = rows.iter().filter(|p| matches!(p.class, PartClass::Printed | PartClass::Soft)).collect();
    let ratios: Vec<f64> = printed.iter().filter_map(|p| p.ratio).collect();
    let mean_ratio = if ratios.is_empty() { None } else { Some(ratios.iter().sum::<f64>() / ratios.len() as f64) };
    r.items = rows
        .iter()
        .map(|p| {
            json!({
                "part": p.name, "link": p.link, "class": p.class, "material": p.material,
                "volume_mm3": r3(p.volume_mm3), "mass_computed_g": r3(p.mass_computed_g),
                "mass_declared_g": p.mass_declared_g.map(r3), "mass_used_g": r3(p.mass_used_g),
                "ratio": p.ratio.map(r3), "centroid": p.centroid, "open_edges": p.open_edges, "inside_out": p.inside_out,
            })
        })
        .collect();
    r.status = if warn_parts.is_empty() { Status::Pass } else { Status::Warn };
    let declared = rows.iter().filter(|p| p.mass_declared_g.is_some()).count();
    r.summary = format!(
        "total {:.1} g over {} parts ({} with a declared mass), centre of mass at ({:.1}, {:.1}, {:.1}) mm{}{}",
        mt, rows.len(), declared, ct.x, ct.y, ct.z,
        mean_ratio.map(|q| format!("; printed parts weigh {:.0} % of solid on average (infill)", q * 100.0)).unwrap_or_default(),
        if warn_parts.is_empty() { String::new() } else { format!("; {} parts to look at", warn_parts.len()) }
    );
    r.metrics = json!({
        "total_mass_g": r3(mt), "com": arr3(ct), "inertia_g_mm2": round6(it),
        "computed_solid_mass_g": r3(rows.iter().map(|p| p.mass_computed_g).sum::<f64>()),
        "printed_mean_ratio": mean_ratio.map(r3), "links": links, "warnings": warn_parts,
        "time_s": r3(t0.elapsed().as_secs_f64()),
    });
    (r, rows)
}

// ---------------------------------------------------------------- 3. range of motion

fn mats_differ(a: &M4, b: &M4) -> bool {
    (0..3).any(|i| (0..4).any(|j| (a.0[i][j] - b.0[i][j]).abs() > 1e-9 * (1.0 + b.0[i][j].abs())))
}

/// Sweeps every independent joint from its home angle to each limit (other joints at home;
/// coupled joints follow their driver) and finds the first angle where two parts of
/// non-adjacent links collide deeper than `tol_mm`. Pairs of a link and its parent or child are
/// skipped (they share pins), and pairs already overlapping at home are left to the interference
/// check.
pub fn rom_sweep(project: &Project, steps: usize, tol_mm: f64) -> CheckResult {
    let t0 = Instant::now();
    let mut r = CheckResult::new("rom", "Range of motion");
    let joints: Vec<&crate::model::Joint> = project
        .joints
        .iter()
        .filter(|j| j.coupled.is_none() && j.kind != "fixed" && j.limits.1 > j.limits.0)
        .collect();
    if joints.is_empty() {
        return CheckResult::skipped("rom", "Range of motion", "no movable joint");
    }
    let steps = steps.max(2);
    let g = geometry(project);
    let n = project.parts.len();
    let pairable = |a: usize, b: usize| {
        let (la, lb) = (&project.parts[a].link, &project.parts[b].link);
        la != lb && !link_adjacent(project, la, lb) && !g.bvh(a).is_empty() && !g.bvh(b).is_empty()
    };
    let collide = |rig: &[M4], a: usize, b: usize| -> Option<f64> {
        pair_contact(&g, a, b, &rig[a], &rig[b], 1, 120).map(|c| c.depth).filter(|d| *d > tol_mm)
    };
    // Baseline at home.
    let home = project.part_matrices(&BTreeMap::new(), &M4::IDENTITY);
    let rig_home = g.rigids(&home);
    let wb_home: Vec<Aabb> = (0..n).map(|i| g.bvh(i).aabb().transformed(&rig_home[i])).collect();
    let mut cand = Vec::new();
    for a in 0..n {
        for b in a + 1..n {
            if pairable(a, b) && wb_home[a].overlaps(&wb_home[b], 0.0) {
                cand.push((a, b));
            }
        }
    }
    let baseline: std::collections::BTreeSet<(usize, usize)> = cand.par_iter().filter(|&&(a, b)| collide(&rig_home, a, b).is_some()).copied().collect();

    let rows: Vec<Value> = joints
        .par_iter()
        .map(|j| {
            let (lo, hi) = j.limits;
            let h = 0.0f64.clamp(lo, hi);
            let qat = |ang: f64| {
                let mut q = BTreeMap::new();
                q.insert(j.name.clone(), ang);
                q
            };
            let m_home = project.part_matrices(&qat(h), &M4::IDENTITY);
            let rh = g.rigids(&m_home);
            let grid: Vec<f64> = (0..=steps).map(|k| lo + (hi - lo) * k as f64 / steps as f64).collect();
            let mut pairs_checked = 0usize;
            let mut test = |ang: f64| -> Option<(usize, usize, f64)> {
                let m = project.part_matrices(&qat(ang), &M4::IDENTITY);
                let rig = g.rigids(&m);
                let moving: Vec<bool> = (0..n).map(|i| mats_differ(&m[i], &m_home[i])).collect();
                let wb: Vec<Aabb> = (0..n).map(|i| g.bvh(i).aabb().transformed(&rig[i])).collect();
                let mut cands = Vec::new();
                for a in 0..n {
                    if !moving[a] {
                        continue;
                    }
                    for b in 0..n {
                        if b == a || (moving[b] && b < a) || !pairable(a, b) {
                            continue;
                        }
                        if baseline.contains(&(a.min(b), a.max(b))) || !wb[a].overlaps(&wb[b], 0.0) {
                            continue;
                        }
                        if moving[b] {
                            let r0 = rh[a].inverse().mul(&rh[b]);
                            let r1 = rig[a].inverse().mul(&rig[b]);
                            if !mats_differ(&r1, &r0) {
                                continue;
                            }
                        }
                        cands.push((a, b));
                    }
                }
                pairs_checked += cands.len();
                cands.par_iter().find_map_first(|&(a, b)| collide(&rig, a, b).map(|d| (a, b, d)))
            };
            let mut hit_up = None;
            let mut free_hi = hi;
            for &a in grid.iter().filter(|&&a| a > h + 1e-9) {
                if let Some(c) = test(a) {
                    hit_up = Some((a, c));
                    free_hi = grid.iter().copied().filter(|&x| x < a).fold(h, f64::max);
                    break;
                }
            }
            let mut hit_dn = None;
            let mut free_lo = lo;
            for &a in grid.iter().rev().filter(|&&a| a < h - 1e-9) {
                if let Some(c) = test(a) {
                    hit_dn = Some((a, c));
                    free_lo = grid.iter().copied().filter(|&x| x > a).fold(h, f64::min);
                    break;
                }
            }
            let hit_json = |h: &Option<(f64, (usize, usize, f64))>| {
                h.as_ref().map(|(ang, (a, b, d))| json!({"angle_deg": r3(*ang), "a": project.parts[*a].name, "b": project.parts[*b].name, "depth_mm": r3(*d)}))
            };
            json!({
                "joint": j.name, "child": j.child, "limits_deg": [lo, hi], "home_deg": h,
                "free_deg": [r3(free_lo), r3(free_hi)],
                "full_range": hit_up.is_none() && hit_dn.is_none(),
                "first_collision_up": hit_json(&hit_up), "first_collision_down": hit_json(&hit_dn),
                "step_deg": r3((hi - lo) / steps as f64), "pairs_checked": pairs_checked,
            })
        })
        .collect();
    let limited: Vec<&Value> = rows.iter().filter(|x| x["full_range"] == json!(false)).collect();
    r.status = if limited.is_empty() { Status::Pass } else { Status::Warn };
    r.summary = format!(
        "{} joints swept in {} steps each: {} reach both limits, {} stop on a collision before a limit (parent and child links skipped since they share pins; {} pairs already overlapping at home left to the interference check)",
        rows.len(), steps, rows.len() - limited.len(), limited.len(), baseline.len()
    );
    r.metrics = json!({
        "joints": rows.len(), "limited": limited.len(), "steps": steps, "tol_mm": tol_mm,
        "baseline_pairs": baseline.iter().map(|&(a, b)| json!([project.parts[a].name, project.parts[b].name])).collect::<Vec<_>>(),
        "time_s": r3(t0.elapsed().as_secs_f64()),
    });
    r.items = rows;
    r
}

// ---------------------------------------------------------------- 4. design for FDM

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct DfmRules {
    pub min_wall_mm: f64,
    pub max_overhang_deg: f64,
    pub min_hole_mm: f64,
    pub nozzle_mm: f64,
    pub bed_mm: [f64; 3],
}

impl Default for DfmRules {
    fn default() -> Self {
        DfmRules { min_wall_mm: 0.8, max_overhang_deg: 45.0, min_hole_mm: 2.0, nozzle_mm: 0.4, bed_mm: [256.0, 256.0, 256.0] }
    }
}

/// Rotation that turns unit axis `a` to point down (-Z).
fn rot_to_down(a: V3) -> M4 {
    let down = v3(0.0, 0.0, -1.0);
    let c = a.dot(down);
    if c > 0.999999 {
        M4::IDENTITY
    } else if c < -0.999999 {
        M4::rotation(V3::X, std::f64::consts::PI)
    } else {
        M4::rotation(a.cross(down), c.clamp(-1.0, 1.0).acos())
    }
}

fn overhang_area(tris: &[[V3; 3]], zmin: f64, cos_lim: f64) -> (f64, f64) {
    let (mut over, mut total) = (0.0, 0.0);
    for t in tris {
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        let a = n.len() * 0.5;
        total += a;
        if a <= 0.0 {
            continue;
        }
        let nz = n.z / (2.0 * a);
        let on_bed = t.iter().all(|p| p.z < zmin + 0.05);
        if nz < -cos_lim && !on_bed {
            over += a;
        }
    }
    (over, total)
}

/// Closed slice loops of triangles at height z: (signed area, perimeter, centroid). With outward
/// normals, outer contours come out counter-clockwise (positive) and holes clockwise.
fn slice_loops(tris: &[[V3; 3]], z: f64) -> Vec<(f64, f64, V3)> {
    let q = |p: V3| ((p.x * 1e5).round() as i64, (p.y * 1e5).round() as i64);
    let mut segs: Vec<(V3, V3)> = Vec::new();
    for t in tris {
        let mut pts = Vec::with_capacity(2);
        for k in 0..3 {
            let (mut a, mut b) = (t[k], t[(k + 1) % 3]);
            if (a.z - z) * (b.z - z) < 0.0 {
                // Same edge, same order, same float result from both neighbouring triangles.
                if (a.x, a.y, a.z) > (b.x, b.y, b.z) {
                    std::mem::swap(&mut a, &mut b);
                }
                let s = (z - a.z) / (b.z - a.z);
                pts.push(a + (b - a) * s);
            }
        }
        if pts.len() != 2 {
            continue;
        }
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        let dir = v3(-n.y, n.x, 0.0);
        let (p, r) = (pts[0], pts[1]);
        if (r - p).dot(dir) >= 0.0 { segs.push((p, r)) } else { segs.push((r, p)) }
    }
    let mut next: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        next.entry(q(s.0)).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();
    for s0 in 0..segs.len() {
        if used[s0] {
            continue;
        }
        let start = q(segs[s0].0);
        let mut pts = vec![segs[s0].0];
        let mut cur = s0;
        used[s0] = true;
        let mut closed = false;
        for _ in 0..segs.len() {
            let end = segs[cur].1;
            if q(end) == start {
                closed = true;
                break;
            }
            pts.push(end);
            let Some(nx) = next.get(&q(end)).and_then(|v| v.iter().copied().find(|&k| !used[k])) else { break };
            used[nx] = true;
            cur = nx;
        }
        if !closed || pts.len() < 3 {
            continue;
        }
        let (mut a2, mut per, mut c) = (0.0, 0.0, V3::ZERO);
        for k in 0..pts.len() {
            let (p, r) = (pts[k], pts[(k + 1) % pts.len()]);
            let cr = p.x * r.y - r.x * p.y;
            a2 += cr;
            c += v3((p.x + r.x) * cr, (p.y + r.y) * cr, 0.0);
            per += (r - p).len();
        }
        let area = a2 * 0.5;
        let cen = if area.abs() > 1e-12 { c / (6.0 * area) } else { pts[0] };
        loops.push((area, per, v3(cen.x, cen.y, z)));
    }
    loops
}

/// Design for FDM printing of every printed (rigid or soft) part: bed fit in the print pose,
/// overhang area, wall thickness by inward rays, and small vertical holes by slicing.
pub fn dfm(project: &Project, rules: DfmRules) -> CheckResult {
    let t0 = Instant::now();
    let mut r = CheckResult::new("dfm", "Design for FDM printing");
    let printed: Vec<usize> = (0..project.parts.len()).filter(|&i| matches!(project.parts[i].class, PartClass::Printed | PartClass::Soft)).collect();
    if printed.is_empty() {
        return CheckResult::skipped("dfm", "Design for FDM printing", "no printed parts");
    }
    let g = geometry(project);
    let cos_lim = rules.max_overhang_deg.to_radians().sin();
    const WALL_SAMPLES: usize = 600;
    let rows: Vec<(Status, Value)> = printed
        .par_iter()
        .map(|&i| {
            let part = &project.parts[i];
            let nt = g.ntri(i);
            let local: Vec<[V3; 3]> = (0..nt).map(|k| g.tri(i, k)).collect();
            let s = g.part_scale[i];
            // Scaled mesh frame to bed frame.
            let (bed_m, source) = match part.print_pose {
                Some(pp) => (pp.mul(&M4::scale(1.0 / s)), "print_pose"),
                None => {
                    let home = g.rigid(i, &part.home);
                    let mut best: Option<(f64, f64, M4)> = None;
                    for a in [V3::X, -V3::X, V3::Y, -V3::Y, V3::Z, -V3::Z] {
                        let m = rot_to_down(a).mul(&home);
                        let tris: Vec<[V3; 3]> = local.iter().map(|t| [m.pt(t[0]), m.pt(t[1]), m.pt(t[2])]).collect();
                        let zmin = tris.iter().flat_map(|t| t.iter().map(|p| p.z)).fold(f64::INFINITY, f64::min);
                        let zmax = tris.iter().flat_map(|t| t.iter().map(|p| p.z)).fold(f64::NEG_INFINITY, f64::max);
                        let (over, _) = overhang_area(&tris, zmin, cos_lim);
                        let hgt = zmax - zmin;
                        let better = match &best {
                            None => true,
                            Some((bh, bo, _)) => hgt < bh * 0.99 || (hgt <= bh * 1.01 && over < *bo),
                        };
                        if better {
                            best = Some((hgt, over, m));
                        }
                    }
                    (best.map(|b| b.2).unwrap_or(M4::IDENTITY), "auto")
                }
            };
            let mut tris: Vec<[V3; 3]> = local.iter().map(|t| [bed_m.pt(t[0]), bed_m.pt(t[1]), bed_m.pt(t[2])]).collect();
            let mut bb = Aabb::EMPTY;
            for t in &tris {
                for p in t {
                    bb.add(*p);
                }
            }
            let shift = v3(-bb.centre().x, -bb.centre().y, -bb.lo.z);
            for t in tris.iter_mut() {
                for p in t.iter_mut() {
                    *p = *p + shift;
                }
            }
            let size = bb.size();
            let fits_xy = (size.x <= rules.bed_mm[0] && size.y <= rules.bed_mm[1]) || (size.y <= rules.bed_mm[0] && size.x <= rules.bed_mm[1]);
            let fits = fits_xy && size.z <= rules.bed_mm[2];
            let (over, total) = overhang_area(&tris, 0.0, cos_lim);
            // Wall thickness: from surface samples, a ray inward along the negative normal; the
            // first hit on a face turned roughly the other way is the opposite wall.
            let bvh = g.bvh(i);
            let samples = area_samples(&local, WALL_SAMPLES);
            let mut walls: Vec<f64> = samples
                .iter()
                .filter_map(|&(p, nrm)| {
                    let d = -nrm;
                    let mut start = 1e-4;
                    for _ in 0..6 {
                        let (t, ti) = bvh.ray(p + d * start, d, 1e6)?;
                        let tt = start + t;
                        let tri = bvh.triangle(ti);
                        let hn = (tri[1] - tri[0]).cross(tri[2] - tri[0]).norm();
                        if hn.dot(d) > 0.5 {
                            return Some(tt);
                        }
                        start = tt + 1e-4;
                    }
                    None
                })
                .collect();
            walls.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let nw = walls.len().max(1) as f64;
            let thin = walls.iter().filter(|&&w| w < rules.min_wall_mm).count() as f64 / nw;
            let very_thin = walls.iter().filter(|&&w| w < rules.min_wall_mm * 0.5).count() as f64 / nw;
            let min_wall = walls.first().copied();
            let p02 = walls.get((walls.len() as f64 * 0.02) as usize).copied();
            // Holes: inner loops of slices that are nearly circular.
            let mut holes: Vec<(f64, V3)> = Vec::new();
            if size.z > 0.0 {
                for k in 0..7 {
                    let z = size.z * (0.08 + 0.84 * k as f64 / 6.0) + 1.234e-4;
                    for (a, per, c) in slice_loops(&tris, z) {
                        if a >= 0.0 || per <= 0.0 {
                            continue;
                        }
                        let circ = 4.0 * std::f64::consts::PI * a.abs() / (per * per);
                        if circ < 0.85 {
                            continue;
                        }
                        let d = 2.0 * (a.abs() / std::f64::consts::PI).sqrt();
                        if d > 12.0 {
                            continue;
                        }
                        if !holes.iter().any(|(hd, hc)| (v3(hc.x, hc.y, 0.0) - v3(c.x, c.y, 0.0)).len() < 0.5 && (hd - d).abs() < 0.2) {
                            holes.push((d, c));
                        }
                    }
                }
            }
            holes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let small: Vec<&(f64, V3)> = holes.iter().filter(|h| h.0 < rules.min_hole_mm).collect();
            let mut issues = Vec::new();
            let mut st = Status::Pass;
            if !fits {
                issues.push(format!("does not fit the {}x{}x{} mm bed", rules.bed_mm[0], rules.bed_mm[1], rules.bed_mm[2]));
                st = Status::Fail;
            }
            if very_thin > 0.02 {
                issues.push(format!("{:.0} % of wall samples under {:.2} mm", very_thin * 100.0, rules.min_wall_mm * 0.5));
                st = Status::Fail;
            } else if thin > 0.02 {
                issues.push(format!("{:.0} % of wall samples under {:.2} mm", thin * 100.0, rules.min_wall_mm));
                st = st.max(Status::Warn);
            }
            if !small.is_empty() {
                issues.push(format!("{} vertical holes under {} mm", small.len(), rules.min_hole_mm));
                st = st.max(Status::Warn);
            }
            let share = if total > 0.0 { over / total } else { 0.0 };
            if share > 0.10 {
                issues.push(format!("{:.0} % of the area overhangs past {} deg (supports)", share * 100.0, rules.max_overhang_deg));
                st = st.max(Status::Warn);
            }
            let row = json!({
                "part": part.name, "class": part.class, "material": part.material, "orientation": source,
                "print_size_mm": arr3(size), "fits_bed": fits,
                "overhang_mm2": r3(over), "overhang_pct": r3(share * 100.0), "area_mm2": r3(total),
                "wall_samples": walls.len(), "thin_wall_pct": r3(thin * 100.0), "very_thin_wall_pct": r3(very_thin * 100.0),
                "min_wall_mm": min_wall.map(r3), "wall_p2_mm": p02.map(r3),
                "holes": holes.iter().map(|(d, c)| json!({
                    "diameter_mm": r3(*d), "at_bed_mm": arr3(*c), "under_min": *d < rules.min_hole_mm,
                    "model_as_mm": [r3(d + 0.2), r3(d + 0.3)],
                })).collect::<Vec<_>>(),
                "status": st, "issues": issues,
            });
            (st, row)
        })
        .collect();
    let worst = rows.iter().map(|x| x.0).max().unwrap_or(Status::Pass);
    let n_fail = rows.iter().filter(|x| x.0 == Status::Fail).count();
    let n_warn = rows.iter().filter(|x| x.0 == Status::Warn).count();
    let overflow = rows.iter().filter(|x| x.1["fits_bed"] == json!(false)).count();
    let small_holes: usize = rows.iter().map(|x| x.1["holes"].as_array().map(|h| h.iter().filter(|h| h["under_min"] == json!(true)).count()).unwrap_or(0)).sum();
    let all_holes: usize = rows.iter().map(|x| x.1["holes"].as_array().map(|h| h.len()).unwrap_or(0)).sum();
    r.status = worst;
    r.summary = format!(
        "{} printed parts: {} fail, {} warn; {} off the bed; {} vertical holes found ({} under {} mm); printed holes come out about 0.2 to 0.3 mm small, model them that much larger",
        rows.len(), n_fail, n_warn, overflow, all_holes, small_holes, rules.min_hole_mm
    );
    r.metrics = json!({"rules": rules, "parts": rows.len(), "fail": n_fail, "warn": n_warn, "bed_overflow": overflow, "holes": all_holes, "small_holes": small_holes, "time_s": r3(t0.elapsed().as_secs_f64())});
    r.items = rows.into_iter().map(|x| x.1).collect();
    r
}

// ---------------------------------------------------------------- 5. contact truth

#[derive(Clone, Debug, serde::Serialize)]
pub struct FrameContact {
    pub t: f64,
    pub frame: usize,
    /// Signed distance from the prop surface to the nearest project surface (negative =
    /// penetration).
    pub gap_mm: f64,
    pub nearest_part: String,
    pub allowed_pen_mm: f64,
    pub contact: bool,
    pub ok: bool,
}

/// Allowed prop penetration per part from `soft` (see [`contact_truth`]).
fn prop_allowance(project: &Project, soft: &[(String, f64)]) -> Vec<f64> {
    project
        .parts
        .iter()
        .map(|p| {
            let (nm, mt) = (lc(&p.name), lc(&p.material));
            soft.iter().filter(|(s, _)| s == "*" || (!s.is_empty() && (nm.contains(&lc(s)) || mt.contains(&lc(s))))).map(|x| x.1).fold(0.0, f64::max)
        })
        .collect()
}

/// For a sphere of radius `rad` at `c` against the parts placed by `mats`: the smallest signed
/// gap and its part, and the part sunk furthest past its allowance (if any) with the excess.
fn prop_gap(g: &Geo, mats: &[M4], allowance: &[f64], c: V3, rad: f64) -> Option<((f64, usize), Option<(usize, f64)>)> {
    let n = allowance.len();
    let rig = g.rigids(mats);
    let mut order: Vec<(f64, usize)> = (0..n).filter(|&i| !g.bvh(i).is_empty() && allowance[i].is_finite()).map(|i| (box_point_dist(&g.bvh(i).aabb().transformed(&rig[i]), c), i)).collect();
    order.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let gap_of = |i: usize, maxd: f64| -> Option<f64> {
        let lp = rig[i].inverse().pt(c);
        let b = g.bvh(i);
        let inside = b.inside(lp);
        let d = b.nearest(lp, if inside { f64::INFINITY } else { maxd })?.1;
        Some(if inside { -(d + rad) } else { d - rad })
    };
    let mut best = (f64::INFINITY, usize::MAX);
    let mut bad: Option<(usize, f64)> = None;
    for &(lb, i) in &order {
        let near = lb <= rad + NUM_TOL_MM;
        if !near && lb - rad > best.0 {
            break;
        }
        let maxd = if near { f64::INFINITY } else { best.0 + rad };
        if let Some(gp) = gap_of(i, maxd) {
            if gp < best.0 {
                best = (gp, i);
            }
            let lim = -(allowance[i] + NUM_TOL_MM);
            if gp < lim && bad.map(|b| gp - lim < b.1).unwrap_or(true) {
                bad = Some((i, gp - lim));
            }
        }
    }
    if best.1 == usize::MAX {
        return None;
    }
    Some((best, bad))
}

/// Contact truth on rendered states (interpolated film frames): for each (part matrices, prop
/// placement), the part the prop sinks into past its allowance, with the penetration (mm), or
/// None when the frame is honest. Films are gated on the frames they show.
pub fn prop_frames_truth(project: &Project, frames: &[(&[M4], Option<M4>)], rad: f64, soft: &[(String, f64)]) -> Vec<Option<(String, f64)>> {
    if rad <= 0.0 || project.parts.is_empty() {
        return vec![None; frames.len()];
    }
    let g = geometry(project);
    let allowance = prop_allowance(project, soft);
    frames
        .par_iter()
        .map(|(mats, prop)| {
            let c = (*prop)?.trans();
            let (_, bad) = prop_gap(&g, mats, &allowance, c, rad)?;
            bad.map(|(i, excess)| (project.parts[i].name.clone(), allowance[i] + NUM_TOL_MM - excess))
        })
        .collect()
}

const NUM_TOL_MM: f64 = 0.05;

/// Checks that a recorded episode is physically honest against the project geometry: the prop
/// (a sphere) never sinks into a hard part, sinks into soft parts no more than their compression,
/// and touches something in every frame flagged as contact (gap at most `gap_tol_mm`).
/// `soft` pairs a part or material name substring ("*" for every part) with its allowed
/// penetration in mm; an infinite allowance leaves the part out of the check.
pub fn contact_truth(project: &Project, episode: &Episode, soft: &[(String, f64)], gap_tol_mm: f64) -> (CheckResult, Vec<FrameContact>) {
    let t0 = Instant::now();
    let mut r = CheckResult::new("contact_truth", "Contact truth");
    let rad = episode.prop_radius_mm;
    if episode.frames.is_empty() || rad <= 0.0 || episode.frames.iter().all(|f| f.prop.is_none()) || project.parts.is_empty() {
        return (CheckResult::skipped("contact_truth", "Contact truth", "no frames with a spherical prop"), Vec::new());
    }
    let g = geometry(project);
    let allowance = prop_allowance(project, soft);
    struct Row {
        fc: FrameContact,
        bad_part: Option<(usize, f64)>,
    }
    let rows: Vec<Row> = episode
        .frames
        .par_iter()
        .enumerate()
        .filter_map(|(fi, f)| {
            let c = f.prop?.trans();
            let mats = project.frame_matrices(&f.q, &f.world, &f.links);
            let (best, bad) = prop_gap(&g, &mats, &allowance, c, rad)?;
            let ok = bad.is_none() && (!f.contact || best.0 <= gap_tol_mm);
            Some(Row {
                fc: FrameContact { t: f.t, frame: fi, gap_mm: best.0, nearest_part: project.parts[best.1].name.clone(), allowed_pen_mm: allowance[best.1], contact: f.contact, ok },
                bad_part: bad,
            })
        })
        .collect();
    let mut items = Vec::new();
    for row in rows.iter().filter(|x| !x.fc.ok) {
        let fc = &row.fc;
        let (reason, part) = match row.bad_part {
            Some((i, _)) => (
                format!("{} sunk {:.2} mm, {:.2} mm allowed", project.parts[i].name, -fc.gap_mm.min(0.0), allowance[i]),
                project.parts[i].name.clone(),
            ),
            None => (format!("flagged contact but the prop floats {:.2} mm away (tolerance {:.2} mm)", fc.gap_mm, gap_tol_mm), fc.nearest_part.clone()),
        };
        items.push(json!({"frame": fc.frame, "t": r3(fc.t), "gap_mm": r3(fc.gap_mm), "part": part, "allowed_pen_mm": fc.allowed_pen_mm, "contact": fc.contact, "reason": reason}));
    }
    let series: Vec<FrameContact> = rows.into_iter().map(|x| x.fc).collect();
    let nc = series.iter().filter(|x| x.contact).count();
    let min_gap = series.iter().map(|x| x.gap_mm).fold(f64::INFINITY, f64::min);
    let max_float = series.iter().filter(|x| x.contact).map(|x| x.gap_mm).fold(f64::NEG_INFINITY, f64::max);
    let bad = items.len();
    r.status = if bad > 0 { Status::Fail } else { Status::Pass };
    r.summary = format!(
        "{} frames ({} in contact): {} bad; deepest penetration {:.2} mm, largest gap while in contact {}",
        series.len(), nc, bad, (-min_gap).max(0.0),
        if nc > 0 { format!("{:.2} mm (tolerance {:.2} mm)", max_float, gap_tol_mm) } else { "n/a".into() }
    );
    r.metrics = json!({
        "frames": series.len(), "contact_frames": nc, "bad_frames": bad, "prop_radius_mm": rad,
        "min_gap_mm": r3(min_gap), "max_gap_in_contact_mm": if nc > 0 { json!(r3(max_float)) } else { Value::Null },
        "gap_tol_mm": gap_tol_mm, "soft": soft.iter().map(|(s, c)| if c.is_finite() { json!({"matches": s, "compression_mm": c}) } else { json!({"matches": s, "ignored": true}) }).collect::<Vec<_>>(),
        "time_s": r3(t0.elapsed().as_secs_f64()),
    });
    r.items = items;
    (r, series)
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{EpFrame, Joint, Part};

    pub fn part(name: &str, mesh: usize, link: &str, class: PartClass, material: &str) -> Part {
        Part {
            name: name.into(),
            mesh,
            home: M4::IDENTITY,
            link: link.into(),
            material: material.into(),
            class,
            color: [0.5, 0.5, 0.5, 1.0],
            part_no: None,
            mass_g: None,
            print_pose: None,
            file: None,
        }
    }

    pub fn project(meshes: Vec<(Mesh, &str, &str, PartClass)>) -> Project {
        let mut p = Project { name: "t".into(), links: vec!["root".into()], ..Default::default() };
        for (m, name, link, class) in meshes {
            p.meshes.push(m);
            p.parts.push(part(name, p.meshes.len() - 1, link, class, "PETG"));
            if !p.links.contains(&link.to_string()) {
                p.links.push(link.into());
            }
        }
        p
    }

    fn mats(p: &Project) -> Vec<M4> {
        p.part_matrices(&BTreeMap::new(), &M4::IDENTITY)
    }

    #[test]
    fn overlapping_boxes_fail_with_depth() {
        let p = project(vec![
            (Mesh::cuboid(V3::ZERO, v3(10.0, 10.0, 10.0)), "a", "root", PartClass::Printed),
            (Mesh::cuboid(v3(8.0, 2.0, 2.0), v3(18.0, 8.0, 8.0)), "b", "root", PartClass::Printed),
        ]);
        let r = interference(&p, &mats(&p), 0.2, &[]);
        assert_eq!(r.status, Status::Fail, "{}", r.summary);
        let d = r.items[0]["depth_mm"].as_f64().unwrap();
        assert!((d - 2.0).abs() < 0.2, "depth {d}");
        let r2 = interference(&p, &mats(&p), 0.2, &[("a".into(), "b".into())]);
        assert_eq!(r2.status, Status::Pass);
    }

    #[test]
    fn resting_box_is_a_touch() {
        let p = project(vec![
            (Mesh::cuboid(V3::ZERO, v3(10.0, 10.0, 10.0)), "a", "root", PartClass::Printed),
            (Mesh::cuboid(v3(2.0, 2.0, 10.0), v3(8.0, 8.0, 15.0)), "b", "root", PartClass::Printed),
        ]);
        let r = interference(&p, &mats(&p), 0.2, &[]);
        assert_eq!(r.status, Status::Pass, "{} {:?}", r.summary, r.items);
    }

    #[test]
    fn scaled_parts_measure_in_mm() {
        // Meshes in metres placed with a 1000 scale, as glTF scenes are.
        let mut p = project(vec![
            (Mesh::cuboid(V3::ZERO, v3(0.010, 0.010, 0.010)), "a", "root", PartClass::Printed),
            (Mesh::cuboid(v3(0.008, 0.002, 0.002), v3(0.018, 0.008, 0.008)), "b", "root", PartClass::Printed),
        ]);
        for x in p.parts.iter_mut() {
            x.home = M4::scale(1000.0);
        }
        let r = interference(&p, &mats(&p), 0.2, &[]);
        let d = r.items[0]["depth_mm"].as_f64().unwrap();
        assert!((d - 2.0).abs() < 0.2, "depth {d}");
        let (_, rows) = mass_properties(&p, &mats(&p));
        assert!((rows[0].volume_mm3 - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn cube_mass_and_inertia_exact() {
        let mut p = project(vec![(Mesh::cuboid(V3::ZERO, v3(10.0, 20.0, 30.0)), "cube", "root", PartClass::Printed)]);
        p.parts[0].material = "steel".into();
        let (r, rows) = mass_properties(&p, &mats(&p));
        let m = 6000.0 / 1000.0 * 7.85;
        assert!((rows[0].mass_used_g - m).abs() < 1e-9);
        assert_eq!(rows[0].centroid, [5.0, 10.0, 15.0]);
        let ixx = m * (20.0f64.powi(2) + 30.0f64.powi(2)) / 12.0;
        let izz = m * (10.0f64.powi(2) + 20.0f64.powi(2)) / 12.0;
        assert!((rows[0].inertia_g_mm2[0] - ixx).abs() < 1e-6 * ixx, "{:?}", rows[0].inertia_g_mm2);
        assert!((rows[0].inertia_g_mm2[2] - izz).abs() < 1e-6 * izz);
        assert!(rows[0].inertia_g_mm2[3].abs() < 1e-6);
        assert_eq!(r.status, Status::Pass);
        // Two cubes side by side: parallel axis.
        let mut p2 = project(vec![
            (Mesh::cuboid(V3::ZERO, v3(10.0, 10.0, 10.0)), "a", "root", PartClass::Printed),
            (Mesh::cuboid(v3(10.0, 0.0, 0.0), v3(20.0, 10.0, 10.0)), "b", "root", PartClass::Printed),
        ]);
        p2.parts[0].material = "steel".into();
        p2.parts[1].material = "steel".into();
        let (r2, _) = mass_properties(&p2, &mats(&p2));
        let mt = 2.0 * 7.85;
        let iyy = mt * (20.0f64.powi(2) + 10.0f64.powi(2)) / 12.0;
        let got = r2.metrics["inertia_g_mm2"][1].as_f64().unwrap();
        assert!((got - iyy).abs() < 0.11, "{got} {iyy}");
    }

    #[test]
    fn open_mesh_warns() {
        let mut m = Mesh::cuboid(V3::ZERO, v3(10.0, 10.0, 10.0));
        m.triangles.pop();
        let p = project(vec![(m, "open", "root", PartClass::Printed)]);
        let (r, rows) = mass_properties(&p, &mats(&p));
        assert!(rows[0].open_edges > 0);
        assert_eq!(r.status, Status::Warn);
    }

    #[test]
    fn rom_hits_wall_at_known_angle() {
        // root -> hub (fixed at 0) -> arm (about Z). The arm tip corner (50, 2) meets the wall
        // y = 25 when 50 sin a + 2 cos a = 25, a = 27.7 deg.
        let mut p = project(vec![
            (Mesh::cuboid(v3(0.0, -2.0, -2.0), v3(50.0, 2.0, 2.0)), "arm", "arm", PartClass::Printed),
            (Mesh::cuboid(v3(20.0, 25.0, -5.0), v3(60.0, 30.0, 5.0)), "wall", "root", PartClass::Printed),
        ]);
        p.links = vec!["root".into(), "hub".into(), "arm".into()];
        let j = |name: &str, parent: &str, child: &str, lim: (f64, f64)| Joint {
            name: name.into(), parent: parent.into(), child: child.into(), origin: M4::IDENTITY, axis: V3::Z, limits: lim, kind: "revolute".into(), coupled: None,
        };
        p.joints = vec![j("j0", "root", "hub", (0.0, 0.0)), j("j1", "hub", "arm", (-90.0, 90.0))];
        let r = rom_sweep(&p, 180, 0.0);
        let it = &r.items[0];
        let up = it["first_collision_up"]["angle_deg"].as_f64().unwrap();
        let exact = 27.7;
        assert!(up >= exact && up <= exact + 1.0 + 1e-9, "{up} {it}");
        assert!(it["first_collision_down"].is_null());
        assert_eq!(it["free_deg"][0].as_f64().unwrap(), -90.0);
        assert_eq!(r.status, Status::Warn);
    }

    #[test]
    fn dfm_flags_thin_wall() {
        let p = project(vec![
            (Mesh::cuboid(V3::ZERO, v3(20.0, 20.0, 0.3)), "plate", "root", PartClass::Printed),
            (Mesh::cuboid(v3(30.0, 0.0, 0.0), v3(50.0, 20.0, 10.0)), "block", "root", PartClass::Printed),
        ]);
        let r = dfm(&p, DfmRules::default());
        let plate = r.items.iter().find(|x| x["part"] == "plate").unwrap();
        assert_eq!(plate["status"], json!(Status::Fail), "{plate}");
        assert!((plate["min_wall_mm"].as_f64().unwrap() - 0.3).abs() < 0.01);
        let block = r.items.iter().find(|x| x["part"] == "block").unwrap();
        assert_eq!(block["status"], json!(Status::Pass), "{block}");
        assert_eq!(r.status, Status::Fail);
    }

    #[test]
    fn dfm_finds_small_hole() {
        // A 20 mm block with a vertical 1.5 mm bore made by a cylinder subtracted by hand: an
        // outer box and an inward-facing cylinder (reversed winding) form the walls.
        let mut m = Mesh::default();
        // Outer square tube walls are enough for slicing: outer box sides plus inner bore.
        let outer = Mesh::cuboid(v3(-10.0, -10.0, 0.0), v3(10.0, 10.0, 10.0));
        m.append(&outer, &M4::IDENTITY);
        let mut bore = Mesh::cylinder(V3::ZERO, 0.75, -1.0, 11.0, 48);
        for t in bore.triangles.iter_mut() {
            t.swap(1, 2);
        }
        m.append(&bore, &M4::IDENTITY);
        let p = project(vec![(m, "bored", "root", PartClass::Printed)]);
        let r = dfm(&p, DfmRules::default());
        let holes = r.items[0]["holes"].as_array().unwrap();
        assert_eq!(holes.len(), 1, "{}", r.items[0]);
        assert!((holes[0]["diameter_mm"].as_f64().unwrap() - 1.5).abs() < 0.02);
        assert_eq!(holes[0]["under_min"], json!(true));
    }

    #[test]
    fn contact_truth_soft_pad() {
        let mut p = project(vec![(Mesh::cuboid(v3(-50.0, -50.0, -5.0), v3(50.0, 50.0, 0.0)), "pad", "root", PartClass::Soft)]);
        p.parts[0].material = "TPU".into();
        let rad = 10.0;
        let fr = |z: f64, contact: bool| EpFrame { prop: Some(M4::translation(v3(0.0, 0.0, z))), contact, ..Default::default() };
        let ep = Episode {
            prop_radius_mm: rad,
            frames: vec![fr(30.0, false), fr(rad - 0.5, true), fr(rad - 1.5, true), fr(rad + 3.0, true), fr(rad + 0.2, true)],
            ..Default::default()
        };
        let (r, s) = contact_truth(&p, &ep, &[("pad".into(), 1.0)], 0.5);
        assert_eq!(s.len(), 5);
        assert!((s[1].gap_mm + 0.5).abs() < 1e-6);
        let ok: Vec<bool> = s.iter().map(|x| x.ok).collect();
        assert_eq!(ok, vec![true, true, false, false, true]);
        assert_eq!(r.status, Status::Fail);
        assert_eq!(r.items.len(), 2);
        // A hard part allows no penetration.
        let (r2, s2) = contact_truth(&p, &ep, &[], 0.5);
        assert!(!s2[1].ok);
        assert_eq!(r2.items.len(), 3);
        // "*" applies a tolerance to every part; a larger one for a match still wins.
        let (_, s3) = contact_truth(&p, &ep, &[("*".into(), 0.6)], 0.5);
        assert!(s3[1].ok && !s3[2].ok);
        let (_, s4) = contact_truth(&p, &ep, &[("*".into(), 0.6), ("tpu".into(), 2.0)], 0.5);
        assert!(s4[2].ok);
        // The same states checked as rendered frames.
        let mats = p.part_matrices(&Default::default(), &M4::IDENTITY);
        let shown: Vec<(&[M4], Option<M4>)> = ep.frames.iter().map(|f| (mats.as_slice(), f.prop)).collect();
        let fb = prop_frames_truth(&p, &shown, rad, &[("pad".into(), 1.0)]);
        assert_eq!(fb.iter().map(|x| x.is_some()).collect::<Vec<_>>(), vec![false, false, true, false, false]);
        let (name, depth) = fb[2].clone().unwrap();
        assert_eq!(name, "pad");
        assert!((depth - 1.5).abs() < 1e-6, "{depth}");
        // An ignored part takes no part in the check.
        let (r5, s5) = contact_truth(&p, &ep, &[("pad".into(), f64::INFINITY)], 0.5);
        assert!(s5.is_empty());
        assert!(r5.items.is_empty());
    }
}
