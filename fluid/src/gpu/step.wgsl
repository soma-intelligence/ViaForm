// One D3Q19 lattice Boltzmann step on the GPU (VF-49). The same pass as `Pass::plane` in
// `solver.rs`: pull-stream from `src`, the boundary rule on every link that crosses a face or a
// solid, collision (BGK or regularized, optional Smagorinsky LES, Guo forcing), outlet sponge,
// partial bounce-back, then the 19 values written to `dst`.
//
// Storage: shifted populations h_q = f_q - w_q in f32, structure of arrays, index
// `q * cells + cell` with `cell = (z * ny + y) * nx + x`. Every boundary rule and the collision
// are written in h; see `mod.rs` for why.
//
// Moving bodies: a cell covered by a body has kind BODY (3). A link from a fluid cell into a body
// cell takes Bouzidi's rule with the moving-wall term for the wall velocity at the link's wall
// point (`moving_link`); the wall distance and body of each link come from the host, the wall
// velocity and lever arm are computed here from the body's pose and velocity.

const WG: u32 = 128u;
const BULK: u32 = 0u;
const SOLID: u32 = 2u;
const BODY: u32 = 3u;

// Face kinds.
const PERIODIC: u32 = 0u;
const WALL: u32 = 1u;
const SLIP: u32 = 2u;
const VELOCITY: u32 = 3u;
const PRESSURE: u32 = 4u;

// Flags.
const F_REGULARIZED: u32 = 1u;
const F_SMAGORINSKY: u32 = 2u;
const F_BODY: u32 = 4u;
const F_FIELD: u32 = 8u;
const F_POROSITY: u32 = 16u;
const F_SPONGE: u32 = 32u;

const CX = array<i32, 19>(0, 1, -1, 0, 0, 0, 0, 1, -1, 1, -1, 1, -1, 1, -1, 0, 0, 0, 0);
const CY = array<i32, 19>(0, 0, 0, 1, -1, 0, 0, 1, -1, -1, 1, 0, 0, 0, 0, 1, -1, 1, -1);
const CZ = array<i32, 19>(0, 0, 0, 0, 0, 1, -1, 0, 0, 0, 0, 1, -1, -1, 1, 1, -1, -1, 1);
const OPP = array<u32, 19>(0u, 2u, 1u, 4u, 3u, 6u, 5u, 8u, 7u, 10u, 9u, 12u, 11u, 14u, 13u, 16u, 15u, 18u, 17u);
const W0: f32 = 1.0 / 3.0;
const W1: f32 = 1.0 / 18.0;
const W2: f32 = 1.0 / 36.0;
const WQ = array<f32, 19>(W0, W1, W1, W1, W1, W1, W1, W2, W2, W2, W2, W2, W2, W2, W2, W2, W2, W2, W2);

struct Params {
    // nx, ny, nz, cells
    dims: vec4<u32>,
    // workgroups per dispatch row, flags, sponge cells, periodic axis mask
    ctl: vec4<u32>,
    // per face: kind, profile (1 parabolic), priority, parabolic axis mask
    face: array<vec4<u32>, 6>,
    // per face: velocity xyz, density
    facev: array<vec4<f32>, 6>,
    // tau, Smagorinsky constant, sponge strength, sponge filter weight (0: density only)
    col: vec4<f32>,
    // uniform body force
    force: vec4<f32>,
    // torque centre
    center: vec4<f32>,
}

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> src: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
// Per cell: kind in bits 0-1, boundary slot + 1 in bits 2-31 (0 for none).
@group(0) @binding(3) var<storage, read> info: array<u32>;
// Per cell: rho - 1, ux, uy, uz of the last step.
@group(0) @binding(4) var<storage, read_write> mac: array<vec4<f32>>;
// Per slot, 19 wall distances (0.5 for halfway bounce-back).
@group(0) @binding(5) var<storage, read> qwall: array<f32>;
// Per slot: force, then torque, of this step.
@group(0) @binding(6) var<storage, read_write> slots: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read> porosity: array<f32>;
@group(0) @binding(8) var<storage, read> field: array<vec4<f32>>;

struct BodyState {
    // reference point, world (lattice) coordinates
    pos: vec4<f32>,
    // velocity of the reference point
    vel: vec4<f32>,
    // angular velocity, world frame
    omega: vec4<f32>,
}

