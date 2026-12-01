// Grid refinement coupling on the GPU (VF-49): the per-cell maps of `multigrid.rs` (moments of
// the pre-collision state, ghost layer rebuilt from interpolated parent moments, restriction band
// rebuilt from interpolated child moments). This source is appended to `step.wgsl`, so the pull
// (`pull_edge`), the equilibrium and the collision (`collide`) are the step kernel's own, and
// `P` is the uniform block of the level the kernel reads (moments) or writes (ghosts, restrict).
//
// Moments, three vec4 per cell, in the lattice units of the level they were measured on:
// (rho - 1, ux, uy, uz), (Sxx, Syy, Szz, Sxy), (Sxz, Syz, 0, 0), S the strain rate.

// Target cells: moment cells, ghost cells or restricted cells.
@group(0) @binding(14) var<storage, read> clist: array<u32>;
// Per target cell, the range of its weights in `cw` (count + 1 entries).
@group(0) @binding(15) var<storage, read> cstart: array<u32>;
// Weights: (index into the source moments, weight as f32 bits).
@group(0) @binding(16) var<storage, read> cw: array<vec2<u32>>;
// Source moments: previous and next parent time level (ghosts), or the child moments
// (restrict, `mom_a` only).
@group(0) @binding(17) var<storage, read> mom_a: array<vec4<f32>>;
@group(0) @binding(18) var<storage, read> mom_b: array<vec4<f32>>;
// Moments written by `moments`; `mom_out2` receives the first step's previous time level.
@group(0) @binding(19) var<storage, read_write> mom_out: array<vec4<f32>>;
@group(0) @binding(20) var<storage, read_write> mom_out2: array<vec4<f32>>;
// count, workgroups per dispatch row, mode (moments: 1 also writes `mom_out2`), time weight of
// `mom_b` as f32 bits (ghosts).
@group(0) @binding(21) var<uniform> CU: vec4<u32>;

fn citem(wid: vec3<u32>, lid: u32) -> u32 {
    return (wid.y * CU.y + wid.x) * WG + lid;
}

// Body force density on a cell of the level `P` describes, as `Solver::cell_force`.
fn cell_force(cell: u32) -> vec3<f32> {
    let flags = P.ctl.y;
    if (flags & F_FIELD) != 0u {
        return field[cell].xyz;
    }
    if (flags & F_BODY) != 0u {
        return P.force.xyz;
    }
    return vec3<f32>(0.0);
}

fn sym_a(fo: vec3<f32>, u: vec3<f32>) -> vec3<f32> {
    return fo * u;
}

fn sym_b(fo: vec3<f32>, u: vec3<f32>) -> vec3<f32> {
    return 0.5 * vec3<f32>(fo.x * u.y + fo.y * u.x, fo.x * u.z + fo.z * u.x, fo.y * u.z + fo.z * u.y);
}

// Moments of the pre-collision state the next step of this level will collide at each listed
// cell (`moments_of` of `Solver::pre_collision`).
@compute @workgroup_size(128)
fn moments(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let i = citem(wid, lid);
    if i >= CU.x {
        return;
    }
    let cell = clist[i];
    let n = P.dims.w;
    let nx = P.dims.x;
    let ny = P.dims.y;
    let nd = vec3<i32>(i32(nx), i32(ny), i32(P.dims.z));
    let p = vec3<i32>(i32(cell % nx), i32((cell / nx) % ny), i32(cell / (nx * ny)));
    let inf = info[cell];
    var f: array<f32, 19>;
    if (inf & 3u) < SOLID {
        let old = mac[cell];
        var fs = vec3<f32>(0.0);
        var ts = vec3<f32>(0.0);
        for (var q = 0u; q < 19u; q++) {
            f[q] = pull_edge(q, p, nd, cell, old, inf >> 2u, false, &fs, &ts);
        }
    } else {
        for (var q = 0u; q < 19u; q++) {
            f[q] = 0.0;
        }
    }
    let fo = cell_force(cell);
    var d = 0.0;
    var j = vec3<f32>(0.0);
    for (var q = 0u; q < 19u; q++) {
        d += f[q];
        j += f[q] * cvec(q);
    }
    let rho = 1.0 + d;
    let u = (j + 0.5 * fo) / rho;
    let uu = 1.5 * dot(u, u);
    var sa = sym_a(fo, u);
    var sb = sym_b(fo, u);
    for (var q = 0u; q < 19u; q++) {
        let c = cvec(q);
        let cu = dot(c, u);
        let dd = f[q] - WQ[q] * (d + rho * (3.0 * cu + 4.5 * cu * cu - uu));
        sa += dd * c * c;
        sb += dd * vec3<f32>(c.x * c.y, c.x * c.z, c.y * c.z);
    }
    var tau = P.col.x;
    if (P.ctl.y & F_SMAGORINSKY) != 0u {
        let cs = P.col.y;
        let qn = sqrt(dot(sa, sa) + 2.0 * dot(sb, sb));
        tau = 0.5 * (tau + sqrt(tau * tau + 18.0 * sqrt(2.0) * cs * cs * qn / rho));
    }
    let k = -1.5 / (rho * tau);
    sa *= k;
    sb *= k;
    mom_out[3u * i] = vec4<f32>(d, u);
    mom_out[3u * i + 1u] = vec4<f32>(sa, sb.x);
    mom_out[3u * i + 2u] = vec4<f32>(sb.y, sb.z, 0.0, 0.0);
    if CU.z == 1u {
        // First step after an init: the state one step back, as far as it is known (the body
        // force has not acted yet).
        mom_out2[3u * i] = vec4<f32>(d, u - fo / rho);
        mom_out2[3u * i + 1u] = vec4<f32>(sa, sb.x);
        mom_out2[3u * i + 2u] = vec4<f32>(sb.y, sb.z, 0.0, 0.0);
    }
}

