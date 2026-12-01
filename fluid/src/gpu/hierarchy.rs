//! Static nested grid refinement on the GPU (VF-49): [`GpuHierarchy`], the CPU
//! [`crate::multigrid::Hierarchy`] with every level a [`GpuSolver`] on one shared device.
//!
//! Same layout, same coupling, same order of operations as the CPU hierarchy (see the
//! `multigrid` module doc and docs/fluid/ENGINE.md, "Grid refinement"); the level geometry,
//! ownership, coupling lists and interpolation weights are built by the CPU code itself
//! (`multigrid::build_geometry`, `build_coupling`, `ownership`, `place_in`), so both
//! hierarchies cover the same cells with the same stencils. On the device:
//!
//! - `moments` (`couple.wgsl`, appended to `step.wgsl`): the pull of the next step at the
//!   listed cells with the step kernel's own boundary rules, then density, velocity and strain
//!   rate (Smagorinsky `tau` included), three vec4 per cell, in f32 with the density as
//!   `rho - 1`.
//! - `ghosts`: the child's ghost layer from the parent moments of the two time levels
//!   (tensor-product quadratic weights, linear in time), rebuilt and collided with the child's
//!   own operator, written into the child's current population buffer.
//! - `restrict_band`: the parent's restriction band from the child moments (cubic weights).
//! - The step kernel of each level, unchanged.
//!
//! Structure: one [`GpuSolver`] per level and coupling kernels that bind two levels' buffers
//! (the moment buffers of a coupling, the populations and uniforms of the level they read or
//! write). The alternative, one population buffer for all levels with per-level offsets, saves
//! no traffic (each level is its own dispatch anyway, its substeps are sequential) and would
//! bind one buffer of the whole hierarchy's size, which runs into the device's storage binding
//! limit first (a 25 M cell hierarchy is 1.9 GB per population buffer, its finest level 1.3 GB).
//! Per-level solvers also keep the whole single-level API (bodies, faces, porosity, readbacks)
//! for each level as it is. Measured overhead of the coupling: docs/fluid/ENGINE.md.
//!
//! Nothing is read back during a step without moving bodies: a level 0 step is one command
//! buffer (several steps are batched while they are small). A level with moving bodies submits
//! each of its substeps (the host re-voxelizes them, as [`GpuSolver::add_body`]). Loads are
//! reduced on the device per substep and read back on demand (one readback for all of a step's
//! partials; [`GpuHierarchy::run_with_loads`] reads every step's once at the end). The optional
//! mass correction reads the owned mass back once per level 0 step.

use std::cell::RefCell;

use crate::EngineError;
use crate::geometry::{Shape, voxelize, wall_distance};
use crate::mesh::{MeshRef, Transform};
use crate::motion::{Body, Motion};
use crate::multigrid::{
    Block, Coupling, Frame, GPU_BYTES_PER_CELL, LevelGeometry, LevelReport, RefinementPlan,
    build_coupling, build_geometry, check_inlets, coords, index, level_config, level_motion,
    ownership, periodic_of, place_in, refined_axes, shape_envelope, swept_envelope,
};
use crate::solver::{BodyLoad, Config};

use super::{
    BodyUpdate, GpuContext, GpuSolver, MeshBody, RW, Recorded, STEP_WGSL, WG, entry, gpu_err, grid, loads_from,
    storage,
};

const COUPLE_WGSL: &str = include_str!("couple.wgsl");
const LEVELS_WGSL: &str = include_str!("levels.wgsl");

/// Cell updates per command buffer when level 0 steps are batched (small hierarchies).
const BATCH_UPDATES: f64 = 2e7;
/// Most level 0 steps in one command buffer.
const BATCH_STEPS: u64 = 64;

struct Pipes {
    moments: wgpu::ComputePipeline,
    ghosts: wgpu::ComputePipeline,
    restrict: wgpu::ComputePipeline,
    owned_sum: wgpu::ComputePipeline,
    owned_change: wgpu::ComputePipeline,
    add_density: wgpu::ComputePipeline,
}

struct GLevel {
    geo: LevelGeometry,
    solver: GpuSolver,
    owned: Vec<bool>,
    owned_bits: wgpu::Buffer,
    shapes: Vec<(Shape, bool)>,
    prev_u: Option<wgpu::Buffer>,
    /// Uniform of the slot reduction (count, workgroups per row).
    slot_uni: wgpu::Buffer,
    /// Uniform of the level reductions (cells, workgroups per row).
    cell_uni: wgpu::Buffer,
    /// Uniform of the density shift (cells, workgroups per row, shift).
    shift_uni: wgpu::Buffer,
}

/// Device side of a [`Coupling`].
struct GCoupling {
    host: Coupling,
    stencil: wgpu::Buffer,
    ghosts: wgpu::Buffer,
    gstart: wgpu::Buffer,
    gw: wgpu::Buffer,
    restrict: wgpu::Buffer,
    children: wgpu::Buffer,
    rstart: wgpu::Buffer,
    rw: wgpu::Buffer,
    /// Parent stencil moments at two time levels; `mom[nxt]` is the newest.
    mom: [wgpu::Buffer; 2],
    /// Child moments read by the restriction.
    cmom: wgpu::Buffer,
    u_mom: wgpu::Buffer,
    u_mom_first: wgpu::Buffer,
    u_mid: wgpu::Buffer,
    u_next: wgpu::Buffer,
    u_child: wgpu::Buffer,
    u_restrict: wgpu::Buffer,
    nxt: usize,
    /// The previous time level is known (false after an init).
    primed: bool,
}

struct BodyEntry {
    level: usize,
    index: usize,
    axis: Option<[f64; 3]>,
}

/// Device partials of one level substep.
struct SubRecord {
    level: usize,
    /// Static slot force and torque partials and their workgroups.
    slots: Option<(wgpu::Buffer, u32)>,
    /// The level's body step record.
    bodies: Option<Recorded>,
}

