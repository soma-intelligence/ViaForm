//! Static nested grid refinement for the CPU solver (VF-49).
//!
//! A [`Hierarchy`] is a stack of levels, each one [`Solver`] on one axis-aligned block. Level 0
//! is the whole domain; level `l + 1` covers a block of level `l` cells (aligned to them) with
//! cells half as wide and time steps half as long (acoustic scaling, refinement ratio 2), so the
//! lattice velocity is the same on every level and the relaxation time follows from equal
//! physical viscosity, `tau_f = 2 (tau_c - 1/2) + 1/2`. Uniform body forces scale as `1/2` per
//! level, forces on bodies as `1 / 2^(d - 1)` and torques as `1 / 2^d` (`d` the number of
//! refined axes) when brought back to level 0 units.
//!
//! Cells are nested by volume: each coarse cell holds 2 x 2 x 2 fine cells, so a fine cell `k`
//! of a block starting at coarse cell `lo` has its centre at coarse coordinate
//! `lo - 1/4 + k/2`, and walls of the domain sit at the same place on every level (halfway
//! bounce-back half a cell out). An axis with a single periodic cell (a 2D run) stays one cell
//! thick on every level.
//!
//! Coupling, after Dupuis and Chopard (2003) and Lagrava, Malaspinas, Latt and Chopard (2012),
//! on the volumetric (cell-centred) arrangement of Eitel-Amor, Meinke and Schroder (2013).
//! Distances below are counted in cells from the block's interface faces (faces that do not
//! lie on the domain boundary):
//!
//! - Fine ghost layer (fine depth 0): its post-collision populations are rebuilt every fine step
//!   from the coarse field, so the fine cells behind it stream in the right values. The coarse
//!   moments (density, velocity, strain rate) are interpolated in space with a tensor-product
//!   quadratic Lagrange stencil (3 x 3 x 3 coarse cells around the nearest one; one-sided next to
//!   a domain face) and, for the intermediate fine step, linearly in time between the two coarse
//!   time levels.
//! - Overlap: the coarse cells at depth 0 are computed by the coarse solver and also covered by
//!   the fine ghost and the first fine cell.
//! - Restriction band (coarse depth 1 and 2): after each coarse step these coarse cells are
//!   rebuilt from their fine children (density and momentum from a cubic through the 4 fine
//!   cells around the coarse centre along each refined axis, strain rate from the plain mean
//!   of the cell's own children), so the coarse cells outside the block
//!   stream in values that carry the fine solution. Two cells deep, so that the coarse
//!   interpolation stencil (which reaches depth 1, whose pull reads depth 2) only sees valid
//!   coarse data.
//! - Coarse cells deeper than that are left to run (they are never read; about 1/16 of the fine
//!   block's cost).
//!
//! Transfer of the non-equilibrium part (rescaling). Each cell's moments are taken from its
//! pre-collision populations (the pull of the next step, [`Solver::pre_collision`]): density,
//! velocity `(j + F/2) / rho`, and the strain rate `S = -(Pi_neq + (F u + u F) / 2) /
//! (2 rho cs^2 tau)` with the cell's effective relaxation time (Smagorinsky included). The strain
//! rate is what is continuous across levels: in lattice units it halves from coarse to fine.
//! The target cell's populations are rebuilt as `f_eq + w_i (Q_i : Pi / (2 cs^4) - F . c_i /
//! (2 cs^2))` with `Pi = -2 rho cs^2 tau_t S - (F u + u F) / 2` and collided with the target
//! level's own operator ([`Solver::collide_cell`]), which is the regularized form of the
//! Dupuis and Chopard rescaling `f_neq_f = (tau_f / (2 tau_c)) f_neq_c` without its singularity
//! at `tau_c = 1`. With Smagorinsky LES the target's `tau_t = tau_0 + 3 sqrt(2) Cs^2 |S|` uses
//! the target level's own filter width (its cell), so `nu_t` is rescaled consistently: the
//! same strain rate gives `nu_t` in proportion to the local cell size squared.
//!
//! Bodies (static shapes, meshes, moving bodies) live on the finest level whose block holds
//! their envelope with [`BODY_MARGIN`] cells to spare, and must stay [`NEST_MARGIN`] cells clear
//! of any finer block; anything else crosses a level interface and is refused.
//!
//! Determinism: every coupling operation is a per-cell map collected in index order, and all
//! sums run in a fixed order, so results are bitwise identical on any thread count.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::EngineError;
use crate::geometry::{Shape, voxelize, wall_distance};
use crate::lattice::{CF, CS2, Q, W, equilibrium};
use crate::motion::{Body, Motion, RigidState, shape_bounds};
use crate::solver::{BodyLoad, Config, Face, Solver};
use crate::units::{Fluid, Units};

/// Cells of a body's level that must separate its envelope from an interface face of that
/// level.
pub const BODY_MARGIN: f64 = 8.0;
/// Cells of level `l` that must separate a level `l + 1` block from an interface face of level
/// `l`, and a body on level `l` from a level `l + 1` block.
pub const NEST_MARGIN: usize = 4;
/// Smallest block, in parent cells, along every refined axis.
pub const MIN_BLOCK: usize = 6;
/// Bytes per cell of a level: two population buffers (2 x 19 f64), the macroscopic field (4
/// f64), cell kind, solid flag, the convergence buffer (3 f64) and the ownership flag.
pub const BYTES_PER_CELL: usize = 2 * Q * 8 + 32 + 1 + 1 + 24 + 1;
/// Bytes per cell of a level of the GPU hierarchy (`gpu::GpuHierarchy`, feature `gpu`): two
/// f32 population buffers (2 x 19 x 4), the macroscopic field (4 f32), the cell info word, the
/// moving-body cell word and the ownership bit (rounded up). Boundary slots (32 bytes each plus
/// 76 for their wall distances) and the coupling lists come on top.
pub const GPU_BYTES_PER_CELL: usize = 2 * Q * 4 + 16 + 4 + 4 + 1;

/// Moments carried across levels: density, velocity, strain rate `xx yy zz xy xz yz`, in the
/// lattice units of the level they were measured on.
pub(crate) type Mom = [f64; 10];

/// A refinement block: cells `lo..hi` (upper bound excluded) of the parent level along each
/// axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub lo: [usize; 3],
    pub hi: [usize; 3],
}

impl Block {
    pub fn new(lo: [usize; 3], hi: [usize; 3]) -> Block {
        Block { lo, hi }
    }
}

/// Physical frame of level 0: cell edge, time step and the position of the low corner of cell
/// `(0, 0, 0)`. Cell `(i, j, k)` of level 0 has its centre at `origin + (i + 1/2) dx`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub dx: f64,
    pub dt: f64,
    pub origin: [f64; 3],
}

impl Frame {
    /// Lattice units of level 0 (`dx = dt = 1`, origin 0): physical coordinates are level 0
    /// cell coordinates plus 1/2.
    pub const LATTICE: Frame = Frame {
        dx: 1.0,
        dt: 1.0,
        origin: [0.0; 3],
    };

    /// From unit scales and the domain corner.
    pub fn from_units(u: &Units, origin: [f64; 3]) -> Frame {
        Frame {
            dx: u.dx,
            dt: u.dt,
            origin,
        }
    }
}

/// Where a level sits.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LevelGeometry {
    /// Cells along x, y, z (ghost layer included).
    pub dims: [usize; 3],
    /// Cell edge and time step, physical units of the [`Frame`].
    pub dx: f64,
    pub dt: f64,
    /// Low corner of cell `(0, 0, 0)`.
    pub origin: [f64; 3],
    /// The block in parent cells (`None` for level 0).
    pub block: Option<Block>,
    /// Faces `-x, +x, -y, +y, -z, +z` that are level interfaces (the others lie on the domain
    /// boundary and keep its condition).
    pub interface: [bool; 6],
}

impl LevelGeometry {
    /// Number of cells.
    pub fn cells(&self) -> usize {
        self.dims[0] * self.dims[1] * self.dims[2]
    }

    /// Cell coordinates (centres at integers) of a physical point.
    pub fn to_lattice(&self, p: [f64; 3]) -> [f64; 3] {
        let mut out = [0.0; 3];
        for a in 0..3 {
            out[a] = (p[a] - self.origin[a]) / self.dx - 0.5;
        }
        out
    }

    /// Physical point of cell coordinates.
    pub fn to_physical(&self, c: [f64; 3]) -> [f64; 3] {
        let mut out = [0.0; 3];
        for a in 0..3 {
            out[a] = self.origin[a] + (c[a] + 0.5) * self.dx;
        }
        out
    }

    /// Distance in cells from the nearest interface face (`usize::MAX` without one).
    fn depth(&self, k: [usize; 3]) -> usize {
        let mut d = usize::MAX;
        for a in 0..3 {
            if self.interface[2 * a] {
                d = d.min(k[a]);
            }
            if self.interface[2 * a + 1] {
                d = d.min(self.dims[a] - 1 - k[a]);
            }
        }
        d
    }
}

