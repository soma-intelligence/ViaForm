//! The D3Q19 lattice Boltzmann solver.
//!
//! Layout: populations are stored structure-of-arrays inside each z plane, index
//! `((z * 19 + q) * ny + y) * nx + x`, so one z plane of all 19 directions is one contiguous
//! slab. A step is one fused pull-stream-collide pass from buffer `f` into buffer `f2`
//! (two buffers, swapped after the pass): each cell gathers `f_q(x - c_q)` from the previous
//! post-collision state, applies the boundary rule on every link that crosses a wall, collides,
//! and writes its own 19 values. rayon runs one task per z plane (`par_chunks_mut` over the
//! slabs); every output value is a pure function of the previous buffer, so the result is
//! bitwise identical on any thread count. Reductions (forces, convergence) are summed per plane
//! and then over planes in z order.
//!
//! Moving bodies ([`Solver::add_body`]): before each pass the bodies are re-voxelized through
//! their pose at mid-step, inside their swept bounding boxes only; freshly uncovered cells are
//! refilled, the cell kinds around changed cells are recomputed, and the moving links (wall
//! distance, wall velocity, lever arm) are rebuilt, all deterministically. With no body none of
//! this runs and the pass is unchanged.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::EngineError;
use crate::lattice::{C, CF, CS2, OPP, Q, W, equilibrium};
use crate::motion::{Body, PsmFraction, PsmWeighting, RigidState, WallModel};

/// Cell kind: fluid whose 18 neighbours are all fluid inside the domain (or across a periodic
/// face), so the fast pull applies.
pub const BULK: u8 = 0;
/// Fluid next to a solid voxel or a non-periodic domain face.
pub const EDGE: u8 = 1;
/// Solid voxel (no-slip, halfway bounce-back on every link into it).
pub const SOLID: u8 = 2;

/// Boundary condition on one face of the box. Faces are ordered `-x, +x, -y, +y, -z, +z`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Face {
    /// Wraps to the opposite face (both faces of the axis must be periodic).
    Periodic,
    /// Halfway bounce-back wall, optionally moving tangentially (Ladd 1994).
    Wall {
        #[serde(default)]
        velocity: [f64; 3],
    },
    /// Free slip (specular reflection).
    Slip,
    /// Velocity inlet: moving-wall bounce-back carrying `velocity` (lattice units).
    Velocity {
        velocity: [f64; 3],
        #[serde(default)]
        profile: Profile,
    },
    /// Pressure outlet: anti-bounce-back at lattice density `density`.
    Pressure {
        #[serde(default = "one")]
        density: f64,
    },
}

fn one() -> f64 {
    1.0
}

/// Absorbing layer (sponge) in front of the pressure faces, see [`Solver::set_absorbing_layer`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sponge {
    /// Thickness, cells from the face.
    pub cells: usize,
    /// Relaxation rate per step at the face (quadratic ramp to zero at `cells`).
    pub strength: f64,
    /// Weight of the exponential time average that is the target velocity, per step
    /// (`1 / filter steps`); 0 keeps the cell's own velocity (density only).
    pub alpha: f64,
}

/// Inlet profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Same velocity on the whole face.
    #[default]
    Uniform,
    /// `velocity` is the peak; times `4 s (L - s) / L^2` across every transverse axis that is
    /// not periodic (plane Poiseuille in 2D, product profile in a duct).
    Parabolic,
}

/// Collision operator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Collision {
    /// Single relaxation time (Bhatnagar, Gross and Krook 1954; Qian et al. 1992).
    Bgk,
    /// Regularized (Latt and Chopard 2006): the non-equilibrium part is projected on its
    /// second-order Hermite moment before relaxing.
    #[default]
    Regularized,
}

/// Solver set-up, all in lattice units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Cells along x, y, z.
    pub dims: [usize; 3],
    /// Relaxation time of the molecular viscosity (`nu = (tau - 1/2) / 3`).
    pub tau: f64,
    #[serde(default)]
    pub collision: Collision,
    /// Smagorinsky constant (typically 0.1 to 0.17); `None` for no LES.
    #[serde(default)]
    pub smagorinsky: Option<f64>,
    /// Uniform body force density (Guo forcing).
    #[serde(default)]
    pub body_force: [f64; 3],
    /// Faces `-x, +x, -y, +y, -z, +z`.
    pub faces: [Face; 6],
}

impl Config {
    /// A box periodic on every face.
    pub fn periodic(dims: [usize; 3], tau: f64) -> Config {
        Config {
            dims,
            tau,
            collision: Collision::Regularized,
            smagorinsky: None,
            body_force: [0.0; 3],
            faces: [Face::Periodic; 6],
        }
    }
}

#[derive(Clone, Copy, Default)]
struct PlaneStat {
    force: [f64; 3],
    torque: [f64; 3],
}

/// Per plane and per body: Galilean-invariant force and torque (0..6), then the plain momentum
/// exchange force and torque (6..12, plus the covered and refilled cells once summed).
type BodyStat = [f64; 12];

/// Owner flag marking a body cell of the previous step while the owners are rebuilt.
const OLD: u16 = 0x8000;

/// One fluid-to-body link of the current step.
#[derive(Clone, Copy, Debug)]
struct MovingLink {
    /// `cell * Q + q`, sorted.
    key: u64,
    /// Wall distance fraction along `-c_q`.
    q: f64,
    /// Wall velocity at the wall point.
    u: [f64; 3],
    /// Wall point minus the body's reference point (unwrapped coordinates).
    r: [f64; 3],
    body: u32,
}

/// Damping per step of the bounced non-equilibrium in a partially saturated cell, times `B`
/// (VF-49). The bounce-back of the non-equilibrium has no dissipation: between two fully
/// covered cells (`B = 1`) the non-equilibrium goes back and forth forever and an `O(u^2)`
/// source of a rotating body piles up in it (stress `1e-3` after 1000 steps against `1e-4` in
/// the fluid); the divergence of that stress at the edge of the covered layer, through the
/// second-order streaming term, drives the fluid out of the body. 0.02 bounds it at the fluid
/// level and is small against the fluid's `1 / tau`, so the wall stays where it was (Taylor-
/// Couette torque within 0.1 % of the undamped operator at 1000 steps, 0.5 % with 0.1).
const PSM_DAMP: f64 = 0.02;

/// No PSM cell at this index.
const NO_PSM: u32 = u32::MAX;

/// One partially saturated cell of the current step (Noble and Torczynski 1998).
#[derive(Clone, Copy, Debug)]
struct PsmCell {
    cell: usize,
    /// Solid fraction from the sub-cell overlap.
    eps: f64,
    /// Weight `B = eps (tau - 1/2) / ((1 - eps) + (tau - 1/2))`.
    b: f64,
    /// Body velocity at the cell centre.
    u: [f64; 3],
    /// Cell centre minus the body's reference point (unwrapped coordinates).
    r: [f64; 3],
    body: u32,
    /// Fully covered and away from the surface band (two cells or more inside the wall).
    deep: bool,
}

/// Loads on one body during the last step, lattice units. Torques are about the body's reference
/// point (its motion centre) at mid-step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyLoad {
    /// Force of the fluid on the body: Galilean-invariant momentum exchange on the links
    /// (Wen et al. 2014, equations 5 to 7), the momentum each population carries relative to
    /// the wall. It already accounts for the mass the moving wall exchanges with the fluid, so
    /// the covered and refilled cells are not added (adding them counts that momentum twice:
    /// 17 % off the momentum balance in `tests/motion.rs`, against 0.4 % without).
    pub force: [f64; 3],
    /// Torque of the same.
    pub torque: [f64; 3],
    /// Plain momentum exchange (Ladd 1994) plus the momentum of the covered cells minus that of
    /// the refilled ones: exactly minus the fluid's momentum change through this body (to
    /// rounding), for momentum balances; much noisier step to step than `force`.
    pub exchange_force: [f64; 3],
    /// Torque of the same.
    pub exchange_torque: [f64; 3],
    /// Cells the body covered (fluid to solid) this step.
    pub covered: usize,
    /// Cells the body uncovered and the solver refilled this step.
    pub refilled: usize,
}

/// How a cell a moving body uncovers gets its populations back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refill {
    /// Equilibrium at the body's velocity at the cell and the neighbours' mean density
    /// (Lallemand and Luo 2003); the scheme of the first moving-body release.
    Equilibrium,
    /// The same equilibrium plus the non-equilibrium part of the fluid neighbour closest to the
    /// wall normal (Caiazzo 2008; Fillion et al.), so the fresh cell starts with the shear
    /// stress of the flow next to it. The default.
    #[default]
    NonEquilibrium,
}

/// Inclusive box of cells in unwrapped integer coordinates (may cross periodic faces).
#[derive(Clone, Copy, Debug, Default)]
struct Region {
    lo: [i64; 3],
    hi: [i64; 3],
}

impl Region {
    fn len(&self) -> usize {
        let mut n = 1usize;
        for a in 0..3 {
            if self.hi[a] < self.lo[a] {
                return 0;
            }
            n *= (self.hi[a] - self.lo[a] + 1) as usize;
        }
        n
    }

    /// Cell `k` in z, y, x order.
    fn at(&self, k: usize) -> [i64; 3] {
        let w0 = (self.hi[0] - self.lo[0] + 1) as usize;
        let w1 = (self.hi[1] - self.lo[1] + 1) as usize;
        [
            self.lo[0] + (k % w0) as i64,
            self.lo[1] + ((k / w0) % w1) as i64,
            self.lo[2] + (k / (w0 * w1)) as i64,
        ]
    }
}

struct BodySlot {
    body: Body,
    state: RigidState,
    region: Region,
    load: BodyLoad,
    /// Covered minus refilled momentum and torque of this step (entries 6..12 of a `BodyStat`).
    pending: BodyStat,
}

/// Lattice Boltzmann state and parameters.
pub struct Solver {
    cfg: Config,
    nx: usize,
    ny: usize,
    nz: usize,
    f: Vec<f64>,
    f2: Vec<f64>,
    /// Per cell `[rho, ux, uy, uz]` of the last step (velocity includes half the body force).
    mac: Vec<[f64; 4]>,
    kind: Vec<u8>,
    solid: Vec<bool>,
    porosity: Option<Vec<f64>>,
    /// Per-cell Guo force density (lattice units); replaces `body_force` on every cell when set.
    force_field: Option<Vec<[f64; 3]>>,
    dirty: bool,
    stats: Vec<PlaneStat>,
    prev_u: Vec<[f64; 3]>,
    /// Torque reference point, lattice coordinates (cell centres are integer coordinates).
    pub torque_center: [f64; 3],
    steps: u64,
    reflect: [[usize; Q]; 8],
    sponge: Option<Sponge>,
    /// Per cell, the time-averaged velocity the absorbing layer relaxes toward (empty unless
    /// the layer relaxes the velocity).
    mean: Vec<[f64; 3]>,
    links: Vec<(u64, f64)>,
    bodies: Vec<BodySlot>,
    /// Per cell: 0, or 1 + the index of the body covering it (empty while there is no body).
    owner: Vec<u16>,
    mlinks: Vec<MovingLink>,
    body_stats: Vec<BodyStat>,
    refill: Refill,
    /// Per cell: index into `psm`, or `NO_PSM` (empty while there is no PSM body).
    psm_index: Vec<u32>,
    /// Partially saturated cells of the current step, in cell order.
    psm: Vec<PsmCell>,
}

