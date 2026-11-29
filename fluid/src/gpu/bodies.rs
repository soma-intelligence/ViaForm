//! Moving rigid bodies for the GPU solver (VF-49): the host half.
//!
//! The same method as the CPU solver's moving bodies (`Solver::add_body`, see
//! `docs/fluid/ENGINE.md`), split between host and device:
//!
//! - Host, every step: pose at mid-step, re-voxelization inside the swept box through the inverse
//!   pose (rayon; meshes added with [`super::GpuSolver::add_mesh_body`] use the row voxeliser of
//!   [`Mesh::voxelize_into`] instead of one winding number per cell), new cell owners, the lists
//!   of covered and uncovered cells, the cell kinds around them, and the moving links (wall
//!   distance from the body's ray hit). Only these deltas go to the device: a scatter list of
//!   changed cell words, the link list, the covered and refilled cells, the body poses.
//! - Device: the scatter, the covered-cell momentum, the refill (equilibrium at the body velocity
//!   and the neighbours' density, plus the non-equilibrium part of the one or two old fluid cells
//!   the host picks along the link nearest the wall normal), the step kernel with the moving-wall rule (wall velocity and
//!   lever arm computed per link from the body's pose), and a per-body reduction of the loads.
//!
//! The host never reads populations back during a run, so its work for step `n + 1` overlaps
//! the device's step `n`. Everything is deterministic: lists are collected in index order and
//! sorted, the device reductions have a fixed shape, and the partials are added in f64 in
//! workgroup order.

use std::sync::Arc;

use rayon::prelude::*;

use crate::EngineError;
use crate::geometry::Shape;
use crate::lattice::{C, CF, Q, W};
use crate::mesh::{Mesh, MeshRef, Transform};
use crate::motion::{Body, Mat3, Motion, RigidState};
use crate::solver::{BULK, EDGE, Refill, SOLID};

/// Cell kind of a cell covered by a moving body (the step kernel treats it as solid and takes
/// the moving-wall rule on links into it).
pub(super) const BODY: u8 = 3;

/// Owner flag marking a body cell of the previous step while the owners are rebuilt.
const OLD: u16 = 0x8000;
/// No cell (refill records without a non-equilibrium source).
const NONE: u32 = u32::MAX;

/// A mesh body for the GPU solver's fast path: the mesh, its placement in its own units, the
/// motion and the grid map (the conventions of [`Body::on_grid`] and [`Shape::Mesh`]).
#[derive(Clone, Debug)]
pub struct MeshBody {
    pub mesh: MeshRef,
    /// Mesh to geometry units, as in `Shape::Mesh`.
    pub transform: Transform,
    pub motion: Motion,
    /// Cell edge in geometry units.
    pub h: f64,
    /// Corner of the grid in geometry units (cell `(i, j, k)` has its centre at
    /// `origin + (i + 1/2, j + 1/2, k + 1/2) h`).
    pub origin: [f64; 3],
}

impl MeshBody {
    /// The equivalent CPU body (same geometry, motion, grid map and bounds), for
    /// [`crate::Solver::add_body`]. Its inside test is the winding number per cell; the GPU
    /// solver's row voxeliser gives the same cells on a watertight mesh up to ties on the
    /// surface.
    pub fn body(&self) -> Body {
        let (lo, hi) = self.mesh.mesh.bbox_transformed(&self.transform);
        Body::new(
            Shape::Mesh {
                mesh: self.mesh.clone(),
                transform: self.transform,
            },
            self.motion.clone(),
        )
        .on_grid(self.h, self.origin)
        .with_bounds(lo, hi)
    }
}

/// Row voxelisation data of a mesh body.
#[derive(Clone)]
pub(super) struct MeshVox {
    pub(super) mesh: Arc<Mesh>,
    /// Mesh to lattice body frame (shape transform, then the grid map).
    pub(super) to_lattice: Transform,
    /// Mesh to geometry units, and the grid map (for the ray hits, done in the same order of
    /// operations as `Body::ray_hit` on a `Shape::Mesh`, so the wall distances are the CPU's
    /// to the bit).
    shape: Transform,
    h: f64,
    origin: [f64; 3],
}