/// Loads of one level 0 step, level 0 lattice units.
#[derive(Clone, Debug, Default)]
struct StepLoads {
    force: [f64; 3],
    torque: [f64; 3],
    bodies: Vec<BodyLoad>,
}

/// A command encoder with one open compute pass, submitted on demand.
struct Enc {
    enc: Option<wgpu::CommandEncoder>,
    pass: Option<wgpu::ComputePass<'static>>,
}

impl Enc {
    fn new() -> Enc {
        Enc {
            enc: None,
            pass: None,
        }
    }

    fn pass(&mut self, d: &wgpu::Device) -> &mut wgpu::ComputePass<'static> {
        if self.pass.is_none() {
            let enc = self.enc.get_or_insert_with(|| {
                d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("fluid hierarchy"),
                })
            });
            let p = enc
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fluid hierarchy"),
                    timestamp_writes: None,
                })
                .forget_lifetime();
            self.pass = Some(p);
        }
        self.pass.as_mut().expect("pass made above")
    }

    fn flush(&mut self, q: &wgpu::Queue) {
        self.pass = None;
        if let Some(e) = self.enc.take() {
            q.submit([e.finish()]);
        }
    }
}

/// Static nested refinement on the GPU: one [`GpuSolver`] per level, coupled on the device
/// every step. The set-up and results of [`crate::multigrid::Hierarchy`], in f32.
pub struct GpuHierarchy {
    ctx: GpuContext,
    levels: Vec<GLevel>,
    couplings: Vec<GCoupling>,
    bodies: Vec<BodyEntry>,
    refined: [bool; 3],
    periodic: [bool; 3],
    dim: i32,
    steps: u64,
    mass_target: Option<f64>,
    pipes: Pipes,
    /// Partials of the last level 0 step (of every step while `run_with_loads` records).
    records: Vec<Vec<SubRecord>>,
    loads: RefCell<Option<StepLoads>>,
}

fn uniform(ctx: &GpuContext, words: [u32; 4]) -> wgpu::Buffer {
    let b = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fluid hierarchy uniform"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    ctx.queue.write_buffer(&b, 0, bytemuck::cast_slice(&words));
    b
}

fn upload(ctx: &GpuContext, label: &str, data: &[u32]) -> wgpu::Buffer {
    let b = storage(
        &ctx.device,
        label,
        (data.len() * 4) as u64,
        wgpu::BufferUsages::empty(),
    );
    if !data.is_empty() {
        ctx.queue.write_buffer(&b, 0, bytemuck::cast_slice(data));
    }
    b
}

/// Uniform words `(count, workgroups per row)` of a kernel over `count` items, `wg` per group.
fn count_uniform(ctx: &GpuContext, count: usize, wg: u32, z: u32, w: u32) -> wgpu::Buffer {
    let (gx, _) = grid((count as u32).div_ceil(wg).max(1));
    uniform(ctx, [count as u32, gx, z, w])
}

fn dispatch(
    pass: &mut wgpu::ComputePass<'static>,
    pipe: &wgpu::ComputePipeline,
    bind: &wgpu::BindGroup,
    count: usize,
    wg: u32,
) {
    let (gx, gy) = grid((count as u32).div_ceil(wg).max(1));
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bind, &[]);
    pass.dispatch_workgroups(gx, gy, 1);
}

fn bind(
    d: &wgpu::Device,
    pipe: &wgpu::ComputePipeline,
    entries: &[wgpu::BindGroupEntry],
) -> wgpu::BindGroup {
    d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("fluid hierarchy"),
        layout: &pipe.get_bind_group_layout(0),
        entries,
    })
}

/// Reads several buffers back with one copy and one wait.
fn read_many(ctx: &GpuContext, bufs: &[&wgpu::Buffer]) -> Result<Vec<Vec<f32>>, EngineError> {
    let total: u64 = bufs.iter().map(|b| b.size()).sum();
    if total == 0 {
        return Ok(vec![Vec::new(); bufs.len()]);
    }
    let d = &ctx.device;
    let staging = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fluid hierarchy readback"),
        size: total,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("fluid hierarchy readback"),
    });
    let mut off = 0;
    for b in bufs {
        enc.copy_buffer_to_buffer(b, 0, &staging, off, b.size());
        off += b.size();
    }
    ctx.queue.submit([enc.finish()]);
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(wgpu::PollType::wait_indefinitely())
        .map_err(gpu_err)?;
    rx.recv().map_err(gpu_err)?.map_err(gpu_err)?;
    let all: Vec<f32> = slice
        .get_mapped_range()
        .map_err(gpu_err)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    staging.unmap();
    let mut out = Vec::with_capacity(bufs.len());
    let mut o = 0usize;
    for b in bufs {
        let n = b.size() as usize / 4;
        out.push(all[o..o + n].to_vec());
        o += n;
    }
    Ok(out)
}

/// Hierarchy hooks on the level solver.
impl GpuSolver {
    /// Kinds, slots, uniforms and bind groups up to date before steps are encoded.
    fn prepare(&mut self) {
        self.rebuild();
        self.write_params();
        if self.binds.is_none() {
            self.binds = Some(self.make_binds());
        }
    }

    /// One static step recorded into `pass` (no moving bodies).
    fn encode_step(&mut self, pass: &mut wgpu::ComputePass<'static>) {
        if self.binds.is_none() {
            self.binds = Some(self.make_binds());
        }
        let (gx, gy) = grid((self.n as u32).div_ceil(WG));
        pass.set_pipeline(&self.step_pipe);
        pass.set_bind_group(0, &self.binds.as_ref().expect("made above")[self.cur], &[]);
        pass.dispatch_workgroups(gx, gy, 1);
        self.cur ^= 1;
        self.steps += 1;
        self.reduced.replace(None);
    }