/// Read-only view used by the parallel pass.
struct Pass<'a> {
    nx: usize,
    ny: usize,
    nz: usize,
    src: &'a [f64],
    kind: &'a [u8],
    porosity: Option<&'a [f64]>,
    force_field: Option<&'a [[f64; 3]]>,
    faces: &'a [Face; 6],
    periodic: [bool; 3],
    parabolic: [[bool; 3]; 6],
    xm: &'a [usize],
    xp: &'a [usize],
    ym: &'a [usize],
    yp: &'a [usize],
    zm: &'a [usize],
    zp: &'a [usize],
    reflect: &'a [[usize; Q]; 8],
    center: [f64; 3],
    col: Col,
    sponge: Option<Sponge>,
    links: &'a [(u64, f64)],
    mlinks: &'a [MovingLink],
    psm_index: &'a [u32],
    psm: &'a [PsmCell],
}

#[derive(Clone, Copy)]
struct Col {
    tau: f64,
    regularized: bool,
    smag: Option<f64>,
    force: [f64; 3],
    has_force: bool,
}

fn priority(f: &Face) -> u8 {
    match f {
        Face::Wall { .. } => 0,
        Face::Velocity { .. } => 1,
        Face::Pressure { .. } => 2,
        Face::Slip => 3,
        Face::Periodic => 4,
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl<'a> Pass<'a> {
    #[inline(always)]
    fn sidx(&self, q: usize, x: usize, y: usize, z: usize) -> usize {
        ((z * Q + q) * self.ny + y) * self.nx + x
    }

    #[inline(always)]
    fn cell(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.ny + y) * self.nx + x
    }

    /// Population `q` arriving at a fluid cell next to a wall or a solid.
    #[allow(clippy::too_many_arguments)]
    fn pull_edge(
        &self,
        q: usize,
        x: usize,
        y: usize,
        z: usize,
        old: [f64; 4],
        stat: &mut PlaneStat,
        bstat: &mut [BodyStat],
    ) -> f64 {
        let c = C[q];
        let n = [self.nx as isize, self.ny as isize, self.nz as isize];
        let mut s = [
            x as isize - c[0] as isize,
            y as isize - c[1] as isize,
            z as isize - c[2] as isize,
        ];
        let mut face: Option<usize> = None;
        let mut crossed = 0usize;
        for a in 0..3 {
            if s[a] < 0 || s[a] >= n[a] {
                if self.periodic[a] {
                    s[a] = s[a].rem_euclid(n[a]);
                } else {
                    let fi = 2 * a + usize::from(s[a] >= n[a]);
                    crossed |= 1 << a;
                    if face.is_none_or(|g| priority(&self.faces[fi]) < priority(&self.faces[g])) {
                        face = Some(fi);
                    }
                }
            }
        }
        let back = self.src[self.sidx(OPP[q], x, y, z)];
        if let Some(fi) = face {
            let rho = old[0];
            return match self.faces[fi] {
                Face::Wall { velocity } => back + 6.0 * W[q] * rho * dot(CF[q], velocity),
                Face::Velocity { velocity, profile } => {
                    let mut v = velocity;
                    if profile == Profile::Parabolic {
                        let p = [x, y, z];
                        let dims = [self.nx, self.ny, self.nz];
                        let mut k = 1.0;
                        for b in 0..3 {
                            if self.parabolic[fi][b] {
                                let l = dims[b] as f64;
                                // At the link's wall crossing (x - c/2), not the cell centre: the
                                // difference between diagonal links carries the inlet shear.
                                let sb = p[b] as f64 + 0.5 - 0.5 * c[b] as f64;
                                k *= 4.0 * sb * (l - sb) / (l * l);
                            }
                        }
                        v = [v[0] * k, v[1] * k, v[2] * k];
                    }
                    back + 6.0 * W[q] * rho * dot(CF[q], v)
                }
                Face::Pressure { density } => {
                    let u = [old[1], old[2], old[3]];
                    let cu = dot(CF[q], u);
                    -back + 2.0 * W[q] * density * (1.0 + 4.5 * cu * cu - 1.5 * dot(u, u))
                }
                Face::Slip => {
                    // Specular reflection: the population left the cell shifted by the
                    // tangential part of c, moving toward the wall in the mirrored direction.
                    let mut t = [x as isize, y as isize, z as isize];
                    for a in 0..3 {
                        if crossed & (1 << a) == 0 {
                            t[a] -= c[a] as isize;
                            if t[a] < 0 || t[a] >= n[a] {
                                if self.periodic[a] {
                                    t[a] = t[a].rem_euclid(n[a]);
                                } else {
                                    return back;
                                }
                            }
                        }
                    }
                    let (tx, ty, tz) = (t[0] as usize, t[1] as usize, t[2] as usize);
                    if self.kind[self.cell(tx, ty, tz)] == SOLID {
                        return back;
                    }
                    self.src[self.sidx(self.reflect[crossed][q], tx, ty, tz)]
                }
                Face::Periodic => unreachable!(),
            };
        }
        let (sx, sy, sz) = (s[0] as usize, s[1] as usize, s[2] as usize);
        if self.kind[self.cell(sx, sy, sz)] == SOLID {
            if !self.mlinks.is_empty()
                && let Ok(k) = self
                    .mlinks
                    .binary_search_by_key(&((self.cell(x, y, z) * Q + q) as u64), |e| e.key)
            {
                return self.moving_link(q, x, y, z, back, old, &self.mlinks[k], bstat);
            }
            // Halfway bounce-back on a resting solid, or Bouzidi's linear interpolated
            // bounce-back when the wall distance of this link is known; momentum exchange
            // (Ladd 1994, Mei et al. 2002).
            let mut out = back;
            let mut qw = 0.5;
            if !self.links.is_empty()
                && let Ok(k) = self
                    .links
                    .binary_search_by_key(&((self.cell(x, y, z) * Q + q) as u64), |e| e.0)
            {
                qw = self.links[k].1;
                if qw < 0.5 {
                    if let Some((ax, ay, az)) = self.fluid_neighbour(x, y, z, c) {
                        out = 2.0 * qw * back
                            + (1.0 - 2.0 * qw) * self.src[self.sidx(OPP[q], ax, ay, az)];
                    } else {
                        qw = 0.5;
                    }
                } else {
                    out = back / (2.0 * qw)
                        + (2.0 * qw - 1.0) / (2.0 * qw) * self.src[self.sidx(q, x, y, z)];
                }
            }
            let sum = back + out;
            let fl = [-sum * CF[q][0], -sum * CF[q][1], -sum * CF[q][2]];
            let r = [
                x as f64 - qw * CF[q][0] - self.center[0],
                y as f64 - qw * CF[q][1] - self.center[1],
                z as f64 - qw * CF[q][2] - self.center[2],
            ];
            let t = cross(r, fl);
            for a in 0..3 {
                stat.force[a] += fl[a];
                stat.torque[a] += t[a];
            }
            return out;
        }
        self.src[self.sidx(q, sx, sy, sz)]
    }

    /// Interpolated bounce-back on a link into a moving body: Bouzidi, Firdaouss and Lallemand
    /// (2001) with the moving-wall term (Ladd 1994) for the wall velocity at the link's wall
    /// point, and the Galilean-invariant momentum exchange of Wen et al. (2014).
    #[allow(clippy::too_many_arguments)]
    fn moving_link(
        &self,
        q: usize,
        x: usize,
        y: usize,
        z: usize,
        back: f64,
        old: [f64; 4],
        l: &MovingLink,
        bstat: &mut [BodyStat],
    ) -> f64 {
        let c = CF[q];
        let m = 6.0 * W[q] * old[0] * dot(c, l.u);
        let mut r = l.r;
        let out = if l.q < 0.5 {
            match self.fluid_neighbour(x, y, z, C[q]) {
                Some((ax, ay, az)) => {
                    2.0 * l.q * back
                        + (1.0 - 2.0 * l.q) * self.src[self.sidx(OPP[q], ax, ay, az)]
                        + m
                }
                None => {
                    // No second fluid node: halfway, the wall half a cell out.
                    for a in 0..3 {
                        r[a] += (l.q - 0.5) * c[a];
                    }
                    back + m
                }
            }
        } else {
            // Same expressions as the static rule, so a body at rest matches it bit for bit.
            back / (2.0 * l.q)
                + (2.0 * l.q - 1.0) / (2.0 * l.q) * self.src[self.sidx(q, x, y, z)]
                + m / (2.0 * l.q)
        };
        // Momentum given to the wall, measured in the wall's frame (Wen et al. 2014):
        // (c_in - u_w) f_in - (c_out - u_w) f_out with c_in = -c_q, f_in = back, c_out = c_q.
        let sum = back + out;
        let diff = back - out;
        let me = [-sum * c[0], -sum * c[1], -sum * c[2]];
        let gi = [
            me[0] - diff * l.u[0],
            me[1] - diff * l.u[1],
            me[2] - diff * l.u[2],
        ];
        let tg = cross(r, gi);
        let tm = cross(r, me);
        let s = &mut bstat[l.body as usize];
        for a in 0..3 {
            s[a] += gi[a];
            s[3 + a] += tg[a];
            s[6 + a] += me[a];
            s[9 + a] += tm[a];
        }
        out
    }

    /// The fluid cell at `x + c` (periodic wrap), if any.
    fn fluid_neighbour(
        &self,
        x: usize,
        y: usize,
        z: usize,
        c: [i32; 3],
    ) -> Option<(usize, usize, usize)> {
        let n = [self.nx as isize, self.ny as isize, self.nz as isize];
        let mut p = [
            x as isize + c[0] as isize,
            y as isize + c[1] as isize,
            z as isize + c[2] as isize,
        ];
        for a in 0..3 {
            if p[a] < 0 || p[a] >= n[a] {
                if !self.periodic[a] {
                    return None;
                }
                p[a] = p[a].rem_euclid(n[a]);
            }
        }
        let (a, b, d) = (p[0] as usize, p[1] as usize, p[2] as usize);
        (self.kind[self.cell(a, b, d)] != SOLID).then_some((a, b, d))
    }

    /// Cells to the nearest pressure face and that face's density.
    fn outlet_distance(&self, x: usize, y: usize, z: usize) -> (usize, f64) {
        let p = [x, y, z];
        let n = [self.nx, self.ny, self.nz];
        let mut d = (usize::MAX, 1.0);
        for fi in 0..6 {
            if let Face::Pressure { density } = self.faces[fi] {
                let a = fi / 2;
                let v = if fi % 2 == 0 { p[a] } else { n[a] - 1 - p[a] };
                if v < d.0 {
                    d = (v, density);
                }
            }
        }
        d
    }

    fn plane(
        &self,
        z: usize,
        dst: &mut [f64],
        mac: &mut [[f64; 4]],
        mean: &mut [[f64; 3]],
        stat: &mut PlaneStat,
        bstat: &mut [BodyStat],
    ) {
        *stat = PlaneStat::default();
        for b in bstat.iter_mut() {
            *b = [0.0; 12];
        }
        let (nx, ny) = (self.nx, self.ny);
        let nxny = nx * ny;
        let zs = [z, self.zm[z], self.zp[z]];
        let sel = |v: i32| match v {
            0 => 0usize,
            1 => 1,
            _ => 2,
        };
        for y in 0..ny {
            let ys = [y, self.ym[y], self.yp[y]];
            // Start of the source row of each direction (only valid for bulk cells).
            let mut row = [0usize; Q];
            for q in 0..Q {
                let cq = C[q];
                row[q] = ((zs[sel(cq[2])] * Q + q) * ny + ys[sel(cq[1])]) * nx;
            }
            for x in 0..nx {
                let c = y * nx + x;
                let cell = z * nxny + c;
                let k = self.kind[cell];
                if k == SOLID {
                    mac[c] = [1.0, 0.0, 0.0, 0.0];
                    for q in 0..Q {
                        dst[q * nxny + c] = W[q];
                    }
                    continue;
                }
                let mut f = [0.0; Q];
                if k == BULK {
                    if x > 0 && x + 1 < nx {
                        for q in 0..Q {
                            f[q] = self.src[row[q] + (x as isize - C[q][0] as isize) as usize];
                        }
                    } else {
                        let xs = [x, self.xm[x], self.xp[x]];
                        for q in 0..Q {
                            f[q] = self.src[row[q] + xs[sel(C[q][0])]];
                        }
                    }
                } else {
                    let old = mac[c];
                    for q in 0..Q {
                        f[q] = self.pull_edge(q, x, y, z, old, stat, bstat);
                    }
                }
                let pre = f;
                let (rho, u) = match self.force_field {
                    Some(ff) => {
                        let g = ff[cell];
                        let col = Col {
                            force: g,
                            has_force: g != [0.0; 3],
                            ..self.col
                        };
                        collide(&mut f, &col)
                    }
                    None => collide(&mut f, &self.col),
                };
                if let Some(sp) = self.sponge {
                    // Absorbing layer in front of pressure faces (Xu and Sagaut 2013):
                    // f += sigma(d) (f_eq(rho_t, u_t) - f_eq(rho, u)), with rho_t the face's
                    // density and u_t the cell's velocity averaged in time by an exponential
                    // filter (as in selective frequency damping, Akervik et al. 2006), so the
                    // waves and eddies are damped and the mean outflow passes. Without the
                    // filter u_t = u and only the density relaxes.
                    let (d, rho_t) = self.outlet_distance(x, y, z);
                    if d < sp.cells {
                        let xi = 1.0 - d as f64 / sp.cells as f64;
                        let s = sp.strength * xi * xi;
                        let ut = if sp.alpha > 0.0 {
                            let m = &mut mean[c];
                            let t = *m;
                            for a in 0..3 {
                                m[a] += sp.alpha * (u[a] - t[a]);
                            }
                            t
                        } else {
                            u
                        };
                        let mut et = [0.0; Q];
                        let mut e = [0.0; Q];
                        equilibrium(rho_t, ut, &mut et);
                        equilibrium(rho, u, &mut e);
                        for q in 0..Q {
                            f[q] += s * (et[q] - e[q]);
                        }
                    }
                }
                if !self.psm_index.is_empty() && self.psm_index[cell] != NO_PSM {
                    // Partially saturated cell (Noble and Torczynski 1998): the fluid
                    // collision weighted by 1 - B plus the solid collision weighted by B,
                    // f = (1 - B) f_fluid + B f_s, with the solid state the bounce-back of the
                    // non-equilibrium around the body velocity,
                    // f_s,i = f_eq,i(rho, u_s) + k (f_opp(i) - f_eq,opp(i)(rho, u)),
                    // k = 1 - PSM_DAMP B.
                    let p = &self.psm[self.psm_index[cell] as usize];
                    let mut ef = [0.0; Q];
                    let mut es = [0.0; Q];
                    equilibrium(rho, u, &mut ef);
                    equilibrium(rho, p.u, &mut es);
                    let b = p.b;
                    // Bounced non-equilibrium, damped by PSM_DAMP B per step (see there).
                    let keep = 1.0 - PSM_DAMP * b;
                    let mut dm = [0.0; 3];
                    for q in 0..Q {
                        // Deep inside the body the cell is set to the equilibrium at the body
                        // velocity (same mass and momentum as the solid operator with B = 1).
                        let fs = if p.deep {
                            es[q]
                        } else {
                            es[q] + keep * (pre[OPP[q]] - ef[OPP[q]])
                        };
                        // Momentum the solid term gives the fluid: B (f_s - f_pre).
                        let d = b * (fs - pre[q]);
                        for a in 0..3 {
                            dm[a] += d * CF[q][a];
                        }
                        f[q] = (1.0 - b) * f[q] + b * fs;
                    }
                    let fl = [-dm[0], -dm[1], -dm[2]];
                    let t = cross(p.r, fl);
                    let s = &mut bstat[p.body as usize];
                    for a in 0..3 {
                        s[a] += fl[a];
                        s[3 + a] += t[a];
                        s[6 + a] += fl[a];
                        s[9 + a] += t[a];
                    }
                }
                if let Some(por) = self.porosity {
                    let ns = por[cell];
                    if ns > 0.0 {
                        // Partial bounce-back (Walsh, Burwinkle and Saar 2009).
                        let mut dm = [0.0; 3];
                        for q in 0..Q {
                            let out = (1.0 - ns) * f[q] + ns * pre[OPP[q]];
                            let d = out - f[q];
                            for a in 0..3 {
                                dm[a] += d * CF[q][a];
                            }
                            f[q] = out;
                        }
                        let fl = [-dm[0], -dm[1], -dm[2]];
                        let r = [
                            x as f64 - self.center[0],
                            y as f64 - self.center[1],
                            z as f64 - self.center[2],
                        ];
                        let t = cross(r, fl);
                        for a in 0..3 {
                            stat.force[a] += fl[a];
                            stat.torque[a] += t[a];
                        }
                    }
                }
                for q in 0..Q {
                    dst[q * nxny + c] = f[q];
                }
                mac[c] = [rho, u[0], u[1], u[2]];
            }
        }
    }
}

#[inline(always)]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Collides one cell in place; returns density and velocity (with half the force).
#[inline(always)]
fn collide(f: &mut [f64; Q], p: &Col) -> (f64, [f64; 3]) {
    let mut rho = 0.0;
    let mut j = [0.0; 3];
    for q in 0..Q {
        rho += f[q];
        j[0] += f[q] * CF[q][0];
        j[1] += f[q] * CF[q][1];
        j[2] += f[q] * CF[q][2];
    }
    let inv = 1.0 / rho;
    let fo = p.force;
    let u = [
        (j[0] + 0.5 * fo[0]) * inv,
        (j[1] + 0.5 * fo[1]) * inv,
        (j[2] + 0.5 * fo[2]) * inv,
    ];
    let mut feq = [0.0; Q];
    equilibrium(rho, u, &mut feq);
    let need_pi = p.regularized || p.smag.is_some();
    let mut pi = [0.0; 6]; // xx yy zz xy xz yz
    if need_pi {
        for q in 0..Q {
            let d = f[q] - feq[q];
            let c = CF[q];
            pi[0] += d * c[0] * c[0];
            pi[1] += d * c[1] * c[1];
            pi[2] += d * c[2] * c[2];
            pi[3] += d * c[0] * c[1];
            pi[4] += d * c[0] * c[2];
            pi[5] += d * c[1] * c[2];
        }
    }
    let mut tau = p.tau;
    if let Some(cs) = p.smag {
        // Smagorinsky through the local non-equilibrium stress (Hou et al. 1996): with
        // nu_t = (Cs dx)^2 |S| and |S| from Pi_neq, tau solves a quadratic.
        let mut s = pi;
        if p.has_force {
            // Chapman-Enskog estimate of Pi^(1) with Guo forcing adds (F u + u F) / 2.
            s[0] += fo[0] * u[0];
            s[1] += fo[1] * u[1];
            s[2] += fo[2] * u[2];
            s[3] += 0.5 * (fo[0] * u[1] + fo[1] * u[0]);
            s[4] += 0.5 * (fo[0] * u[2] + fo[2] * u[0]);
            s[5] += 0.5 * (fo[1] * u[2] + fo[2] * u[1]);
        }
        let qn = (s[0] * s[0]
            + s[1] * s[1]
            + s[2] * s[2]
            + 2.0 * (s[3] * s[3] + s[4] * s[4] + s[5] * s[5]))
            .sqrt();
        tau = 0.5
            * (p.tau
                + (p.tau * p.tau + 18.0 * std::f64::consts::SQRT_2 * cs * cs * qn * inv).sqrt());
    }
    let omega = 1.0 / tau;
    let mut src = [0.0; Q];
    if p.has_force {
        let k = 1.0 - 0.5 * omega;
        for q in 0..Q {
            let c = CF[q];
            let cu = dot(c, u);
            let a = [
                3.0 * (c[0] - u[0]) + 9.0 * cu * c[0],
                3.0 * (c[1] - u[1]) + 9.0 * cu * c[1],
                3.0 * (c[2] - u[2]) + 9.0 * cu * c[2],
            ];
            src[q] = k * W[q] * dot(a, fo);
        }
    }
    if p.regularized {
        let tr = (pi[0] + pi[1] + pi[2]) * CS2;
        let keep = 1.0 - omega;
        // With Guo forcing u carries half the force, so the pre-collision state has a first-order
        // non-equilibrium moment j - rho u = -F/2; it is kept and relaxed like in BGK, otherwise
        // the projection drops part of the force (12.5 % at tau = 0.8).
        let m1 = [-0.5 * fo[0], -0.5 * fo[1], -0.5 * fo[2]];
        for q in 0..Q {
            let c = CF[q];
            let qp = c[0] * c[0] * pi[0]
                + c[1] * c[1] * pi[1]
                + c[2] * c[2] * pi[2]
                + 2.0 * (c[0] * c[1] * pi[3] + c[0] * c[2] * pi[4] + c[1] * c[2] * pi[5])
                - tr;
            f[q] = feq[q] + keep * W[q] * (4.5 * qp + 3.0 * dot(c, m1)) + src[q];
        }
    } else {
        for q in 0..Q {
            f[q] += -omega * (f[q] - feq[q]) + src[q];
        }
    }
    (rho, u)
}

fn wrap_tables(n: usize) -> (Vec<usize>, Vec<usize>) {
    let m = (0..n).map(|i| if i == 0 { n - 1 } else { i - 1 }).collect();
    let p = (0..n).map(|i| if i + 1 == n { 0 } else { i + 1 }).collect();
    (m, p)
}

impl Solver {
    /// A solver at rest (density 1, velocity 0), every cell fluid.
    pub fn new(cfg: Config) -> Result<Solver, EngineError> {
        let [nx, ny, nz] = cfg.dims;
        if nx == 0 || ny == 0 || nz == 0 {
            return Err(EngineError::new(
                "bad_grid",
                "every dimension needs at least one cell",
            ));
        }
        let n = nx
            .checked_mul(ny)
            .and_then(|v| v.checked_mul(nz))
            .ok_or_else(|| EngineError::new("too_large", "grid too large"))?;
        if n > 200_000_000 {
            return Err(EngineError::new(
                "too_large",
                format!("{n} cells is more than the 200M limit"),
            ));
        }
        if !(cfg.tau > 0.5 && cfg.tau.is_finite()) {
            return Err(EngineError::new(
                "unstable",
                format!("tau {} must be above 0.5", cfg.tau),
            ));
        }
        for a in 0..3 {
            let (lo, hi) = (cfg.faces[2 * a], cfg.faces[2 * a + 1]);
            if (lo == Face::Periodic) != (hi == Face::Periodic) {
                return Err(EngineError::new(
                    "bad_boundary",
                    format!("axis {a}: periodic faces come in pairs"),
                ));
            }
        }
        if let Some(c) = cfg.smagorinsky
            && !(0.0..=0.5).contains(&c)
        {
            return Err(EngineError::new(
                "bad_parameter",
                "smagorinsky constant must be in [0, 0.5]",
            ));
        }
        let mut reflect = [[0usize; Q]; 8];
        for (mask, row) in reflect.iter_mut().enumerate() {
            for q in 0..Q {
                let mut c = C[q];
                for (a, ca) in c.iter_mut().enumerate() {
                    if mask & (1 << a) != 0 {
                        *ca = -*ca;
                    }
                }
                row[q] = (0..Q).find(|&r| C[r] == c).unwrap_or(q);
            }
        }
        let mut s = Solver {
            nx,
            ny,
            nz,
            f: vec![0.0; n * Q],
            f2: vec![0.0; n * Q],
            mac: vec![[1.0, 0.0, 0.0, 0.0]; n],
            kind: vec![BULK; n],
            solid: vec![false; n],
            porosity: None,
            force_field: None,
            dirty: true,
            stats: vec![PlaneStat::default(); nz],
            prev_u: Vec::new(),
            torque_center: [0.0; 3],
            steps: 0,
            reflect,
            sponge: None,
            mean: Vec::new(),
            links: Vec::new(),
            bodies: Vec::new(),
            owner: Vec::new(),
            mlinks: Vec::new(),
            body_stats: vec![[0.0; 12]; nz],
            refill: Refill::default(),
            psm_index: Vec::new(),
            psm: Vec::new(),
            cfg,
        };
        s.init(|_, _, _| (1.0, [0.0; 3]));
        Ok(s)
    }

    /// The set-up.
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    /// Cells along x, y, z.
    pub fn dims(&self) -> [usize; 3] {
        [self.nx, self.ny, self.nz]
    }
    /// Steps run so far.
    pub fn steps(&self) -> u64 {
        self.steps
    }
    /// Kinematic viscosity of the molecular part, lattice units.
    pub fn viscosity(&self) -> f64 {
        (self.cfg.tau - 0.5) * CS2
    }

    /// Linear cell index `(z * ny + y) * nx + x`.
    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.ny + y) * self.nx + x
    }

    /// Changes the uniform body force (lattice units). Ignored while a force field is set.
    pub fn set_body_force(&mut self, g: [f64; 3]) {
        self.cfg.body_force = g;
    }

    /// Per-cell body force density, lattice units, cell index order (length `nx * ny * nz`).
    /// Each cell gets Guo forcing (Guo, Zheng and Shi 2002) with its own `F`, exactly as the
    /// uniform [`Config::body_force`] does for every cell, so a field of identical values gives
    /// the same flow. The field replaces the uniform body force on every cell while it is set
    /// (add the uniform part into the field to keep both); an empty vector removes it. Used for
    /// actuator disks: a rotor's thrust and torque spread as forces on a disk of voxels.
    ///
    /// # Panics
    /// When a non-empty field does not have one value per cell.
    pub fn set_force_field(&mut self, f: Vec<[f64; 3]>) {
        if f.is_empty() {
            self.force_field = None;
            return;
        }
        assert_eq!(
            f.len(),
            self.solid.len(),
            "force field has {} cells, grid has {}",
            f.len(),
            self.solid.len()
        );
        self.force_field = Some(f);
    }

    /// The per-cell force field, if set.
    pub fn force_field(&self) -> Option<&[[f64; 3]]> {
        self.force_field.as_deref()
    }

    /// Changes a face condition (the periodic pairing must stay as built).
    pub fn set_face(&mut self, i: usize, face: Face) -> Result<(), EngineError> {
        if (face == Face::Periodic) != (self.cfg.faces[i] == Face::Periodic) {
            return Err(EngineError::new(
                "bad_boundary",
                "a face cannot switch to or from periodic",
            ));
        }
        self.cfg.faces[i] = face;
        if let Some(sp) = self.sponge
            && sp.alpha > 0.0
            && self.mean.is_empty()
        {
            self.set_absorbing_layer(sp.cells, sp.strength, Some(1.0 / sp.alpha));
        }
        Ok(())
    }

    /// Density sponge of `cells` cells in front of every pressure outlet, relaxation rate up to
    /// `strength` per step (quadratic ramp, 0.02 to 0.1 typical). It damps the acoustic waves that
    /// a velocity inlet and a pressure outlet otherwise reflect back and forth for thousands of
    /// steps at low viscosity; `cells = 0` turns it off.
    pub fn set_sponge(&mut self, cells: usize, strength: f64) {
        self.set_absorbing_layer(cells, strength, None);
    }

    /// Absorbing layer of `cells` cells in front of every pressure face (outlets and far
    /// field): after the collision, `f += sigma(d) (f_eq(rho_t, u_t) - f_eq(rho, u))` with
    /// `sigma = strength (1 - d / cells)^2` at `d` cells from the face (Xu and Sagaut 2013),
    /// `rho_t` that face's density and `u_t` the cell's velocity low-pass filtered in time,
    /// `u_t += (u - u_t) / filter_steps` every step (the target of selective frequency damping,
    /// Akervik et al. 2006). Waves and eddies faster than the filter are absorbed, the mean
    /// outflow passes. `filter_steps = None` relaxes the density only ([`Solver::set_sponge`]);
    /// `cells = 0` turns the layer off. The average starts from the current velocity field and
    /// restarts with [`Solver::init`].
    pub fn set_absorbing_layer(&mut self, cells: usize, strength: f64, filter_steps: Option<f64>) {
        let alpha = filter_steps.filter(|t| *t >= 1.0).map_or(0.0, |t| 1.0 / t);
        self.sponge = (cells > 0 && strength > 0.0).then_some(Sponge {
            cells,
            strength: strength.min(1.0),
            alpha,
        });
        let has_face = self.cfg.faces.iter().any(|f| matches!(f, Face::Pressure { .. }));
        if self.sponge.is_some() && alpha > 0.0 && has_face {
            if self.mean.is_empty() {
                self.mean = self.mac.iter().map(|m| [m[1], m[2], m[3]]).collect();
            }
        } else {
            self.mean = Vec::new();
        }
    }

    /// The absorbing layer in use.
    pub fn sponge(&self) -> Option<Sponge> {
        self.sponge
    }

    /// The time-averaged velocity field of the absorbing layer (empty without velocity
    /// relaxation; only cells inside the layer are kept up to date).
    pub fn sponge_mean(&self) -> &[[f64; 3]] {
        &self.mean
    }

    /// Wall distances for interpolated bounce-back (Bouzidi, Firdaouss and Lallemand 2001).
    /// For every link from a fluid cell centre `p` (cell coordinates) toward a solid voxel along
    /// `d = -c_q`, `dist(p, d)` returns the fraction `t` in (0, 1] at which the wall is crossed
    /// (`p + t d`), or `None` to keep halfway bounce-back (`t = 1/2`). Call after the solid mask
    /// is final; changing the mask clears the distances.
    pub fn set_wall_distance(&mut self, dist: impl Fn([f64; 3], [f64; 3]) -> Option<f64>) {
        if self.dirty {
            self.classify();
        }
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        let periodic = [
            self.cfg.faces[0] == Face::Periodic,
            self.cfg.faces[2] == Face::Periodic,
            self.cfg.faces[4] == Face::Periodic,
        ];
        let mut links = Vec::new();
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = self.index(x, y, z);
                    if self.kind[i] != EDGE {
                        continue;
                    }
                    'q: for q in 1..Q {
                        let c = C[q];
                        let n = [nx as isize, ny as isize, nz as isize];
                        let mut p = [
                            x as isize - c[0] as isize,
                            y as isize - c[1] as isize,
                            z as isize - c[2] as isize,
                        ];
                        for a in 0..3 {
                            if p[a] < 0 || p[a] >= n[a] {
                                if !periodic[a] {
                                    continue 'q;
                                }
                                p[a] = p[a].rem_euclid(n[a]);
                            }
                        }
                        if !self.solid[self.index(p[0] as usize, p[1] as usize, p[2] as usize)] {
                            continue;
                        }
                        let d = [-CF[q][0], -CF[q][1], -CF[q][2]];
                        if let Some(t) = dist([x as f64, y as f64, z as f64], d)
                            && t.is_finite()
                        {
                            links.push(((i * Q + q) as u64, t.clamp(1e-3, 1.0)));
                        }
                    }
                }
            }
        }
        self.links = links;
    }

    /// Marks one voxel solid or fluid.
    pub fn set_solid(&mut self, x: usize, y: usize, z: usize, solid: bool) {
        let i = self.index(x, y, z);
        self.solid[i] = solid;
        self.dirty = true;
        self.links.clear();
    }

    /// Replaces the solid mask (length `nx * ny * nz`, cell index order).
    pub fn set_solid_mask(&mut self, mask: &[bool]) -> Result<(), EngineError> {
        if mask.len() != self.solid.len() {
            return Err(EngineError::new(
                "bad_mask",
                format!(
                    "mask has {} cells, grid has {}",
                    mask.len(),
                    self.solid.len()
                ),
            ));
        }
        self.solid.copy_from_slice(mask);
        self.dirty = true;
        self.links.clear();
        Ok(())
    }

    /// Solid mask.
    pub fn solid_mask(&self) -> &[bool] {
        &self.solid
    }

    /// Partial bounce-back fraction `n_s` per cell in [0, 1] (0 fluid, 1 fully reflecting),
    /// applied on fluid cells. See [`crate::porosity_from_design`] for the mapping from a
    /// topology optimisation density.
    pub fn set_porosity(&mut self, ns: Option<Vec<f64>>) -> Result<(), EngineError> {
        if let Some(v) = &ns {
            if v.len() != self.solid.len() {
                return Err(EngineError::new(
                    "bad_mask",
                    "porosity field has the wrong length",
                ));
            }
            if v.iter().any(|x| !(0.0..=1.0).contains(x)) {
                return Err(EngineError::new(
                    "bad_mask",
                    "porosity values must be in [0, 1]",
                ));
            }
        }
        self.porosity = ns;
        Ok(())
    }

    /// Sets every fluid cell to the equilibrium of `init(x, y, z) -> (rho, u)`.
    pub fn init(&mut self, init: impl Fn(usize, usize, usize) -> (f64, [f64; 3]) + Sync) {
        let (nx, ny) = (self.nx, self.ny);
        let nxny = nx * ny;
        self.f
            .par_chunks_mut(Q * nxny)
            .zip(self.mac.par_chunks_mut(nxny))
            .enumerate()
            .for_each(|(z, (fp, mp))| {
                let mut feq = [0.0; Q];
                for y in 0..ny {
                    for x in 0..nx {
                        let c = y * nx + x;
                        let (rho, u) = init(x, y, z);
                        equilibrium(rho, u, &mut feq);
                        for q in 0..Q {
                            fp[q * nxny + c] = feq[q];
                        }
                        mp[c] = [rho, u[0], u[1], u[2]];
                    }
                }
            });
        if !self.mean.is_empty() {
            self.mean = self.mac.iter().map(|m| [m[1], m[2], m[3]]).collect();
        }
    }

    fn periodic_axes(&self) -> [bool; 3] {
        [
            self.cfg.faces[0] == Face::Periodic,
            self.cfg.faces[2] == Face::Periodic,
            self.cfg.faces[4] == Face::Periodic,
        ]
    }

    fn classify(&mut self) {
        let (nx, ny) = (self.nx, self.ny);
        let dims = [self.nx, self.ny, self.nz];
        let periodic = self.periodic_axes();
        let solid = &self.solid;
        let owner = &self.owner;
        self.kind
            .par_chunks_mut(nx * ny)
            .enumerate()
            .for_each(|(z, kp)| {
                for y in 0..ny {
                    for x in 0..nx {
                        kp[y * nx + x] = kind_at(solid, owner, dims, periodic, x, y, z);
                    }
                }
            });
        self.dirty = false;
    }

    /// One time step.
    pub fn step(&mut self) {
        if self.dirty {
            self.classify();
        }
        if !self.bodies.is_empty() {
            self.update_bodies();
        }
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        let (xm, xp) = wrap_tables(nx);
        let (ym, yp) = wrap_tables(ny);
        let (zm, zp) = wrap_tables(nz);
        let faces = self.cfg.faces;
        let periodic = [
            faces[0] == Face::Periodic,
            faces[2] == Face::Periodic,
            faces[4] == Face::Periodic,
        ];
        let mut parabolic = [[false; 3]; 6];
        for (fi, row) in parabolic.iter_mut().enumerate() {
            for (b, v) in row.iter_mut().enumerate() {
                *v = b != fi / 2 && !periodic[b];
            }
        }
        let g = self.cfg.body_force;
        let pass = Pass {
            nx,
            ny,
            nz,
            src: &self.f,
            kind: &self.kind,
            porosity: self.porosity.as_deref(),
            force_field: self.force_field.as_deref(),
            faces: &faces,
            periodic,
            parabolic,
            xm: &xm,
            xp: &xp,
            ym: &ym,
            yp: &yp,
            zm: &zm,
            zp: &zp,
            reflect: &self.reflect,
            center: self.torque_center,
            col: Col {
                tau: self.cfg.tau,
                regularized: self.cfg.collision == Collision::Regularized,
                smag: self.cfg.smagorinsky.filter(|c| *c > 0.0),
                force: g,
                has_force: g != [0.0; 3],
            },
            sponge: self.sponge,
            links: &self.links,
            mlinks: &self.mlinks,
            psm_index: &self.psm_index,
            psm: &self.psm,
        };
        let nxny = nx * ny;
        let nb = self.bodies.len().max(1);
        let means: Vec<&mut [[f64; 3]]> = if self.mean.is_empty() {
            (0..nz).map(|_| &mut [][..]).collect()
        } else {
            self.mean.chunks_mut(nxny).collect()
        };
        self.f2
            .par_chunks_mut(Q * nxny)
            .zip(self.mac.par_chunks_mut(nxny))
            .zip(means.into_par_iter())
            .zip(self.stats.par_iter_mut())
            .zip(self.body_stats.par_chunks_mut(nb))
            .enumerate()
            .for_each(|(z, ((((dst, mac), mean), stat), bstat))| {
                pass.plane(z, dst, mac, mean, stat, bstat);
            });
        std::mem::swap(&mut self.f, &mut self.f2);
        self.steps += 1;
        if !self.bodies.is_empty() {
            for (b, slot) in self.bodies.iter_mut().enumerate() {
                let mut links = [0.0; 12];
                for z in 0..self.nz {
                    let p = &self.body_stats[z * nb + b];
                    for k in 0..12 {
                        links[k] += p[k];
                    }
                }
                let mut t = links;
                for k in 6..12 {
                    t[k] += slot.pending[k];
                }
                let l = &mut slot.load;
                l.force = [t[0], t[1], t[2]];
                l.torque = [t[3], t[4], t[5]];
                l.exchange_force = [t[6], t[7], t[8]];
                l.exchange_torque = [t[9], t[10], t[11]];
            }
        }
    }

    /// Runs `n` steps.
    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }

    /// Runs until [`Solver::relative_change`] measured every `every` steps falls under `tol`,
    /// or `max` steps. Returns `(steps run, converged)`.
    pub fn run_to_steady(&mut self, max: u64, every: u64, tol: f64) -> (u64, bool) {
        let every = every.max(1);
        self.relative_change();
        let mut done = 0;
        while done < max {
            let k = every.min(max - done);
            self.run(k);
            done += k;
            let r = self.relative_change();
            if !r.is_finite() {
                return (done, false);
            }
            if r < tol {
                return (done, true);
            }
        }
        (done, false)
    }

    /// Relative L2 change of the velocity field since the previous call
    /// (`|u - u_prev| / |u|`, fluid cells); 1 on the first call.
    pub fn relative_change(&mut self) -> f64 {
        let first = self.prev_u.len() != self.mac.len();
        if first {
            self.prev_u = vec![[0.0; 3]; self.mac.len()];
        }
        let nxny = self.nx * self.ny;
        let sums: Vec<(f64, f64)> = self
            .mac
            .par_chunks(nxny)
            .zip(self.prev_u.par_chunks_mut(nxny))
            .map(|(m, p)| {
                let (mut d, mut s) = (0.0, 0.0);
                for (mi, pi) in m.iter().zip(p.iter_mut()) {
                    let u = [mi[1], mi[2], mi[3]];
                    for a in 0..3 {
                        d += (u[a] - pi[a]) * (u[a] - pi[a]);
                        s += u[a] * u[a];
                    }
                    *pi = u;
                }
                (d, s)
            })
            .collect();
        let (d, s) = sums.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
        if first {
            return 1.0;
        }
        if s == 0.0 {
            return if d == 0.0 { 0.0 } else { f64::INFINITY };
        }
        (d / s).sqrt()
    }

    /// Density at a cell (last step).
    pub fn density(&self, x: usize, y: usize, z: usize) -> f64 {
        self.mac[self.index(x, y, z)][0]
    }
    /// Velocity at a cell (last step).
    pub fn velocity(&self, x: usize, y: usize, z: usize) -> [f64; 3] {
        let m = self.mac[self.index(x, y, z)];
        [m[1], m[2], m[3]]
    }
    /// Per cell `[rho, ux, uy, uz]`, cell index order.
    pub fn macroscopic(&self) -> &[[f64; 4]] {
        &self.mac
    }
    /// Raw populations (layout in the module doc), for determinism checks.
    pub fn populations(&self) -> &[f64] {
        &self.f
    }

    /// Force of the fluid on the solid voxels and porous cells in the last step (lattice units).
    pub fn force(&self) -> [f64; 3] {
        self.stats.iter().fold([0.0; 3], |a, s| {
            [a[0] + s.force[0], a[1] + s.force[1], a[2] + s.force[2]]
        })
    }
    /// Torque about `torque_center` of the same force (lattice units).
    pub fn torque(&self) -> [f64; 3] {
        self.stats.iter().fold([0.0; 3], |a, s| {
            [a[0] + s.torque[0], a[1] + s.torque[1], a[2] + s.torque[2]]
        })
    }

    /// Largest velocity magnitude over fluid cells (lattice units).
    pub fn max_velocity(&self) -> f64 {
        let nxny = self.nx * self.ny;
        let per: Vec<f64> = self
            .mac
            .par_chunks(nxny)
            .zip(self.kind.par_chunks(nxny))
            .map(|(m, k)| {
                m.iter()
                    .zip(k)
                    .filter(|(_, k)| **k != SOLID)
                    .map(|(m, _)| (m[1] * m[1] + m[2] * m[2] + m[3] * m[3]).sqrt())
                    .fold(0.0, f64::max)
            })
            .collect();
        per.into_iter().fold(0.0, f64::max)
    }

    /// Mean density over the fluid cells of the plane `index` normal to `axis`.
    pub fn plane_mean_density(&self, axis: usize, index: usize) -> f64 {
        let (mut s, mut n) = (0.0, 0usize);
        let d = self.dims();
        for z in 0..d[2] {
            for y in 0..d[1] {
                for x in 0..d[0] {
                    if [x, y, z][axis] != index {
                        continue;
                    }
                    let i = self.index(x, y, z);
                    if !self.is_solid_index(i) {
                        s += self.mac[i][0];
                        n += 1;
                    }
                }
            }
        }
        if n == 0 { 1.0 } else { s / n as f64 }
    }

    /// Velocity interpolated trilinearly at a point in cell coordinates (clamped to the grid).
    pub fn sample(&self, p: [f64; 3]) -> [f64; 4] {
        let d = self.dims();
        let mut i0 = [0usize; 3];
        let mut t = [0.0; 3];
        for a in 0..3 {
            let v = p[a].clamp(0.0, (d[a] - 1) as f64);
            let fl = v.floor().min((d[a].max(2) - 2) as f64).max(0.0);
            i0[a] = fl as usize;
            t[a] = if d[a] == 1 { 0.0 } else { v - fl };
        }
        let mut out = [0.0; 4];
        for corner in 0..8 {
            let mut w = 1.0;
            let mut c = [0usize; 3];
            for a in 0..3 {
                let hi = corner >> a & 1 == 1;
                c[a] = if hi { (i0[a] + 1).min(d[a] - 1) } else { i0[a] };
                w *= if hi { t[a] } else { 1.0 - t[a] };
            }
            if w == 0.0 {
                continue;
            }
            let m = self.mac[self.index(c[0], c[1], c[2])];
            for k in 0..4 {
                out[k] += w * m[k];
            }
        }
        out
    }
}

