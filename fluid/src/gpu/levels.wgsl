// Per-level sums of the GPU refinement hierarchy (VF-49) over the cells a level owns (one bit
// per cell, `multigrid::ownership`), skipping solid and body cells: mass and momentum, the
// velocity change for convergence, and the uniform density shift of the optional mass
// correction. Partials per workgroup, added on the host in f64 in workgroup order.

const RW: u32 = 256u;
const SOLID: u32 = 2u;
const WQ = array<f32, 19>(
    1.0 / 3.0,
    1.0 / 18.0, 1.0 / 18.0, 1.0 / 18.0, 1.0 / 18.0, 1.0 / 18.0, 1.0 / 18.0,
    1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0,
    1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0,
);

// cells, workgroups per dispatch row, density shift as f32 bits (add_density), unused
@group(0) @binding(0) var<uniform> R: vec4<u32>;
@group(0) @binding(1) var<storage, read> info: array<u32>;
// rho - 1, ux, uy, uz per cell.
@group(0) @binding(2) var<storage, read> mac: array<vec4<f32>>;
// Ownership, one bit per cell.
@group(0) @binding(3) var<storage, read> owned: array<u32>;
// Two vec4 per workgroup: (sum (rho - 1), sum rho u), (cells, 0, 0, 0).
@group(0) @binding(4) var<storage, read_write> sum_out: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> prev: array<vec4<f32>>;
// One vec4 per workgroup: (sum |u - u_prev|^2, sum |u|^2, 0, 0).
@group(0) @binding(6) var<storage, read_write> change_out: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> pops: array<f32>;

var<workgroup> sa: array<vec4<f32>, 256>;
var<workgroup> sb: array<vec4<f32>, 256>;

fn tree(lid: u32) {
    for (var k = RW / 2u; k > 0u; k >>= 1u) {
        workgroupBarrier();
        if lid < k {
            sa[lid] += sa[lid + k];
            sb[lid] += sb[lid + k];
        }
    }
    workgroupBarrier();
}

fn counted(i: u32) -> bool {
    return ((owned[i >> 5u] >> (i & 31u)) & 1u) == 1u && (info[i] & 3u) < SOLID;
}

@compute @workgroup_size(256)
fn owned_sum(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let g = wid.y * R.y + wid.x;
    let i = g * RW + lid;
    var a = vec4<f32>(0.0);
    var b = vec4<f32>(0.0);
    if i < R.x && counted(i) {
        let m = mac[i];
        a = vec4<f32>(m.x, (1.0 + m.x) * m.yzw);
        b = vec4<f32>(1.0, 0.0, 0.0, 0.0);
    }
    sa[lid] = a;
    sb[lid] = b;
    tree(lid);
    if lid == 0u {
        sum_out[2u * g] = sa[0];
        sum_out[2u * g + 1u] = sb[0];
    }
}

@compute @workgroup_size(256)
fn owned_change(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let g = wid.y * R.y + wid.x;
    let i = g * RW + lid;
    var a = vec4<f32>(0.0);
    if i < R.x && counted(i) {
        let u = mac[i].yzw;
        let d = u - prev[i].xyz;
        a = vec4<f32>(dot(d, d), dot(u, u), 0.0, 0.0);
        prev[i] = vec4<f32>(u, 0.0);
    }
    sa[lid] = a;
    sb[lid] = vec4<f32>(0.0);
    tree(lid);
    if lid == 0u {
        change_out[g] = sa[0];
    }
}

// Adds `w_q d` to every population of the fluid cells (`Solver::add_density`).
@compute @workgroup_size(256)
fn add_density(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let i = (wid.y * R.y + wid.x) * RW + lid;
    if i >= R.x || (info[i] & 3u) >= SOLID {
        return;
    }
    let d = bitcast<f32>(R.z);
    for (var q = 0u; q < 19u; q++) {
        pops[q * R.x + i] += WQ[q] * d;
    }
}