    /// One step with moving bodies (submitted), with its body partials.
    fn body_step_recorded(&mut self) -> Option<Recorded> {
        self.recording = Some(Vec::new());
        self.body_step();
        self.reduced.replace(None);
        self.recording.take().and_then(|mut r| r.pop())
    }

    /// The slot reduction of the last step, recorded into `pass`.
    fn encode_slot_partials(
        &self,
        pass: &mut wgpu::ComputePass<'static>,
        uni: &wgpu::Buffer,
    ) -> Option<(wgpu::Buffer, u32)> {
        if self.slot_count == 0 {
            return None;
        }
        let groups = (self.slot_count as u32).div_ceil(RW);
        let out = storage(
            &self.ctx.device,
            "fluid slot partials",
            groups as u64 * 32,
            wgpu::BufferUsages::empty(),
        );
        let b = bind(
            &self.ctx.device,
            &self.slots_pipe,
            &[entry(0, uni), entry(1, &self.slots), entry(2, &out)],
        );
        dispatch(pass, &self.slots_pipe, &b, self.slot_count, RW);
        Some((out, groups))
    }

    fn is_solid_index(&self, i: usize) -> bool {
        self.solid[i] || self.with_owner(|o| o.get(i).is_some_and(|o| *o != 0))
    }

    /// Bytes of the device buffers this solver holds.
    fn device_bytes(&self) -> u64 {
        let gb = &self.gb;
        [
            &self.pops[0],
            &self.pops[1],
            &self.info,
            &self.mac,
            &self.qwall,
            &self.slots,
            &self.porosity_buf,
            &self.field_buf,
            &gb.states,
            &gb.mcell,
            &gb.mslot,
            &gb.entries,
            &gb.lout,
            &gb.scatter,
            &gb.covered,
            &gb.fill,
        ]
        .iter()
        .map(|b| b.size())
        .sum::<u64>()
            + self.prev.as_ref().map_or(0, |b| b.size())
            + self.dev.as_ref().map_or(0, |d| d.bytes())
    }
}

