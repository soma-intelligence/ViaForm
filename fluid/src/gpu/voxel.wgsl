// Moving mesh bodies updated on the GPU (VF-49): the device half of `voxel.rs`.
//
// Per step, for the box W that holds every body's previous and new sweep box plus one cell:
//
// - `inside`: every cell of each body's sweep box, centre taken to the body frame, ray parity
//   along a fixed body axis through a 2D bin grid of the triangles (the CPU row voxeliser's
//   exact canonical edge functions and tie rule, in f32). A cell whose f32 answer could differ
//   from the exact one (a crossing, a triangle edge or a leaky row within the rounding bound)
//   goes on the ambiguous list for the host, which decides it in f64 and with the winding
//   number when that is close too; the other cells set their body's bit in `ins`.
// - `fix`: the host's decisions for the ambiguous cells.
// - `finalize`: new owner (lowest body bit, never a static solid), covered and uncovered flags.
// - `kinds`: cell kinds of W (the CPU's `kind_at`), links of the fluid cells into bodies.
// - `scan_block`, `scan_add`: exclusive prefix sums of (links, slots, covered, uncovered).
// - `setup`: totals, parameters and indirect dispatch sizes of the kernels that follow.
// - `emit`: moving slots and link records, covered and refill records in the formats of
//   `bodies.wgsl`.
// - `links`: the wall distance of every link, from a ray hit through a 3D grid of the
//   triangles.
// - `unmark`: clears the uncovered marks once the refill records are written.

const RW: u32 = 256u;
const NONE: u32 = 0xffffffffu;
const MARK: u32 = 0x80000000u;
const BULK: u32 = 0u;
const EDGE: u32 = 1u;
const SOLID: u32 = 2u;
const BODY: u32 = 3u;
// Rounding bound per unit of coordinate magnitude: 32 f32 ulps.
const KT: f32 = 1.9e-6;

const CX = array<i32, 19>(0, 1, -1, 0, 0, 0, 0, 1, -1, 1, -1, 1, -1, 1, -1, 0, 0, 0, 0);
const CY = array<i32, 19>(0, 0, 0, 1, -1, 0, 0, 1, -1, -1, 1, 0, 0, 0, 0, 1, -1, 1, -1);
const CZ = array<i32, 19>(0, 0, 0, 0, 0, 1, -1, 0, 0, 0, 0, 1, -1, -1, 1, 1, -1, -1, 1);

struct Step {
    // nx, ny, nz, cells
    dims: vec4<u32>,
    // corner of W (unwrapped), periodic axis mask
    wlo: vec4<i32>,
    // widths of W, cells of W
    ww: vec4<u32>,
    // bodies, refill (1 non-equilibrium), host resolution (1 on), ambiguous list capacity
    ctl: vec4<u32>,
    // capacities: links, moving slots, covered, refilled
    cap: vec4<u32>,
    // scan counts of levels 0 to 3
    scan: vec4<u32>,
}

struct MeshRec {
    // first triangle, bin starts, bin triangles, grid starts (offsets into `tri` and `idx`)
    off: vec4<u32>,
    // grid triangles, bins along y, bins along z, unused
    off2: vec4<u32>,
    // grid dims
    gdim: vec4<u32>,
    // bounding box of the body-frame mesh (w of bmin: largest coordinate)
    bmin: vec4<f32>,
    bmax: vec4<f32>,
    // bin origin (y, z), bin size
    bin: vec4<f32>,
    // grid origin, voxel size
    grid: vec4<f32>,
}

struct Pose {
    // rows of the world-to-body rotation, axes permuted so that x is the ray axis
    a0: vec4<f32>,
    a1: vec4<f32>,
    a2: vec4<f32>,
    // reference point position, high and low parts
    phi: vec4<f32>,
    plo: vec4<f32>,
    // body-frame translation (reference minus mesh anchor, permuted)
    t: vec4<f32>,
    vel: vec4<f32>,
    omega: vec4<f32>,
    // new sweep box corner and widths, previous one
    rlo: vec4<i32>,
    rw: vec4<u32>,
    olo: vec4<i32>,
    ow: vec4<u32>,
}