impl MeshVox {
    pub(super) fn new(mb: &MeshBody) -> MeshVox {
        let grid = Transform {
            rotation: [1.0, 0.0, 0.0, 0.0],
            translation: [
                -mb.origin[0] / mb.h - 0.5,
                -mb.origin[1] / mb.h - 0.5,
                -mb.origin[2] / mb.h - 0.5,
            ],
            scale: 1.0 / mb.h,
        };
        MeshVox {
            mesh: mb.mesh.mesh.clone(),
            to_lattice: grid.then_after(&mb.transform),
            shape: mb.transform,
            h: mb.h,
            origin: mb.origin,
        }
    }

    /// `Body::ray_hit` of the mesh body, but searching only up to `t_max` (the BVH prunes every
    /// node farther than the link): the same hit when it is within `t_max`, `None` otherwise.
    fn ray_hit_within(&self, b: [f64; 3], d: [f64; 3], t_max: f64) -> Option<f64> {
        let h = self.h;
        let p = [
            self.origin[0] + (b[0] + 0.5) * h,
            self.origin[1] + (b[1] + 0.5) * h,
            self.origin[2] + (b[2] + 0.5) * h,
        ];
        let d = [d[0] * h, d[1] * h, d[2] * h];
        self.mesh.ray_hit_within(
            self.shape.inverse_apply(p),
            self.shape.inverse_direction(d),
            t_max,
        )
    }
}

/// Inclusive box of cells in unwrapped integer coordinates (may cross periodic faces).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Region {
    pub(super) lo: [i64; 3],
    pub(super) hi: [i64; 3],
}

impl Region {
    pub(super) fn width(&self, a: usize) -> usize {
        if self.hi[a] < self.lo[a] {
            0
        } else {
            (self.hi[a] - self.lo[a] + 1) as usize
        }
    }

    pub(super) fn len(&self) -> usize {
        self.width(0) * self.width(1) * self.width(2)
    }

    /// Cell `k` in z, y, x order.
    pub(super) fn at(&self, k: usize) -> [i64; 3] {
        let (w0, w1) = (self.width(0), self.width(1));
        [
            self.lo[0] + (k % w0) as i64,
            self.lo[1] + ((k / w0) % w1) as i64,
            self.lo[2] + (k / (w0 * w1)) as i64,
        ]
    }
}

pub(super) struct BodySlot {
    pub(super) body: Body,
    pub(super) vox: Option<MeshVox>,
    pub(super) state: RigidState,
    pub(super) region: Region,
    pub(super) covered: usize,
    pub(super) refilled: usize,
}

/// Grid facts the body update needs.
#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub(super) dims: [usize; 3],
    pub(super) periodic: [bool; 3],
}

impl Grid {
    /// Cell index of the unwrapped point `u`, wrapping periodic axes; `None` outside a
    /// non-periodic face.
    pub(super) fn wrap(&self, u: [i64; 3]) -> Option<usize> {
        let mut w = [0usize; 3];
        for a in 0..3 {
            let n = self.dims[a] as i64;
            let mut v = u[a];
            if v < 0 || v >= n {
                if !self.periodic[a] {
                    return None;
                }
                v = v.rem_euclid(n);
            }
            w[a] = v as usize;
        }
        Some((w[2] * self.dims[1] + w[1]) * self.dims[0] + w[0])
    }

    fn coords(&self, i: usize) -> [i64; 3] {
        let [nx, ny, _] = self.dims;
        [
            (i % nx) as i64,
            ((i / nx) % ny) as i64,
            (i / (nx * ny)) as i64,
        ]
    }
}

/// Kind of cell `i` from the static mask and the body owners, the CPU's `kind_at` with a
/// separate code for body cells.
pub(super) fn kind_of(solid: &[bool], owner: &[u16], g: Grid, i: usize) -> u8 {
    if solid[i] {
        return SOLID;
    }
    if !owner.is_empty() && owner[i] != 0 {
        return BODY;
    }
    let u = g.coords(i);
    for c in C.iter().skip(1) {
        let v = [u[0] + c[0] as i64, u[1] + c[1] as i64, u[2] + c[2] as i64];
        match g.wrap(v) {
            None => return EDGE,
            Some(j) if solid[j] || (!owner.is_empty() && owner[j] != 0) => return EDGE,
            _ => {}
        }
    }
    BULK
}

pub(super) fn f64x(u: [i64; 3]) -> [f64; 3] {
    [u[0] as f64, u[1] as f64, u[2] as f64]
}

