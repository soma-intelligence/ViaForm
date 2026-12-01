// Moving rigid bodies on the GPU (VF-49): the small kernels that run before and after the step
// kernel when bodies are present. The host re-voxelizes the bodies each step (see `bodies.rs`)
// and uploads only what changed; these kernels apply it on the device.
//
// - `scatter`: writes the new cell info words (kind and static slot) and moving-slot indices of
//   the cells whose state changed.
// - `covered`: momentum (and its moment) of the populations of the cells a body just covered.
// - `refill`: equilibrium at the body velocity and the neighbours' mean density in the cells a
//   body just uncovered, plus (`Refill::NonEquilibrium`) the non-equilibrium part of the old
//   fluid cells `j1` and `j2` the host picks along the link nearest the wall normal.
// - `reduce_strided`: the same sums in a fixed 64 workgroups, each thread striding over the
//   entries (the device body update, whose entry count only the device knows).
// - `reduce_bodies`: per-workgroup sums of the per-entry loads (links, covered, refilled), one
//   set per body; the host adds the partials in f64 in workgroup order.
//
// Per-entry loads (`lout`, four vec4 per entry): Galilean-invariant force, its torque, plain
// exchange force, its torque. Entries 0 .. links are the moving links (written by the step
// kernel), then the covered cells, then the refilled cells. `ebody` holds the body of every
// entry in the same order (the `y` word of the link records).

const RW: u32 = 256u;

const CX = array<i32, 19>(0, 1, -1, 0, 0, 0, 0, 1, -1, 1, -1, 1, -1, 1, -1, 0, 0, 0, 0);
const CY = array<i32, 19>(0, 0, 0, 1, -1, 0, 0, 1, -1, -1, 1, 0, 0, 0, 0, 1, -1, 1, -1);
const CZ = array<i32, 19>(0, 0, 0, 0, 0, 1, -1, 0, 0, 0, 0, 1, -1, -1, 1, 1, -1, -1, 1);
const W0: f32 = 1.0 / 3.0;
const W1: f32 = 1.0 / 18.0;
const W2: f32 = 1.0 / 36.0;
const WQ = array<f32, 19>(W0, W1, W1, W1, W1, W1, W1, W2, W2, W2, W2, W2, W2, W2, W2, W2, W2, W2, W2);

struct BodyParams {
    // count, workgroups per dispatch row, first entry in `lout`, bodies
    ctl: vec4<u32>,
    // nx, ny, nz, cells
    dims: vec4<u32>,
}

// A storage block (not a uniform) so the device body update can point it at the parameter
// records its `setup` kernel writes.
@group(0) @binding(0) var<storage, read> B: BodyParams;
// Scatter records: cell, info word, moving slot + 1 (0 for none), unused.
@group(0) @binding(1) var<storage, read> sc: array<vec4<u32>>;
@group(0) @binding(2) var<storage, read_write> info: array<u32>;
@group(0) @binding(3) var<storage, read_write> mcell: array<u32>;
// Current populations (shifted, structure of arrays).
@group(0) @binding(4) var<storage, read_write> pops: array<f32>;
// rho - 1, ux, uy, uz per cell.
@group(0) @binding(5) var<storage, read_write> mac: array<vec4<f32>>;
// Covered cells: (cell as bits, r.xyz), r the cell minus the body's reference point.
@group(0) @binding(6) var<storage, read> cov: array<vec4<f32>>;
// Refilled cells, three vec4 each: (cell bits, neighbour mask bits, j1 bits, j2 bits), (u_w, 0),
// (r, 0); j1 and j2 are `NONE` when there is no non-equilibrium source.
@group(0) @binding(7) var<storage, read> fill: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read_write> lout: array<vec4<f32>>;
// Link records (wall distance bits, body); the y word is the body of every entry.
@group(0) @binding(9) var<storage, read> ebody: array<vec2<u32>>;
@group(0) @binding(10) var<storage, read_write> partial: array<vec4<f32>>;