/// Kind of cell `(x, y, z)` from the static mask and the body owners.
fn kind_at(
    solid: &[bool],
    owner: &[u16],
    dims: [usize; 3],
    periodic: [bool; 3],
    x: usize,
    y: usize,
    z: usize,
) -> u8 {
    let [nx, ny, nz] = dims;
    let eff = |i: usize| solid[i] || (!owner.is_empty() && owner[i] != 0);
    if eff((z * ny + y) * nx + x) {
        return SOLID;
    }
    let n = [nx as isize, ny as isize, nz as isize];
    for c in C.iter().skip(1) {
        let p = [
            x as isize + c[0] as isize,
            y as isize + c[1] as isize,
            z as isize + c[2] as isize,
        ];
        let mut s = [0usize; 3];
        for a in 0..3 {
            let mut v = p[a];
            if v < 0 || v >= n[a] {
                if !periodic[a] {
                    return EDGE;
                }
                v = v.rem_euclid(n[a]);
            }
            s[a] = v as usize;
        }
        if eff((s[2] * ny + s[1]) * nx + s[0]) {
            return EDGE;
        }
    }
    BULK
}

/// Cell index of the unwrapped integer point `u`, wrapping periodic axes; `None` outside a
/// non-periodic face.
fn wrap_cell(dims: [usize; 3], periodic: [bool; 3], u: [i64; 3]) -> Option<usize> {
    let mut w = [0usize; 3];
    for a in 0..3 {
        let n = dims[a] as i64;
        let mut v = u[a];
        if v < 0 || v >= n {
            if !periodic[a] {
                return None;
            }
            v = v.rem_euclid(n);
        }
        w[a] = v as usize;
    }
    Some((w[2] * dims[1] + w[1]) * dims[0] + w[0])
}