fn bad(code: &'static str, m: impl Into<String>) -> EngineError {
    EngineError::new(code, m)
}

/// Lays out the levels: validates the blocks and computes dims, spacing and interface faces.
pub(crate) fn build_geometry(
    base_dims: [usize; 3],
    periodic: [bool; 3],
    frame: Frame,
    blocks: &[Block],
) -> Result<Vec<LevelGeometry>, EngineError> {
    if !(frame.dx > 0.0 && frame.dt > 0.0 && frame.dx.is_finite() && frame.dt.is_finite()) {
        return Err(bad("bad_units", "frame dx and dt must be positive"));
    }
    let refined = refined_axes(base_dims, periodic);
    let mut out = vec![LevelGeometry {
        dims: base_dims,
        dx: frame.dx,
        dt: frame.dt,
        origin: frame.origin,
        block: None,
        interface: [false; 6],
    }];
    for (k, blk) in blocks.iter().enumerate() {
        let p = out.last().cloned().expect("level 0");
        let mut b = *blk;
        let mut g = LevelGeometry {
            dims: [1; 3],
            dx: 0.5 * p.dx,
            dt: 0.5 * p.dt,
            origin: p.origin,
            block: None,
            interface: [false; 6],
        };
        let lv = k + 1;
        let mut any = false;
        for a in 0..3 {
            let n = p.dims[a];
            if !refined[a] {
                b.lo[a] = 0;
                b.hi[a] = 1;
                g.origin[a] = p.origin[a] + 0.5 * p.dx - 0.5 * g.dx;
                continue;
            }
            if !(b.lo[a] < b.hi[a] && b.hi[a] <= n) {
                return Err(bad(
                    "bad_grid",
                    format!(
                        "level {lv}: block {:?}..{:?} outside its parent",
                        b.lo, b.hi
                    ),
                ));
            }
            if b.hi[a] - b.lo[a] < MIN_BLOCK {
                return Err(bad(
                    "bad_grid",
                    format!("level {lv}: a block needs at least {MIN_BLOCK} parent cells per axis"),
                ));
            }
            let touch = [b.lo[a] == 0, b.hi[a] == n];
            if periodic[a] && touch[0] != touch[1] {
                return Err(bad(
                    "bad_grid",
                    format!(
                        "level {lv}: a block may touch a periodic face (axis {a}) only by spanning the whole axis"
                    ),
                ));
            }
            for side in 0..2 {
                let fi = 2 * a + side;
                if touch[side] {
                    if p.interface[fi] {
                        return Err(bad(
                            "bad_grid",
                            format!("level {lv}: the block touches an interface face of level {k}"),
                        ));
                    }
                } else {
                    g.interface[fi] = true;
                    any = true;
                    let gap = if side == 0 { b.lo[a] } else { n - b.hi[a] };
                    let need = if p.interface[fi] { NEST_MARGIN } else { 2 };
                    if gap < need {
                        return Err(bad(
                            "bad_grid",
                            format!(
                                "level {lv}: the block must keep {need} cells of level {k} to the face (axis {a}), it keeps {gap}"
                            ),
                        ));
                    }
                }
            }
            g.dims[a] = 2 * (b.hi[a] - b.lo[a]);
            g.origin[a] = p.origin[a] + b.lo[a] as f64 * p.dx;
        }
        if !any {
            return Err(bad(
                "bad_grid",
                format!("level {lv}: the block covers its whole parent"),
            ));
        }
        g.block = Some(b);
        out.push(g);
    }
    Ok(out)
}

pub(crate) fn refined_axes(dims: [usize; 3], periodic: [bool; 3]) -> [bool; 3] {
    [
        !(dims[0] == 1 && periodic[0]),
        !(dims[1] == 1 && periodic[1]),
        !(dims[2] == 1 && periodic[2]),
    ]
}

pub(crate) fn periodic_of(faces: &[Face; 6]) -> [bool; 3] {
    [
        faces[0] == Face::Periodic,
        faces[2] == Face::Periodic,
        faces[4] == Face::Periodic,
    ]
}

/// Lagrange weights of the nodes `j0, j0 + 1, ..` (`m` of them) at `x`.
fn lagrange(j0: i64, m: usize, x: f64) -> Vec<(i64, f64)> {
    let mut out = Vec::with_capacity(m);
    for i in 0..m {
        let xi = (j0 + i as i64) as f64;
        let mut w = 1.0;
        for j in 0..m {
            if j != i {
                let xj = (j0 + j as i64) as f64;
                w *= (x - xj) / (xi - xj);
            }
        }
        out.push((j0 + i as i64, w));
    }
    out
}

/// One-dimensional interpolation weights at `m + delta` on `n` cells: the quadratic through
/// `m - 1, m, m + 1` (wrapped on a periodic axis), shifted inward next to a domain face.
fn weights_1d(m: i64, delta: f64, n: usize, periodic: bool) -> Vec<(usize, f64)> {
    let x = m as f64 + delta;
    let n_i = n as i64;
    let raw = if periodic || n >= 3 {
        let j0 = if periodic {
            m - 1
        } else {
            (m - 1).clamp(0, n_i - 3)
        };
        lagrange(j0, 3, x)
    } else if n == 2 {
        lagrange(0, 2, x)
    } else {
        vec![(0, 1.0)]
    };
    let mut out: Vec<(usize, f64)> = Vec::new();
    for (j, w) in raw {
        let j = j.rem_euclid(n_i) as usize;
        match out.iter_mut().find(|e| e.0 == j) {
            Some(e) => e.1 += w,
            None => out.push((j, w)),
        }
    }
    out
}

pub(crate) fn index(dims: [usize; 3], k: [usize; 3]) -> usize {
    (k[2] * dims[1] + k[1]) * dims[0] + k[0]
}

pub(crate) fn coords(dims: [usize; 3], i: usize) -> [usize; 3] {
    [
        i % dims[0],
        (i / dims[0]) % dims[1],
        i / (dims[0] * dims[1]),
    ]
}

/// Cells between a parent level and its child block.
pub(crate) struct Coupling {
    /// Parent cells whose moments the ghost interpolation reads (sorted).
    pub(crate) stencil: Vec<usize>,
    /// Child ghost cells.
    pub(crate) ghosts: Vec<usize>,
    /// Per ghost, the range of its weights in `weights`.
    pub(crate) starts: Vec<usize>,
    /// `(index into stencil, weight)`.
    pub(crate) weights: Vec<(u32, f64)>,
    /// Parent cells rebuilt from their children.
    pub(crate) restrict: Vec<usize>,
    /// Child cells the restriction reads (sorted).
    pub(crate) children: Vec<usize>,
    /// Per restricted cell, the range of its weights in `rweights`.
    pub(crate) rstarts: Vec<usize>,
    /// `(index into children, weight)`: the cubic of density and momentum. The first `rown`
    /// entries of each range are the restricted cell's own children, whose plain mean is the
    /// strain rate (see `restrict`).
    pub(crate) rweights: Vec<(u32, f64)>,
    /// Own children per restricted cell, `2^d` for `d` refined axes.
    pub(crate) rown: usize,
    /// Parent moments at the two time levels of the current parent step.
    prev: Option<Vec<Mom>>,
    next: Vec<Mom>,
}

