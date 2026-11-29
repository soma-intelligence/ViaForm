// Reductions for the GPU solver (VF-49): per-workgroup partial sums of the momentum-exchange
// force and torque over the boundary slots, and of the velocity change over the cells. The host
// adds the partials in f64, in workgroup order, so the result does not depend on scheduling.

const RW: u32 = 256u;

// count, workgroups per dispatch row
@group(0) @binding(0) var<uniform> R: vec4<u32>;
// Force and torque per slot (two vec4 each).
@group(0) @binding(1) var<storage, read> slot_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> slot_out: array<vec4<f32>>;
// rho - 1, u per cell; previous u per cell; partial (|du|^2, |u|^2) per workgroup.
@group(0) @binding(3) var<storage, read> mac_in: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> prev: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> change_out: array<vec4<f32>>;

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

@compute @workgroup_size(256)
fn reduce_slots(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let g = wid.y * R.y + wid.x;
    let i = g * RW + lid;
    var a = vec4<f32>(0.0);
    var b = vec4<f32>(0.0);
    if i < R.x {
        a = slot_in[2u * i];
        b = slot_in[2u * i + 1u];
    }
    sa[lid] = a;
    sb[lid] = b;
    tree(lid);
    if lid == 0u {
        slot_out[2u * g] = sa[0];
        slot_out[2u * g + 1u] = sb[0];
    }
}

@compute @workgroup_size(256)
fn change(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let g = wid.y * R.y + wid.x;
    let i = g * RW + lid;
    var a = vec4<f32>(0.0);
    if i < R.x {
        let u = mac_in[i].yzw;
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