fn coords(dims: [usize; 3], i: usize) -> (usize, usize, usize) {
    (i % dims[0], (i / dims[0]) % dims[1], i / (dims[0] * dims[1]))
}

fn f64x(u: [i64; 3]) -> [f64; 3] {
    [u[0] as f64, u[1] as f64, u[2] as f64]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Moving rigid bodies.
impl Solver {
    fn is_solid_index(&self, i: usize) -> bool {
        self.solid[i] || (!self.owner.is_empty() && self.owner[i] != 0)
    }

    /// Whether a cell is solid, static or covered by a body (as of the last step).
    pub fn is_solid(&self, x: usize, y: usize, z: usize) -> bool {
        self.is_solid_index(self.index(x, y, z))
    }

    /// Sweep box of a body at a pose: its world bounding box plus two cells, clamped to the
    /// domain on walled axes; on a periodic axis it may cross the faces (unwrapped
    /// coordinates) and is at most one period long, that period placed over the bounding box
    /// (not starting at its lower margin, which on a thin axis lies below the geometry).
    fn region_for(&self, body: &Body, st: &RigidState) -> Region {
        let n = [self.nx as i64, self.ny as i64, self.nz as i64];
        let periodic = self.periodic_axes();
        let mut r = Region {
            lo: [0; 3],
            hi: [n[0] - 1, n[1] - 1, n[2] - 1],
        };
        let Some((lo, hi)) = body.lattice_bounds() else {
            return r;
        };
        let mut wl = [f64::INFINITY; 3];
        let mut wh = [f64::NEG_INFINITY; 3];
        for corner in 0..8 {
            let b = [
                if corner & 1 == 0 { lo[0] } else { hi[0] },
                if corner & 2 == 0 { lo[1] } else { hi[1] },
                if corner & 4 == 0 { lo[2] } else { hi[2] },
            ];
            let x = st.to_world(b);
            for a in 0..3 {
                wl[a] = wl[a].min(x[a]);
                wh[a] = wh[a].max(x[a]);
            }
        }
        if wl.iter().chain(wh.iter()).any(|v| !v.is_finite()) {
            return r;
        }
        for a in 0..3 {
            let l = wl[a].floor() as i64 - 2;
            let h = wh[a].ceil() as i64 + 2;
            if periodic[a] {
                if h - l + 1 >= n[a] {
                    // One period is enough, but it must be the period where the geometry is:
                    // centred on the cell centres inside the bounding box when they fill a
                    // period (a thin box, or a body as long as the box), otherwise around them.
                    let (ci, cj) = (wl[a].ceil() as i64, wh[a].floor() as i64);
                    let span = cj - ci + 1;
                    r.lo[a] = if span >= n[a] {
                        ci + (span - n[a]) / 2
                    } else {
                        ci - (n[a] - span.max(0)) / 2
                    };
                    r.hi[a] = r.lo[a] + n[a] - 1;
                } else {
                    r.lo[a] = l;
                    r.hi[a] = h;
                }
            } else {
                r.lo[a] = l.max(0);
                r.hi[a] = h.min(n[a] - 1);
            }
        }
        r
    }

    fn inside(&self, body: &Body, st: &RigidState, reg: &Region) -> Vec<bool> {
        (0..reg.len())
            .into_par_iter()
            .map(|k| body.contains(st.to_body(f64x(reg.at(k)))))
            .collect()
    }

    /// Adds a moving rigid body; returns its index. The body is voxelized at once (at the pose
    /// of the coming step) without any momentum accounting: the fluid it covers simply goes.
    /// Static solids keep their cells; where bodies overlap, the lower index owns the cell.
    /// A body must be smaller than the box minus four cells along every periodic axis it is
    /// not invariant along.
    pub fn add_body(&mut self, body: Body) -> Result<usize, EngineError> {
        body.validate()?;
        if self.bodies.len() + 2 >= OLD as usize {
            return Err(EngineError::new("too_large", "too many bodies"));
        }
        if self.owner.is_empty() {
            self.owner = vec![0; self.solid.len()];
        }
        let b = self.bodies.len();
        let st = body.motion.state(self.steps as f64 + 0.5);
        let reg = self.region_for(&body, &st);
        if body.wall == WallModel::Psm {
            // Partially saturated: no cell is ever solid; the solid fractions are built at
            // the start of every step.
            if self.psm_index.is_empty() {
                self.psm_index = vec![NO_PSM; self.solid.len()];
            }
            self.bodies.push(BodySlot {
                body,
                state: st,
                region: reg,
                load: BodyLoad::default(),
                pending: [0.0; 12],
            });
            self.body_stats = vec![[0.0; 12]; self.nz * self.bodies.len()];
            return Ok(b);
        }
        let inside = self.inside(&body, &st, &reg);
        let dims = self.dims();
        let periodic = self.periodic_axes();
        for (k, &ins) in inside.iter().enumerate() {
            if !ins {
                continue;
            }
            if let Some(i) = wrap_cell(dims, periodic, reg.at(k))
                && !self.solid[i]
                && self.owner[i] == 0
            {
                self.owner[i] = (b + 1) as u16;
            }
        }
        self.bodies.push(BodySlot {
            body,
            state: st,
            region: reg,
            load: BodyLoad::default(),
            pending: [0.0; 12],
        });
        self.body_stats = vec![[0.0; 12]; self.nz * self.bodies.len()];
        self.dirty = true;
        Ok(b)
    }

    /// Refill scheme for the cells moving bodies uncover (default [`Refill::NonEquilibrium`]).
    pub fn set_refill(&mut self, r: Refill) {
        self.refill = r;
    }

    /// The refill scheme in use.
    pub fn refill(&self) -> Refill {
        self.refill
    }

    /// Number of bodies.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Body `i`.
    pub fn body(&self, i: usize) -> &Body {
        &self.bodies[i].body
    }

    /// Replaces the motion of body `i` from the next step on (the caller keeps the pose
    /// continuous; a jump covers and uncovers cells in one step).
    pub fn set_body_motion(
        &mut self,
        i: usize,
        motion: crate::motion::Motion,
    ) -> Result<(), EngineError> {
        motion.validate()?;
        self.bodies[i].body.motion = motion;
        Ok(())
    }

    /// Pose and velocity of body `i` used by the last step (mid-step time).
    pub fn body_state(&self, i: usize) -> RigidState {
        self.bodies[i].state
    }

    /// Loads on body `i` during the last step.
    pub fn body_load(&self, i: usize) -> BodyLoad {
        self.bodies[i].load
    }

    /// Torque of the fluid on body `i` about its own rotation axis (through its reference
    /// point), last step; `None` for a motion without an axis.
    pub fn body_axis_torque(&self, i: usize) -> Option<f64> {
        let s = &self.bodies[i];
        let a = s.body.motion.axis()?;
        let t = s.load.torque;
        Some(t[0] * a[0] + t[1] * a[1] + t[2] * a[2])
    }

    /// Total momentum `sum rho u` of the fluid cells (velocity with half the body force),
    /// summed per plane then in z order.
    pub fn fluid_momentum(&self) -> [f64; 3] {
        let nxny = self.nx * self.ny;
        let per: Vec<[f64; 3]> = (0..self.nz)
            .into_par_iter()
            .map(|z| {
                let mut m = [0.0; 3];
                for c in 0..nxny {
                    let i = z * nxny + c;
                    if self.is_solid_index(i) {
                        continue;
                    }
                    let v = self.mac[i];
                    for a in 0..3 {
                        m[a] += v[0] * v[a + 1];
                    }
                }
                m
            })
            .collect();
        per.iter().fold([0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]])
    }

    /// Post-collision populations of cell `i` (current buffer) minus the equilibrium of its last
    /// macroscopic state.
    fn non_equilibrium(&self, i: usize) -> [f64; Q] {
        let (x, y, z) = coords(self.dims(), i);
        let m = self.mac[i];
        let mut n = [0.0; Q];
        equilibrium(m[0], [m[1], m[2], m[3]], &mut n);
        for (q, v) in n.iter_mut().enumerate() {
            *v = self.f[((z * Q + q) * self.ny + y) * self.nx + x] - *v;
        }
        n
    }

    /// Momentum `sum c f` of the populations of cell `i` in the current buffer.
    fn cell_momentum(f: &[f64], dims: [usize; 3], i: usize) -> [f64; 3] {
        let (x, y, z) = coords(dims, i);
        let mut m = [0.0; 3];
        for q in 1..Q {
            let v = f[((z * Q + q) * dims[1] + y) * dims[0] + x];
            for a in 0..3 {
                m[a] += v * CF[q][a];
            }
        }
        m
    }

    /// Moves the bodies to the mid-step pose: new owners, covered and refilled cells (with their
    /// momentum), cell kinds around the changes, and the moving links.
    fn update_bodies(&mut self) {
        let t = self.steps as f64 + 0.5;
        let nb = self.bodies.len();
        let dims = self.dims();
        let periodic = self.periodic_axes();
        let states: Vec<RigidState> = self
            .bodies
            .iter()
            .map(|s| s.body.motion.state(t))
            .collect();
        let regions: Vec<Region> = (0..nb)
            .map(|b| self.region_for(&self.bodies[b].body, &states[b]))
            .collect();
        let psm_body: Vec<bool> = self
            .bodies
            .iter()
            .map(|s| s.body.wall == WallModel::Psm)
            .collect();
        let insides: Vec<Vec<bool>> = (0..nb)
            .map(|b| {
                if psm_body[b] {
                    Vec::new()
                } else {
                    self.inside(&self.bodies[b].body, &states[b], &regions[b])
                }
            })
            .collect();

        // 1. Flag the cells each body owned in the previous step.
        for b in 0..nb {
            if psm_body[b] {
                continue;
            }
            let reg = self.bodies[b].region;
            let tag = (b + 1) as u16;
            for k in 0..reg.len() {
                if let Some(i) = wrap_cell(dims, periodic, reg.at(k))
                    && self.owner[i] == tag
                {
                    self.owner[i] = tag | OLD;
                }
            }
        }

        // 2. New owners; a fluid cell taken over is covered and its momentum goes to the body.
        let mut pending = vec![[0.0f64; 12]; nb];
        let mut counts = vec![(0usize, 0usize); nb];
        let mut changed: Vec<usize> = Vec::new();
        for b in 0..nb {
            let reg = regions[b];
            let st = states[b];
            let tag = (b + 1) as u16;
            for (k, &ins) in insides[b].iter().enumerate() {
                if !ins {
                    continue;
                }
                let u = reg.at(k);
                let Some(i) = wrap_cell(dims, periodic, u) else {
                    continue;
                };
                if self.solid[i] {
                    continue;
                }
                let o = self.owner[i];
                if o == 0 {
                    let m = Solver::cell_momentum(&self.f, dims, i);
                    let tq = cross(sub(f64x(u), st.position), m);
                    let p = &mut pending[b];
                    for a in 0..3 {
                        p[6 + a] += m[a];
                        p[9 + a] += tq[a];
                    }
                    counts[b].0 += 1;
                    changed.push(i);
                    self.owner[i] = tag;
                } else if o & OLD != 0 {
                    self.owner[i] = tag;
                }
            }
        }

        // 3. Cells still flagged were uncovered.
        let mut fresh: Vec<(usize, usize, [i64; 3])> = Vec::new();
        for b in 0..nb {
            if psm_body[b] {
                continue;
            }
            let reg = self.bodies[b].region;
            let tag = (b + 1) as u16 | OLD;
            for k in 0..reg.len() {
                let u = reg.at(k);
                if let Some(i) = wrap_cell(dims, periodic, u)
                    && self.owner[i] == tag
                {
                    self.owner[i] = 0;
                    if !self.solid[i] {
                        fresh.push((i, b, u));
                    }
                }
            }
        }
        let mut fresh_ids: Vec<usize> = fresh.iter().map(|e| e.0).collect();
        fresh_ids.sort_unstable();
        // Old fluid: not solid, not owned, not refilled this step.
        let is_old_fluid = |owner: &[u16], j: usize| {
            !self.solid[j] && owner[j] == 0 && fresh_ids.binary_search(&j).is_err()
        };
        let mut fills: Vec<([f64; Q], f64)> = Vec::with_capacity(fresh.len());
        for &(i, b, u) in &fresh {
            // Equilibrium at the wall velocity of the body at the cell and the density of the
            // surrounding fluid (weighted mean over the neighbours that were fluid already),
            // as Lallemand and Luo (2003).
            let (x, y, z) = coords(dims, i);
            let (mut acc, mut wsum) = (0.0, 0.0);
            // Discrete wall normal, pointing from the solid to the fluid.
            let mut nrm = [0.0; 3];
            for q in 1..Q {
                let v = [
                    x as i64 + C[q][0] as i64,
                    y as i64 + C[q][1] as i64,
                    z as i64 + C[q][2] as i64,
                ];
                let Some(j) = wrap_cell(dims, periodic, v) else {
                    continue;
                };
                if self.is_solid_index(j) {
                    for a in 0..3 {
                        nrm[a] -= W[q] * CF[q][a];
                    }
                } else if is_old_fluid(&self.owner, j) {
                    acc += W[q] * self.mac[j][0];
                    wsum += W[q];
                }
            }
            let rho = if wsum > 0.0 { acc / wsum } else { 1.0 };
            let st = states[b];
            let uw = st.velocity_at(f64x(u));
            let mut fi = [0.0; Q];
            equilibrium(rho, uw, &mut fi);
            if self.refill == Refill::NonEquilibrium {
                // Plus the non-equilibrium part (post-collision populations minus their
                // equilibrium) extrapolated along the link closest to the wall normal: second
                // order, 2 n(x + c) - n(x + 2c), when both cells were fluid already, else the
                // first cell's own (Caiazzo 2008).
                let mut best: Option<(f64, usize)> = None;
                for q in 1..Q {
                    let v = [
                        x as i64 + C[q][0] as i64,
                        y as i64 + C[q][1] as i64,
                        z as i64 + C[q][2] as i64,
                    ];
                    let Some(j) = wrap_cell(dims, periodic, v) else {
                        continue;
                    };
                    if !is_old_fluid(&self.owner, j) {
                        continue;
                    }
                    let len = if q < 7 { 1.0 } else { std::f64::consts::SQRT_2 };
                    let score = dot(CF[q], nrm) / len;
                    if best.is_none_or(|(s, _)| score > s) {
                        best = Some((score, q));
                    }
                }
                if let Some((_, q)) = best {
                    let at = |k: i64| {
                        wrap_cell(
                            dims,
                            periodic,
                            [
                                x as i64 + k * C[q][0] as i64,
                                y as i64 + k * C[q][1] as i64,
                                z as i64 + k * C[q][2] as i64,
                            ],
                        )
                    };
                    let j1 = at(1).unwrap_or(i);
                    let j2 = at(2).filter(|&j| j != i && is_old_fluid(&self.owner, j));
                    let n1 = self.non_equilibrium(j1);
                    match j2 {
                        Some(j2) => {
                            let n2 = self.non_equilibrium(j2);
                            for k in 0..Q {
                                fi[k] += 2.0 * n1[k] - n2[k];
                            }
                        }
                        None => {
                            for k in 0..Q {
                                fi[k] += n1[k];
                            }
                        }
                    }
                }
            }
            fills.push((fi, rho));
        }
        for (&(i, b, u), &(fi, rho)) in fresh.iter().zip(&fills) {
            let (x, y, z) = coords(dims, i);
            let st = states[b];
            let uw = st.velocity_at(f64x(u));
            let mut m = [0.0; 3];
            for q in 0..Q {
                self.f[((z * Q + q) * dims[1] + y) * dims[0] + x] = fi[q];
                for a in 0..3 {
                    m[a] += fi[q] * CF[q][a];
                }
            }
            self.mac[i] = [rho, uw[0], uw[1], uw[2]];
            let tq = cross(sub(f64x(u), st.position), m);
            let p = &mut pending[b];
            for a in 0..3 {
                p[6 + a] -= m[a];
                p[9 + a] -= tq[a];
            }
            counts[b].1 += 1;
            changed.push(i);
        }

        // 4. Cell kinds of the changed cells and their neighbours.
        if !changed.is_empty() {
            let mut cells = Vec::with_capacity(changed.len() * Q);
            for &i in &changed {
                let (x, y, z) = coords(dims, i);
                for c in C.iter() {
                    let v = [
                        x as i64 + c[0] as i64,
                        y as i64 + c[1] as i64,
                        z as i64 + c[2] as i64,
                    ];
                    if let Some(j) = wrap_cell(dims, periodic, v) {
                        cells.push(j);
                    }
                }
            }
            cells.sort_unstable();
            cells.dedup();
            for &j in &cells {
                let (x, y, z) = coords(dims, j);
                self.kind[j] = kind_at(&self.solid, &self.owner, dims, periodic, x, y, z);
            }
        }

        // 5. Moving links: every link from a fluid cell into a body cell, with the wall
        // distance from the body's ray hit (halfway when it has none), the wall velocity and
        // the lever arm at the wall point.
        let mut mlinks = Vec::new();
        for b in 0..nb {
            if psm_body[b] {
                continue;
            }
            let reg = regions[b];
            let st = states[b];
            let body = &self.bodies[b].body;
            let tag = (b + 1) as u16;
            let (solid, owner, kind) = (&self.solid, &self.owner, &self.kind);
            let part: Vec<MovingLink> = (0..reg.len())
                .into_par_iter()
                .flat_map_iter(|k| {
                    let u = reg.at(k);
                    let mut out = Vec::new();
                    let Some(i) = wrap_cell(dims, periodic, u) else {
                        return out;
                    };
                    if solid[i] || owner[i] != 0 || kind[i] != EDGE {
                        return out;
                    }
                    let p = f64x(u);
                    let pb = st.to_body(p);
                    for q in 1..Q {
                        let s = [
                            u[0] - C[q][0] as i64,
                            u[1] - C[q][1] as i64,
                            u[2] - C[q][2] as i64,
                        ];
                        match wrap_cell(dims, periodic, s) {
                            Some(j) if owner[j] == tag => {}
                            _ => continue,
                        }
                        let d = [-CF[q][0], -CF[q][1], -CF[q][2]];
                        let qw = body
                            .ray_hit(pb, st.direction_to_body(d))
                            .filter(|t| t.is_finite() && *t <= 1.0 + 1e-9)
                            .map(|t| t.clamp(1e-3, 1.0))
                            .unwrap_or(0.5);
                        let xw = [p[0] + qw * d[0], p[1] + qw * d[1], p[2] + qw * d[2]];
                        out.push(MovingLink {
                            key: (i * Q + q) as u64,
                            q: qw,
                            u: st.velocity_at(xw),
                            r: sub(xw, st.position),
                            body: b as u32,
                        });
                    }
                    out
                })
                .collect();
            mlinks.extend(part);
        }
        mlinks.sort_unstable_by_key(|l| l.key);
        self.mlinks = mlinks;

        // 6. Partially saturated cells of the PSM bodies.
        if psm_body.iter().any(|p| *p) {
            self.update_psm(&psm_body, &states, &regions);
        }

        for (b, slot) in self.bodies.iter_mut().enumerate() {
            slot.state = states[b];
            slot.region = regions[b];
            slot.pending = pending[b];
            slot.load.covered = counts[b].0;
            slot.load.refilled = counts[b].1;
        }
    }
}