pub(crate) fn build_coupling(
    p: &LevelGeometry,
    c: &LevelGeometry,
    refined: [bool; 3],
    periodic: [bool; 3],
) -> Coupling {
    let b = c.block.expect("child block");
    let parent_periodic = [
        periodic[0] && !p.interface[0] && !p.interface[1],
        periodic[1] && !p.interface[2] && !p.interface[3],
        periodic[2] && !p.interface[4] && !p.interface[5],
    ];
    // Ghost cells and their weights on parent cells.
    let mut ghosts = Vec::new();
    let mut raw: Vec<Vec<(usize, f64)>> = Vec::new();
    for k2 in 0..c.dims[2] {
        for k1 in 0..c.dims[1] {
            for k0 in 0..c.dims[0] {
                let k = [k0, k1, k2];
                if c.depth(k) != 0 {
                    continue;
                }
                let mut per: [Vec<(usize, f64)>; 3] = [vec![], vec![], vec![]];
                for a in 0..3 {
                    per[a] = if refined[a] {
                        let m = (b.lo[a] + k[a] / 2) as i64;
                        let delta = if k[a] % 2 == 0 { -0.25 } else { 0.25 };
                        weights_1d(m, delta, p.dims[a], parent_periodic[a])
                    } else {
                        vec![(0, 1.0)]
                    };
                }
                let mut w = Vec::with_capacity(27);
                for &(j2, w2) in &per[2] {
                    for &(j1, w1) in &per[1] {
                        for &(j0, w0) in &per[0] {
                            w.push((index(p.dims, [j0, j1, j2]), w0 * w1 * w2));
                        }
                    }
                }
                w.sort_by_key(|e| e.0);
                ghosts.push(index(c.dims, k));
                raw.push(w);
            }
        }
    }
    let mut stencil: Vec<usize> = raw.iter().flatten().map(|e| e.0).collect();
    stencil.sort_unstable();
    stencil.dedup();
    let mut starts = Vec::with_capacity(ghosts.len() + 1);
    let mut weights = Vec::new();
    for w in &raw {
        starts.push(weights.len());
        for &(cell, wt) in w {
            let s = stencil.binary_search(&cell).expect("stencil cell");
            weights.push((s as u32, wt));
        }
    }
    starts.push(weights.len());

    // Restriction band: parent cells of the block at depth 1 and 2 from its interface faces.
    // Each is rebuilt from the cubic through the 4 child cells around its centre along every
    // refined axis (the parent centre lies half way between its two children), one-sided next
    // to a domain face and wrapped on a periodic axis. A plain mean of the children would miss
    // the centre value by `u'' dx^2 / 32` per axis, which for a channel profile shows up as a
    // pressure jump at the interface and a global loss of flow rate.
    //
    // The strain rate (the non-equilibrium) is the plain mean of the cell's own children, not
    // the cubic: at tau near 1/2 the fine level carries grid-scale fluctuations of S, and the
    // cubic's negative end weights pass them to the coarse cell amplified instead of filtering
    // them (Lagrava et al. 2012 filter the non-equilibrium for the same reason). Where a
    // turbulent wake left a fine block, the cubic of S put spurious momentum and energy into
    // the coarse band: a forced jet through two interfaces at tau 0.5005 gained 20 % more
    // momentum than its impulse (`gpu_hierarchy_forced_jet_conserves_momentum`), and the
    // prop5 hover bench grew a recirculating ring that made its thrust swing by a factor of 4
    // (VF-49, docs/fluid/runs/prop5_0p5mm_restriction).
    let child_periodic = [
        periodic[0] && !c.interface[0] && !c.interface[1],
        periodic[1] && !c.interface[2] && !c.interface[3],
        periodic[2] && !c.interface[4] && !c.interface[5],
    ];
    let mut restrict = Vec::new();
    let mut rraw: Vec<Vec<(usize, f64)>> = Vec::new();
    let rown = 1usize << refined.iter().filter(|r| **r).count();
    for p2 in b.lo[2]..b.hi[2] {
        for p1 in b.lo[1]..b.hi[1] {
            for p0 in b.lo[0]..b.hi[0] {
                let pk = [p0, p1, p2];
                let mut d = usize::MAX;
                for a in 0..3 {
                    if c.interface[2 * a] {
                        d = d.min(pk[a] - b.lo[a]);
                    }
                    if c.interface[2 * a + 1] {
                        d = d.min(b.hi[a] - 1 - pk[a]);
                    }
                }
                if d != 1 && d != 2 {
                    continue;
                }
                restrict.push(index(p.dims, pk));
                let mut per: [Vec<(usize, f64)>; 3] = [vec![], vec![], vec![]];
                for a in 0..3 {
                    per[a] = if refined[a] {
                        let f0 = (2 * (pk[a] - b.lo[a])) as i64;
                        let n = c.dims[a] as i64;
                        let j0 = if child_periodic[a] {
                            f0 - 1
                        } else {
                            (f0 - 1).clamp(0, n - 4)
                        };
                        let mut w: Vec<(usize, f64)> = Vec::new();
                        for (j, wt) in lagrange(j0, 4, f0 as f64 + 0.5) {
                            let j = j.rem_euclid(n) as usize;
                            match w.iter_mut().find(|e| e.0 == j) {
                                Some(e) => e.1 += wt,
                                None => w.push((j, wt)),
                            }
                        }
                        w
                    } else {
                        vec![(0, 1.0)]
                    };
                }
                let mut w = Vec::with_capacity(64);
                for &(j2, w2) in &per[2] {
                    for &(j1, w1) in &per[1] {
                        for &(j0, w0) in &per[0] {
                            w.push((index(c.dims, [j0, j1, j2]), w0 * w1 * w2));
                        }
                    }
                }
                // The cell's own children first (the strain rate's support).
                let own = |cell: usize| {
                    let k = coords(c.dims, cell);
                    (0..3).all(|a| !refined[a] || k[a] / 2 == pk[a] - b.lo[a])
                };
                w.sort_by_key(|e| !own(e.0));
                debug_assert_eq!(w.iter().filter(|e| own(e.0)).count(), rown);
                rraw.push(w);
            }
        }
    }
    let mut children: Vec<usize> = rraw.iter().flatten().map(|e| e.0).collect();
    children.sort_unstable();
    children.dedup();
    let mut rstarts = Vec::with_capacity(restrict.len() + 1);
    let mut rweights = Vec::new();
    for w in &rraw {
        rstarts.push(rweights.len());
        for &(cell, wt) in w {
            let s = children.binary_search(&cell).expect("child cell");
            rweights.push((s as u32, wt));
        }
    }
    rstarts.push(rweights.len());
    let n = stencil.len();
    Coupling {
        stencil,
        ghosts,
        starts,
        weights,
        restrict,
        children,
        rstarts,
        rweights,
        rown,
        prev: None,
        next: vec![[0.0; 10]; n],
    }
}

#[inline]
fn sym_fu(f: [f64; 3], u: [f64; 3]) -> [f64; 6] {
    [
        f[0] * u[0],
        f[1] * u[1],
        f[2] * u[2],
        0.5 * (f[0] * u[1] + f[1] * u[0]),
        0.5 * (f[0] * u[2] + f[2] * u[0]),
        0.5 * (f[1] * u[2] + f[2] * u[1]),
    ]
}

#[inline]
fn norm6(s: &[f64]) -> f64 {
    (s[0] * s[0] + s[1] * s[1] + s[2] * s[2] + 2.0 * (s[3] * s[3] + s[4] * s[4] + s[5] * s[5]))
        .sqrt()
}

/// Moments of a pre-collision state (see the module doc).
fn moments_of(f: &[f64; Q], force: [f64; 3], tau0: f64, smag: Option<f64>) -> Mom {
    let mut rho = 0.0;
    let mut j = [0.0; 3];
    for q in 0..Q {
        rho += f[q];
        for a in 0..3 {
            j[a] += f[q] * CF[q][a];
        }
    }
    let u = [
        (j[0] + 0.5 * force[0]) / rho,
        (j[1] + 0.5 * force[1]) / rho,
        (j[2] + 0.5 * force[2]) / rho,
    ];
    let mut feq = [0.0; Q];
    equilibrium(rho, u, &mut feq);
    let mut s = sym_fu(force, u);
    for q in 0..Q {
        let d = f[q] - feq[q];
        let c = CF[q];
        s[0] += d * c[0] * c[0];
        s[1] += d * c[1] * c[1];
        s[2] += d * c[2] * c[2];
        s[3] += d * c[0] * c[1];
        s[4] += d * c[0] * c[2];
        s[5] += d * c[1] * c[2];
    }
    let tau = match smag {
        Some(cs) => {
            0.5 * (tau0
                + (tau0 * tau0 + 18.0 * std::f64::consts::SQRT_2 * cs * cs * norm6(&s) / rho)
                    .sqrt())
        }
        None => tau0,
    };
    let k = -1.0 / (2.0 * rho * CS2 * tau);
    [
        rho,
        u[0],
        u[1],
        u[2],
        k * s[0],
        k * s[1],
        k * s[2],
        k * s[3],
        k * s[4],
        k * s[5],
    ]
}

fn level_moments(s: &mut Solver, cells: &[usize]) -> Vec<Mom> {
    let pre = s.pre_collision(cells);
    let tau0 = s.config().tau;
    let smag = s.config().smagorinsky.filter(|c| *c > 0.0);
    let s = &*s;
    cells
        .par_iter()
        .zip(pre.par_iter())
        .map(|(&i, f)| moments_of(f, s.cell_force(i), tau0, smag))
        .collect()
}

/// Post-collision populations of cell `i` of `s` for the moments `m` (in `s`'s units).
fn rebuild(s: &Solver, i: usize, m: &Mom) -> [f64; Q] {
    let cfg = s.config();
    let force = s.cell_force(i);
    let rho = m[0];
    let u = [m[1], m[2], m[3]];
    let strain = &m[4..10];
    let mut tau = cfg.tau;
    if let Some(cs) = cfg.smagorinsky.filter(|c| *c > 0.0) {
        tau += 3.0 * std::f64::consts::SQRT_2 * cs * cs * norm6(strain);
    }
    let fu = sym_fu(force, u);
    let k = -2.0 * rho * CS2 * tau;
    let mut pi = [0.0; 6];
    for a in 0..6 {
        pi[a] = k * strain[a] - fu[a];
    }
    let mut f = [0.0; Q];
    equilibrium(rho, u, &mut f);
    let tr = (pi[0] + pi[1] + pi[2]) * CS2;
    let m1 = [-0.5 * force[0], -0.5 * force[1], -0.5 * force[2]];
    for q in 0..Q {
        let c = CF[q];
        let qp = c[0] * c[0] * pi[0]
            + c[1] * c[1] * pi[1]
            + c[2] * c[2] * pi[2]
            + 2.0 * (c[0] * c[1] * pi[3] + c[0] * c[2] * pi[4] + c[1] * c[2] * pi[5])
            - tr;
        f[q] += W[q] * (4.5 * qp + 3.0 * (c[0] * m1[0] + c[1] * m1[1] + c[2] * m1[2]));
    }
    s.collide_cell(i, &mut f);
    f
}