@group(0) @binding(0) var<uniform> S: Step;
@group(0) @binding(1) var<storage, read> meshes: array<MeshRec>;
// Three vec4 per triangle: body-frame vertex (permuted), w = vertex index bits.
@group(0) @binding(2) var<storage, read> tri: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> idx: array<u32>;
@group(0) @binding(4) var<storage, read> poses: array<Pose>;
// Scan level.
@group(0) @binding(5) var<uniform> LV: vec4<u32>;
@group(0) @binding(6) var<storage, read_write> ins_a: array<atomic<u32>>;
// Ambiguous cells: count, unused, then (region cell, body) pairs.
@group(0) @binding(7) var<storage, read_write> amb: array<atomic<u32>>;
// Per cell: owning body + 1 in bits 0-15; an uncovered cell carries MARK and its old owner in
// bits 16-30 until `unmark`.
@group(0) @binding(8) var<storage, read_write> owner: array<u32>;
@group(0) @binding(9) var<storage, read> ssolid: array<u32>;
@group(0) @binding(10) var<storage, read_write> info: array<u32>;
@group(0) @binding(11) var<storage, read_write> ev: array<vec4<u32>>;
@group(0) @binding(12) var<storage, read> pre: array<vec4<u32>>;
@group(0) @binding(13) var<storage, read> sin: array<vec4<u32>>;
@group(0) @binding(14) var<storage, read_write> sout: array<vec4<u32>>;
@group(0) @binding(15) var<storage, read_write> bsum: array<vec4<u32>>;
@group(0) @binding(16) var<storage, read> badd: array<vec4<u32>>;
// Totals (links, slots, covered, refilled, clamped), sticky overflow bits, raw totals.
@group(0) @binding(17) var<storage, read_write> tot: array<u32>;
// Parameter records of the `bodies.wgsl` kernels, 64 words apart.
@group(0) @binding(18) var<storage, read_write> dp: array<u32>;
@group(0) @binding(19) var<storage, read_write> ind: array<u32>;
@group(0) @binding(20) var<storage, read_write> mcell: array<u32>;
@group(0) @binding(21) var<storage, read_write> mslot: array<vec2<u32>>;
@group(0) @binding(22) var<storage, read_write> entries: array<vec2<u32>>;
@group(0) @binding(23) var<storage, read_write> cov: array<vec4<f32>>;
@group(0) @binding(24) var<storage, read_write> fill: array<vec4<f32>>;
// Per solid-neighbour mask, the 18 directions by decreasing `c.n / |c|` (five bits each).
@group(0) @binding(25) var<storage, read> rank: array<u32>;
// Host decisions: count, then (W cell, body bits).
@group(0) @binding(26) var<storage, read> fixes: array<vec2<u32>>;
@group(0) @binding(27) var<storage, read> ins: array<u32>;
@group(0) @binding(28) var<storage, read_write> ins_rw: array<u32>;
@group(0) @binding(29) var<storage, read> top: array<vec4<u32>>;

fn thread(wid: vec3<u32>, nw: vec3<u32>, lid: u32) -> u32 {
    return (wid.y * nw.x + wid.x) * RW + lid;
}

fn periodic(a: u32) -> bool {
    return ((u32(S.wlo.w) >> a) & 1u) == 1u;
}

fn rem(v: i32, n: i32) -> i32 {
    let r = v % n;
    return select(r, r + n, r < 0);
}

fn dimi(a: u32) -> i32 {
    return i32(S.dims[a]);
}

fn index_of(c: vec3<i32>) -> u32 {
    return (u32(c.z) * S.dims.y + u32(c.y)) * S.dims.x + u32(c.x);
}

fn cvec(q: u32) -> vec3<i32> {
    return vec3<i32>(CX[q], CY[q], CZ[q]);
}

// Opposite direction (the D3Q19 directions come in pairs q, q + 1 from q = 1).
fn opp(q: u32) -> u32 {
    return select(q - 1u, q + 1u, (q & 1u) == 1u);
}

// Index offset of direction q for a cell with every neighbour inside the grid.
fn offset(q: u32) -> i32 {
    let nx = i32(S.dims.x);
    return CX[q] + (CY[q] + CZ[q] * i32(S.dims.y)) * nx;
}

fn interior(c: vec3<i32>) -> bool {
    let n = vec3<i32>(S.dims.xyz);
    return all(c > vec3<i32>(0)) && all(c < n - vec3<i32>(1));
}