/// Share of the `n^3` sub-points of a cell inside (`inside` takes an offset from the centre).
fn psm_points(n: usize, inside: &dyn Fn([f64; 3]) -> bool) -> f64 {
    let off = |s: usize| (s as f64 + 0.5) / n as f64 - 0.5;
    let mut c = 0usize;
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                if inside([off(x), off(y), off(z)]) {
                    c += 1;
                }
            }
        }
    }
    c as f64 / (n * n * n) as f64
}

/// Bisection steps on a segment interval that changes state (resolution `1 / (n 2^steps)`).
const PSM_BISECT: usize = 10;

/// Covered length of the `n x n` segments across the cell along each axis. The axes are
/// weighted by the square of their crossing count, each crossing at the position `s` in [0, 1]
/// along its segment counted as `4 s (1 - s)`, so a crossing that leaves through a segment end
/// fades out instead of switching the weights (segments parallel to the wall say little).
fn psm_lines(n: usize, inside: &dyn Fn([f64; 3]) -> bool) -> f64 {
    let off = |s: usize| (s as f64 + 0.5) / n as f64 - 0.5;
    let h = 1.0 / n as f64;
    let mut est = [0.0f64; 3];
    let mut cross = [0.0f64; 3];
    for a in 0..3 {
        let (b, c) = ((a + 1) % 3, (a + 2) % 3);
        let mut sum = 0.0;
        for j in 0..n {
            for l in 0..n {
                let at = |t: f64| {
                    let mut o = [0.0; 3];
                    o[a] = t;
                    o[b] = off(j);
                    o[c] = off(l);
                    inside(o)
                };
                let mut t0 = -0.5;
                let mut s0 = at(t0);
                for k in 1..=n {
                    let t1 = -0.5 + k as f64 * h;
                    let s1 = at(t1);
                    if s0 == s1 {
                        if s0 {
                            sum += h;
                        }
                    } else {
                        // Bisect for the crossing; the inside part is on the side of the
                        // inside end.
                        let (mut lo, mut hi) = (t0, t1);
                        for _ in 0..PSM_BISECT {
                            let m = 0.5 * (lo + hi);
                            if at(m) == s0 {
                                lo = m;
                            } else {
                                hi = m;
                            }
                        }
                        let x = 0.5 * (lo + hi);
                        sum += if s0 { x - t0 } else { t1 - x };
                        let u = x + 0.5;
                        cross[a] += 4.0 * u * (1.0 - u);
                    }
                    t0 = t1;
                    s0 = s1;
                }
            }
        }
        est[a] = sum / (n * n) as f64;
    }
    let w: [f64; 3] = cross.map(|c| c * c);
    let ws = w[0] + w[1] + w[2];
    if ws == 0.0 {
        return (est[0] + est[1] + est[2]) / 3.0;
    }
    (w[0] * est[0] + w[1] * est[1] + w[2] * est[2]) / ws
}