/// Writes the child's ghost layer from parent moments `pm` (parent units).
fn write_ghosts(child: &mut Solver, c: &Coupling, pm: &[Mom]) {
    let vals: Vec<[f64; Q]> = {
        let child = &*child;
        (0..c.ghosts.len())
            .into_par_iter()
            .map(|g| {
                let mut m = [0.0; 10];
                for &(s, w) in &c.weights[c.starts[g]..c.starts[g + 1]] {
                    let v = &pm[s as usize];
                    for k in 0..10 {
                        m[k] += w * v[k];
                    }
                }
                // Strain rate in child lattice units (time step halved).
                for v in m.iter_mut().skip(4) {
                    *v *= 0.5;
                }
                rebuild(child, c.ghosts[g], &m)
            })
            .collect()
    };
    child.set_cell_populations(&c.ghosts, &vals);
}

/// Rebuilds the parent's restriction band from the child moments `cm` (child units, one per
/// entry of `c.children`).
fn restrict(parent: &mut Solver, c: &Coupling, cm: &[Mom]) {
    let vals: Vec<[f64; Q]> = {
        let parent = &*parent;
        (0..c.restrict.len())
            .into_par_iter()
            .map(|r| {
                let mut rho = 0.0;
                let mut j = [0.0; 3];
                let mut s = [0.0; 6];
                let ws = 1.0 / c.rown as f64;
                for (e, &(k, w)) in c.rweights[c.rstarts[r]..c.rstarts[r + 1]].iter().enumerate() {
                    let m = &cm[k as usize];
                    rho += w * m[0];
                    for a in 0..3 {
                        j[a] += w * m[0] * m[1 + a];
                    }
                    if e < c.rown {
                        for a in 0..6 {
                            s[a] += ws * m[4 + a];
                        }
                    }
                }
                // Interpolated density, momentum and strain rate; the strain rate doubles in
                // parent lattice units.
                let m = [
                    rho,
                    j[0] / rho,
                    j[1] / rho,
                    j[2] / rho,
                    2.0 * s[0],
                    2.0 * s[1],
                    2.0 * s[2],
                    2.0 * s[3],
                    2.0 * s[4],
                    2.0 * s[5],
                ];
                rebuild(parent, c.restrict[r], &m)
            })
            .collect()
    };
    parent.set_cell_populations(&c.restrict, &vals);
}