// The cell c + d (periodic wrap), or -1 outside a walled face.
fn neighbour(c: vec3<i32>, d: vec3<i32>) -> i32 {
    var a = c + d;
    for (var k = 0u; k < 3u; k++) {
        let n = dimi(k);
        if a[k] < 0 || a[k] >= n {
            if !periodic(k) {
                return -1;
            }
            a[k] = rem(a[k], n);
        }
    }
    return i32(index_of(a));
}

fn wrapped(u: vec3<i32>) -> vec3<i32> {
    var c = u;
    for (var k = 0u; k < 3u; k++) {
        if periodic(k) {
            c[k] = rem(u[k], dimi(k));
        }
    }
    return c;
}

// Index in W of the (wrapped) cell c, NONE outside W.
fn widx(c: vec3<i32>) -> u32 {
    var w = vec3<u32>(0u);
    for (var k = 0u; k < 3u; k++) {
        var d = c[k] - S.wlo[k];
        if periodic(k) {
            d = rem(d, dimi(k));
        }
        if d < 0 || u32(d) >= S.ww[k] {
            return NONE;
        }
        w[k] = u32(d);
    }
    return (w.z * S.ww.y + w.y) * S.ww.x + w.x;
}

fn wcell(w: u32) -> vec3<i32> {
    let l = vec3<i32>(
        i32(w % S.ww.x),
        i32((w / S.ww.x) % S.ww.y),
        i32(w / (S.ww.x * S.ww.y)),
    );
    return wrapped(S.wlo.xyz + l);
}

// Unwrapped coordinates of the cell c in the sweep box starting at lo (the host's `Region::at`).
fn unwrap_in(c: vec3<i32>, lo: vec4<i32>) -> vec3<i32> {
    var u = c;
    for (var k = 0u; k < 3u; k++) {
        if periodic(k) {
            u[k] = lo[k] + rem(c[k] - lo[k], dimi(k));
        }
    }
    return u;
}

fn static_solid(i: u32) -> bool {
    return ((ssolid[i >> 5u] >> (i & 31u)) & 1u) == 1u;
}

fn tag(i: u32) -> u32 {
    return owner[i] & 0xffffu;
}

// x - p for the unwrapped cell u (exact difference of the integer and the high part first).
fn rel(p: Pose, u: vec3<i32>) -> vec3<f32> {
    return (vec3<f32>(u) - p.phi.xyz) - p.plo.xyz;
}

fn to_local(p: Pose, d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(p.a0.xyz, d), dot(p.a1.xyz, d), dot(p.a2.xyz, d)) + p.t.xyz;
}

fn dir_local(p: Pose, d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(p.a0.xyz, d), dot(p.a1.xyz, d), dot(p.a2.xyz, d));
}

fn maxc(v: vec3<f32>) -> f32 {
    let a = abs(v);
    return max(a.x, max(a.y, a.z));
}