/// Partially saturated bodies (`WallModel::Psm`).
impl Solver {
    /// Solid fractions, body velocities and weights of the PSM bodies at the mid-step pose.
    ///
    /// The cell centres of the sweep box are tested first (one inside test per cell). A cell
    /// whose 3 x 3 x 3 neighbourhood is mixed, or that touches such a cell, is in the surface
    /// band: its fraction is the share of `n^3` sub-points (`n = Body::psm_samples`, at
    /// `(s + 1/2) / n - 1/2` per axis) inside the body. Elsewhere the fraction is 0 or 1 from
    /// the centre. Where bodies overlap the lower index wins; static solids and cells owned by
    /// a bounce-back body are left out.
    fn update_psm(&mut self, psm_body: &[bool], states: &[RigidState], regions: &[Region]) {
        for c in &self.psm {
            self.psm_index[c.cell] = NO_PSM;
        }
        let dims = self.dims();
        let periodic = self.periodic_axes();
        let t1 = self.cfg.tau - 0.5;
        let mut cells: Vec<PsmCell> = Vec::new();
        for b in 0..self.bodies.len() {
            if !psm_body[b] {
                continue;
            }
            let reg = regions[b];
            let st = states[b];
            let body = &self.bodies[b].body;
            let len = reg.len();
            if len == 0 {
                continue;
            }
            let w = [0, 1, 2].map(|a| (reg.hi[a] - reg.lo[a] + 1) as i64);
            // A window that is one full period of a periodic axis wraps onto itself (a 2D case
            // one cell thick); elsewhere the margins put everything outside it in the fluid.
            let wraps = [0, 1, 2].map(|a| periodic[a] && w[a] == dims[a] as i64);
            let centre = self.inside(body, &st, &reg);
            let at = |v: &[bool], k: usize, d: [i64; 3]| -> bool {
                let mut p = [
                    k as i64 % w[0] + d[0],
                    (k as i64 / w[0]) % w[1] + d[1],
                    k as i64 / (w[0] * w[1]) + d[2],
                ];
                for a in 0..3 {
                    if p[a] < 0 || p[a] >= w[a] {
                        if !wraps[a] {
                            return false;
                        }
                        p[a] = p[a].rem_euclid(w[a]);
                    }
                }
                v[((p[2] * w[1] + p[1]) * w[0] + p[0]) as usize]
            };
            let around = |v: &[bool], k: usize, f: &dyn Fn(bool) -> bool| -> bool {
                for dz in -1..=1 {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            if f(at(v, k, [dx, dy, dz])) {
                                return true;
                            }
                        }
                    }
                }
                false
            };
            let mixed: Vec<bool> = (0..len)
                .into_par_iter()
                .map(|k| {
                    let c = centre[k];
                    around(&centre, k, &|v| v != c)
                })
                .collect();
            let band: Vec<bool> = (0..len)
                .into_par_iter()
                .map(|k| mixed[k] || around(&mixed, k, &|v| v))
                .collect();
            let n = body.psm_samples.max(1);
            let mode = body.psm_fraction;
            let weighting = body.psm_weighting;
            let eps: Vec<f64> = (0..len)
                .into_par_iter()
                .map(|k| {
                    if !band[k] {
                        return if centre[k] { 1.0 } else { 0.0 };
                    }
                    let p = f64x(reg.at(k));
                    let ins = |o: [f64; 3]| body.contains(st.to_body([p[0] + o[0], p[1] + o[1], p[2] + o[2]]));
                    match mode {
                        PsmFraction::Points => psm_points(n, &ins),
                        PsmFraction::Lines => psm_lines(n, &ins),
                    }
                })
                .collect();
            for (k, &e) in eps.iter().enumerate() {
                if e <= 0.0 {
                    continue;
                }
                let u = reg.at(k);
                let Some(i) = wrap_cell(dims, periodic, u) else {
                    continue;
                };
                if self.solid[i]
                    || (!self.owner.is_empty() && self.owner[i] != 0)
                    || self.psm_index[i] != NO_PSM
                {
                    continue;
                }
                let p = f64x(u);
                self.psm_index[i] = 0;
                cells.push(PsmCell {
                    cell: i,
                    eps: e,
                    b: match weighting {
                        PsmWeighting::Tau => e * t1 / ((1.0 - e) + t1),
                        PsmWeighting::Linear => e,
                    },
                    u: st.velocity_at(p),
                    r: sub(p, st.position),
                    body: b as u32,
                    deep: e >= 1.0 && !band[k],
                });
            }
        }
        cells.sort_unstable_by_key(|c| c.cell);
        for (k, c) in cells.iter().enumerate() {
            self.psm_index[c.cell] = k as u32;
        }
        self.psm = cells;
    }

    /// Solid fraction of cell `i` from the PSM bodies in the last step (0 without any).
    pub fn psm_fraction(&self, i: usize) -> f64 {
        match self.psm_index.get(i) {
            Some(&k) if k != NO_PSM => self.psm[k as usize].eps,
            _ => 0.0,
        }
    }

    /// Number of cells with a non-zero PSM solid fraction in the last step.
    pub fn psm_cell_count(&self) -> usize {
        self.psm.len()
    }
}