/// Refuses a level that touches a parabolic inlet without spanning it.
pub(crate) fn check_inlets(cfg: &Config, geos: &[LevelGeometry]) -> Result<(), EngineError> {
    for (l, g) in geos.iter().enumerate().skip(1) {
        for fi in 0..6 {
            if g.interface[fi] {
                continue;
            }
            if let Face::Velocity {
                profile: crate::solver::Profile::Parabolic,
                ..
            } = cfg.faces[fi]
            {
                for b in 0..3 {
                    if b != fi / 2 && (g.interface[2 * b] || g.interface[2 * b + 1]) {
                        return Err(bad(
                            "bad_grid",
                            format!(
                                "level {l} touches a parabolic inlet: it must span the inlet face"
                            ),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Level `l`'s set-up from level 0's: `tau` and the body force rescaled, the domain faces it
/// touches, and a wall on its interface faces (the ghost cells' own update is overwritten every
/// step; any face will do).
pub(crate) fn level_config(cfg: &Config, g: &LevelGeometry, l: usize) -> Config {
    let k = (1u64 << l) as f64;
    let mut faces = cfg.faces;
    for fi in 0..6 {
        if g.interface[fi] {
            faces[fi] = Face::Wall { velocity: [0.0; 3] };
        }
    }
    Config {
        dims: g.dims,
        tau: k * (cfg.tau - 0.5) + 0.5,
        collision: cfg.collision,
        smagorinsky: cfg.smagorinsky,
        body_force: [
            cfg.body_force[0] / k,
            cfg.body_force[1] / k,
            cfg.body_force[2] / k,
        ],
        faces,
    }
}

/// Cells level `l` reports for: not covered by a finer level, not in its ghost layer or the
/// overlap.
pub(crate) fn ownership(geos: &[LevelGeometry], l: usize) -> Vec<bool> {
    let g = &geos[l];
    let child = geos.get(l + 1);
    let mut owned = vec![false; g.cells()];
    for (i, o) in owned.iter_mut().enumerate() {
        let k = coords(g.dims, i);
        let mut own = l == 0 || g.depth(k) >= 2;
        if own && let Some(c) = child {
            let b = c.block.expect("block");
            if (0..3).all(|a| k[a] >= b.lo[a] && k[a] < b.hi[a]) {
                let mut d = usize::MAX;
                for a in 0..3 {
                    if c.interface[2 * a] {
                        d = d.min(k[a] - b.lo[a]);
                    }
                    if c.interface[2 * a + 1] {
                        d = d.min(b.hi[a] - 1 - k[a]);
                    }
                }
                own = d == 0;
            }
        }
        *o = own;
    }
    owned
}

/// Whether level `l` holds the physical box `env` with [`BODY_MARGIN`] to its interface faces.
fn fits_in(
    geos: &[LevelGeometry],
    refined: [bool; 3],
    periodic: [bool; 3],
    l: usize,
    env: &[[f64; 3]; 2],
) -> bool {
    let g = &geos[l];
    let lo = g.to_lattice(env[0]);
    let hi = g.to_lattice(env[1]);
    for a in 0..3 {
        if !refined[a] {
            continue;
        }
        let n = g.dims[a] as f64;
        let periodic = periodic[a];
        if g.interface[2 * a] {
            if lo[a] < BODY_MARGIN - 0.5 {
                return false;
            }
        } else if !periodic && lo[a] < -0.5 {
            return false;
        }
        if g.interface[2 * a + 1] {
            if hi[a] > n - 0.5 - BODY_MARGIN {
                return false;
            }
        } else if !periodic && hi[a] > n - 0.5 {
            return false;
        }
    }
    true
}

/// Whether `env` comes within [`NEST_MARGIN`] level `l` cells of the level `l + 1` block.
fn near_child_in(
    geos: &[LevelGeometry],
    refined: [bool; 3],
    l: usize,
    env: &[[f64; 3]; 2],
) -> bool {
    let Some(c) = geos.get(l + 1) else {
        return false;
    };
    let b = c.block.expect("block");
    let g = &geos[l];
    let lo = g.to_lattice(env[0]);
    let hi = g.to_lattice(env[1]);
    let m = NEST_MARGIN as f64;
    (0..3).all(|a| {
        !refined[a] || (hi[a] >= b.lo[a] as f64 - m - 0.5 && lo[a] <= b.hi[a] as f64 + m - 0.5)
    })
}

/// [`Hierarchy::place`] on a level layout.
pub(crate) fn place_in(
    geos: &[LevelGeometry],
    refined: [bool; 3],
    periodic: [bool; 3],
    env: [[f64; 3]; 2],
) -> Result<usize, EngineError> {
    if env.iter().flatten().any(|v| !v.is_finite()) || (0..3).any(|a| env[0][a] > env[1][a]) {
        return Err(bad("bad_parameter", "bad body envelope"));
    }
    if !fits_in(geos, refined, periodic, 0, &env) {
        return Err(bad("bad_parameter", "the body leaves the domain"));
    }
    let mut l = 0;
    while l + 1 < geos.len() && fits_in(geos, refined, periodic, l + 1, &env) {
        l += 1;
    }
    if near_child_in(geos, refined, l, &env) {
        return Err(bad(
            "crosses_interface",
            format!(
                "the body (envelope {:?} to {:?}) crosses the interface between levels {l} and {}: enlarge the level {} block or move the body",
                env[0],
                env[1],
                l + 1,
                l + 1
            ),
        ));
    }
    Ok(l)
}

struct Level {
    geo: LevelGeometry,
    solver: Solver,
    /// Cells this level reports for (not covered by a finer level, not in the ghost layer or
    /// the overlap).
    owned: Vec<bool>,
    /// Static shapes on this level, with their interpolated-wall flag.
    shapes: Vec<(Shape, bool)>,
    /// Force and torque of the static solids, mean over the substeps of the last level-0 step,
    /// level 0 units.
    force: [f64; 3],
    torque: [f64; 3],
    prev_u: Vec<[f64; 3]>,
}

struct BodyEntry {
    level: usize,
    index: usize,
    axis: Option<[f64; 3]>,
    load: BodyLoad,
}

/// Sizes of one level, for reports.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LevelReport {
    pub level: usize,
    pub dims: [usize; 3],
    pub cells: usize,
    pub owned_cells: usize,
    pub dx: f64,
    pub dt: f64,
    pub tau: f64,
    pub memory_bytes: usize,
}

/// Static nested refinement: one [`Solver`] per level, coupled every step (module doc).
pub struct Hierarchy {
    levels: Vec<Level>,
    couplings: Vec<Coupling>,
    bodies: Vec<BodyEntry>,
    refined: [bool; 3],
    dim: i32,
    torque_center: [f64; 3],
    steps: u64,
    /// Target mass of the optional closed-domain mass correction.
    mass_target: Option<f64>,
}

/// A physical motion (seconds, frame units, radians per second) seen from a level's lattice.
pub(crate) fn level_motion(m: &Motion, geo: &LevelGeometry) -> Motion {
    if matches!(m, Motion::Fixed) {
        return Motion::Fixed;
    }
    let m = m.clone();
    let (dx, dt, origin) = (geo.dx, geo.dt, geo.origin);
    let map = move |p: [f64; 3]| {
        [
            (p[0] - origin[0]) / dx - 0.5,
            (p[1] - origin[1]) / dx - 0.5,
            (p[2] - origin[2]) / dx - 0.5,
        ]
    };
    Motion::function(move |t| {
        let s = m.state(t * dt);
        RigidState {
            rotation: s.rotation,
            reference: map(s.reference),
            position: map(s.position),
            omega: [s.omega[0] * dt, s.omega[1] * dt, s.omega[2] * dt],
            velocity: [
                s.velocity[0] * dt / dx,
                s.velocity[1] * dt / dx,
                s.velocity[2] * dt / dx,
            ],
        }
    })
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    [a[0] / n, a[1] / n, a[2] / n]
}

/// Box swept by a box `lo..hi` turning about `axis` through `center`.
fn rotation_envelope(
    lo: [f64; 3],
    hi: [f64; 3],
    center: [f64; 3],
    axis: [f64; 3],
) -> [[f64; 3]; 2] {
    let a = unit(axis);
    let (mut r, mut h0, mut h1) = (0.0f64, f64::INFINITY, f64::NEG_INFINITY);
    for corner in 0..8 {
        let p = [
            if corner & 1 == 0 { lo[0] } else { hi[0] },
            if corner & 2 == 0 { lo[1] } else { hi[1] },
            if corner & 4 == 0 { lo[2] } else { hi[2] },
        ];
        let d = [p[0] - center[0], p[1] - center[1], p[2] - center[2]];
        let h = d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
        let perp = [d[0] - h * a[0], d[1] - h * a[1], d[2] - h * a[2]];
        r = r.max((perp[0] * perp[0] + perp[1] * perp[1] + perp[2] * perp[2]).sqrt());
        h0 = h0.min(h);
        h1 = h1.max(h);
    }
    let mut out = [[0.0; 3]; 2];
    for k in 0..3 {
        let e = r * (1.0 - a[k] * a[k]).max(0.0).sqrt();
        let (x0, x1) = (a[k] * h0, a[k] * h1);
        out[0][k] = center[k] + x0.min(x1) - e;
        out[1][k] = center[k] + x0.max(x1) + e;
    }
    out
}

/// The box a body stays inside over its whole motion, when it follows from its bounds and its
/// motion: fixed bodies, and bodies that only turn about a fixed axis (a steady rotation
/// without translation, or a schedule without displacement). `None` otherwise (pass an
/// envelope to [`Hierarchy::add_body`]).
pub fn swept_envelope(body: &Body) -> Option<[[f64; 3]; 2]> {
    let (lo, hi) = body.bounds?;
    match &body.motion {
        Motion::Fixed => Some([lo, hi]),
        Motion::Steady {
            center,
            axis,
            velocity,
            ..
        } if *velocity == [0.0; 3] => Some(rotation_envelope(lo, hi, *center, *axis)),
        Motion::Schedule {
            center,
            axis,
            samples,
        } if samples.iter().all(|s| s.displacement == [0.0; 3]) => {
            Some(rotation_envelope(lo, hi, *center, *axis))
        }
        _ => None,
    }
}

/// Bounding box of a shape, when it is bounded.
pub fn shape_envelope(s: &Shape) -> Option<[[f64; 3]; 2]> {
    match s {
        Shape::Mesh { mesh, transform } => {
            let (lo, hi) = mesh.mesh.bbox_transformed(transform);
            Some([lo, hi])
        }
        _ => shape_bounds(s).map(|(lo, hi)| [lo, hi]),
    }
}

impl Hierarchy {
    /// Builds the levels. `cfg` is level 0 (its dims, relaxation time, collision, Smagorinsky
    /// constant, uniform body force and faces); every finer level gets `tau` and the body force
    /// rescaled, the domain faces it touches and a ghost layer on its other faces. `frame`
    /// places level 0 in physical units (bodies and shapes are given in those units);
    /// `blocks[k]` is level `k + 1`'s block in level `k` cells.
    pub fn new(cfg: Config, frame: Frame, blocks: &[Block]) -> Result<Hierarchy, EngineError> {
        let periodic = periodic_of(&cfg.faces);
        let geos = build_geometry(cfg.dims, periodic, frame, blocks)?;
        let refined = refined_axes(cfg.dims, periodic);
        check_inlets(&cfg, &geos)?;
        let mut levels = Vec::with_capacity(geos.len());
        for (l, g) in geos.iter().enumerate() {
            let solver = Solver::new(level_config(&cfg, g, l))?;
            levels.push(Level {
                geo: g.clone(),
                solver,
                owned: ownership(&geos, l),
                shapes: Vec::new(),
                force: [0.0; 3],
                torque: [0.0; 3],
                prev_u: Vec::new(),
            });
        }
        let couplings = (0..geos.len() - 1)
            .map(|l| build_coupling(&geos[l], &geos[l + 1], refined, periodic))
            .collect();
        Ok(Hierarchy {
            levels,
            couplings,
            bodies: Vec::new(),
            refined,
            dim: refined.iter().filter(|r| **r).count() as i32,
            torque_center: frame.origin,
            steps: 0,
            mass_target: None,
        })
    }

    /// From a physical plan; `cfg.dims` is replaced by the plan's level 0 dims and `dt` is
    /// level 0's time step.
    pub fn from_plan(
        plan: &RefinementPlan,
        mut cfg: Config,
        dt: f64,
    ) -> Result<Hierarchy, EngineError> {
        cfg.dims = plan.base_dims;
        if periodic_of(&cfg.faces) != plan.periodic {
            return Err(bad(
                "bad_boundary",
                "the plan and the faces disagree on periodic axes",
            ));
        }
        let frame = Frame {
            dx: plan.dx0,
            dt,
            origin: plan.origin,
        };
        Hierarchy::new(cfg, frame, &plan.blocks)
    }

    /// Number of levels.
    pub fn levels(&self) -> usize {
        self.levels.len()
    }
    /// Level `l`'s solver.
    pub fn level(&self, l: usize) -> &Solver {
        &self.levels[l].solver
    }
    /// Level `l`'s solver, for set-up the hierarchy does not wrap (a sponge, a force field).
    /// Solid cells must stay clear of the coupling cells ([`Hierarchy::check_interfaces`]).
    pub fn level_mut(&mut self, l: usize) -> &mut Solver {
        &mut self.levels[l].solver
    }
    /// Level `l`'s placement.
    pub fn geometry(&self, l: usize) -> &LevelGeometry {
        &self.levels[l].geo
    }
    /// Level `l`'s ownership mask (cell index order).
    pub fn owned(&self, l: usize) -> &[bool] {
        &self.levels[l].owned
    }
    /// Ghost cells of level `l` (rebuilt from level `l - 1` every step; their own update and
    /// macroscopic values are not meaningful). Empty for level 0.
    pub fn ghosts(&self, l: usize) -> &[usize] {
        if l == 0 {
            &[]
        } else {
            &self.couplings[l - 1].ghosts
        }
    }
    /// Level 0 steps run.
    pub fn steps(&self) -> u64 {
        self.steps
    }
    /// Refined axes (an axis with one periodic cell is not refined).
    pub fn refined_axes(&self) -> [bool; 3] {
        self.refined
    }

    /// Per-level sizes.
    pub fn report(&self) -> Vec<LevelReport> {
        self.levels
            .iter()
            .enumerate()
            .map(|(l, lv)| LevelReport {
                level: l,
                dims: lv.geo.dims,
                cells: lv.geo.cells(),
                owned_cells: lv.owned.iter().filter(|o| **o).count(),
                dx: lv.geo.dx,
                dt: lv.geo.dt,
                tau: lv.solver.config().tau,
                memory_bytes: lv.geo.cells() * BYTES_PER_CELL,
            })
            .collect()
    }
    /// Cells over all levels.
    pub fn total_cells(&self) -> usize {
        self.levels.iter().map(|l| l.geo.cells()).sum()
    }
    /// Memory estimate of all levels (bytes).
    pub fn memory_bytes(&self) -> usize {
        self.total_cells() * BYTES_PER_CELL
    }

    /// Sets every level to the equilibrium of `init(p) -> (rho, u)` at its cell centres
    /// (physical point `p`, lattice density and velocity, which are the same on all levels).
    /// Under a body force the populations carry the momentum `rho u - F/2` of the level's own
    /// force, so that the velocity the solver reads, `(j + F/2) / rho`, is `u` on every level
    /// (a plain equilibrium would start each level half of its own step's force ahead, which
    /// differs between levels).
    pub fn init(&mut self, init: impl Fn([f64; 3]) -> (f64, [f64; 3]) + Sync) {
        for lv in &mut self.levels {
            let g = lv.geo.clone();
            let uniform = lv.solver.config().body_force;
            let field = lv.solver.force_field().map(|f| f.to_vec());
            let dims = g.dims;
            lv.solver.init(|x, y, z| {
                let (rho, u) = init(g.to_physical([x as f64, y as f64, z as f64]));
                let f = match &field {
                    Some(ff) => ff[index(dims, [x, y, z])],
                    None => uniform,
                };
                let k = 0.5 / rho;
                (rho, [u[0] - k * f[0], u[1] - k * f[1], u[2] - k * f[2]])
            });
        }
        for c in &mut self.couplings {
            c.prev = None;
        }
    }

    /// Changes the uniform body force (level 0 lattice units; finer levels get it rescaled).
    pub fn set_body_force(&mut self, g: [f64; 3]) {
        for (l, lv) in self.levels.iter_mut().enumerate() {
            let k = (1u64 << l) as f64;
            lv.solver.set_body_force([g[0] / k, g[1] / k, g[2] / k]);
        }
    }

    /// Outlet sponge of `cells` level 0 cells (more on finer levels touching an outlet).
    pub fn set_sponge(&mut self, cells: usize, strength: f64) {
        self.set_absorbing_layer(cells, strength, None);
    }

    /// Absorbing layer of `cells` level 0 cells in front of the pressure faces, as
    /// [`Solver::set_absorbing_layer`]: every level that touches such a face gets the same
    /// physical thickness (`cells << l`) and filter time (`filter_steps << l` of its steps).
    /// The per-step rate `strength` is kept on every level, so finer levels, which take more
    /// steps, absorb at least as hard as level 0.
    pub fn set_absorbing_layer(&mut self, cells: usize, strength: f64, filter_steps: Option<f64>) {
        for (l, lv) in self.levels.iter_mut().enumerate() {
            let k = (1u64 << l) as f64;
            lv.solver.set_absorbing_layer(cells << l, strength, filter_steps.map(|t| t * k));
        }
    }

    /// Torque reference point (physical) for [`Hierarchy::torque`].
    pub fn set_torque_center(&mut self, p: [f64; 3]) {
        self.torque_center = p;
        for lv in &mut self.levels {
            lv.solver.torque_center = lv.geo.to_lattice(p);
        }
    }

    fn geos(&self) -> Vec<LevelGeometry> {
        self.levels.iter().map(|l| l.geo.clone()).collect()
    }

    /// The finest level whose block holds `env` (physical box) with [`BODY_MARGIN`] to spare;
    /// an error when the box reaches a level interface.
    pub fn place(&self, env: [[f64; 3]; 2]) -> Result<usize, EngineError> {
        let periodic = periodic_of(&self.levels[0].solver.config().faces);
        place_in(&self.geos(), self.refined, periodic, env)
    }

    /// Adds a static solid shape (frame units; meshes included), on the finest level that holds
    /// it. `bounds` overrides the shape's own bounding box (needed for unbounded cylinders).
    /// `interpolated` gives its links Bouzidi wall distances. Returns the level.
    pub fn add_solid(
        &mut self,
        shape: Shape,
        bounds: Option<[[f64; 3]; 2]>,
        interpolated: bool,
    ) -> Result<usize, EngineError> {
        let env = bounds
            .or_else(|| shape_envelope(&shape))
            .ok_or_else(|| bad("bad_parameter", "the shape is unbounded: pass its bounds"))?;
        let l = self.place(env)?;
        let lv = &mut self.levels[l];
        lv.shapes.push((shape, interpolated));
        let shapes: Vec<Shape> = lv.shapes.iter().map(|s| s.0.clone()).collect();
        let g = lv.geo.clone();
        let mask = voxelize(&shapes, g.dims, g.dx, g.origin);
        lv.solver.set_solid_mask(&mask)?;
        let interp: Vec<Shape> = lv
            .shapes
            .iter()
            .filter(|s| s.1)
            .map(|s| s.0.clone())
            .collect();
        if !interp.is_empty() {
            lv.solver
                .set_wall_distance(wall_distance(&interp, g.dx, g.origin));
        }
        self.check_interfaces()?;
        Ok(l)
    }

    /// Adds a moving (or fixed) body: geometry in frame units, motion in physical units
    /// (seconds, frame lengths, radians per second; the body frame is the frame of the
    /// geometry). `envelope` is the box it stays inside over the run, derived by
    /// [`swept_envelope`] when omitted. Placed on the finest level that holds it; returns the
    /// body index.
    pub fn add_body(
        &mut self,
        body: Body,
        envelope: Option<[[f64; 3]; 2]>,
    ) -> Result<usize, EngineError> {
        body.validate()?;
        let env = envelope.or_else(|| swept_envelope(&body)).ok_or_else(|| {
            bad(
                "bad_parameter",
                "the body's envelope does not follow from its bounds and motion: pass one",
            )
        })?;
        let l = self.place(env)?;
        let g = self.levels[l].geo.clone();
        let mut b = body.clone().on_grid(g.dx, g.origin);
        b.motion = level_motion(&body.motion, &g);
        let index = self.levels[l].solver.add_body(b)?;
        self.bodies.push(BodyEntry {
            level: l,
            index,
            axis: body.motion.axis(),
            load: BodyLoad::default(),
        });
        self.check_interfaces()?;
        Ok(self.bodies.len() - 1)
    }

    /// Level of body `i`.
    pub fn body_level(&self, i: usize) -> usize {
        self.bodies[i].level
    }

    /// Checks that no coupling cell is solid (bodies and shapes clear of the interfaces).
    pub fn check_interfaces(&mut self) -> Result<(), EngineError> {
        for (l, c) in self.couplings.iter().enumerate() {
            let p = &self.levels[l].solver;
            let ch = &self.levels[l + 1].solver;
            let bad_p = c
                .stencil
                .iter()
                .chain(c.restrict.iter())
                .any(|&i| p.is_solid_cell(i));
            let bad_c = c
                .ghosts
                .iter()
                .chain(c.children.iter())
                .any(|&i| ch.is_solid_cell(i));
            if bad_p || bad_c {
                return Err(bad(
                    "crosses_interface",
                    format!(
                        "a solid reaches the interface between levels {l} and {}",
                        l + 1
                    ),
                ));
            }
        }
        Ok(())
    }

    /// One level 0 step (`2^l` steps of level `l`).
    pub fn step(&mut self) {
        for lv in &mut self.levels {
            lv.force = [0.0; 3];
            lv.torque = [0.0; 3];
        }
        for b in &mut self.bodies {
            b.load = BodyLoad::default();
        }
        self.advance(0);
        self.steps += 1;
        if let Some(m0) = self.mass_target {
            let vol = self.sum_owned(|_| [1.0, 0.0, 0.0])[0];
            let d = (m0 - self.mass()) / vol;
            for lv in &mut self.levels {
                lv.solver.add_density(d);
            }
        }
    }

    /// Mass correction for closed domains (no inlet or outlet). The coupling is not
    /// conservative: the populations streamed across an interface come from interpolated
    /// moments, not from matched fluxes, so the two levels' truncation errors (wall slip, the
    /// force term) create or destroy a little mass every step. In a closed box the density then
    /// drifts linearly (8e-10 of the mass per step in the H = 8 Poiseuille test) and a steady
    /// state is never reached. When on, every step adds the missing mass back as a uniform
    /// density shift of all fluid cells (momentum unchanged), holding the owned mass at its value
    /// when this is called. Leave it off with inlets or outlets, which fix the density
    /// themselves.
    pub fn set_mass_correction(&mut self, on: bool) {
        self.mass_target = on.then(|| self.mass());
    }

    /// Runs `n` level 0 steps.
    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }

    /// One step of level `l` and, recursively, two of each finer level. Time levels: after
    /// `k` steps a level's buffer holds the post-collision populations of its state at time
    /// `k - 1` (its own steps), and the pull of that buffer is its state at time `k`. So with
    /// level `l` at `k` steps and level `l + 1` at `2k`: the parent's pull is the state at
    /// `k`; the child's ghosts must stream out the state at `k - 1/2` (mean of the parent's
    /// last two pulls) for its first substep and at `k` for its second; and the parent's
    /// restriction band in the buffer its step produced must hold the state at `k`, which the
    /// child's pull gives before its first substep.
    fn advance(&mut self, l: usize) {
        let has_child = l + 1 < self.levels.len();
        if has_child {
            let next = level_moments(&mut self.levels[l].solver, &self.couplings[l].stencil);
            let c = &mut self.couplings[l];
            if c.prev.is_none() {
                // First step after an init: the state one step back, as far as it is known
                // (the body force has not acted yet).
                let s = &self.levels[l].solver;
                let prev = c
                    .stencil
                    .iter()
                    .zip(&next)
                    .map(|(&i, m)| {
                        let f = s.cell_force(i);
                        let mut p = *m;
                        for a in 0..3 {
                            p[1 + a] -= f[a] / m[0];
                        }
                        p
                    })
                    .collect();
                c.prev = Some(prev);
            }
            c.next = next;
        }
        self.levels[l].solver.step();
        self.accumulate(l);
        if !has_child {
            return;
        }
        {
            let c = &self.couplings[l];
            let prev = c.prev.as_ref().expect("previous moments");
            let mid: Vec<Mom> = prev
                .par_iter()
                .zip(c.next.par_iter())
                .map(|(a, b)| {
                    let mut m = [0.0; 10];
                    for k in 0..10 {
                        m[k] = 0.5 * (a[k] + b[k]);
                    }
                    m
                })
                .collect();
            write_ghosts(&mut self.levels[l + 1].solver, c, &mid);
        }
        let cm = level_moments(&mut self.levels[l + 1].solver, &self.couplings[l].children);
        self.advance(l + 1);
        {
            let c = &self.couplings[l];
            write_ghosts(&mut self.levels[l + 1].solver, c, &c.next);
        }
        self.advance(l + 1);
        restrict(&mut self.levels[l].solver, &self.couplings[l], &cm);
        let c = &mut self.couplings[l];
        c.prev = Some(std::mem::take(&mut c.next));
    }

    /// Force scale from level `l` to level 0 lattice units.
    fn force_scale(&self, l: usize) -> f64 {
        0.5f64.powi(l as i32 * (self.dim - 1))
    }
    fn torque_scale(&self, l: usize) -> f64 {
        0.5f64.powi(l as i32 * self.dim)
    }

    fn accumulate(&mut self, l: usize) {
        let sub = 0.5f64.powi(l as i32);
        let (fs, ts) = (self.force_scale(l) * sub, self.torque_scale(l) * sub);
        let lv = &mut self.levels[l];
        let (f, t) = (lv.solver.force(), lv.solver.torque());
        for a in 0..3 {
            lv.force[a] += f[a] * fs;
            lv.torque[a] += t[a] * ts;
        }
        for b in &mut self.bodies {
            if b.level != l {
                continue;
            }
            let s = self.levels[l].solver.body_load(b.index);
            for a in 0..3 {
                b.load.force[a] += s.force[a] * fs;
                b.load.torque[a] += s.torque[a] * ts;
                b.load.exchange_force[a] += s.exchange_force[a] * fs;
                b.load.exchange_torque[a] += s.exchange_torque[a] * ts;
            }
            b.load.covered += s.covered;
            b.load.refilled += s.refilled;
        }
    }

    /// Force of the fluid on the static solids of all levels, mean over the last level 0 step,
    /// level 0 lattice units (summed level by level from level 0).
    pub fn force(&self) -> [f64; 3] {
        self.levels.iter().fold([0.0; 3], |a, l| {
            [a[0] + l.force[0], a[1] + l.force[1], a[2] + l.force[2]]
        })
    }
    /// Torque of the same about [`Hierarchy::set_torque_center`], level 0 lattice units.
    pub fn torque(&self) -> [f64; 3] {
        self.levels.iter().fold([0.0; 3], |a, l| {
            [a[0] + l.torque[0], a[1] + l.torque[1], a[2] + l.torque[2]]
        })
    }
    /// Loads on body `i`, mean over the last level 0 step, level 0 lattice units (torques about
    /// the body's motion centre); `covered` and `refilled` are summed over the substeps.
    pub fn body_load(&self, i: usize) -> BodyLoad {
        self.bodies[i].load
    }
    /// Torque on body `i` about its motion axis, level 0 units.
    pub fn body_axis_torque(&self, i: usize) -> Option<f64> {
        let b = &self.bodies[i];
        let a = b.axis?;
        let t = b.load.torque;
        Some(t[0] * a[0] + t[1] * a[1] + t[2] * a[2])
    }

    fn volume(&self, l: usize) -> f64 {
        0.5f64.powi(l as i32 * self.dim)
    }

    /// Mass of the fluid over the owned cells of every level, level 0 cell volumes, summed
    /// level by level, per plane.
    pub fn mass(&self) -> f64 {
        self.sum_owned(|m| [m[0], 0.0, 0.0])[0]
    }
    /// Momentum `sum rho u` of the same cells.
    pub fn momentum(&self) -> [f64; 3] {
        self.sum_owned(|m| [m[0] * m[1], m[0] * m[2], m[0] * m[3]])
    }

    fn sum_owned(&self, f: impl Fn(&[f64; 4]) -> [f64; 3] + Sync) -> [f64; 3] {
        let mut total = [0.0; 3];
        for (l, lv) in self.levels.iter().enumerate() {
            let d = lv.geo.dims;
            let plane = d[0] * d[1];
            let s = &lv.solver;
            let per: Vec<[f64; 3]> = (0..d[2])
                .into_par_iter()
                .map(|z| {
                    let mut acc = [0.0; 3];
                    for i in z * plane..(z + 1) * plane {
                        if lv.owned[i] && !s.is_solid_cell(i) {
                            let v = f(&s.macroscopic()[i]);
                            for a in 0..3 {
                                acc[a] += v[a];
                            }
                        }
                    }
                    acc
                })
                .collect();
            let vol = self.volume(l);
            let mut lsum = [0.0; 3];
            for p in &per {
                for a in 0..3 {
                    lsum[a] += p[a];
                }
            }
            for a in 0..3 {
                total[a] += lsum[a] * vol;
            }
        }
        total
    }

    /// Relative L2 change of the velocity over the owned cells (cell volume weighted) since
    /// the previous call; 1 on the first call.
    pub fn relative_change(&mut self) -> f64 {
        let (mut d, mut s) = (0.0, 0.0);
        let mut first = false;
        for l in 0..self.levels.len() {
            let vol = self.volume(l);
            let lv = &mut self.levels[l];
            let n = lv.geo.cells();
            if lv.prev_u.len() != n {
                lv.prev_u = vec![[0.0; 3]; n];
                first = true;
            }
            let plane = lv.geo.dims[0] * lv.geo.dims[1];
            let mac = lv.solver.macroscopic();
            let owned = &lv.owned;
            let solver = &lv.solver;
            let sums: Vec<(f64, f64)> = lv
                .prev_u
                .par_chunks_mut(plane)
                .enumerate()
                .map(|(z, pu)| {
                    let (mut dd, mut ss) = (0.0, 0.0);
                    for (c, p) in pu.iter_mut().enumerate() {
                        let i = z * plane + c;
                        if !owned[i] || solver.is_solid_cell(i) {
                            continue;
                        }
                        let u = [mac[i][1], mac[i][2], mac[i][3]];
                        for a in 0..3 {
                            dd += (u[a] - p[a]) * (u[a] - p[a]);
                            ss += u[a] * u[a];
                        }
                        *p = u;
                    }
                    (dd, ss)
                })
                .collect();
            for (a, b) in sums {
                d += a * vol;
                s += b * vol;
            }
        }
        if first {
            return 1.0;
        }
        if s == 0.0 {
            return if d == 0.0 { 0.0 } else { f64::INFINITY };
        }
        (d / s).sqrt()
    }

    /// Runs until [`Hierarchy::relative_change`] measured every `every` level 0 steps falls
    /// under `tol`, or `max` steps. Returns `(steps run, converged)`.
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

    /// The finest level owning the cell nearest to the physical point `p`, with that cell.
    pub fn locate(&self, p: [f64; 3]) -> Option<(usize, usize)> {
        for l in (0..self.levels.len()).rev() {
            let g = &self.levels[l].geo;
            let c = g.to_lattice(p);
            let mut k = [0usize; 3];
            let mut inside = true;
            for a in 0..3 {
                if !self.refined[a] {
                    continue;
                }
                let r = c[a].round();
                if r < 0.0 || r >= g.dims[a] as f64 {
                    inside = false;
                    break;
                }
                k[a] = r as usize;
            }
            if !inside {
                continue;
            }
            let i = index(g.dims, k);
            if self.levels[l].owned[i] {
                return Some((l, i));
            }
        }
        None
    }

    /// Density and velocity at a physical point, trilinear on the finest level owning it.
    pub fn sample(&self, p: [f64; 3]) -> Option<[f64; 4]> {
        let (l, _) = self.locate(p)?;
        let g = &self.levels[l].geo;
        Some(self.levels[l].solver.sample(g.to_lattice(p)))
    }
}

/// Refinement laid out in physical units.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RefinementPlan {
    /// Domain size and corner.
    pub size: [f64; 3],
    pub origin: [f64; 3],
    /// Level 0 cell edge (`finest_dx * 2^(levels - 1)`).
    pub dx0: f64,
    pub base_dims: [usize; 3],
    pub periodic: [bool; 3],
    pub blocks: Vec<Block>,
    pub levels: Vec<LevelGeometry>,
}

impl RefinementPlan {
    /// Domain `size` with its corner at `origin`, finest cell edge `finest_dx`, and refinement
    /// boxes `[min, max]` from the coarsest to the finest (each inside the previous one), all
    /// in the same physical units. Level 0 has `boxes.len() + 1` levels' worth of doubling over
    /// the finest; its dims are rounded up, so the domain may grow by up to one level 0 cell.
    /// Each box grows to whole parent cells; a box that comes within two parent cells of a
    /// domain face is extended to it.
    pub fn new(
        size: [f64; 3],
        origin: [f64; 3],
        finest_dx: f64,
        boxes: &[[[f64; 3]; 2]],
        periodic: [bool; 3],
    ) -> Result<RefinementPlan, EngineError> {
        if !(finest_dx > 0.0 && finest_dx.is_finite())
            || size.iter().any(|s| s.is_nan() || *s <= 0.0)
        {
            return Err(bad("bad_units", "size and finest dx must be positive"));
        }
        let dx0 = finest_dx * (1u64 << boxes.len()) as f64;
        let mut base_dims = [0usize; 3];
        for a in 0..3 {
            base_dims[a] = ((size[a] / dx0) - 1e-9).ceil().max(1.0) as usize;
        }
        let frame = Frame {
            dx: dx0,
            dt: 1.0,
            origin,
        };
        let refined = refined_axes(base_dims, periodic);
        let mut blocks: Vec<Block> = Vec::new();
        for bx in boxes {
            let geos = build_geometry(base_dims, periodic, frame, &blocks)?;
            let p = geos.last().expect("level");
            let mut b = Block::new([0; 3], [1; 3]);
            for a in 0..3 {
                if !refined[a] {
                    continue;
                }
                let n = p.dims[a];
                let lo = ((bx[0][a] - p.origin[a]) / p.dx + 1e-9).floor().max(0.0) as usize;
                let hi = (((bx[1][a] - p.origin[a]) / p.dx - 1e-9).ceil() as usize).min(n);
                let (mut lo, mut hi) = (lo.min(n), hi.max(lo.min(n)));
                // Within two cells of a domain face: extend to it (a periodic axis is then
                // spanned whole, since a block may only touch periodic faces that way).
                let near_lo = !p.interface[2 * a] && lo < 2;
                let near_hi = !p.interface[2 * a + 1] && n - hi < 2;
                if periodic[a] && (near_lo || near_hi) {
                    lo = 0;
                    hi = n;
                } else {
                    if near_lo {
                        lo = 0;
                    }
                    if near_hi {
                        hi = n;
                    }
                }
                b.lo[a] = lo;
                b.hi[a] = hi;
            }
            blocks.push(b);
        }
        let levels = build_geometry(base_dims, periodic, frame, &blocks)?;
        Ok(RefinementPlan {
            size,
            origin,
            dx0,
            base_dims,
            periodic,
            blocks,
            levels,
        })
    }

    /// Cells per level.
    pub fn cells(&self) -> Vec<usize> {
        self.levels.iter().map(|l| l.cells()).collect()
    }
    /// Cells over all levels.
    pub fn total_cells(&self) -> usize {
        self.cells().iter().sum()
    }
    /// Cells of the domain at the finest spacing everywhere.
    pub fn uniform_cells(&self) -> f64 {
        let dx = self.levels.last().expect("level").dx;
        self.size.iter().map(|s| (s / dx).ceil()).product()
    }
    /// Memory estimate (bytes).
    pub fn memory_bytes(&self) -> usize {
        self.total_cells() * BYTES_PER_CELL
    }
    /// Memory estimate of the GPU hierarchy (bytes, [`GPU_BYTES_PER_CELL`] per cell).
    pub fn gpu_memory_bytes(&self) -> usize {
        self.total_cells() * GPU_BYTES_PER_CELL
    }
    /// Level 0 units for a reference velocity at a lattice Mach number (the same lattice
    /// velocity on every level), and the relaxation time of each level for `fluid`.
    pub fn units(
        &self,
        fluid: Fluid,
        u_ref: f64,
        mach: f64,
    ) -> Result<(Units, Vec<f64>), EngineError> {
        let u = Units::from_mach(self.dx0, u_ref, fluid.density, mach)?;
        let tau0 = u.tau(fluid.viscosity);
        let taus = (0..self.levels.len())
            .map(|l| (1u64 << l) as f64 * (tau0 - 0.5) + 0.5)
            .collect();
        Ok((u, taus))
    }
}

/// Nested refinement boxes around a body box `min..max`: the finest one `margin_cells` finest
/// cells larger on every side, each coarser one `margin_cells` of its own cells larger than
/// the next finer. `levels` refined levels; coarsest box first (the order
/// [`RefinementPlan::new`] takes).
pub fn boxes_around(
    min: [f64; 3],
    max: [f64; 3],
    finest_dx: f64,
    levels: usize,
    margin_cells: f64,
) -> Vec<[[f64; 3]; 2]> {
    let mut out = Vec::with_capacity(levels);
    let (mut lo, mut hi) = (min, max);
    let mut dx = finest_dx;
    for _ in 0..levels {
        for a in 0..3 {
            lo[a] -= margin_cells * dx;
            hi[a] += margin_cells * dx;
        }
        out.push([lo, hi]);
        dx *= 2.0;
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadratic_weights() {
        let w = weights_1d(5, -0.25, 20, false);
        let sum: f64 = w.iter().map(|e| e.1).sum();
        assert!((sum - 1.0).abs() < 1e-15);
        assert_eq!(w, vec![(4, 5.0 / 32.0), (5, 30.0 / 32.0), (6, -3.0 / 32.0)]);
        // One-sided next to a face, exact on a parabola.
        let w = weights_1d(0, -0.25, 20, false);
        let x: f64 = -0.25;
        let v: f64 = w.iter().map(|&(j, wt)| wt * (j as f64).powi(2)).sum();
        assert!((v - x * x).abs() < 1e-14);
        // Periodic with one cell.
        assert_eq!(weights_1d(0, 0.25, 1, true), vec![(0, 1.0)]);
    }

    #[test]
    fn moments_round_trip() {
        // Rebuilding the pre-collision state from its moments gives back the same moments.
        let m: Mom = [
            1.01, 0.03, -0.02, 0.01, 1e-3, -4e-4, -6e-4, 2e-4, -3e-4, 5e-4,
        ];
        let force = [1e-5, 0.0, -2e-5];
        for smag in [None, Some(0.14)] {
            let tau0 = 0.56;
            // Pre-collision populations as rebuild constructs them, before collision.
            let strain = &m[4..10];
            let mut tau = tau0;
            if let Some(cs) = smag {
                tau += 3.0 * std::f64::consts::SQRT_2 * cs * cs * norm6(strain);
            }
            let u = [m[1], m[2], m[3]];
            let fu = sym_fu(force, u);
            let mut pi = [0.0; 6];
            for a in 0..6 {
                pi[a] = -2.0 * m[0] * CS2 * tau * strain[a] - fu[a];
            }
            let mut f = [0.0; Q];
            equilibrium(m[0], u, &mut f);
            let tr = (pi[0] + pi[1] + pi[2]) * CS2;
            for q in 0..Q {
                let c = CF[q];
                let qp = c[0] * c[0] * pi[0]
                    + c[1] * c[1] * pi[1]
                    + c[2] * c[2] * pi[2]
                    + 2.0 * (c[0] * c[1] * pi[3] + c[0] * c[2] * pi[4] + c[1] * c[2] * pi[5])
                    - tr;
                f[q] +=
                    W[q] * (4.5 * qp - 1.5 * (c[0] * force[0] + c[1] * force[1] + c[2] * force[2]));
            }
            let back = moments_of(&f, force, tau0, smag);
            for k in 0..10 {
                assert!(
                    (back[k] - m[k]).abs() < 1e-14,
                    "{smag:?} {k}: {} vs {}",
                    back[k],
                    m[k]
                );
            }
        }
    }

    #[test]
    fn envelope_of_a_spinning_box() {
        let e = rotation_envelope(
            [-1.0, -0.2, -0.1],
            [1.0, 0.2, 0.1],
            [0.0; 3],
            [0.0, 0.0, 1.0],
        );
        let r = (1.0f64 + 0.04).sqrt();
        assert!((e[0][0] + r).abs() < 1e-12 && (e[1][1] - r).abs() < 1e-12);
        assert!((e[0][2] + 0.1).abs() < 1e-12 && (e[1][2] - 0.1).abs() < 1e-12);
    }
}