// Ray parity along +x through the body-frame point x: bit 0 inside (running count of signed
// crossings below x at least 1, as the CPU's row voxeliser), bit 1 ambiguous within `tau`.
fn classify(m: MeshRec, x: vec3<f32>, tau: f32) -> u32 {
    if any(x < m.bmin.xyz - vec3<f32>(tau)) || any(x > m.bmax.xyz + vec3<f32>(tau)) {
        return 0u;
    }
    let b1 = i32(floor((x.y - m.bin.x) / m.bin.z));
    let b2 = i32(floor((x.z - m.bin.y) / m.bin.z));
    if b1 < 0 || b2 < 0 || u32(b1) >= m.off2.y || u32(b2) >= m.off2.z {
        return 0u;
    }
    let bin = u32(b2) * m.off2.y + u32(b1);
    let s0 = idx[m.off.y + bin];
    let s1 = idx[m.off.y + bin + 1u];
    var count = 0;
    var total = 0;
    var amb = false;
    for (var s = s0; s < s1; s++) {
        let t = m.off.x + idx[m.off.z + s];
        let r0 = tri[3u * t];
        let r1 = tri[3u * t + 1u];
        let r2 = tri[3u * t + 2u];
        // Farther than tau from the triangle's (y, z) box: neither a crossing nor a tie.
        let lo2 = min(r0.yz, min(r1.yz, r2.yz)) - vec2<f32>(tau);
        let hi2 = max(r0.yz, max(r1.yz, r2.yz)) + vec2<f32>(tau);
        if any(x.yz < lo2) || any(x.yz > hi2) {
            continue;
        }
        var v = array<vec3<f32>, 3>(r0.xyz, r1.xyz, r2.xyz);
        var id = array<u32, 3>(bitcast<u32>(r0.w), bitcast<u32>(r1.w), bitcast<u32>(r2.w));
        let area = (v[1].y - v[0].y) * (v[2].z - v[0].z) - (v[1].z - v[0].z) * (v[2].y - v[0].y);
        if area == 0.0 {
            continue;
        }
        let pos = area > 0.0;
        var lam = array<f32, 3>(0.0, 0.0, 0.0);
        var hit = true;
        var dmin = 3.0e38;
        for (var e = 0u; e < 3u; e++) {
            let e1 = (e + 1u) % 3u;
            let a = v[e];
            let b = v[e1];
            // Canonical edge order (y, then z, then vertex index): the two triangles of an
            // edge evaluate the same expression with opposite signs.
            let fwd = a.y < b.y || (a.y == b.y && (a.z < b.z || (a.z == b.z && id[e] < id[e1])));
            var p = b;
            var q = a;
            if fwd {
                p = a;
                q = b;
            }
            let ecan = (q.y - p.y) * (x.z - p.z) - (q.z - p.z) * (x.y - p.y);
            let scan = ecan > 0.0 || (ecan == 0.0 && (q.y - p.y > 0.0 || q.z - p.z > 0.0));
            let sg = select(!scan, scan, fwd);
            if sg != pos {
                hit = false;
            }
            let lv = select(-ecan, ecan, fwd);
            lam[(e + 2u) % 3u] = lv;
            let io = select(-lv, lv, pos);
            dmin = min(dmin, io / max(length(vec2<f32>(q.y - p.y, q.z - p.z)), 1e-30));
        }
        let sum = lam[0] + lam[1] + lam[2];
        var xc = (v[0].x + v[1].x + v[2].x) / 3.0;
        if sum != 0.0 {
            xc = (lam[0] * v[0].x + lam[1] * v[1].x + lam[2] * v[2].x) / sum;
        }
        if hit {
            let sgn = select(1, -1, pos);
            total += sgn;
            if xc < x.x {
                count += sgn;
            }
        }
        if dmin > -tau {
            let lo = min(v[0].x, min(v[1].x, v[2].x)) - tau;
            let hi = max(v[0].x, max(v[1].x, v[2].x)) + tau;
            if x.x >= lo && x.x <= hi {
                if dmin < tau {
                    amb = true;
                } else {
                    let n = cross(v[1] - v[0], v[2] - v[0]);
                    let slope = length(n.yz) / abs(n.x);
                    if abs(xc - x.x) < tau * (1.0 + slope) {
                        amb = true;
                    }
                }
            }
        }
    }
    var r = select(0u, 1u, count >= 1);
    if amb || total != 0 {
        r |= 2u;
    }
    return r;
}

@compute @workgroup_size(256)
fn inside(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let b = wid.z;
    let k = (wid.y * nw.x + wid.x) * RW + lid;
    let p = poses[b];
    let w3 = p.rw.xyz;
    if k >= w3.x * w3.y * w3.z {
        return;
    }
    let u = p.rlo.xyz + vec3<i32>(i32(k % w3.x), i32((k / w3.x) % w3.y), i32(k / (w3.x * w3.y)));
    let w = widx(wrapped(u));
    if w == NONE {
        return;
    }
    let d = rel(p, u);
    let x = to_local(p, d);
    let m = meshes[b];
    let tau = KT * (m.bmin.w + maxc(d) + maxc(p.t.xyz) + 1.0);
    let r = classify(m, x, tau);
    if (r & 2u) != 0u && S.ctl.z == 1u {
        let a = atomicAdd(&amb[0], 1u);
        if a < S.ctl.w {
            atomicStore(&amb[2u + 2u * a], k);
            atomicStore(&amb[3u + 2u * a], b);
        }
        return;
    }
    if (r & 1u) != 0u {
        atomicOr(&ins_a[w], 1u << b);
    }
}

@compute @workgroup_size(256)
fn fix(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let k = thread(wid, nw, lid);
    if k >= fixes[0].x {
        return;
    }
    let f = fixes[k + 1u];
    ins_rw[f.x] = ins_rw[f.x] | f.y;
}