/// Coupling hooks: per-cell access to the populations, for grid refinement
/// ([`crate::multigrid`]) and for handing a state over between solvers. None of these change
/// what [`Solver::step`] computes.
impl Solver {
    /// Linear cell index to `(x, y, z)`.
    pub fn cell_coords(&self, i: usize) -> [usize; 3] {
        let (x, y, z) = coords(self.dims(), i);
        [x, y, z]
    }

    /// Whether cell `i` (linear index) is solid, static or covered by a body.
    pub fn is_solid_cell(&self, i: usize) -> bool {
        self.is_solid_index(i)
    }

    /// Body force density acting on cell `i`: its entry of the force field when one is set,
    /// otherwise the uniform [`Config::body_force`].
    pub fn cell_force(&self, i: usize) -> [f64; 3] {
        match &self.force_field {
            Some(ff) => ff[i],
            None => self.cfg.body_force,
        }
    }

    /// The 19 populations of cell `i` in the current buffer (post-collision of the last step,
    /// the values the next step pulls from).
    pub fn cell_populations(&self, i: usize) -> [f64; Q] {
        let (x, y, z) = coords(self.dims(), i);
        let mut out = [0.0; Q];
        for (q, v) in out.iter_mut().enumerate() {
            *v = self.f[((z * Q + q) * self.ny + y) * self.nx + x];
        }
        out
    }