@group(0) @binding(9) var<storage, read> bodies: array<BodyState>;
// Per cell: 0, or 1 + the moving slot of a fluid cell with links into a body.
@group(0) @binding(10) var<storage, read> mcell: array<u32>;
// Per moving slot: index of its first link, mask of the directions q that are body links.
@group(0) @binding(11) var<storage, read> mslot: array<vec2<u32>>;
// Per link: wall distance (f32 bits), body.
@group(0) @binding(12) var<storage, read> links: array<vec2<u32>>;
// Per link, four vec4: Galilean-invariant force and torque, plain exchange force and torque.
@group(0) @binding(13) var<storage, read_write> lout: array<vec4<f32>>;
// Per cell: time-averaged velocity in yzw, the absorbing layer's target (placeholder when off).
@group(0) @binding(14) var<storage, read_write> mean: array<vec4<f32>>;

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

fn periodic(a: u32) -> bool {
    return ((P.ctl.w >> a) & 1u) == 1u;
}

fn index_of(p: vec3<i32>) -> u32 {
    return (u32(p.z) * P.dims.y + u32(p.y)) * P.dims.x + u32(p.x);
}

fn kind_at(p: vec3<i32>) -> u32 {
    return info[index_of(p)] & 3u;
}

fn cvec(q: u32) -> vec3<f32> {
    return vec3<f32>(f32(CX[q]), f32(CY[q]), f32(CZ[q]));
}

// Population q arriving at a fluid cell next to a face or a solid (`Pass::pull_edge`).
// `moving` is false for the refinement's moment kernel (`couple.wgsl`), which must not write
// the per-link loads: it takes plain bounce-back on a link into a body (the refinement keeps
// bodies clear of the cells it reads).
fn pull_edge(
    q: u32,
    p: vec3<i32>,
    nd: vec3<i32>,
    cell: u32,
    old: vec4<f32>,
    slot: u32,
    moving: bool,
    fs: ptr<function, vec3<f32>>,
    ts: ptr<function, vec3<f32>>,
) -> f32 {
    let n = P.dims.w;
    let c = vec3<i32>(CX[q], CY[q], CZ[q]);
    var s = p - c;
    var face = 6u;
    var crossed = 0u;
    for (var a = 0u; a < 3u; a++) {
        if s[a] < 0 || s[a] >= nd[a] {
            if periodic(a) {
                s[a] = wrap(s[a], nd[a]);
            } else {
                let fi = 2u * a + select(0u, 1u, s[a] >= nd[a]);
                crossed |= 1u << a;
                if face == 6u || P.face[fi].z < P.face[face].z {
                    face = fi;
                }
            }
        }
    }
    let back = src[OPP[q] * n + cell];
    let w = WQ[q];
    let cf = cvec(q);
    if face < 6u {
        let fk = P.face[face].x;
        let rho = 1.0 + old.x;
        if fk == WALL {
            return back + 6.0 * w * rho * dot(cf, P.facev[face].xyz);
        }
        if fk == VELOCITY {
            var v = P.facev[face].xyz;
            if P.face[face].y == 1u {
                var k = 1.0;
                for (var b = 0u; b < 3u; b++) {
                    if ((P.face[face].w >> b) & 1u) == 1u {
                        let l = f32(nd[b]);
                        // At the link's wall crossing (x - c/2), as on the CPU.
                        let sb = f32(p[b]) + 0.5 - 0.5 * f32(c[b]);
                        k *= 4.0 * sb * (l - sb) / (l * l);
                    }
                }
                v *= k;
            }
            return back + 6.0 * w * rho * dot(cf, v);
        }
        if fk == PRESSURE {
            // Anti-bounce-back in shifted form: f = -f*_opp + 2 w rho_w (1 + 4.5 cu^2 - 1.5 u^2)
            // becomes h = -h*_opp + 2 w ((rho_w - 1) + rho_w (4.5 cu^2 - 1.5 u^2)).
            let u = old.yzw;
            let cu = dot(cf, u);
            let dens = P.facev[face].w;
            return -back + 2.0 * w * ((dens - 1.0) + dens * (4.5 * cu * cu - 1.5 * dot(u, u)));
        }
        // Free slip: specular reflection.
        var t = p;
        for (var a = 0u; a < 3u; a++) {
            if ((crossed >> a) & 1u) == 0u {
                t[a] -= c[a];
                if t[a] < 0 || t[a] >= nd[a] {
                    if periodic(a) {
                        t[a] = wrap(t[a], nd[a]);
                    } else {
                        return back;
                    }
                }
            }
        }
        if kind_at(t) >= SOLID {
            return back;
        }
        var mc = c;
        for (var a = 0u; a < 3u; a++) {
            if ((crossed >> a) & 1u) == 1u {
                mc[a] = -mc[a];
            }
        }
        var r = q;
        for (var k = 0u; k < 19u; k++) {
            if CX[k] == mc.x && CY[k] == mc.y && CZ[k] == mc.z {
                r = k;
            }
        }
        return src[r * n + index_of(t)];
    }
    let sk = kind_at(s);
    if sk == BODY {
        if !moving {
            return back;
        }
        return moving_link(q, p, nd, cell, old, back);
    }
    if sk == SOLID {
        // Halfway or Bouzidi interpolated bounce-back, momentum exchange.
        var out = back;
        var qw = 0.5;
        if slot > 0u {
            qw = qwall[(slot - 1u) * 19u + q];
            if qw < 0.5 {
                var a = p + c;
                var inside = true;
                for (var b = 0u; b < 3u; b++) {
                    if a[b] < 0 || a[b] >= nd[b] {
                        if periodic(b) {
                            a[b] = wrap(a[b], nd[b]);
                        } else {
                            inside = false;
                        }
                    }
                }
                if inside && kind_at(a) < SOLID {
                    out = 2.0 * qw * back + (1.0 - 2.0 * qw) * src[OPP[q] * n + index_of(a)];
                } else {
                    qw = 0.5;
                }
            } else {
                out = back / (2.0 * qw) + (2.0 * qw - 1.0) / (2.0 * qw) * src[q * n + cell];
            }
        }
        // f*_opp + f_q = h*_opp + h_q + 2 w_q.
        let sum = back + out + 2.0 * w;
        let fl = -sum * cf;
        let r = vec3<f32>(p) - qw * cf - P.center.xyz;
        *fs += fl;
        *ts += cross(r, fl);
        return out;
    }
    return src[q * n + index_of(s)];
}