@compute @workgroup_size(256)
fn finalize(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let w = thread(wid, nw, lid);
    if w >= S.ww.w {
        return;
    }
    let i = index_of(wcell(w));
    if static_solid(i) {
        // A static solid is never a body cell, nor covered or uncovered (the host's rule).
        owner[i] = 0u;
        ev[w] = vec4<u32>(0u);
        return;
    }
    let old = owner[i] & 0xffffu;
    let word = ins[w];
    var nw2 = 0u;
    if word != 0u {
        // The lowest body index wins an overlap.
        nw2 = firstTrailingBit(word) + 1u;
    }
    var o = nw2;
    var e = vec4<u32>(0u);
    if old == 0u && nw2 != 0u {
        e.z = 1u;
    }
    if old != 0u && nw2 == 0u {
        e.w = 1u;
        o = MARK | (old << 16u);
    }
    owner[i] = o;
    ev[w] = e;
}

@compute @workgroup_size(256)
fn kinds(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let w = thread(wid, nw, lid);
    if w >= S.ww.w {
        return;
    }
    let c = wcell(w);
    let i = index_of(c);
    var k = BULK;
    var mask = 0u;
    if static_solid(i) {
        k = SOLID;
    } else if tag(i) != 0u {
        k = BODY;
    } else {
        // One pass over the neighbours: the kind (any solid or body neighbour, or a walled
        // face) and the links into bodies (bit q when the cell at x - c_q is a body cell).
        let inner = interior(c);
        var edge = false;
        for (var q = 1u; q < 19u; q++) {
            var j = i32(i) + offset(q);
            if !inner {
                j = neighbour(c, cvec(q));
            }
            if j < 0 {
                edge = true;
                continue;
            }
            let t = tag(u32(j));
            if t != 0u {
                edge = true;
                mask |= 1u << opp(q);
            } else if static_solid(u32(j)) {
                edge = true;
            }
        }
        if edge {
            k = EDGE;
        }
    }
    let word = (info[i] & ~3u) | k;
    if word != info[i] {
        info[i] = word;
    }
    ev[w].x = countOneBits(mask);
    ev[w].y = select(0u, 1u, mask != 0u);
}

var<workgroup> sh: array<vec4<u32>, 256>;

@compute @workgroup_size(256)
fn scan_block(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let g = wid.y * nw.x + wid.x;
    let i = g * RW + lid;
    let cnt = S.scan[LV.x];
    var v = vec4<u32>(0u);
    if i < cnt {
        v = sin[i];
    }
    sh[lid] = v;
    workgroupBarrier();
    for (var off = 1u; off < RW; off <<= 1u) {
        var t = vec4<u32>(0u);
        if lid >= off {
            t = sh[lid - off];
        }
        workgroupBarrier();
        sh[lid] += t;
        workgroupBarrier();
    }
    if i < cnt {
        sout[i] = sh[lid] - v;
    }
    if lid == RW - 1u {
        bsum[g] = sh[lid];
    }
}

@compute @workgroup_size(256)
fn scan_add(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let g = wid.y * nw.x + wid.x;
    let i = g * RW + lid;
    if i < S.scan[LV.x] {
        sout[i] += badd[g];
    }
}

fn args(rec: u32, count: u32, base: u32) {
    let groups = (count + RW - 1u) / RW;
    var gx = min(groups, 32768u);
    var gy = 0u;
    if gx > 0u {
        gy = (groups + gx - 1u) / gx;
    } else {
        gx = 1u;
    }
    dp[rec * 64u] = count;
    dp[rec * 64u + 1u] = gx;
    dp[rec * 64u + 2u] = base;
    dp[rec * 64u + 3u] = S.ctl.x;
    dp[rec * 64u + 4u] = S.dims.x;
    dp[rec * 64u + 5u] = S.dims.y;
    dp[rec * 64u + 6u] = S.dims.z;
    dp[rec * 64u + 7u] = S.dims.w;
    ind[rec * 4u] = gx;
    ind[rec * 4u + 1u] = gy;
    ind[rec * 4u + 2u] = 1u;
}