pub(super) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Unit quaternion `[w, x, y, z]` of a rotation matrix (Shepperd's method).
fn quaternion(m: &Mat3) -> [f64; 4] {
    let tr = m[0][0] + m[1][1] + m[2][2];
    let q = if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [
            0.25 * s,
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
        ]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        [
            (m[2][1] - m[1][2]) / s,
            0.25 * s,
            (m[0][1] + m[1][0]) / s,
            (m[0][2] + m[2][0]) / s,
        ]
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        [
            (m[0][2] - m[2][0]) / s,
            (m[0][1] + m[1][0]) / s,
            0.25 * s,
            (m[1][2] + m[2][1]) / s,
        ]
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        [
            (m[1][0] - m[0][1]) / s,
            (m[0][2] + m[2][0]) / s,
            (m[1][2] + m[2][1]) / s,
            0.25 * s,
        ]
    };
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    q.map(|v| v / n)
}

/// Sweep box of a body at a pose, as the CPU's `region_for`: the world bounding box plus two
/// cells, clamped on walled axes, at most one period long on periodic ones (that period placed
/// on the geometry, so a body on a thin periodic axis is voxelized).
pub(super) fn region_for(body: &Body, st: &RigidState, g: Grid) -> Region {
    let n = g.dims.map(|v| v as i64);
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
        if g.periodic[a] {
            if h - l + 1 >= n[a] {
                // One period, placed where the geometry is (the CPU's `region_for` since
                // 2026-11-29): centred on the cell centres inside the box when they fill a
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

/// Inside test of every cell of the region at a pose, region order.
pub(super) fn inside(slot_body: &Body, vox: Option<&MeshVox>, st: &RigidState, reg: &Region) -> Vec<bool> {
    let len = reg.len();
    if len == 0 {
        return Vec::new();
    }
    if let Some(v) = vox {
        // world = R (b - c) + p after the mesh-to-lattice map.
        let r = &st.rotation;
        let rc = [
            r[0][0] * st.reference[0] + r[0][1] * st.reference[1] + r[0][2] * st.reference[2],
            r[1][0] * st.reference[0] + r[1][1] * st.reference[1] + r[1][2] * st.reference[2],
            r[2][0] * st.reference[0] + r[2][1] * st.reference[1] + r[2][2] * st.reference[2],
        ];
        let pose = Transform {
            rotation: quaternion(r),
            translation: sub(st.position, rc),
            scale: 1.0,
        };
        let tf = pose.then_after(&v.to_lattice);
        let dims = [reg.width(0), reg.width(1), reg.width(2)];
        let origin = [
            reg.lo[0] as f64 - 0.5,
            reg.lo[1] as f64 - 0.5,
            reg.lo[2] as f64 - 0.5,
        ];
        return v.mesh.voxelize_transformed(&tf, dims, 1.0, origin);
    }
    (0..len)
        .into_par_iter()
        .map(|k| slot_body.contains(st.to_body(f64x(reg.at(k)))))
        .collect()
}

/// Everything one step uploads.
#[derive(Default)]
pub(super) struct StepData {
    /// (cell, info word, moving slot + 1, 0) for every cell whose words changed.
    pub(super) scatter: Vec<[u32; 4]>,
    /// (first link, direction mask) per moving slot.
    pub(super) mslots: Vec<[u32; 2]>,
    /// (wall distance bits, body) per link, then (0, body) per covered and per refilled cell.
    pub(super) entries: Vec<[u32; 2]>,
    pub(super) links: usize,
    /// (cell bits, r) per covered cell.
    pub(super) covered: Vec<[f32; 4]>,
    /// Three vec4 per refilled cell.
    pub(super) fill: Vec<[f32; 4]>,
    /// (position, velocity, omega) per body.
    pub(super) states: Vec<[f32; 12]>,
    /// Seconds spent in the inside tests and in the link ray hits.
    pub(super) voxelize_seconds: f64,
    pub(super) link_seconds: f64,
}

/// Host state of the moving bodies.
#[derive(Default)]
pub(super) struct Movers {
    pub(super) slots: Vec<BodySlot>,
    /// Per cell: 0, or 1 + the body covering it (with `OLD` during an update).
    pub(super) owner: Vec<u16>,
    /// Per cell: 0, or 1 + its moving slot of the current step.
    pub(super) mcell: Vec<u32>,
    /// Cells with a non-zero `mcell`.
    pub(super) moving: Vec<u32>,
    /// Refill scheme of the uncovered cells (`Solver::set_refill`).
    pub(super) refill: Refill,
}

impl Movers {
    /// Adds a body voxelized at the pose `st`, no momentum accounting.
    pub(super) fn add(
        &mut self,
        body: Body,
        vox: Option<MeshVox>,
        st: RigidState,
        solid: &[bool],
        g: Grid,
    ) -> Result<usize, EngineError> {
        body.validate()?;
        if self.slots.len() + 2 >= OLD as usize {
            return Err(EngineError::new("too_large", "too many bodies"));
        }
        if self.owner.is_empty() {
            self.owner = vec![0; solid.len()];
            self.mcell = vec![0; solid.len()];
        }
        let b = self.slots.len();
        let reg = region_for(&body, &st, g);
        let ins = inside(&body, vox.as_ref(), &st, &reg);
        for (k, &v) in ins.iter().enumerate() {
            if !v {
                continue;
            }
            if let Some(i) = g.wrap(reg.at(k))
                && !solid[i]
                && self.owner[i] == 0
            {
                self.owner[i] = (b + 1) as u16;
            }
        }
        self.slots.push(BodySlot {
            body,
            vox,
            state: st,
            region: reg,
            covered: 0,
            refilled: 0,
        });
        Ok(b)
    }

    /// Moves the bodies to their pose at time `t` (mid-step): new owners, covered and refilled
    /// cells, kinds and info words around the changes (updating `kind` and `info`, whose
    /// static slot bits stay), moving links.
    pub(super) fn update(
        &mut self,
        t: f64,
        solid: &[bool],
        kind: &mut [u8],
        info: &mut [u32],
        g: Grid,
    ) -> StepData {
        let nb = self.slots.len();
        let clock = std::time::Instant::now();
        let states: Vec<RigidState> = self.slots.iter().map(|s| s.body.motion.state(t)).collect();
        let regions: Vec<Region> = (0..nb)
            .map(|b| region_for(&self.slots[b].body, &states[b], g))
            .collect();
        let insides: Vec<Vec<bool>> = (0..nb)
            .map(|b| {
                let s = &self.slots[b];
                inside(&s.body, s.vox.as_ref(), &states[b], &regions[b])
            })
            .collect();
        let voxelize_seconds = clock.elapsed().as_secs_f64();
        let owner = &mut self.owner;

        // 1. Flag the cells each body owned in the previous step.
        for (b, s) in self.slots.iter().enumerate() {
            let tag = (b + 1) as u16;
            for k in 0..s.region.len() {
                if let Some(i) = g.wrap(s.region.at(k))
                    && owner[i] == tag
                {
                    owner[i] = tag | OLD;
                }
            }
        }

        // 2. New owners; a fluid cell taken over is covered.
        let mut data = StepData::default();
        let mut counts = vec![(0usize, 0usize); nb];
        let mut changed: Vec<usize> = Vec::new();
        let mut cov_body: Vec<u32> = Vec::new();
        for b in 0..nb {
            let (reg, st, tag) = (regions[b], states[b], (b + 1) as u16);
            for (k, &ins) in insides[b].iter().enumerate() {
                if !ins {
                    continue;
                }
                let u = reg.at(k);
                let Some(i) = g.wrap(u) else {
                    continue;
                };
                if solid[i] {
                    continue;
                }
                let o = owner[i];
                if o == 0 {
                    let r = sub(f64x(u), st.position);
                    data.covered.push([
                        f32::from_bits(i as u32),
                        r[0] as f32,
                        r[1] as f32,
                        r[2] as f32,
                    ]);
                    cov_body.push(b as u32);
                    counts[b].0 += 1;
                    changed.push(i);
                    owner[i] = tag;
                } else if o & OLD != 0 {
                    owner[i] = tag;
                }
            }
        }

        // 3. Cells still flagged were uncovered.
        let mut fresh: Vec<(usize, usize, [i64; 3])> = Vec::new();
        for (b, s) in self.slots.iter().enumerate() {
            let tag = (b + 1) as u16 | OLD;
            for k in 0..s.region.len() {
                let u = s.region.at(k);
                if let Some(i) = g.wrap(u)
                    && owner[i] == tag
                {
                    owner[i] = 0;
                    if !solid[i] {
                        fresh.push((i, b, u));
                    }
                }
            }
        }
        let mut fresh_ids: Vec<usize> = fresh.iter().map(|e| e.0).collect();
        fresh_ids.sort_unstable();
        let mut fill_body: Vec<u32> = Vec::new();
        // Old fluid: not solid, not owned, not refilled this step.
        let old_fluid = |owner: &[u16], j: usize| {
            !solid[j] && owner[j] == 0 && fresh_ids.binary_search(&j).is_err()
        };
        for &(i, b, u) in &fresh {
            let p = g.coords(i);
            let at = |q: usize, k: i64| {
                let c = C[q];
                g.wrap([
                    p[0] + k * c[0] as i64,
                    p[1] + k * c[1] as i64,
                    p[2] + k * c[2] as i64,
                ])
            };
            let mut mask = 0u32;
            // Discrete wall normal, pointing from the solid to the fluid (`Solver::update_bodies`).
            let mut nrm = [0.0; 3];
            for q in 1..Q {
                let Some(j) = at(q, 1) else {
                    continue;
                };
                if solid[j] || owner[j] != 0 {
                    for a in 0..3 {
                        nrm[a] -= W[q] * CF[q][a];
                    }
                } else if old_fluid(owner, j) {
                    mask |= 1 << q;
                }
            }
            // Cells the non-equilibrium part is taken from: `j1 = x + c_k` along the old fluid
            // link closest to the wall normal and, when it was old fluid too, `j2 = x + 2 c_k`;
            // `NONE` for none.
            let (mut j1, mut j2) = (NONE, NONE);
            if self.refill == Refill::NonEquilibrium {
                let mut best: Option<(f64, usize)> = None;
                for q in 1..Q {
                    if (mask >> q) & 1 == 0 {
                        continue;
                    }
                    let len = if q < 7 { 1.0 } else { std::f64::consts::SQRT_2 };
                    let c = CF[q];
                    let score = (c[0] * nrm[0] + c[1] * nrm[1] + c[2] * nrm[2]) / len;
                    if best.is_none_or(|(sc, _)| score > sc) {
                        best = Some((score, q));
                    }
                }
                if let Some((_, q)) = best {
                    j1 = at(q, 1).expect("old fluid neighbour") as u32;
                    if let Some(j) = at(q, 2).filter(|&j| j != i && old_fluid(owner, j)) {
                        j2 = j as u32;
                    }
                }
            }
            let st = states[b];
            let uw = st.velocity_at(f64x(u));
            let r = sub(f64x(u), st.position);
            data.fill.push([
                f32::from_bits(i as u32),
                f32::from_bits(mask),
                f32::from_bits(j1),
                f32::from_bits(j2),
            ]);
            data.fill
                .push([uw[0] as f32, uw[1] as f32, uw[2] as f32, 0.0]);
            data.fill.push([r[0] as f32, r[1] as f32, r[2] as f32, 0.0]);
            fill_body.push(b as u32);
            counts[b].1 += 1;
            changed.push(i);
        }

        // 4. Kinds and info words of the changed cells and their neighbours.
        let mut touched: Vec<usize> = Vec::new();
        if !changed.is_empty() {
            let mut cells = Vec::with_capacity(changed.len() * Q);
            for &i in &changed {
                let p = g.coords(i);
                for c in C.iter() {
                    let v = [p[0] + c[0] as i64, p[1] + c[1] as i64, p[2] + c[2] as i64];
                    if let Some(j) = g.wrap(v) {
                        cells.push(j);
                    }
                }
            }
            cells.sort_unstable();
            cells.dedup();
            for &j in &cells {
                let k = kind_of(solid, owner, g, j);
                kind[j] = k;
                let w = (info[j] & !3) | u32::from(k);
                if w != info[j] {
                    info[j] = w;
                    touched.push(j);
                }
            }
        }

        // 5. Moving links, sorted by (cell, direction).
        let clock = std::time::Instant::now();
        let mut mlinks: Vec<(u64, f32, u32)> = Vec::new();
        for b in 0..nb {
            let (reg, st, tag) = (regions[b], states[b], (b + 1) as u16);
            let body = &self.slots[b].body;
            let vox = self.slots[b].vox.as_ref();
            let (owner, kind) = (&*owner, &*kind);
            let part: Vec<(u64, f32, u32)> = (0..reg.len())
                .into_par_iter()
                .flat_map_iter(|k| {
                    let u = reg.at(k);
                    let mut out = Vec::new();
                    let Some(i) = g.wrap(u) else {
                        return out;
                    };
                    if kind[i] != EDGE {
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
                        match g.wrap(s) {
                            Some(j) if owner[j] == tag => {}
                            _ => continue,
                        }
                        let d = [-CF[q][0], -CF[q][1], -CF[q][2]];
                        let db = st.direction_to_body(d);
                        let hit = match vox {
                            Some(v) => v.ray_hit_within(pb, db, 1.0 + 1e-9),
                            None => body.ray_hit(pb, db),
                        };
                        let qw = hit
                            .filter(|t| t.is_finite() && *t <= 1.0 + 1e-9)
                            .map(|t| t.clamp(1e-3, 1.0))
                            .unwrap_or(0.5);
                        out.push(((i * Q + q) as u64, qw as f32, b as u32));
                    }
                    out
                })
                .collect();
            mlinks.extend(part);
        }
        mlinks.sort_unstable_by_key(|l| l.0);
        data.voxelize_seconds = voxelize_seconds;
        data.link_seconds = clock.elapsed().as_secs_f64();

        // Moving slots: one per cell with links, its links contiguous in direction order.
        for &c in &self.moving {
            self.mcell[c as usize] = 0;
            touched.push(c as usize);
        }
        self.moving.clear();
        for (k, &(key, qw, b)) in mlinks.iter().enumerate() {
            let (cell, q) = ((key / Q as u64) as usize, (key % Q as u64) as u32);
            if self.mcell[cell] == 0 {
                data.mslots.push([k as u32, 0]);
                self.mcell[cell] = data.mslots.len() as u32;
                self.moving.push(cell as u32);
                touched.push(cell);
            }
            data.mslots.last_mut().expect("pushed above")[1] |= 1 << q;
            data.entries.push([qw.to_bits(), b]);
        }
        data.links = mlinks.len();
        data.entries.extend(cov_body.iter().map(|b| [0, *b]));
        data.entries.extend(fill_body.iter().map(|b| [0, *b]));
        touched.sort_unstable();
        touched.dedup();
        data.scatter = touched
            .iter()
            .map(|&j| [j as u32, info[j], self.mcell[j], 0])
            .collect();
        data.states = states
            .iter()
            .map(|s| {
                [
                    s.position[0] as f32,
                    s.position[1] as f32,
                    s.position[2] as f32,
                    0.0,
                    s.velocity[0] as f32,
                    s.velocity[1] as f32,
                    s.velocity[2] as f32,
                    0.0,
                    s.omega[0] as f32,
                    s.omega[1] as f32,
                    s.omega[2] as f32,
                    0.0,
                ]
            })
            .collect();
        for (b, s) in self.slots.iter_mut().enumerate() {
            s.state = states[b];
            s.region = regions[b];
            s.covered = counts[b].0;
            s.refilled = counts[b].1;
        }
        data
    }

    /// Forgets the moving slots (after a full rebuild cleared them on the device).
    pub(super) fn clear_moving(&mut self) {
        for &c in &self.moving {
            self.mcell[c as usize] = 0;
        }
        self.moving.clear();
    }
}

/// Momentum `sum rho u` of a macroscopic field over the cells that are not solid, summed per z
/// plane and then in z order (as the CPU's `fluid_momentum`).
pub(super) fn momentum(
    mac: &[[f64; 4]],
    solid: impl Fn(usize) -> bool + Sync,
    nxny: usize,
) -> [f64; 3] {
    let per: Vec<[f64; 3]> = mac
        .par_chunks(nxny)
        .enumerate()
        .map(|(z, plane)| {
            let mut m = [0.0; 3];
            for (c, v) in plane.iter().enumerate() {
                if solid(z * nxny + c) {
                    continue;
                }
                for a in 0..3 {
                    m[a] += v[0] * v[a + 1];
                }
            }
            m
        })
        .collect();
    per.iter()
        .fold([0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::rotation;

    #[test]
    fn quaternion_round_trip() {
        for (axis, angle) in [
            ([0.0, 0.0, 1.0], 0.3),
            ([1.0, 2.0, -0.5], 2.9),
            ([0.0, 1.0, 0.0], -3.1),
            ([1.0, 0.0, 0.0], 3.1),
        ] {
            let n: f64 = axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2];
            let a = [axis[0] / n.sqrt(), axis[1] / n.sqrt(), axis[2] / n.sqrt()];
            let m = rotation(a, angle);
            let t = Transform {
                rotation: quaternion(&m),
                translation: [0.0; 3],
                scale: 1.0,
            };
            let back = t.matrix();
            for i in 0..3 {
                for j in 0..3 {
                    assert!((back[i][j] - m[i][j]).abs() < 1e-12, "{axis:?} {angle}");
                }
            }
        }
    }
}