// Post-collision populations of `cell` (level `P`) for density, velocity and strain rate in
// this level's units (`rebuild` in `multigrid.rs`), written to `dst`.
fn rebuild(cell: u32, d: f32, u: vec3<f32>, sa: vec3<f32>, sb: vec3<f32>) {
    let n = P.dims.w;
    let fo = cell_force(cell);
    let has_force = any(fo != vec3<f32>(0.0));
    let rho = 1.0 + d;
    var tau = P.col.x;
    if (P.ctl.y & F_SMAGORINSKY) != 0u {
        let cs = P.col.y;
        tau += 3.0 * sqrt(2.0) * cs * cs * sqrt(dot(sa, sa) + 2.0 * dot(sb, sb));
    }
    let k = -2.0 * rho * tau / 3.0;
    let pa = k * sa - sym_a(fo, u);
    let pb = k * sb - sym_b(fo, u);
    let tr = (pa.x + pa.y + pa.z) / 3.0;
    let m1 = -0.5 * fo;
    let uu = 1.5 * dot(u, u);
    var f: array<f32, 19>;
    for (var q = 0u; q < 19u; q++) {
        let c = cvec(q);
        let cu = dot(c, u);
        let qp = dot(c * c, pa) + 2.0 * dot(vec3<f32>(c.x * c.y, c.x * c.z, c.y * c.z), pb) - tr;
        f[q] = WQ[q] * (d + rho * (3.0 * cu + 4.5 * cu * cu - uu)) + WQ[q] * (4.5 * qp + 3.0 * dot(c, m1));
    }
    collide(&f, fo, has_force);
    for (var q = 0u; q < 19u; q++) {
        dst[q * n + cell] = f[q];
    }
}

// Child ghost layer from the parent moments at the time `(1 - t) prev + t next` (`write_ghosts`).
@compute @workgroup_size(128)
fn ghosts(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let g = citem(wid, lid);
    if g >= CU.x {
        return;
    }
    let t = bitcast<f32>(CU.w);
    let s = 1.0 - t;
    var m0 = vec4<f32>(0.0);
    var m1 = vec4<f32>(0.0);
    var m2 = vec4<f32>(0.0);
    for (var k = cstart[g]; k < cstart[g + 1u]; k++) {
        let e = cw[k];
        let w = bitcast<f32>(e.y);
        let o = 3u * e.x;
        m0 += w * (s * mom_a[o] + t * mom_b[o]);
        m1 += w * (s * mom_a[o + 1u] + t * mom_b[o + 1u]);
        m2 += w * (s * mom_a[o + 2u] + t * mom_b[o + 2u]);
    }
    // Strain rate in child lattice units (time step halved).
    rebuild(clist[g], m0.x, m0.yzw, 0.5 * m1.xyz, 0.5 * vec3<f32>(m1.w, m2.x, m2.y));
}

// Parent restriction band from the child moments (`restrict`).
@compute @workgroup_size(128)
fn restrict_band(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let r = citem(wid, lid);
    if r >= CU.x {
        return;
    }
    var d = 0.0;
    var j = vec3<f32>(0.0);
    var sa = vec3<f32>(0.0);
    var sb = vec3<f32>(0.0);
    // The first `CU.z` entries are the cell's own children: their plain mean is the strain
    // rate (`restrict` in `multigrid.rs`).
    let own = cstart[r] + CU.z;
    let ws = 1.0 / f32(CU.z);
    for (var k = cstart[r]; k < cstart[r + 1u]; k++) {
        let e = cw[k];
        let w = bitcast<f32>(e.y);
        let o = 3u * e.x;
        let a = mom_a[o];
        d += w * a.x;
        j += w * (1.0 + a.x) * a.yzw;
        if k < own {
            let b = mom_a[o + 1u];
            let c = mom_a[o + 2u];
            sa += ws * b.xyz;
            sb += ws * vec3<f32>(b.w, c.x, c.y);
        }
    }
    // The strain rate doubles in parent lattice units.
    rebuild(clist[r], d, j / (1.0 + d), 2.0 * sa, 2.0 * sb);
}