@compute @workgroup_size(1)
fn setup() {
    let t = top[0];
    var over = 0u;
    if t.x > S.cap.x {
        over |= 1u;
    }
    if t.y > S.cap.y {
        over |= 2u;
    }
    if t.z > S.cap.z {
        over |= 4u;
    }
    if t.w > S.cap.w {
        over |= 8u;
    }
    let l = min(t.x, S.cap.x);
    let c = min(t.z, S.cap.z);
    let f = min(t.w, S.cap.w);
    tot[0] = l;
    tot[1] = min(t.y, S.cap.y);
    tot[2] = c;
    tot[3] = f;
    tot[4] = tot[4] | over;
    tot[5] = t.x;
    tot[6] = t.z;
    tot[7] = t.w;
    // covered, refill, unmark, reduction (a fixed 64 workgroups, its own count), links
    args(0u, c, l);
    args(1u, f, l + c);
    args(2u, f, 0u);
    args(3u, l + c + f, 0u);
    args(4u, l, 0u);
}

// Moller-Trumbore, both sides, edges widened (`mesh.rs`, in f32); -1 for none.
fn ray_tri(v0: vec3<f32>, v1: vec3<f32>, v2: vec3<f32>, p: vec3<f32>, d: vec3<f32>) -> f32 {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let pv = cross(d, e2);
    let det = dot(e1, pv);
    if abs(det) <= 1e-7 * length(e1) * length(e2) * length(d) {
        return -1.0;
    }
    let inv = 1.0 / det;
    let s = p - v0;
    let u = dot(s, pv) * inv;
    if u < -1e-5 || u > 1.0 + 1e-5 {
        return -1.0;
    }
    let qv = cross(s, e1);
    let v = dot(d, qv) * inv;
    if v < -1e-5 || u + v > 1.0 + 1e-5 {
        return -1.0;
    }
    let t = dot(e2, qv) * inv;
    if t < -1e-5 {
        return -1.0;
    }
    return max(t, 0.0);
}

// Wall fraction of the link from p along d (body frame), as the host: the closest hit within
// the link, clamped to [1e-3, 1], or 0.5 without one.
fn link_q(m: MeshRec, p: vec3<f32>, d: vec3<f32>) -> f32 {
    let tm = 1.000001;
    let e = p + tm * d;
    let lo = (min(p, e) - vec3<f32>(1e-3) - m.grid.xyz) / m.grid.w;
    let hi = (max(p, e) + vec3<f32>(1e-3) - m.grid.xyz) / m.grid.w;
    let g = vec3<i32>(m.gdim.xyz);
    let i0 = max(vec3<i32>(floor(lo)), vec3<i32>(0));
    let i1 = min(vec3<i32>(floor(hi)), g - vec3<i32>(1));
    var best = 3.0e38;
    for (var z = i0.z; z <= i1.z; z++) {
        for (var y = i0.y; y <= i1.y; y++) {
            for (var x = i0.x; x <= i1.x; x++) {
                let vox = (u32(z) * m.gdim.y + u32(y)) * m.gdim.x + u32(x);
                let s0 = idx[m.off.w + vox];
                let s1 = idx[m.off.w + vox + 1u];
                for (var s = s0; s < s1; s++) {
                    let t = m.off.x + idx[m.off2.x + s];
                    let h = ray_tri(tri[3u * t].xyz, tri[3u * t + 1u].xyz, tri[3u * t + 2u].xyz, p, d);
                    if h >= 0.0 && h <= tm && h < best {
                        best = h;
                    }
                }
            }
        }
    }
    if best > tm {
        return 0.5;
    }
    return clamp(best, 1e-3, 1.0);
}

// Direction of the 18 sorted by `c.n / |c|` for the solid mask `sm`: the first one in `cm`.
fn best_link(sm: u32, cm: u32) -> u32 {
    let base = 3u * sm;
    for (var r = 0u; r < 18u; r++) {
        let q = (rank[base + r / 6u] >> (5u * (r % 6u))) & 31u;
        if ((cm >> q) & 1u) == 1u {
            return q;
        }
    }
    return 0u;
}

fn old_fluid(j: u32) -> bool {
    return !static_solid(j) && owner[j] == 0u;
}