// The fluid cell at p + c (periodic wrap), or -1.
fn fluid_at(p: vec3<i32>, c: vec3<i32>, nd: vec3<i32>) -> i32 {
    var a = p + c;
    for (var b = 0u; b < 3u; b++) {
        if a[b] < 0 || a[b] >= nd[b] {
            if periodic(b) {
                a[b] = wrap(a[b], nd[b]);
            } else {
                return -1;
            }
        }
    }
    if kind_at(a) >= SOLID {
        return -1;
    }
    return i32(index_of(a));
}

// Link q of a fluid cell into a moving body (`Pass::moving_link`): Bouzidi, Firdaouss and
// Lallemand (2001) with the moving-wall term of Ladd (1994) at the wall point, and the
// Galilean-invariant momentum exchange of Wen et al. (2014). In shifted populations the
// interpolation weights sum to one, so the rule reads the same in h; only the exchange sum gets
// its constant 2 w_q.
fn moving_link(q: u32, p: vec3<i32>, nd: vec3<i32>, cell: u32, old: vec4<f32>, back: f32) -> f32 {
    let n = P.dims.w;
    let ms = mcell[cell];
    if ms == 0u {
        return back;
    }
    let rec = mslot[ms - 1u];
    let bit = 1u << q;
    if (rec.y & bit) == 0u {
        return back;
    }
    let li = rec.x + countOneBits(rec.y & (bit - 1u));
    let lk = links[li];
    let qw = bitcast<f32>(lk.x);
    let b = bodies[lk.y];
    let w = WQ[q];
    let cf = cvec(q);
    let c = vec3<i32>(CX[q], CY[q], CZ[q]);
    // Wall point x - q c relative to the reference point, nearest periodic image.
    var r = vec3<f32>(p) - qw * cf - b.pos.xyz;
    for (var a = 0u; a < 3u; a++) {
        if periodic(a) {
            let l = f32(nd[a]);
            r[a] -= l * round(r[a] / l);
        }
    }
    let uw = b.vel.xyz + cross(b.omega.xyz, r);
    let m = 6.0 * w * (1.0 + old.x) * dot(cf, uw);
    // The static rule's expressions, then the wall term in a separate addition, so the
    // compiler cannot fuse it into them and a body at rest gives the static solid's values
    // bit for bit.
    var out: f32;
    var mw = m;
    if qw < 0.5 {
        let j = fluid_at(p, c, nd);
        if j >= 0 {
            out = 2.0 * qw * back + (1.0 - 2.0 * qw) * src[OPP[q] * n + u32(j)];
        } else {
            // No second fluid node: halfway, the wall half a cell out.
            r += (qw - 0.5) * cf;
            out = back;
        }
    } else {
        out = back / (2.0 * qw) + (2.0 * qw - 1.0) / (2.0 * qw) * src[q * n + cell];
        mw = m / (2.0 * qw);
    }
    if mw != 0.0 {
        out += mw;
    }
    // f*_opp + f_q = h*_opp + h_q + 2 w_q; f*_opp - f_q = h*_opp - h_q.
    let sum = back + out + 2.0 * w;
    let diff = back - out;
    let me = -sum * cf;
    let gi = me - diff * uw;
    lout[4u * li] = vec4<f32>(gi, 0.0);
    lout[4u * li + 1u] = vec4<f32>(cross(r, gi), 0.0);
    lout[4u * li + 2u] = vec4<f32>(me, 0.0);
    lout[4u * li + 3u] = vec4<f32>(cross(r, me), 0.0);
    return out;
}