impl GpuHierarchy {
    /// Builds the levels on `ctx`'s device, as [`crate::multigrid::Hierarchy::new`].
    pub fn new(
        ctx: &GpuContext,
        cfg: Config,
        frame: Frame,
        blocks: &[Block],
    ) -> Result<GpuHierarchy, EngineError> {
        let periodic = periodic_of(&cfg.faces);
        let geos = build_geometry(cfg.dims, periodic, frame, blocks)?;
        let refined = refined_axes(cfg.dims, periodic);
        check_inlets(&cfg, &geos)?;
        let d = &ctx.device;
        let module = |src: &str| {
            d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fluid hierarchy"),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let couple = module(&format!("{STEP_WGSL}\n{COUPLE_WGSL}"));
        let lv = module(LEVELS_WGSL);
        let pipe = |m: &wgpu::ShaderModule, e: &str| {
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(e),
                layout: None,
                module: m,
                entry_point: Some(e),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let pipes = Pipes {
            moments: pipe(&couple, "moments"),
            ghosts: pipe(&couple, "ghosts"),
            restrict: pipe(&couple, "restrict_band"),
            owned_sum: pipe(&lv, "owned_sum"),
            owned_change: pipe(&lv, "owned_change"),
            add_density: pipe(&lv, "add_density"),
        };
        let mut levels = Vec::with_capacity(geos.len());
        for (l, g) in geos.iter().enumerate() {
            let solver = GpuSolver::with_context(ctx, level_config(&cfg, g, l))?;
            let owned = ownership(&geos, l);
            let mut bits = vec![0u32; owned.len().div_ceil(32)];
            for (i, o) in owned.iter().enumerate() {
                if *o {
                    bits[i >> 5] |= 1 << (i & 31);
                }
            }
            let n = g.cells();
            levels.push(GLevel {
                geo: g.clone(),
                solver,
                owned,
                owned_bits: upload(ctx, "fluid owned", &bits),
                shapes: Vec::new(),
                prev_u: None,
                slot_uni: uniform(ctx, [0; 4]),
                cell_uni: count_uniform(ctx, n, RW, 0, 0),
                shift_uni: uniform(ctx, [0; 4]),
            });
        }
        let mut couplings = Vec::with_capacity(geos.len().saturating_sub(1));
        for l in 0..geos.len().saturating_sub(1) {
            let host = build_coupling(&geos[l], &geos[l + 1], refined, periodic);
            let u32s = |v: &[usize]| v.iter().map(|&x| x as u32).collect::<Vec<u32>>();
            let pairs = |v: &[(u32, f64)]| {
                v.iter()
                    .flat_map(|&(i, w)| [i, (w as f32).to_bits()])
                    .collect::<Vec<u32>>()
            };
            let ns = host.stencil.len();
            let nc = host.children.len();
            let mom = |k: usize| {
                storage(
                    d,
                    "fluid moments",
                    (k * 48) as u64,
                    wgpu::BufferUsages::empty(),
                )
            };
            let (ng, nr) = (host.ghosts.len(), host.restrict.len());
            couplings.push(GCoupling {
                stencil: upload(ctx, "fluid stencil", &u32s(&host.stencil)),
                ghosts: upload(ctx, "fluid ghosts", &u32s(&host.ghosts)),
                gstart: upload(ctx, "fluid ghost starts", &u32s(&host.starts)),
                gw: upload(ctx, "fluid ghost weights", &pairs(&host.weights)),
                restrict: upload(ctx, "fluid restrict", &u32s(&host.restrict)),
                children: upload(ctx, "fluid children", &u32s(&host.children)),
                rstart: upload(ctx, "fluid restrict starts", &u32s(&host.rstarts)),
                rw: upload(ctx, "fluid restrict weights", &pairs(&host.rweights)),
                mom: [mom(ns), mom(ns)],
                cmom: mom(nc),
                u_mom: count_uniform(ctx, ns, WG, 0, 0),
                u_mom_first: count_uniform(ctx, ns, WG, 1, 0),
                u_mid: count_uniform(ctx, ng, WG, 0, 0.5f32.to_bits()),
                u_next: count_uniform(ctx, ng, WG, 0, 1.0f32.to_bits()),
                u_child: count_uniform(ctx, nc, WG, 0, 0),
                u_restrict: count_uniform(ctx, nr, WG, host.rown as u32, 0),
                host,
                nxt: 0,
                primed: false,
            });
        }
        Ok(GpuHierarchy {
            ctx: ctx.clone(),
            levels,
            couplings,
            bodies: Vec::new(),
            refined,
            periodic,
            dim: refined.iter().filter(|r| **r).count() as i32,
            steps: 0,
            mass_target: None,
            pipes,
            records: Vec::new(),
            loads: RefCell::new(None),
        })
    }

    /// From a physical plan, as [`crate::multigrid::Hierarchy::from_plan`].
    pub fn from_plan(
        ctx: &GpuContext,
        plan: &RefinementPlan,
        mut cfg: Config,
        dt: f64,
    ) -> Result<GpuHierarchy, EngineError> {
        cfg.dims = plan.base_dims;
        if periodic_of(&cfg.faces) != plan.periodic {
            return Err(EngineError::new(
                "bad_boundary",
                "the plan and the faces disagree on periodic axes",
            ));
        }
        let frame = Frame {
            dx: plan.dx0,
            dt,
            origin: plan.origin,
        };
        GpuHierarchy::new(ctx, cfg, frame, &plan.blocks)
    }

    /// Number of levels.
    pub fn levels(&self) -> usize {
        self.levels.len()
    }
    /// Level `l`'s solver.
    pub fn level(&self, l: usize) -> &GpuSolver {
        &self.levels[l].solver
    }
    /// Level `l`'s solver, for set-up the hierarchy does not wrap (solid masks, wall distances,
    /// force fields). Solid cells must stay clear of the coupling cells
    /// ([`GpuHierarchy::check_interfaces`]).
    pub fn level_mut(&mut self, l: usize) -> &mut GpuSolver {
        &mut self.levels[l].solver
    }
    /// Level `l`'s placement.
    pub fn geometry(&self, l: usize) -> &LevelGeometry {
        &self.levels[l].geo
    }
    /// Level `l`'s ownership mask.
    pub fn owned(&self, l: usize) -> &[bool] {
        &self.levels[l].owned
    }
    /// Ghost cells of level `l` (empty for level 0).
    pub fn ghosts(&self, l: usize) -> &[usize] {
        if l == 0 {
            &[]
        } else {
            &self.couplings[l - 1].host.ghosts
        }
    }
    /// Level 0 steps run.
    pub fn steps(&self) -> u64 {
        self.steps
    }
    /// Refined axes.
    pub fn refined_axes(&self) -> [bool; 3] {
        self.refined
    }
    /// The device.
    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    /// Per-level sizes; `memory_bytes` is [`GPU_BYTES_PER_CELL`] per cell.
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
                memory_bytes: lv.geo.cells() * GPU_BYTES_PER_CELL,
            })
            .collect()
    }
    /// Cells over all levels.
    pub fn total_cells(&self) -> usize {
        self.levels.iter().map(|l| l.geo.cells()).sum()
    }
    /// Cell updates of one level 0 step (`sum cells_l 2^l`).
    pub fn updates_per_step(&self) -> usize {
        self.levels
            .iter()
            .enumerate()
            .map(|(l, lv)| lv.geo.cells() << l)
            .sum()
    }
    /// Bytes of every device buffer the hierarchy holds (populations, fields, slots, bodies,
    /// coupling lists and moments).
    pub fn memory_bytes(&self) -> usize {
        let mut b: u64 = 0;
        for lv in &self.levels {
            b += lv.solver.device_bytes()
                + lv.owned_bits.size()
                + lv.prev_u.as_ref().map_or(0, |p| p.size());
        }
        for c in &self.couplings {
            b += [
                &c.stencil,
                &c.ghosts,
                &c.gstart,
                &c.gw,
                &c.restrict,
                &c.children,
                &c.rstart,
                &c.rw,
                &c.mom[0],
                &c.mom[1],
                &c.cmom,
            ]
            .iter()
            .map(|x| x.size())
            .sum::<u64>();
        }
        b as usize
    }

    /// Sets every level to the equilibrium of `init(p) -> (rho, u)` at its cell centres, with
    /// the momentum `rho u - F/2` of the level's own force, as
    /// [`crate::multigrid::Hierarchy::init`].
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
            c.primed = false;
        }
        self.records.clear();
        self.loads.replace(None);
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

    /// Absorbing layer in front of the pressure faces, as
    /// [`crate::multigrid::Hierarchy::set_absorbing_layer`].
    pub fn set_absorbing_layer(&mut self, cells: usize, strength: f64, filter_steps: Option<f64>) {
        for (l, lv) in self.levels.iter_mut().enumerate() {
            let k = (1u64 << l) as f64;
            lv.solver.set_absorbing_layer(cells << l, strength, filter_steps.map(|t| t * k));
        }
    }

    /// Torque reference point (physical) for [`GpuHierarchy::torque`].
    pub fn set_torque_center(&mut self, p: [f64; 3]) {
        for lv in &mut self.levels {
            lv.solver.torque_center = lv.geo.to_lattice(p);
        }
    }

    /// Mass correction for closed domains, as
    /// [`crate::multigrid::Hierarchy::set_mass_correction`]. On the GPU it reads the owned mass
    /// back once per level 0 step, and the shift is applied in f32 (a shift under half an ulp
    /// of a population is lost, so the mass is held to f32 round-off rather than exactly).
    pub fn set_mass_correction(&mut self, on: bool) -> Result<(), EngineError> {
        self.mass_target = if on { Some(self.mass()?) } else { None };
        Ok(())
    }

    fn geos(&self) -> Vec<LevelGeometry> {
        self.levels.iter().map(|l| l.geo.clone()).collect()
    }

    /// The finest level whose block holds `env` (physical box) with
    /// [`crate::multigrid::BODY_MARGIN`] to spare; an error when the box reaches an interface.
    pub fn place(&self, env: [[f64; 3]; 2]) -> Result<usize, EngineError> {
        place_in(&self.geos(), self.refined, self.periodic, env)
    }

    /// Adds a static solid shape on the finest level that holds it, as
    /// [`crate::multigrid::Hierarchy::add_solid`]. Returns the level.
    pub fn add_solid(
        &mut self,
        shape: Shape,
        bounds: Option<[[f64; 3]; 2]>,
        interpolated: bool,
    ) -> Result<usize, EngineError> {
        let env = bounds.or_else(|| shape_envelope(&shape)).ok_or_else(|| {
            EngineError::new("bad_parameter", "the shape is unbounded: pass its bounds")
        })?;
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

    /// Adds a moving (or fixed) body, as [`crate::multigrid::Hierarchy::add_body`] (geometry in
    /// frame units, motion in physical units). Returns the body index.
    pub fn add_body(
        &mut self,
        body: Body,
        envelope: Option<[[f64; 3]; 2]>,
    ) -> Result<usize, EngineError> {
        body.validate()?;
        let env = envelope.or_else(|| swept_envelope(&body)).ok_or_else(|| {
            EngineError::new(
                "bad_parameter",
                "the body's envelope does not follow from its bounds and motion: pass one",
            )
        })?;
        let l = self.place(env)?;
        let g = self.levels[l].geo.clone();
        let mut b = body.clone().on_grid(g.dx, g.origin);
        b.motion = level_motion(&body.motion, &g);
        let index = self.levels[l].solver.add_body(b)?;
        self.push_body(l, index, body.motion.axis())
    }

    /// Where every level re-voxelizes its bodies ([`GpuSolver::set_body_update`]).
    pub fn set_body_update(&mut self, mode: BodyUpdate) {
        for lv in &mut self.levels {
            lv.solver.set_body_update(mode);
        }
    }

    /// Adds a mesh body on the GPU solver's fast path ([`GpuSolver::add_mesh_body`], the row
    /// voxeliser): `transform` maps the mesh to frame units, `motion` is physical. The CPU
    /// equivalent is `Hierarchy::add_body(Body::new(Shape::Mesh { mesh, transform }, motion)
    /// .with_bounds(..))`. Returns the body index.
    pub fn add_mesh_body(
        &mut self,
        mesh: MeshRef,
        transform: Transform,
        motion: Motion,
        envelope: Option<[[f64; 3]; 2]>,
    ) -> Result<usize, EngineError> {
        motion.validate()?;
        let (lo, hi) = mesh.mesh.bbox_transformed(&transform);
        let probe = Body::new(
            Shape::Mesh {
                mesh: mesh.clone(),
                transform,
            },
            motion.clone(),
        )
        .with_bounds(lo, hi);
        let env = envelope.or_else(|| swept_envelope(&probe)).ok_or_else(|| {
            EngineError::new(
                "bad_parameter",
                "the body's envelope does not follow from its bounds and motion: pass one",
            )
        })?;
        let l = self.place(env)?;
        let g = self.levels[l].geo.clone();
        let mb = MeshBody {
            mesh,
            transform,
            motion: level_motion(&motion, &g),
            h: g.dx,
            origin: g.origin,
        };
        let index = self.levels[l].solver.add_mesh_body(&mb)?;
        self.push_body(l, index, motion.axis())
    }

    fn push_body(
        &mut self,
        level: usize,
        index: usize,
        axis: Option<[f64; 3]>,
    ) -> Result<usize, EngineError> {
        self.bodies.push(BodyEntry { level, index, axis });
        self.loads.replace(None);
        self.check_interfaces()?;
        Ok(self.bodies.len() - 1)
    }

    /// Level of body `i`.
    pub fn body_level(&self, i: usize) -> usize {
        self.bodies[i].level
    }
    /// Number of bodies.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Checks that no coupling cell is solid, as
    /// [`crate::multigrid::Hierarchy::check_interfaces`].
    pub fn check_interfaces(&self) -> Result<(), EngineError> {
        for (l, c) in self.couplings.iter().enumerate() {
            let p = &self.levels[l].solver;
            let ch = &self.levels[l + 1].solver;
            let h = &c.host;
            let bad_p = h
                .stencil
                .iter()
                .chain(h.restrict.iter())
                .any(|&i| p.is_solid_index(i));
            let bad_c = h
                .ghosts
                .iter()
                .chain(h.children.iter())
                .any(|&i| ch.is_solid_index(i));
            if bad_p || bad_c {
                return Err(EngineError::new(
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
    pub fn step(&mut self) -> Result<(), EngineError> {
        self.run(1)
    }

    /// Runs `n` level 0 steps. Without moving bodies and mass correction nothing waits for the
    /// device.
    pub fn run(&mut self, n: u64) -> Result<(), EngineError> {
        self.run_inner(n, false)
    }

    fn run_inner(&mut self, n: u64, keep: bool) -> Result<(), EngineError> {
        if n == 0 {
            return Ok(());
        }
        for lv in &mut self.levels {
            lv.solver.prepare();
            let sc = lv.solver.slot_count;
            let (gx, _) = grid((sc as u32).div_ceil(RW).max(1));
            self.ctx.queue.write_buffer(
                &lv.slot_uni,
                0,
                bytemuck::cast_slice(&[sc as u32, gx, 0, 0]),
            );
        }
        let batch =
            ((BATCH_UPDATES / self.updates_per_step().max(1) as f64) as u64).clamp(1, BATCH_STEPS);
        let mut enc = Enc::new();
        for k in 0..n {
            if !keep {
                self.records.clear();
            }
            let mut subs = Vec::new();
            self.advance(0, &mut enc, &mut subs);
            self.records.push(subs);
            self.steps += 1;
            if let Some(m0) = self.mass_target {
                enc.flush(&self.ctx.queue);
                self.correct_mass(m0, &mut enc)?;
            }
            if (k + 1) % batch == 0 {
                enc.flush(&self.ctx.queue);
            }
        }
        enc.flush(&self.ctx.queue);
        self.loads.replace(None);
        Ok(())
    }

    fn correct_mass(&mut self, m0: f64, enc: &mut Enc) -> Result<(), EngineError> {
        let sums = self.owned_sums()?;
        let (mut mass, mut vol) = (0.0, 0.0);
        for (l, s) in sums.iter().enumerate() {
            let v = self.volume(l);
            mass += (s.count + s.d) * v;
            vol += s.count * v;
        }
        let d = ((m0 - mass) / vol) as f32;
        let dev = &self.ctx.device;
        for lv in &self.levels {
            let n = lv.geo.cells();
            let (gx, _) = grid((n as u32).div_ceil(RW).max(1));
            self.ctx.queue.write_buffer(
                &lv.shift_uni,
                0,
                bytemuck::cast_slice(&[n as u32, gx, d.to_bits(), 0]),
            );
            let s = &lv.solver;
            let b = bind(
                dev,
                &self.pipes.add_density,
                &[
                    entry(0, &lv.shift_uni),
                    entry(1, &s.info),
                    entry(7, &s.pops[s.cur]),
                ],
            );
            dispatch(enc.pass(dev), &self.pipes.add_density, &b, n, RW);
        }
        enc.flush(&self.ctx.queue);
        Ok(())
    }

    /// Moments of level `l`'s listed cells into `out` (and `out2` in the first-step mode).
    #[allow(clippy::too_many_arguments)]
    fn encode_moments(
        &self,
        l: usize,
        list: &wgpu::Buffer,
        count: usize,
        out: &wgpu::Buffer,
        out2: &wgpu::Buffer,
        uni: &wgpu::Buffer,
        enc: &mut Enc,
    ) {
        if count == 0 {
            return;
        }
        let s = &self.levels[l].solver;
        let gb = &s.gb;
        let d = &self.ctx.device;
        let b = bind(
            d,
            &self.pipes.moments,
            &[
                entry(0, &s.params),
                entry(1, &s.pops[s.cur]),
                entry(3, &s.info),
                entry(4, &s.mac),
                entry(5, &s.qwall),
                entry(8, &s.field_buf),
                entry(9, &gb.states),
                entry(10, &gb.mcell),
                entry(11, &gb.mslot),
                entry(12, &gb.entries),
                entry(13, &gb.lout),
                entry(14, list),
                entry(19, out),
                entry(20, out2),
                entry(21, uni),
            ],
        );
        dispatch(enc.pass(d), &self.pipes.moments, &b, count, WG);
    }

    /// The child's ghost layer from coupling `l`'s parent moments, `next` for the second substep.
    fn encode_ghosts(&self, l: usize, next: bool, enc: &mut Enc) {
        let c = &self.couplings[l];
        let count = c.host.ghosts.len();
        if count == 0 {
            return;
        }
        let s = &self.levels[l + 1].solver;
        let d = &self.ctx.device;
        let b = bind(
            d,
            &self.pipes.ghosts,
            &[
                entry(0, &s.params),
                entry(2, &s.pops[s.cur]),
                entry(8, &s.field_buf),
                entry(14, &c.ghosts),
                entry(15, &c.gstart),
                entry(16, &c.gw),
                entry(17, &c.mom[c.nxt ^ 1]),
                entry(18, &c.mom[c.nxt]),
                entry(21, if next { &c.u_next } else { &c.u_mid }),
            ],
        );
        dispatch(enc.pass(d), &self.pipes.ghosts, &b, count, WG);
    }

    /// The parent's restriction band from coupling `l`'s child moments.
    fn encode_restrict(&self, l: usize, enc: &mut Enc) {
        let c = &self.couplings[l];
        let count = c.host.restrict.len();
        if count == 0 {
            return;
        }
        let s = &self.levels[l].solver;
        let d = &self.ctx.device;
        let b = bind(
            d,
            &self.pipes.restrict,
            &[
                entry(0, &s.params),
                entry(2, &s.pops[s.cur]),
                entry(8, &s.field_buf),
                entry(14, &c.restrict),
                entry(15, &c.rstart),
                entry(16, &c.rw),
                entry(17, &c.cmom),
                entry(21, &c.u_restrict),
            ],
        );
        dispatch(enc.pass(d), &self.pipes.restrict, &b, count, WG);
    }

    /// One substep of level `l` with its load partials.
    fn step_level(&mut self, l: usize, enc: &mut Enc, subs: &mut Vec<SubRecord>) {
        let dev = self.ctx.device.clone();
        let lv = &mut self.levels[l];
        let bodies = if lv.solver.movers.slots.is_empty() {
            lv.solver.encode_step(enc.pass(&dev));
            None
        } else {
            enc.flush(&self.ctx.queue);
            lv.solver.body_step_recorded()
        };
        let slots = lv.solver.encode_slot_partials(enc.pass(&dev), &lv.slot_uni);
        subs.push(SubRecord {
            level: l,
            slots,
            bodies,
        });
    }

    /// One step of level `l` and, recursively, two of each finer level, in the order of
    /// `Hierarchy::advance`.
    fn advance(&mut self, l: usize, enc: &mut Enc, subs: &mut Vec<SubRecord>) {
        let has_child = l + 1 < self.levels.len();
        if has_child {
            let c = &self.couplings[l];
            let first = !c.primed;
            self.encode_moments(
                l,
                &c.stencil,
                c.host.stencil.len(),
                &c.mom[c.nxt],
                &c.mom[c.nxt ^ 1],
                if first { &c.u_mom_first } else { &c.u_mom },
                enc,
            );
            self.couplings[l].primed = true;
        }
        self.step_level(l, enc, subs);
        if !has_child {
            return;
        }
        self.encode_ghosts(l, false, enc);
        {
            let c = &self.couplings[l];
            self.encode_moments(
                l + 1,
                &c.children,
                c.host.children.len(),
                &c.cmom,
                &c.mom[0],
                &c.u_child,
                enc,
            );
        }
        self.advance(l + 1, enc, subs);
        self.encode_ghosts(l, true, enc);
        self.advance(l + 1, enc, subs);
        self.encode_restrict(l, enc);
        self.couplings[l].nxt ^= 1;
    }

    fn force_scale(&self, l: usize) -> f64 {
        0.5f64.powi(l as i32 * (self.dim - 1))
    }
    fn torque_scale(&self, l: usize) -> f64 {
        0.5f64.powi(l as i32 * self.dim)
    }
    fn volume(&self, l: usize) -> f64 {
        0.5f64.powi(l as i32 * self.dim)
    }

    /// Loads of every recorded step (one readback).
    fn resolve(&self) -> Result<Vec<StepLoads>, EngineError> {
        let mut bufs: Vec<&wgpu::Buffer> = Vec::new();
        for subs in &self.records {
            for s in subs {
                if let Some((b, _)) = &s.slots {
                    bufs.push(b);
                }
                if let Some((Some(b), _, _)) = &s.bodies {
                    bufs.push(b);
                }
            }
        }
        let data = read_many(&self.ctx, &bufs)?;
        let mut k = 0;
        let mut out = Vec::with_capacity(self.records.len());
        for subs in &self.records {
            let mut st = StepLoads {
                bodies: vec![BodyLoad::default(); self.bodies.len()],
                ..Default::default()
            };
            for s in subs {
                let l = s.level;
                let sub = 0.5f64.powi(l as i32);
                let (fs, ts) = (self.force_scale(l) * sub, self.torque_scale(l) * sub);
                if s.slots.is_some() {
                    for p in data[k].as_chunks::<8>().0 {
                        for a in 0..3 {
                            st.force[a] += p[a] as f64 * fs;
                            st.torque[a] += p[4 + a] as f64 * ts;
                        }
                    }
                    k += 1;
                }
                if let Some((buf, groups, counts)) = &s.bodies {
                    let loads = if buf.is_some() {
                        k += 1;
                        loads_from(&data[k - 1], *groups, counts)
                    } else {
                        loads_from(&[], 0, counts)
                    };
                    for (bi, b) in self.bodies.iter().enumerate() {
                        if b.level != l {
                            continue;
                        }
                        let s = &loads[b.index];
                        let t = &mut st.bodies[bi];
                        for a in 0..3 {
                            t.force[a] += s.force[a] * fs;
                            t.torque[a] += s.torque[a] * ts;
                            t.exchange_force[a] += s.exchange_force[a] * fs;
                            t.exchange_torque[a] += s.exchange_torque[a] * ts;
                        }
                        t.covered += s.covered;
                        t.refilled += s.refilled;
                    }
                }
            }
            out.push(st);
        }
        Ok(out)
    }

    fn last_loads(&self) -> Result<StepLoads, EngineError> {
        if let Some(l) = self.loads.borrow().as_ref() {
            return Ok(l.clone());
        }
        let l = self.resolve()?.pop().unwrap_or_else(|| StepLoads {
            bodies: vec![BodyLoad::default(); self.bodies.len()],
            ..Default::default()
        });
        self.loads.replace(Some(l.clone()));
        Ok(l)
    }

    /// Runs `n` level 0 steps and returns the loads of every body at every step
    /// (`[step][body]`, level 0 units), read back once at the end.
    pub fn run_with_loads(&mut self, n: u64) -> Result<Vec<Vec<BodyLoad>>, EngineError> {
        self.records.clear();
        self.run_inner(n, true)?;
        let all = self.resolve()?;
        if let Some(last) = self.records.pop() {
            self.records = vec![last];
        }
        self.loads
            .replace(all.last().cloned().or_else(|| Some(StepLoads::default())));
        Ok(all.into_iter().map(|s| s.bodies).collect())
    }

    /// Force of the fluid on the static solids of all levels, mean over the last level 0 step,
    /// level 0 lattice units.
    pub fn force(&self) -> Result<[f64; 3], EngineError> {
        Ok(self.last_loads()?.force)
    }
    /// Torque of the same about [`GpuHierarchy::set_torque_center`], level 0 lattice units.
    pub fn torque(&self) -> Result<[f64; 3], EngineError> {
        Ok(self.last_loads()?.torque)
    }
    /// Loads on body `i`, mean over the last level 0 step, level 0 lattice units.
    pub fn body_load(&self, i: usize) -> Result<BodyLoad, EngineError> {
        Ok(self.last_loads()?.bodies[i])
    }
    /// Torque on body `i` about its motion axis, level 0 units.
    pub fn body_axis_torque(&self, i: usize) -> Result<Option<f64>, EngineError> {
        let Some(a) = self.bodies[i].axis else {
            return Ok(None);
        };
        let t = self.body_load(i)?.torque;
        Ok(Some(t[0] * a[0] + t[1] * a[1] + t[2] * a[2]))
    }

    /// Per level: owned fluid cells, `sum (rho - 1)` and `sum rho u` over them.
    fn owned_sums(&self) -> Result<Vec<OwnedSum>, EngineError> {
        let d = &self.ctx.device;
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fluid owned sums"),
        });
        let mut outs = Vec::with_capacity(self.levels.len());
        {
            let mut pass = enc
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fluid owned sums"),
                    timestamp_writes: None,
                })
                .forget_lifetime();
            for lv in &self.levels {
                let n = lv.geo.cells();
                let groups = (n as u32).div_ceil(RW);
                let out = storage(
                    d,
                    "fluid owned partials",
                    groups as u64 * 32,
                    wgpu::BufferUsages::empty(),
                );
                let s = &lv.solver;
                let b = bind(
                    d,
                    &self.pipes.owned_sum,
                    &[
                        entry(0, &lv.cell_uni),
                        entry(1, &s.info),
                        entry(2, &s.mac),
                        entry(3, &lv.owned_bits),
                        entry(4, &out),
                    ],
                );
                dispatch(&mut pass, &self.pipes.owned_sum, &b, n, RW);
                outs.push(out);
            }
        }
        self.ctx.queue.submit([enc.finish()]);
        let refs: Vec<&wgpu::Buffer> = outs.iter().collect();
        let data = read_many(&self.ctx, &refs)?;
        Ok(data
            .iter()
            .map(|p| {
                let mut s = OwnedSum::default();
                for c in p.as_chunks::<8>().0 {
                    s.d += c[0] as f64;
                    for a in 0..3 {
                        s.j[a] += c[1 + a] as f64;
                    }
                    s.count += c[4] as f64;
                }
                s
            })
            .collect())
    }

    /// Mass of the fluid over the owned cells of every level, level 0 cell volumes.
    pub fn mass(&self) -> Result<f64, EngineError> {
        let sums = self.owned_sums()?;
        Ok(sums
            .iter()
            .enumerate()
            .map(|(l, s)| (s.count + s.d) * self.volume(l))
            .sum())
    }
    /// Momentum `sum rho u` of the same cells.
    pub fn momentum(&self) -> Result<[f64; 3], EngineError> {
        let sums = self.owned_sums()?;
        let mut out = [0.0; 3];
        for (l, s) in sums.iter().enumerate() {
            for a in 0..3 {
                out[a] += s.j[a] * self.volume(l);
            }
        }
        Ok(out)
    }

    /// Relative L2 change of the velocity over the owned cells (cell volume weighted) since
    /// the previous call; 1 on the first call. It levels off at a few 1e-7 in f32.
    pub fn relative_change(&mut self) -> Result<f64, EngineError> {
        let d = self.ctx.device.clone();
        let mut first = false;
        for lv in &mut self.levels {
            if lv.prev_u.is_none() {
                lv.prev_u = Some(storage(
                    &d,
                    "fluid hierarchy prev u",
                    (lv.geo.cells() * 16) as u64,
                    wgpu::BufferUsages::empty(),
                ));
                first = true;
            }
        }
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fluid hierarchy change"),
        });
        let mut outs = Vec::with_capacity(self.levels.len());
        {
            let mut pass = enc
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fluid hierarchy change"),
                    timestamp_writes: None,
                })
                .forget_lifetime();
            for lv in &self.levels {
                let n = lv.geo.cells();
                let groups = (n as u32).div_ceil(RW);
                let out = storage(
                    &d,
                    "fluid change partials",
                    groups as u64 * 16,
                    wgpu::BufferUsages::empty(),
                );
                let s = &lv.solver;
                let b = bind(
                    &d,
                    &self.pipes.owned_change,
                    &[
                        entry(0, &lv.cell_uni),
                        entry(1, &s.info),
                        entry(2, &s.mac),
                        entry(3, &lv.owned_bits),
                        entry(5, lv.prev_u.as_ref().expect("made above")),
                        entry(6, &out),
                    ],
                );
                dispatch(&mut pass, &self.pipes.owned_change, &b, n, RW);
                outs.push(out);
            }
        }
        self.ctx.queue.submit([enc.finish()]);
        let refs: Vec<&wgpu::Buffer> = outs.iter().collect();
        let data = read_many(&self.ctx, &refs)?;
        let (mut dd, mut ss) = (0.0, 0.0);
        for (l, p) in data.iter().enumerate() {
            let vol = self.volume(l);
            let (mut a, mut b) = (0.0, 0.0);
            for c in p.as_chunks::<4>().0 {
                a += c[0] as f64;
                b += c[1] as f64;
            }
            dd += a * vol;
            ss += b * vol;
        }
        if first {
            return Ok(1.0);
        }
        if ss == 0.0 {
            return Ok(if dd == 0.0 { 0.0 } else { f64::INFINITY });
        }
        Ok((dd / ss).sqrt())
    }

    /// Runs until [`GpuHierarchy::relative_change`] measured every `every` level 0 steps falls
    /// under `tol`, or `max` steps. Returns `(steps run, converged)`.
    pub fn run_to_steady(
        &mut self,
        max: u64,
        every: u64,
        tol: f64,
    ) -> Result<(u64, bool), EngineError> {
        let every = every.max(1);
        self.relative_change()?;
        let mut done = 0;
        while done < max {
            let k = every.min(max - done);
            self.run(k)?;
            done += k;
            let r = self.relative_change()?;
            if !r.is_finite() {
                return Ok((done, false));
            }
            if r < tol {
                return Ok((done, true));
            }
        }
        Ok((done, false))
    }

    /// Level `l`'s macroscopic field `[rho, ux, uy, uz]` (one readback).
    pub fn macroscopic(&self, l: usize) -> Result<Vec<[f64; 4]>, EngineError> {
        self.levels[l].solver.macroscopic()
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

    /// Cell coordinates of cell `i` of level `l`.
    pub fn cell_coords(&self, l: usize, i: usize) -> [usize; 3] {
        coords(self.levels[l].geo.dims, i)
    }

    /// Waits until every submitted step has run (for timing).
    pub fn sync(&self) -> Result<(), EngineError> {
        self.levels[0].solver.sync()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct OwnedSum {
    count: f64,
    d: f64,
    j: [f64; 3],
}