@compute @workgroup_size(256)
fn emit(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let w = thread(wid, nw, lid);
    if w >= S.ww.w {
        return;
    }
    let c = wcell(w);
    let i = index_of(c);
    let e = ev[w];
    let p = pre[w];
    let nl = tot[0];
    let nc = tot[2];
    let ecap = S.cap.x + S.cap.z + S.cap.w;
    if e.y != 0u && p.y < S.cap.y {
        var mask = 0u;
        for (var q = 1u; q < 19u; q++) {
            let s = neighbour(c, -cvec(q));
            if s >= 0 && tag(u32(s)) != 0u {
                mask |= 1u << q;
            }
        }
        mcell[i] = p.y + 1u;
        mslot[p.y] = vec2<u32>(p.x, mask);
        var j = 0u;
        for (var q = 1u; q < 19u; q++) {
            if ((mask >> q) & 1u) == 0u {
                continue;
            }
            let li = p.x + j;
            j += 1u;
            if li >= S.cap.x {
                continue;
            }
            // Cell, direction and body; `links` replaces them by the wall distance and body.
            let bo = tag(u32(neighbour(c, -cvec(q)))) - 1u;
            entries[li] = vec2<u32>(i, q | (bo << 8u));
        }
    } else {
        mcell[i] = 0u;
    }
    if e.z != 0u && p.z < S.cap.z {
        let bo = tag(i) - 1u;
        let ps = poses[bo];
        let r = rel(ps, unwrap_in(c, ps.rlo));
        cov[p.z] = vec4<f32>(bitcast<f32>(i), r);
        if nl + p.z < ecap {
            entries[nl + p.z] = vec2<u32>(0u, bo);
        }
    }
    if e.w != 0u && p.w < S.cap.w {
        let bo = ((owner[i] >> 16u) & 0x7fffu) - 1u;
        let ps = poses[bo];
        let r = rel(ps, unwrap_in(c, ps.olo));
        let uw = ps.vel.xyz + cross(ps.omega.xyz, r);
        // Solid neighbours (normal) and old fluid ones (density, non-equilibrium source).
        var sm = 0u;
        var cm = 0u;
        for (var q = 1u; q < 19u; q++) {
            let j = neighbour(c, cvec(q));
            if j < 0 {
                continue;
            }
            let ju = u32(j);
            if static_solid(ju) || tag(ju) != 0u {
                sm |= 1u << (q - 1u);
            } else if (owner[ju] & MARK) == 0u {
                cm |= 1u << q;
            }
        }
        var j1 = NONE;
        var j2 = NONE;
        if S.ctl.y == 1u && cm != 0u {
            let k = best_link(sm, cm);
            j1 = u32(neighbour(c, cvec(k)));
            let jj = neighbour(c, 2 * cvec(k));
            if jj >= 0 && u32(jj) != i && old_fluid(u32(jj)) {
                j2 = u32(jj);
            }
        }
        fill[3u * p.w] = vec4<f32>(bitcast<f32>(i), bitcast<f32>(cm), bitcast<f32>(j1), bitcast<f32>(j2));
        fill[3u * p.w + 1u] = vec4<f32>(uw, 0.0);
        fill[3u * p.w + 2u] = vec4<f32>(r, 0.0);
        if nl + nc + p.w < ecap {
            entries[nl + nc + p.w] = vec2<u32>(0u, bo);
        }
    }
}

// Wall distance of every moving link, one thread per link (the links of a cell are found
// in `emit`, the ray hits here, so no thread waits on the few cells with links).
@compute @workgroup_size(256)
fn links(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let k = thread(wid, nw, lid);
    if k >= tot[0] {
        return;
    }
    let e = entries[k];
    let i = e.x;
    let q = e.y & 0xffu;
    let bo = e.y >> 8u;
    let c = vec3<i32>(
        i32(i % S.dims.x),
        i32((i / S.dims.x) % S.dims.y),
        i32(i / (S.dims.x * S.dims.y)),
    );
    let ps = poses[bo];
    let x = to_local(ps, rel(ps, unwrap_in(c, ps.rlo)));
    let d = dir_local(ps, -vec3<f32>(cvec(q)));
    let qv = link_q(meshes[bo], x, d);
    entries[k] = vec2<u32>(bitcast<u32>(qv), bo);
}

@compute @workgroup_size(256)
fn unmark(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nw: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let k = thread(wid, nw, lid);
    if k >= tot[3] {
        return;
    }
    owner[bitcast<u32>(fill[3u * k].x)] = 0u;
}