    /// Overwrites the populations of the listed cells in the current buffer, so the next step
    /// streams these values out of them. The macroscopic field is left as it was.
    ///
    /// # Panics
    /// When `cells` and `values` differ in length or a cell is out of range.
    pub fn set_cell_populations(&mut self, cells: &[usize], values: &[[f64; Q]]) {
        assert_eq!(cells.len(), values.len(), "one set of populations per cell");
        let dims = self.dims();
        for (&i, v) in cells.iter().zip(values) {
            let (x, y, z) = coords(dims, i);
            for q in 0..Q {
                self.f[((z * Q + q) * dims[1] + y) * dims[0] + x] = v[q];
            }
        }
    }

    /// Replaces every population (the layout of [`Solver::populations`], for instance what a
    /// GPU solver downloads). The macroscopic field keeps its last values until the next step.
    pub fn set_populations(&mut self, f: &[f64]) -> Result<(), EngineError> {
        if f.len() != self.f.len() {
            return Err(EngineError::new(
                "bad_mask",
                format!(
                    "{} populations given, the grid holds {}",
                    f.len(),
                    self.f.len()
                ),
            ));
        }
        self.f.copy_from_slice(f);
        Ok(())
    }

    /// Adds `d` to the density of every fluid cell (`w_q d` to each population of the current
    /// buffer), leaving the momentum as it is. Used by the refinement's optional mass
    /// correction of closed domains.
    pub fn add_density(&mut self, d: f64) {
        let nxny = self.nx * self.ny;
        let kind = &self.kind;
        self.f
            .par_chunks_mut(Q * nxny)
            .enumerate()
            .for_each(|(z, fp)| {
                for c in 0..nxny {
                    if kind[z * nxny + c] == SOLID {
                        continue;
                    }
                    for q in 0..Q {
                        fp[q * nxny + c] += W[q] * d;
                    }
                }
            });
    }

    /// The pre-collision populations the next step will collide at each listed fluid cell:
    /// the same pull, with the same boundary rules, as [`Solver::step`], on the current buffer
    /// (solid cells give the rest weights). Moving bodies are taken at the pose of the last
    /// step (the next step moves them first), so cells next to a moving body may differ from
    /// what the step will see; the refinement keeps bodies away from the cells it reads.
    pub fn pre_collision(&mut self, cells: &[usize]) -> Vec<[f64; Q]> {
        if self.dirty {
            self.classify();
        }
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        let (xm, xp) = wrap_tables(nx);
        let (ym, yp) = wrap_tables(ny);
        let (zm, zp) = wrap_tables(nz);
        let faces = self.cfg.faces;
        let periodic = self.periodic_axes();
        let mut parabolic = [[false; 3]; 6];
        for (fi, row) in parabolic.iter_mut().enumerate() {
            for (b, v) in row.iter_mut().enumerate() {
                *v = b != fi / 2 && !periodic[b];
            }
        }
        let g = self.cfg.body_force;
        let pass = Pass {
            nx,
            ny,
            nz,
            src: &self.f,
            kind: &self.kind,
            porosity: self.porosity.as_deref(),
            force_field: self.force_field.as_deref(),
            faces: &faces,
            periodic,
            parabolic,
            xm: &xm,
            xp: &xp,
            ym: &ym,
            yp: &yp,
            zm: &zm,
            zp: &zp,
            reflect: &self.reflect,
            center: self.torque_center,
            col: Col {
                tau: self.cfg.tau,
                regularized: self.cfg.collision == Collision::Regularized,
                smag: self.cfg.smagorinsky.filter(|c| *c > 0.0),
                force: g,
                has_force: g != [0.0; 3],
            },
            sponge: self.sponge,
            links: &self.links,
            mlinks: &self.mlinks,
            psm_index: &self.psm_index,
            psm: &self.psm,
        };
        let nb = self.bodies.len().max(1);
        let dims = [nx, ny, nz];
        let (kind, mac) = (&self.kind, &self.mac);
        cells
            .par_iter()
            .map_init(
                || vec![[0.0f64; 12]; nb],
                |bstat, &i| {
                    if kind[i] == SOLID {
                        return W;
                    }
                    let (x, y, z) = coords(dims, i);
                    let old = mac[i];
                    let mut stat = PlaneStat::default();
                    let mut f = [0.0; Q];
                    for (q, v) in f.iter_mut().enumerate() {
                        *v = pass.pull_edge(q, x, y, z, old, &mut stat, bstat);
                    }
                    f
                },
            )
            .collect()
    }

    /// Collides one set of pre-collision populations in place with this solver's operator
    /// (BGK or regularized, Smagorinsky when set, Guo forcing with the force acting on cell
    /// `i`); returns density and velocity. Sponge and partial bounce-back are not applied.
    pub fn collide_cell(&self, i: usize, f: &mut [f64; Q]) -> (f64, [f64; 3]) {
        let g = self.cell_force(i);
        let col = Col {
            tau: self.cfg.tau,
            regularized: self.cfg.collision == Collision::Regularized,
            smag: self.cfg.smagorinsky.filter(|c| *c > 0.0),
            force: g,
            has_force: g != [0.0; 3],
        };
        collide(f, &col)
    }
}