// Collides one cell in place (shifted populations); returns (rho - 1, u with half the force).
fn collide(f: ptr<function, array<f32, 19>>, fo: vec3<f32>, has_force: bool) -> vec4<f32> {
    var d = 0.0;
    var j = vec3<f32>(0.0);
    for (var q = 0u; q < 19u; q++) {
        let v = (*f)[q];
        d += v;
        j += v * cvec(q);
    }
    let rho = 1.0 + d;
    let inv = 1.0 / rho;
    let u = (j + 0.5 * fo) * inv;
    let uu = 1.5 * dot(u, u);
    var heq: array<f32, 19>;
    for (var q = 0u; q < 19u; q++) {
        let cu = dot(cvec(q), u);
        heq[q] = WQ[q] * (d + rho * (3.0 * cu + 4.5 * cu * cu - uu));
    }
    let flags = P.ctl.y;
    let regularized = (flags & F_REGULARIZED) != 0u;
    let smag = (flags & F_SMAGORINSKY) != 0u;
    // xx yy zz xy xz yz
    var pa = vec3<f32>(0.0);
    var pb = vec3<f32>(0.0);
    if regularized || smag {
        for (var q = 0u; q < 19u; q++) {
            let dd = (*f)[q] - heq[q];
            let c = cvec(q);
            pa += dd * c * c;
            pb += dd * vec3<f32>(c.x * c.y, c.x * c.z, c.y * c.z);
        }
    }
    var tau = P.col.x;
    if smag {
        var sa = pa;
        var sb = pb;
        if has_force {
            sa += fo * u;
            sb += 0.5 * vec3<f32>(fo.x * u.y + fo.y * u.x, fo.x * u.z + fo.z * u.x, fo.y * u.z + fo.z * u.y);
        }
        let qn = sqrt(dot(sa, sa) + 2.0 * dot(sb, sb));
        let cs = P.col.y;
        tau = 0.5 * (tau + sqrt(tau * tau + 18.0 * sqrt(2.0) * cs * cs * qn * inv));
    }
    let omega = 1.0 / tau;
    let k = 1.0 - 0.5 * omega;
    let tr = (pa.x + pa.y + pa.z) / 3.0;
    let keep = 1.0 - omega;
    let m1 = -0.5 * fo;
    for (var q = 0u; q < 19u; q++) {
        let c = cvec(q);
        var s = 0.0;
        if has_force {
            let cu = dot(c, u);
            s = k * WQ[q] * dot(3.0 * (c - u) + 9.0 * cu * c, fo);
        }
        if regularized {
            let qp = dot(c * c, pa) + 2.0 * dot(vec3<f32>(c.x * c.y, c.x * c.z, c.y * c.z), pb) - tr;
            (*f)[q] = heq[q] + keep * WQ[q] * (4.5 * qp + 3.0 * dot(c, m1)) + s;
        } else {
            (*f)[q] = (*f)[q] - omega * ((*f)[q] - heq[q]) + s;
        }
    }
    return vec4<f32>(d, u);
}

// Cells to the nearest pressure face (x) and that face's index (y, 6 for none).
fn outlet_distance(p: vec3<i32>, nd: vec3<i32>) -> vec2<u32> {
    var d = vec2<u32>(0xffffffffu, 6u);
    for (var fi = 0u; fi < 6u; fi++) {
        if P.face[fi].x == PRESSURE {
            let a = fi / 2u;
            var v = p[a];
            if fi % 2u == 1u {
                v = nd[a] - 1 - p[a];
            }
            if u32(v) < d.x {
                d = vec2<u32>(u32(v), fi);
            }
        }
    }
    return d;
}