fn item(wid: vec3<u32>, lid: u32) -> u32 {
    return (wid.y * B.ctl.y + wid.x) * RW + lid;
}

@compute @workgroup_size(256)
fn scatter(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let i = item(wid, lid);
    if i >= B.ctl.x {
        return;
    }
    let r = sc[i];
    info[r.x] = r.y;
    mcell[r.x] = r.z;
}

// The w lanes count the covered (third vec4) and refilled (fourth) cells, so the reductions
// also give the per-body counts.
fn put(e: u32, ef: vec3<f32>, et: vec3<f32>, covered: f32, refilled: f32) {
    lout[4u * e] = vec4<f32>(0.0);
    lout[4u * e + 1u] = vec4<f32>(0.0);
    lout[4u * e + 2u] = vec4<f32>(ef, covered);
    lout[4u * e + 3u] = vec4<f32>(et, refilled);
}

@compute @workgroup_size(256)
fn covered(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let i = item(wid, lid);
    if i >= B.ctl.x {
        return;
    }
    let rec = cov[i];
    let cell = bitcast<u32>(rec.x);
    let n = B.dims.w;
    // sum c_q f_q = sum c_q h_q: the shift w_q has no momentum.
    var m = vec3<f32>(0.0);
    for (var q = 1u; q < 19u; q++) {
        m += pops[q * n + cell] * vec3<f32>(f32(CX[q]), f32(CY[q]), f32(CZ[q]));
    }
    put(B.ctl.z + i, m, cross(rec.yzw, m), 1.0, 0.0);
}

fn wrap(v: i32, n: i32) -> i32 {
    var r = v;
    if r < 0 {
        r += n;
    }
    if r >= n {
        r -= n;
    }
    return r;
}

const NONE: u32 = 0xffffffffu;

// Population `q` of cell `j` minus its equilibrium at the cell's stored density and velocity
// (`Solver::non_equilibrium`); the shift `w_q` cancels.
fn non_equilibrium(q: u32, j: u32, n: u32) -> f32 {
    let mj = mac[j];
    let u = mj.yzw;
    let c = vec3<f32>(f32(CX[q]), f32(CY[q]), f32(CZ[q]));
    let cu = dot(c, u);
    let eq = WQ[q] * (mj.x + (1.0 + mj.x) * (3.0 * cu + 4.5 * cu * cu - 1.5 * dot(u, u)));
    return pops[q * n + j] - eq;
}

@compute @workgroup_size(256)
fn refill(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let i = item(wid, lid);
    if i >= B.ctl.x {
        return;
    }
    let a = fill[3u * i];
    let uw = fill[3u * i + 1u].xyz;
    let r = fill[3u * i + 2u].xyz;
    let cell = bitcast<u32>(a.x);
    let mask = bitcast<u32>(a.y);
    let n = B.dims.w;
    let nx = B.dims.x;
    let ny = B.dims.y;
    let nd = vec3<i32>(i32(nx), i32(ny), i32(B.dims.z));
    let p = vec3<i32>(i32(cell % nx), i32((cell / nx) % ny), i32(cell / (nx * ny)));
    // w-weighted mean density of the neighbours that were fluid already (the host sets one mask
    // bit per such direction; they are inside the domain or across a periodic face).
    var acc = 0.0;
    var ws = 0.0;
    for (var q = 1u; q < 19u; q++) {
        if ((mask >> q) & 1u) == 1u {
            let s = vec3<i32>(
                wrap(p.x + CX[q], nd.x),
                wrap(p.y + CY[q], nd.y),
                wrap(p.z + CZ[q], nd.z),
            );
            acc += WQ[q] * mac[(u32(s.z) * ny + u32(s.y)) * nx + u32(s.x)].x;
            ws += WQ[q];
        }
    }
    var d = 0.0;
    if ws > 0.0 {
        d = acc / ws;
    }
    let rho = 1.0 + d;
    let uu = 1.5 * dot(uw, uw);
    let j1 = bitcast<u32>(a.z);
    let j2 = bitcast<u32>(a.w);
    var m = vec3<f32>(0.0);
    for (var q = 0u; q < 19u; q++) {
        let c = vec3<f32>(f32(CX[q]), f32(CY[q]), f32(CZ[q]));
        let cu = dot(c, uw);
        var h = WQ[q] * (d + rho * (3.0 * cu + 4.5 * cu * cu - uu));
        if j1 != NONE {
            // Non-equilibrium part extrapolated along the link nearest the wall normal.
            let g1 = non_equilibrium(q, j1, n);
            if j2 != NONE {
                h += 2.0 * g1 - non_equilibrium(q, j2, n);
            } else {
                h += g1;
            }
        }
        pops[q * n + cell] = h;
        m += h * c;
    }
    mac[cell] = vec4<f32>(d, uw);
    put(B.ctl.z + i, -m, -cross(r, m), 0.0, 1.0);
}