@compute @workgroup_size(128)
fn step(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let cell = (wid.y * P.ctl.x + wid.x) * WG + lid;
    let n = P.dims.w;
    if cell >= n {
        return;
    }
    let nx = P.dims.x;
    let ny = P.dims.y;
    let nd = vec3<i32>(i32(nx), i32(ny), i32(P.dims.z));
    let p = vec3<i32>(i32(cell % nx), i32((cell / nx) % ny), i32(cell / (nx * ny)));
    let inf = info[cell];
    let kind = inf & 3u;
    let slot = inf >> 2u;
    if kind >= SOLID {
        for (var q = 0u; q < 19u; q++) {
            dst[q * n + cell] = 0.0;
        }
        mac[cell] = vec4<f32>(0.0);
        // A cell with a static slot that a body covers keeps the slot: no load this step.
        if slot > 0u {
            slots[2u * (slot - 1u)] = vec4<f32>(0.0);
            slots[2u * (slot - 1u) + 1u] = vec4<f32>(0.0);
        }
        return;
    }
    var f: array<f32, 19>;
    var fsum = vec3<f32>(0.0);
    var tsum = vec3<f32>(0.0);
    let interior = all(p > vec3<i32>(0)) && all(p < nd - vec3<i32>(1));
    if kind == BULK && interior {
        // No wrap: the source of direction q is a fixed offset from the cell.
        let sy = i32(nx);
        let sz = i32(nx * ny);
        for (var q = 0u; q < 19u; q++) {
            let off = CX[q] + CY[q] * sy + CZ[q] * sz;
            f[q] = src[q * n + u32(i32(cell) - off)];
        }
    } else if kind == BULK {
        for (var q = 0u; q < 19u; q++) {
            let s = vec3<i32>(wrap(p.x - CX[q], nd.x), wrap(p.y - CY[q], nd.y), wrap(p.z - CZ[q], nd.z));
            f[q] = src[q * n + index_of(s)];
        }
    } else {
        let old = mac[cell];
        for (var q = 0u; q < 19u; q++) {
            f[q] = pull_edge(q, p, nd, cell, old, slot, true, &fsum, &tsum);
        }
    }
    let pre = f;
    let flags = P.ctl.y;
    var fo = vec3<f32>(0.0);
    var has_force = false;
    if (flags & F_FIELD) != 0u {
        fo = field[cell].xyz;
        has_force = any(fo != vec3<f32>(0.0));
    } else if (flags & F_BODY) != 0u {
        fo = P.force.xyz;
        has_force = true;
    }
    let m = collide(&f, fo, has_force);
    if (flags & F_SPONGE) != 0u {
        // Absorbing layer (`Pass::plane`): f += s (f_eq(rho_t, u_t) - f_eq(rho, u)), written as
        // s w_q ((rho_t - rho) + rho_t P(u_t) - rho P(u)) with P the velocity terms, so the
        // density difference is not lost to f32 rounding.
        let od = outlet_distance(p, nd);
        let cells = P.ctl.z;
        if od.x < cells {
            let xi = 1.0 - f32(od.x) / f32(cells);
            let s = P.col.z * xi * xi;
            let u = m.yzw;
            var ut = u;
            let alpha = P.col.w;
            if alpha > 0.0 {
                let t = mean[cell];
                ut = t.yzw;
                mean[cell] = vec4<f32>(0.0, t.yzw + alpha * (u - t.yzw));
            }
            let dt = P.facev[od.y].w - 1.0;
            let rt = 1.0 + dt;
            let rho = 1.0 + m.x;
            let dr = dt - m.x;
            let uu = 1.5 * dot(u, u);
            let tt = 1.5 * dot(ut, ut);
            for (var q = 0u; q < 19u; q++) {
                let c = cvec(q);
                let cu = dot(c, u);
                let ct = dot(c, ut);
                let pu = 3.0 * cu + 4.5 * cu * cu - uu;
                let pt = 3.0 * ct + 4.5 * ct * ct - tt;
                f[q] += s * WQ[q] * (dr + rt * pt - rho * pu);
            }
        }
    }
    if (flags & F_POROSITY) != 0u {
        let ns = porosity[cell];
        if ns > 0.0 {
            // Partial bounce-back (Walsh, Burwinkle and Saar 2009).
            var dm = vec3<f32>(0.0);
            for (var q = 0u; q < 19u; q++) {
                let out = (1.0 - ns) * f[q] + ns * pre[OPP[q]];
                dm += (out - f[q]) * cvec(q);
                f[q] = out;
            }
            let fl = -dm;
            let r = vec3<f32>(p) - P.center.xyz;
            fsum += fl;
            tsum += cross(r, fl);
        }
    }
    for (var q = 0u; q < 19u; q++) {
        dst[q * n + cell] = f[q];
    }
    mac[cell] = m;
    if slot > 0u {
        slots[2u * (slot - 1u)] = vec4<f32>(fsum, 0.0);
        slots[2u * (slot - 1u) + 1u] = vec4<f32>(tsum, 0.0);
    }
}