var<workgroup> s0: array<vec4<f32>, 256>;
var<workgroup> s1: array<vec4<f32>, 256>;
var<workgroup> s2: array<vec4<f32>, 256>;
var<workgroup> s3: array<vec4<f32>, 256>;

@compute @workgroup_size(256)
fn reduce_bodies(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let g = wid.y * B.ctl.y + wid.x;
    let i = g * RW + lid;
    let nb = B.ctl.w;
    var body = 0xffffffffu;
    if i < B.ctl.x {
        body = ebody[i].y;
    }
    for (var b = 0u; b < nb; b++) {
        var v0 = vec4<f32>(0.0);
        var v1 = vec4<f32>(0.0);
        var v2 = vec4<f32>(0.0);
        var v3 = vec4<f32>(0.0);
        if body == b {
            v0 = lout[4u * i];
            v1 = lout[4u * i + 1u];
            v2 = lout[4u * i + 2u];
            v3 = lout[4u * i + 3u];
        }
        workgroupBarrier();
        s0[lid] = v0;
        s1[lid] = v1;
        s2[lid] = v2;
        s3[lid] = v3;
        for (var k = RW / 2u; k > 0u; k >>= 1u) {
            workgroupBarrier();
            if lid < k {
                s0[lid] += s0[lid + k];
                s1[lid] += s1[lid + k];
                s2[lid] += s2[lid + k];
                s3[lid] += s3[lid + k];
            }
        }
        workgroupBarrier();
        if lid == 0u {
            let o = 4u * (g * nb + b);
            partial[o] = s0[0];
            partial[o + 1u] = s1[0];
            partial[o + 2u] = s2[0];
            partial[o + 3u] = s3[0];
        }
    }
}

@compute @workgroup_size(256)
fn reduce_strided(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let g = wid.x;
    let nb = B.ctl.w;
    let count = B.ctl.x;
    let stride = 64u * RW;
    for (var b = 0u; b < nb; b++) {
        var v0 = vec4<f32>(0.0);
        var v1 = vec4<f32>(0.0);
        var v2 = vec4<f32>(0.0);
        var v3 = vec4<f32>(0.0);
        for (var i = g * RW + lid; i < count; i += stride) {
            if ebody[i].y == b {
                v0 += lout[4u * i];
                v1 += lout[4u * i + 1u];
                v2 += lout[4u * i + 2u];
                v3 += lout[4u * i + 3u];
            }
        }
        workgroupBarrier();
        s0[lid] = v0;
        s1[lid] = v1;
        s2[lid] = v2;
        s3[lid] = v3;
        for (var k = RW / 2u; k > 0u; k >>= 1u) {
            workgroupBarrier();
            if lid < k {
                s0[lid] += s0[lid + k];
                s1[lid] += s1[lid + k];
                s2[lid] += s2[lid + k];
                s3[lid] += s3[lid + k];
            }
        }
        workgroupBarrier();
        if lid == 0u {
            let o = 4u * (g * nb + b);
            partial[o] = s0[0];
            partial[o + 1u] = s1[0];
            partial[o + 2u] = s2[0];
            partial[o + 3u] = s3[0];
        }
    }
}
