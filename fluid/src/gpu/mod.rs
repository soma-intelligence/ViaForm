//! wgpu compute backend of the lattice Boltzmann step, feature `gpu` (VF-49).
//!
//! [`GpuSolver`] runs the same step as the CPU [`Solver`] (D3Q19, BGK or regularized collision,
//! Smagorinsky LES per cell, Guo forcing uniform or per cell, halfway and Bouzidi bounce-back,
//! moving walls and velocity inlets, pressure outlets, free slip, periodic faces, partial
//! bounce-back, outlet sponge, momentum-exchange force and torque) on a wgpu device, Metal on
//! Apple. The CPU f64 solver stays the reference; `tests/gpu.rs` checks this one against it.
//!
//! Design.
//!
//! - Precision: populations in f32, stored shifted, `h_q = f_q - w_q`. At rest `f_q` is `w_q`
//!   (up to 1/3) and the physics lives in deviations of order `w_q (rho - 1)` and `w_q c.u`
//!   (1e-3 to 1e-5 of `w_q` at low Mach). Stored raw, the f32 mantissa spends its bits on the
//!   constant `w_q` and the deviations keep about 3 to 5 significant digits; shifted, they keep
//!   the full 24 bits. The density is carried as `rho - 1` for the same reason. Every boundary
//!   rule and the collision are rewritten in `h` (they are linear in `f` with coefficients that
//!   sum to one, except anti-bounce-back and the momentum exchange, whose constant parts are
//!   written out in the shader).
//! - Layout: structure of arrays, index `q * cells + cell`, `cell = (z * ny + y) * nx + x`, so
//!   neighbouring threads (consecutive x) read and write consecutive addresses for every `q`.
//! - Scheme: pull with two buffers (read `src`, write `dst`, swap), the same fused
//!   stream-collide as the CPU. The AA pattern would halve the population memory (one buffer,
//!   152 instead of 304 bytes per cell in f32 at D3Q19), but its even and odd steps store the
//!   populations at different places, which makes Bouzidi's rule (it reads the previous
//!   post-collision value at `x + c` and at `x` itself) and the slip reflection two different
//!   kernels each, and the CPU and GPU could no longer hand over state between any two steps.
//!   With 48 GB of unified memory the two buffers fit up to about 150 M cells, so the simpler
//!   pull wins for now.
//! - Boundary data: one `u32` per cell holds the cell kind (bulk, edge, solid) and, for fluid
//!   cells with a solid neighbour or a porosity, a boundary slot. A slot carries 19 wall
//!   distances (0.5 for halfway bounce-back) and receives the cell's force and torque each step.
//!   Force and torque are summed over the slots by a GPU reduction (one level, 256 slots per
//!   workgroup) and the partials are added on the host in f64.
//! - Moving rigid bodies ([`GpuSolver::add_body`], [`GpuSolver::add_mesh_body`]): the CPU's
//!   method (pose at mid-step, re-voxelization in the swept box, covered cells give their
//!   momentum, uncovered cells refilled as on the CPU (`Refill`), Bouzidi with the moving-wall
//!   term, Galilean-invariant and plain exchange loads per body). The host re-voxelizes and uploads
//!   only the changed cell words, the link list and the covered and refilled cells each step;
//!   the device does the refill, the moving-wall rule and a per-body reduction (`bodies.rs`,
//!   `bodies.wgsl`). Without a body none of it runs and the step is the static one.
//!
//! - Grid refinement ([`GpuHierarchy`], `hierarchy.rs`, `couple.wgsl`, `levels.wgsl`): the CPU
//!   [`crate::multigrid::Hierarchy`] with one `GpuSolver` per level on a shared device and the
//!   coupling (moments, ghost layer, restriction band) in kernels that bind two levels' buffers.
//!
//! What the CPU solver does not expose (porosity, wall distances, sponge) has to be set on the
//! GPU solver with the same calls; [`GpuSolver::from_solver`] copies everything readable.

use std::cell::RefCell;
use std::collections::VecDeque;

use rayon::prelude::*;

use crate::EngineError;
use crate::lattice::{C, CF, CS2, Q, W};
use crate::motion::{Body, Motion, RigidState};
use crate::solver::{
    BULK, BodyLoad, Collision, Config, EDGE, Face, Profile, Refill, SOLID, Solver, Sponge,
};

mod bodies;
mod hierarchy;
mod voxel;

pub use bodies::MeshBody;
use bodies::{Grid, MeshVox, Movers, StepData};
pub use hierarchy::GpuHierarchy;
pub use voxel::BodyUpdate;

const STEP_WGSL: &str = include_str!("step.wgsl");
const REDUCE_WGSL: &str = include_str!("reduce.wgsl");
const BODIES_WGSL: &str = include_str!("bodies.wgsl");

/// Threads per workgroup of the step kernel (matches `WG` in `step.wgsl`).
const WG: u32 = 128;
/// Threads per workgroup of the reductions (matches `RW` in `reduce.wgsl`).
const RW: u32 = 256;
/// Workgroups per dispatch row (the rest goes in rows along y).
const ROW: u32 = 32768;
/// Steps recorded in one command buffer by [`GpuSolver::run`].
const BATCH: u64 = 64;
/// 32-bit words in the step kernel's uniform block.
const PARAM_WORDS: usize = 68;
/// Body steps in flight before the host waits for the oldest (bounds the queued uploads while
/// still letting the host re-voxelize step `n + 1` during the device's step `n`).
const IN_FLIGHT: usize = 3;

const F_REGULARIZED: u32 = 1;
const F_SMAGORINSKY: u32 = 2;
const F_BODY: u32 = 4;
const F_FIELD: u32 = 8;
const F_POROSITY: u32 = 16;
const F_SPONGE: u32 = 32;

fn gpu_err(e: impl std::fmt::Display) -> EngineError {
    EngineError::new("gpu_failed", e.to_string())
}

/// A wgpu device and queue, shared by any number of [`GpuSolver`]s.
#[derive(Clone)]
pub struct GpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter: String,
    limits: wgpu::Limits,
}

impl GpuContext {
    /// The high-performance adapter of this machine (Metal on Apple), without a window, with
    /// every limit the adapter offers (the populations of a 256^3 grid are 1.3 GB per buffer).
    pub fn new() -> Result<GpuContext, EngineError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| EngineError::new("no_gpu", format!("no GPU adapter: {e}")))?;
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("viaform fluid"),
            required_features: wgpu::Features::empty(),
            required_limits: limits.clone(),
            ..Default::default()
        }))
        .map_err(|e| EngineError::new("no_gpu", format!("GPU device: {e}")))?;
        let info = adapter.get_info();
        Ok(GpuContext {
            device,
            queue,
            adapter: format!("{} ({:?})", info.name, info.backend),
            limits,
        })
    }

    /// Adapter name and backend, for reports.
    pub fn adapter_name(&self) -> &str {
        &self.adapter
    }
}

/// Lattice Boltzmann state on the GPU; the same set-up calls and results as [`Solver`].
pub struct GpuSolver {
    ctx: GpuContext,
    cfg: Config,
    nx: usize,
    ny: usize,
    nz: usize,
    n: usize,
    step_pipe: wgpu::ComputePipeline,
    slots_pipe: wgpu::ComputePipeline,
    change_pipe: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    pops: [wgpu::Buffer; 2],
    /// Index of the buffer that holds the current populations.
    cur: usize,
    info: wgpu::Buffer,
    mac: wgpu::Buffer,
    qwall: wgpu::Buffer,
    slots: wgpu::Buffer,
    slot_count: usize,
    porosity_buf: wgpu::Buffer,
    field_buf: wgpu::Buffer,
    binds: Option<[wgpu::BindGroup; 2]>,
    prev: Option<wgpu::Buffer>,
    solid: Vec<bool>,
    kind: Vec<u8>,
    porosity: Option<Vec<f64>>,
    force_field: Option<Vec<[f64; 3]>>,
    links: Vec<(u64, f64)>,
    sponge: Option<Sponge>,
    /// Per cell, the time-averaged velocity of the absorbing layer in `.yzw` (16-byte
    /// placeholder unless the layer relaxes the velocity).
    mean_buf: wgpu::Buffer,
    mean_on: bool,
    /// Mask, porosity or links changed: kinds, slots and their buffers are rebuilt before the
    /// next step.
    dirty: bool,
    steps: u64,
    /// Force and torque of the last step, read back once per step on demand.
    reduced: RefCell<Option<([f64; 3], [f64; 3])>>,
    /// Torque reference point, lattice coordinates (cell centres are integer coordinates).
    pub torque_center: [f64; 3],
    /// Host copy of the per-cell info words (kind and static slot).
    info_host: Vec<u32>,
    movers: Movers,
    gb: BodyBuffers,
    body_pipes: Option<BodyPipes>,
    /// Per-body partial sums of the last body step and their workgroup count.
    last_partials: Option<(wgpu::Buffer, u32)>,
    last_loads: RefCell<Option<Vec<BodyLoad>>>,
    /// Partials of every step while [`GpuSolver::run_with_loads`] records.
    recording: Option<Vec<Recorded>>,
    inflight: VecDeque<wgpu::SubmissionIndex>,
    stats: BodyStats,
    /// Where the bodies are re-voxelized, the device state of [`BodyUpdate::Device`], whether
    /// the last body step used it, and its test switches (host resolution, pipelining).
    body_update: BodyUpdate,
    dev: Option<voxel::DeviceBodies>,
    dev_was_active: bool,
    dev_options: (bool, bool),
    /// The device's owners, read back on demand while they are newer than the host's.
    owner_cache: RefCell<Option<Vec<u16>>>,
}

/// Host cost of the moving bodies since the solver was made, for benchmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyStats {
    /// Steps run with bodies.
    pub steps: u64,
    /// Wall time of the host update (re-voxelization, deltas, links), seconds.
    pub host_seconds: f64,
    /// Of which the inside tests of the swept boxes.
    pub voxelize_seconds: f64,
    /// Of which the wall distances of the moving links (ray hits).
    pub link_seconds: f64,
    /// Bytes uploaded for the bodies (scatter list, links, covered and refilled cells, poses).
    pub uploaded_bytes: u64,
    /// Moving links of the last step.
    pub links: usize,
    /// Changed cells (scatter records) of the last step.
    pub scattered: usize,
    /// Steps whose body update ran on the device ([`BodyUpdate::Device`]).
    pub device_steps: u64,
    /// Cells of the last device step whose f32 inside test was within the rounding bound of
    /// the surface (decided on the host), and their total.
    pub ambiguous: usize,
    pub ambiguous_total: u64,
    /// Of `host_seconds`, the time the host waited for the device's inside tests.
    pub wait_seconds: f64,
    /// Device steps that overflowed a list capacity (grown for the next steps; the loads of
    /// such a step miss the cut entries).
    pub overflows: u64,
}

/// One recorded body step: its partials buffer (none without entries), workgroups, and the
/// covered and refilled counts per body.
type Recorded = (Option<wgpu::Buffer>, u32, Vec<(usize, usize)>);

/// Device buffers of the moving bodies (16-byte placeholders until a body is added).
struct BodyBuffers {
    states: wgpu::Buffer,
    mcell: wgpu::Buffer,
    mslot: wgpu::Buffer,
    entries: wgpu::Buffer,
    lout: wgpu::Buffer,
    scatter: wgpu::Buffer,
    covered: wgpu::Buffer,
    fill: wgpu::Buffer,
    /// Uniforms of the scatter, covered, refill and reduction kernels.
    uni: [wgpu::Buffer; 4],
}

struct BodyPipes {
    scatter: wgpu::ComputePipeline,
    covered: wgpu::ComputePipeline,
    refill: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
}

fn storage(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    extra: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC
            | extra,
        mapped_at_creation: false,
    })
}

fn face_code(f: &Face) -> (u32, u32) {
    match f {
        Face::Periodic => (0, 4),
        Face::Wall { .. } => (1, 0),
        Face::Slip => (2, 3),
        Face::Velocity { .. } => (3, 1),
        Face::Pressure { .. } => (4, 2),
    }
}

/// `(groups per row, rows)` for `groups` workgroups.
fn grid(groups: u32) -> (u32, u32) {
    let gx = groups.clamp(1, ROW);
    (gx, groups.div_ceil(gx))
}

fn validate(cfg: &Config) -> Result<usize, EngineError> {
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
    // The kernel indexes populations with 32-bit integers.
    if n.saturating_mul(Q) >= u32::MAX as usize || n > 200_000_000 {
        return Err(EngineError::new(
            "too_large",
            format!("{n} cells is more than the GPU solver's 200M limit"),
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
    Ok(n)
}

impl GpuSolver {
    /// A solver at rest (density 1, velocity 0), every cell fluid, on a device of its own.
    pub fn new(cfg: Config) -> Result<GpuSolver, EngineError> {
        GpuSolver::with_context(&GpuContext::new()?, cfg)
    }

    /// A solver at rest on `ctx`'s device.
    pub fn with_context(ctx: &GpuContext, cfg: Config) -> Result<GpuSolver, EngineError> {
        let n = validate(&cfg)?;
        let [nx, ny, nz] = cfg.dims;
        let pop_bytes = (n * Q * 4) as u64;
        let lim = &ctx.limits;
        if pop_bytes > lim.max_storage_buffer_binding_size || pop_bytes > lim.max_buffer_size {
            return Err(EngineError::new(
                "too_large",
                format!(
                    "{n} cells need {pop_bytes} bytes per population buffer, the device binds at most {}",
                    lim.max_storage_buffer_binding_size.min(lim.max_buffer_size)
                ),
            ));
        }
        let d = &ctx.device;
        let pipe = |src: &str, entry: &str| {
            let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(entry),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            });
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let none = wgpu::BufferUsages::empty();
        let params = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid params"),
            size: (PARAM_WORDS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut s = GpuSolver {
            step_pipe: pipe(STEP_WGSL, "step"),
            slots_pipe: pipe(REDUCE_WGSL, "reduce_slots"),
            change_pipe: pipe(REDUCE_WGSL, "change"),
            params,
            pops: [
                storage(d, "fluid f0", pop_bytes, none),
                storage(d, "fluid f1", pop_bytes, none),
            ],
            cur: 0,
            info: storage(d, "fluid info", (n * 4) as u64, none),
            mac: storage(d, "fluid mac", (n * 16) as u64, none),
            qwall: storage(d, "fluid qwall", 16, none),
            slots: storage(d, "fluid slots", 32, none),
            slot_count: 0,
            porosity_buf: storage(d, "fluid porosity", 16, none),
            field_buf: storage(d, "fluid force field", 16, none),
            binds: None,
            prev: None,
            solid: vec![false; n],
            kind: vec![BULK; n],
            porosity: None,
            force_field: None,
            links: Vec::new(),
            sponge: None,
            mean_buf: storage(d, "fluid sponge mean", 16, none),
            mean_on: false,
            dirty: true,
            steps: 0,
            reduced: RefCell::new(None),
            torque_center: [0.0; 3],
            info_host: vec![0; n],
            movers: Movers::default(),
            gb: BodyBuffers {
                states: storage(d, "fluid body states", 48, none),
                mcell: storage(d, "fluid mcell", 16, none),
                mslot: storage(d, "fluid mslot", 16, none),
                entries: storage(d, "fluid body entries", 16, none),
                lout: storage(d, "fluid body loads", 64, none),
                scatter: storage(d, "fluid body scatter", 16, none),
                covered: storage(d, "fluid covered", 16, none),
                fill: storage(d, "fluid refill", 48, none),
                uni: std::array::from_fn(|_| storage(d, "fluid body params", 32, none)),
            },
            body_pipes: None,
            last_partials: None,
            last_loads: RefCell::new(None),
            recording: None,
            inflight: VecDeque::new(),
            stats: BodyStats::default(),
            body_update: BodyUpdate::default(),
            dev: None,
            dev_was_active: false,
            dev_options: (true, true),
            owner_cache: RefCell::new(None),
            nx,
            ny,
            nz,
            n,
            cfg,
            ctx: ctx.clone(),
        };
        s.init(|_, _, _| (1.0, [0.0; 3]));
        Ok(s)
    }

    /// A GPU solver with `cpu`'s set-up and state: configuration, solid mask, force field,
    /// torque centre, populations and macroscopic field, and its moving bodies (voxelized at the
    /// pose of the CPU's last step, so the next step covers and uncovers the same cells). The
    /// CPU solver does not expose its porosity, wall distances and sponge: set them again with
    /// the same calls. A mesh body comes over on the generic path (winding number per cell).
    pub fn from_solver(ctx: &GpuContext, cpu: &Solver) -> Result<GpuSolver, EngineError> {
        let mut g = GpuSolver::with_context(ctx, cpu.config().clone())?;
        g.set_solid_mask(cpu.solid_mask())?;
        if let Some(ff) = cpu.force_field() {
            g.set_force_field(ff.to_vec());
        }
        g.torque_center = cpu.torque_center;
        g.upload_populations(cpu.populations(), Some(cpu.macroscopic()))?;
        g.steps = cpu.steps();
        g.set_refill(cpu.refill());
        // Bodies at the pose of the CPU's last step, so the owners match its mask.
        for i in 0..cpu.body_count() {
            g.add_body_at(cpu.body(i).clone(), None, cpu.body_state(i))?;
        }
        Ok(g)
    }

    /// The device this solver runs on.
    pub fn context(&self) -> &GpuContext {
        &self.ctx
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
    /// Boundary slots (fluid cells with a solid neighbour or a porosity) of the current set-up.
    pub fn boundary_cells(&mut self) -> usize {
        self.rebuild();
        self.slot_count
    }

    /// Changes the uniform body force (lattice units). Ignored while a force field is set.
    pub fn set_body_force(&mut self, g: [f64; 3]) {
        self.cfg.body_force = g;
    }

    /// Per-cell body force density, as [`Solver::set_force_field`]; an empty vector removes it.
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
            self.n,
            "force field has {} cells, grid has {}",
            f.len(),
            self.n
        );
        let data: Vec<f32> = f
            .iter()
            .flat_map(|v| [v[0] as f32, v[1] as f32, v[2] as f32, 0.0])
            .collect();
        self.field_buf = self.upload_new("fluid force field", bytemuck::cast_slice(&data));
        self.binds = None;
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
            && !self.mean_on
        {
            self.set_absorbing_layer(sp.cells, sp.strength, Some(1.0 / sp.alpha));
        }
        Ok(())
    }

    /// Refill scheme for the cells moving bodies uncover, as [`Solver::set_refill`] (default
    /// [`Refill::NonEquilibrium`]).
    pub fn set_refill(&mut self, r: Refill) {
        self.drop_prepared();
        self.movers.refill = r;
    }

    /// The refill scheme in use.
    pub fn refill(&self) -> Refill {
        self.movers.refill
    }

    /// Density sponge in front of pressure outlets, as [`Solver::set_sponge`].
    pub fn set_sponge(&mut self, cells: usize, strength: f64) {
        self.set_absorbing_layer(cells, strength, None);
    }

    /// Absorbing layer in front of the pressure faces, as [`Solver::set_absorbing_layer`]. The
    /// time average starts from the current velocity field (the device's macroscopic field).
    pub fn set_absorbing_layer(&mut self, cells: usize, strength: f64, filter_steps: Option<f64>) {
        let alpha = filter_steps.filter(|t| *t >= 1.0).map_or(0.0, |t| 1.0 / t);
        self.sponge = (cells > 0 && strength > 0.0).then_some(Sponge {
            cells,
            strength: strength.min(1.0),
            alpha,
        });
        let has_face = self.cfg.faces.iter().any(|f| matches!(f, Face::Pressure { .. }));
        let want = self.sponge.is_some() && alpha > 0.0 && has_face;
        if want && !self.mean_on {
            let d = &self.ctx.device;
            self.mean_buf = storage(d, "fluid sponge mean", (self.n * 16) as u64, wgpu::BufferUsages::empty());
            let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("fluid sponge mean") });
            enc.copy_buffer_to_buffer(&self.mac, 0, &self.mean_buf, 0, (self.n * 16) as u64);
            self.ctx.queue.submit([enc.finish()]);
            self.mean_on = true;
            self.binds = None;
        } else if !want && self.mean_on {
            self.mean_buf = storage(&self.ctx.device, "fluid sponge mean", 16, wgpu::BufferUsages::empty());
            self.mean_on = false;
            self.binds = None;
        }
    }

    /// The absorbing layer in use.
    pub fn sponge(&self) -> Option<Sponge> {
        self.sponge
    }

    /// Wall distances for interpolated bounce-back, exactly as [`Solver::set_wall_distance`]
    /// (same links, same clamping). Call after the solid mask is final.
    pub fn set_wall_distance(&mut self, dist: impl Fn([f64; 3], [f64; 3]) -> Option<f64>) {
        self.classify();
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        let periodic = self.periodic();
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
        self.dirty = true;
    }

    /// Replaces the wall distances with a link list in the CPU's format: `(cell * 19 + q, t)`,
    /// `t` in (0, 1] the wall crossing along `-c_q` from the cell centre. For moving bodies,
    /// whose links change every step. Links of cells that are not next to a solid are ignored.
    pub fn set_links(&mut self, mut links: Vec<(u64, f64)>) {
        links.sort_by_key(|l| l.0);
        self.links = links;
        self.dirty = true;
    }

    /// The wall distance links, `(cell * 19 + q, t)`.
    pub fn links(&self) -> &[(u64, f64)] {
        &self.links
    }

    /// Marks one voxel solid or fluid (clears the wall distances, as on the CPU).
    pub fn set_solid(&mut self, x: usize, y: usize, z: usize, solid: bool) {
        let i = self.index(x, y, z);
        self.solid[i] = solid;
        self.links.clear();
        self.dirty = true;
    }

    /// Replaces the solid mask (clears the wall distances; set them again after this call).
    pub fn set_solid_mask(&mut self, mask: &[bool]) -> Result<(), EngineError> {
        if mask.len() != self.n {
            return Err(EngineError::new(
                "bad_mask",
                format!("mask has {} cells, grid has {}", mask.len(), self.n),
            ));
        }
        self.solid.copy_from_slice(mask);
        self.links.clear();
        self.dirty = true;
        Ok(())
    }

    /// Solid mask.
    pub fn solid_mask(&self) -> &[bool] {
        &self.solid
    }

    /// Partial bounce-back fraction per cell, as [`Solver::set_porosity`].
    pub fn set_porosity(&mut self, ns: Option<Vec<f64>>) -> Result<(), EngineError> {
        if let Some(v) = &ns {
            if v.len() != self.n {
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
            let data: Vec<f32> = v.iter().map(|x| *x as f32).collect();
            self.porosity_buf = self.upload_new("fluid porosity", bytemuck::cast_slice(&data));
            self.binds = None;
        }
        self.porosity = ns;
        self.dirty = true;
        Ok(())
    }

    /// Sets every cell to the equilibrium of `init(x, y, z) -> (rho, u)`.
    pub fn init(&mut self, init: impl Fn(usize, usize, usize) -> (f64, [f64; 3]) + Sync) {
        let (nx, ny, n) = (self.nx, self.ny, self.n);
        let cells: Vec<(f64, [f64; 3])> = (0..n)
            .into_par_iter()
            .map(|i| init(i % nx, (i / nx) % ny, i / (nx * ny)))
            .collect();
        let mut h = vec![0f32; n * Q];
        h.par_chunks_mut(n).enumerate().for_each(|(q, hq)| {
            for (i, (rho, u)) in cells.iter().enumerate() {
                hq[i] = shifted_equilibrium(q, *rho, *u) as f32;
            }
        });
        let mac: Vec<f32> = cells
            .iter()
            .flat_map(|(rho, u)| [(rho - 1.0) as f32, u[0] as f32, u[1] as f32, u[2] as f32])
            .collect();
        let q = &self.ctx.queue;
        q.write_buffer(&self.pops[self.cur], 0, bytemuck::cast_slice(&h));
        q.write_buffer(&self.mac, 0, bytemuck::cast_slice(&mac));
        if self.mean_on {
            q.write_buffer(&self.mean_buf, 0, bytemuck::cast_slice(&mac));
        }
        q.submit([]);
        self.reduced.replace(None);
    }

    /// Uploads populations in the CPU solver's layout ([`Solver::populations`]) and, when given,
    /// the macroscopic field of the last step ([`Solver::macroscopic`]; the walls and outlets
    /// read the previous density and velocity). Without it the field is recomputed from the
    /// populations (exact without body forces).
    pub fn upload_populations(
        &mut self,
        f: &[f64],
        mac: Option<&[[f64; 4]]>,
    ) -> Result<(), EngineError> {
        let n = self.n;
        if f.len() != n * Q || mac.is_some_and(|m| m.len() != n) {
            return Err(EngineError::new(
                "bad_mask",
                "population or macroscopic field has the wrong length",
            ));
        }
        let nxny = self.nx * self.ny;
        let mut h = vec![0f32; n * Q];
        h.par_chunks_mut(n).enumerate().for_each(|(q, hq)| {
            for (i, v) in hq.iter_mut().enumerate() {
                let (z, c) = (i / nxny, i % nxny);
                *v = (f[(z * Q + q) * nxny + c] - W[q]) as f32;
            }
        });
        let m: Vec<f32> = (0..n)
            .into_par_iter()
            .flat_map_iter(|i| {
                let v = match mac {
                    Some(m) => m[i],
                    None => {
                        let (z, c) = (i / nxny, i % nxny);
                        let (mut rho, mut j) = (0.0, [0.0; 3]);
                        for q in 0..Q {
                            let fq = f[(z * Q + q) * nxny + c];
                            rho += fq;
                            for a in 0..3 {
                                j[a] += fq * CF[q][a];
                            }
                        }
                        [rho, j[0] / rho, j[1] / rho, j[2] / rho]
                    }
                };
                [(v[0] - 1.0) as f32, v[1] as f32, v[2] as f32, v[3] as f32]
            })
            .collect();
        let q = &self.ctx.queue;
        q.write_buffer(&self.pops[self.cur], 0, bytemuck::cast_slice(&h));
        q.write_buffer(&self.mac, 0, bytemuck::cast_slice(&m));
        q.submit([]);
        self.reduced.replace(None);
        Ok(())
    }

    /// Populations in the CPU solver's layout and in f64 (unshifted).
    pub fn download_populations(&self) -> Result<Vec<f64>, EngineError> {
        let n = self.n;
        let h = self.read(&self.pops[self.cur], (n * Q * 4) as u64)?;
        let nxny = self.nx * self.ny;
        let mut f = vec![0f64; n * Q];
        f.par_chunks_mut(Q * nxny).enumerate().for_each(|(z, fz)| {
            for q in 0..Q {
                for c in 0..nxny {
                    fz[q * nxny + c] = h[q * n + z * nxny + c] as f64 + W[q];
                }
            }
        });
        Ok(f)
    }

    /// Per cell `[rho, ux, uy, uz]` of the last step, cell index order (one readback).
    pub fn macroscopic(&self) -> Result<Vec<[f64; 4]>, EngineError> {
        let m = self.read(&self.mac, (self.n * 16) as u64)?;
        Ok(m.as_chunks::<4>()
            .0
            .iter()
            .map(|v| [1.0 + v[0] as f64, v[1] as f64, v[2] as f64, v[3] as f64])
            .collect())
    }

    /// Force of the fluid on the solid voxels and porous cells in the last step (lattice
    /// units), by a GPU reduction over the boundary slots.
    pub fn force(&self) -> Result<[f64; 3], EngineError> {
        Ok(self.reduce()?.0)
    }

    /// Torque about `torque_center` of the same force (lattice units).
    pub fn torque(&self) -> Result<[f64; 3], EngineError> {
        Ok(self.reduce()?.1)
    }

    /// One time step (submitted, not waited for).
    pub fn step(&mut self) {
        self.run(1);
    }

    /// Runs `n` steps, recorded `BATCH` per command buffer; returns without waiting for the
    /// device (any readback waits).
    pub fn run(&mut self, n: u64) {
        if n == 0 {
            return;
        }
        self.rebuild();
        self.write_params();
        if !self.movers.slots.is_empty() {
            for _ in 0..n {
                self.body_step();
            }
            self.reduced.replace(None);
            return;
        }
        if self.binds.is_none() {
            self.binds = Some(self.make_binds());
        }
        let groups = (self.n as u32).div_ceil(WG);
        let (gx, gy) = grid(groups);
        let mut left = n;
        while left > 0 {
            let k = left.min(BATCH);
            let mut enc = self
                .ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("fluid steps"),
                });
            {
                let binds = self.binds.as_ref().expect("bind groups made above");
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fluid step"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.step_pipe);
                for _ in 0..k {
                    pass.set_bind_group(0, &binds[self.cur], &[]);
                    pass.dispatch_workgroups(gx, gy, 1);
                    self.cur ^= 1;
                }
            }
            self.ctx.queue.submit([enc.finish()]);
            left -= k;
        }
        self.steps += n;
        self.reduced.replace(None);
    }

    /// Waits until every submitted step has run (for timing).
    pub fn sync(&self) -> Result<(), EngineError> {
        self.ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(gpu_err)
    }

    /// Runs until [`GpuSolver::relative_change`] measured every `every` steps falls under `tol`,
    /// or `max` steps. Returns `(steps run, converged)`. In f32 the change does not fall much
    /// below 1e-7.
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
            self.run(k);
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

    /// Relative L2 change of the velocity field since the previous call (`|u - u_prev| / |u|`),
    /// 1 on the first call; summed on the GPU per workgroup, then in f64.
    pub fn relative_change(&mut self) -> Result<f64, EngineError> {
        let first = self.prev.is_none();
        if first {
            self.prev = Some(storage(
                &self.ctx.device,
                "fluid prev u",
                (self.n * 16) as u64,
                wgpu::BufferUsages::empty(),
            ));
        }
        let prev = self.prev.as_ref().expect("made above");
        let groups = (self.n as u32).div_ceil(RW);
        let partial = self.reduction(
            &self.change_pipe,
            self.n as u32,
            groups,
            &[(3, &self.mac), (4, prev)],
            (5, 1),
        )?;
        let (mut d, mut s) = (0.0, 0.0);
        for p in partial.as_chunks::<4>().0 {
            d += p[0] as f64;
            s += p[1] as f64;
        }
        if first {
            return Ok(1.0);
        }
        if s == 0.0 {
            return Ok(if d == 0.0 { 0.0 } else { f64::INFINITY });
        }
        Ok((d / s).sqrt())
    }

    // Internals.

    fn periodic(&self) -> [bool; 3] {
        [
            self.cfg.faces[0] == Face::Periodic,
            self.cfg.faces[2] == Face::Periodic,
            self.cfg.faces[4] == Face::Periodic,
        ]
    }

    fn upload_new(&self, label: &str, data: &[u8]) -> wgpu::Buffer {
        let b = storage(
            &self.ctx.device,
            label,
            data.len() as u64,
            wgpu::BufferUsages::empty(),
        );
        self.ctx.queue.write_buffer(&b, 0, data);
        b
    }

    fn grid_info(&self) -> Grid {
        Grid {
            dims: [self.nx, self.ny, self.nz],
            periodic: self.periodic(),
        }
    }

    /// Cell kinds exactly as the CPU's `classify`, with `BODY` for cells a body covers.
    fn classify(&mut self) {
        let nxny = self.nx * self.ny;
        let g = self.grid_info();
        let (solid, owner) = (&self.solid, &self.movers.owner);
        self.kind
            .par_chunks_mut(nxny)
            .enumerate()
            .for_each(|(z, kp)| {
                for (c, k) in kp.iter_mut().enumerate() {
                    *k = bodies::kind_of(solid, owner, g, z * nxny + c);
                }
            });
    }

    /// Kinds, boundary slots, wall distances and their buffers, when the mask, the porosity or
    /// the links changed.
    fn rebuild(&mut self) {
        if !self.dirty {
            return;
        }
        self.sync_owner();
        if let Some(d) = self.dev.as_mut() {
            d.upload_solid = true;
        }
        self.classify();
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        let periodic = self.periodic();
        let solid = &self.solid;
        let kind = &self.kind;
        let por = self.porosity.as_deref();
        // A slot for every fluid cell with a solid neighbour (it has momentum-exchange links)
        // or a porosity (partial bounce-back drag).
        // The slot depends on the static set-up only, so a body passing by never moves it (a
        // cell a body covers keeps its slot, with zero loads while covered).
        let needs: Vec<bool> = (0..self.n)
            .into_par_iter()
            .map(|i| {
                if kind[i] == SOLID {
                    return false;
                }
                if por.is_some_and(|p| p[i] > 0.0) {
                    return true;
                }
                if kind[i] == BULK {
                    return false;
                }
                let (x, y, z) = (i % nx, (i / nx) % ny, i / (nx * ny));
                let n = [nx as isize, ny as isize, nz as isize];
                C.iter().skip(1).any(|c| {
                    let mut p = [
                        x as isize - c[0] as isize,
                        y as isize - c[1] as isize,
                        z as isize - c[2] as isize,
                    ];
                    for a in 0..3 {
                        if p[a] < 0 || p[a] >= n[a] {
                            if !periodic[a] {
                                return false;
                            }
                            p[a] = p[a].rem_euclid(n[a]);
                        }
                    }
                    solid[(p[2] as usize * ny + p[1] as usize) * nx + p[0] as usize]
                })
            })
            .collect();
        let mut slot_of = vec![0u32; self.n];
        let mut count = 0usize;
        for (i, need) in needs.iter().enumerate() {
            if *need {
                count += 1;
                slot_of[i] = count as u32;
            }
        }
        let info: Vec<u32> = (0..self.n)
            .map(|i| u32::from(self.kind[i]) | (slot_of[i] << 2))
            .collect();
        let mut qw = vec![0.5f32; count.max(1) * Q];
        for &(key, t) in &self.links {
            let (cell, q) = ((key / Q as u64) as usize, (key % Q as u64) as usize);
            if cell < self.n && slot_of[cell] > 0 {
                qw[(slot_of[cell] as usize - 1) * Q + q] = t as f32;
            }
        }
        let queue = &self.ctx.queue;
        queue.write_buffer(&self.info, 0, bytemuck::cast_slice(&info));
        if !self.movers.slots.is_empty() {
            // Moving slots are rebuilt from scratch by the next body step.
            queue.write_buffer(&self.gb.mcell, 0, &vec![0u8; self.n * 4]);
            self.movers.clear_moving();
        }
        let qbytes = (qw.len() * 4) as u64;
        if self.qwall.size() < qbytes {
            self.qwall = storage(
                &self.ctx.device,
                "fluid qwall",
                qbytes,
                wgpu::BufferUsages::empty(),
            );
            self.binds = None;
        }
        queue.write_buffer(&self.qwall, 0, bytemuck::cast_slice(&qw));
        let sbytes = (count.max(1) * 32) as u64;
        if self.slots.size() < sbytes {
            self.slots = storage(
                &self.ctx.device,
                "fluid slots",
                sbytes,
                wgpu::BufferUsages::empty(),
            );
            self.binds = None;
        }
        // Slots of cells that just lost theirs must not keep old values.
        queue.write_buffer(&self.slots, 0, &vec![0u8; sbytes as usize]);
        self.info_host = info;
        self.slot_count = count;
        self.dirty = false;
    }

    fn write_params(&self) {
        let mut w = [0u32; PARAM_WORDS];
        let f = |v: f64| (v as f32).to_bits();
        let groups = (self.n as u32).div_ceil(WG);
        let periodic = self.periodic();
        let mut flags = 0;
        if self.cfg.collision == Collision::Regularized {
            flags |= F_REGULARIZED;
        }
        let smag = self.cfg.smagorinsky.filter(|c| *c > 0.0);
        if smag.is_some() {
            flags |= F_SMAGORINSKY;
        }
        if self.cfg.body_force != [0.0; 3] {
            flags |= F_BODY;
        }
        if self.force_field.is_some() {
            flags |= F_FIELD;
        }
        if self.porosity.is_some() {
            flags |= F_POROSITY;
        }
        if self.sponge.is_some() {
            flags |= F_SPONGE;
        }
        w[0] = self.nx as u32;
        w[1] = self.ny as u32;
        w[2] = self.nz as u32;
        w[3] = self.n as u32;
        w[4] = grid(groups).0;
        w[5] = flags;
        w[6] = self.sponge.map_or(0, |s| s.cells as u32);
        w[7] = (0..3).map(|a| u32::from(periodic[a]) << a).sum();
        for (fi, face) in self.cfg.faces.iter().enumerate() {
            let (kind, prio) = face_code(face);
            let mut mask = 0;
            for b in 0..3 {
                if b != fi / 2 && !periodic[b] {
                    mask |= 1 << b;
                }
            }
            let (vel, dens, parabolic) = match *face {
                Face::Wall { velocity } => (velocity, 1.0, false),
                Face::Velocity { velocity, profile } => {
                    (velocity, 1.0, profile == Profile::Parabolic)
                }
                Face::Pressure { density } => ([0.0; 3], density, false),
                _ => ([0.0; 3], 1.0, false),
            };
            w[8 + 4 * fi..12 + 4 * fi].copy_from_slice(&[kind, u32::from(parabolic), prio, mask]);
            w[32 + 4 * fi..36 + 4 * fi].copy_from_slice(&[
                f(vel[0]),
                f(vel[1]),
                f(vel[2]),
                f(dens),
            ]);
        }
        w[56] = f(self.cfg.tau);
        w[57] = f(smag.unwrap_or(0.0));
        w[58] = f(self.sponge.map_or(0.0, |s| s.strength));
        w[59] = f(if self.mean_on { self.sponge.map_or(0.0, |s| s.alpha) } else { 0.0 });
        let g = self.cfg.body_force;
        w[60..63].copy_from_slice(&[f(g[0]), f(g[1]), f(g[2])]);
        let c = self.torque_center;
        w[64..67].copy_from_slice(&[f(c[0]), f(c[1]), f(c[2])]);
        self.ctx
            .queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&w));
    }

    fn make_binds(&self) -> [wgpu::BindGroup; 2] {
        let layout = self.step_pipe.get_bind_group_layout(0);
        let make = |a: usize| {
            self.ctx
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fluid step"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.params.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.pops[a].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.pops[a ^ 1].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: self.info.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: self.mac.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: self.qwall.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: self.slots.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: self.porosity_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: self.field_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 9,
                            resource: self.gb.states.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 10,
                            resource: self.gb.mcell.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 11,
                            resource: self.gb.mslot.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 12,
                            resource: self.gb.entries.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 13,
                            resource: self.gb.lout.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 14,
                            resource: self.mean_buf.as_entire_binding(),
                        },
                    ],
                })
        };
        [make(0), make(1)]
    }

    /// Runs one reduction kernel over `count` items in `groups` workgroups, with `inputs` bound
    /// at their binding numbers and the partials buffer at `out.0` (`out.1` vec4 per
    /// workgroup); returns the partials as f32.
    fn reduction(
        &self,
        pipe: &wgpu::ComputePipeline,
        count: u32,
        groups: u32,
        inputs: &[(u32, &wgpu::Buffer)],
        out: (u32, u64),
    ) -> Result<Vec<f32>, EngineError> {
        let (out_binding, vec4s) = out;
        let d = &self.ctx.device;
        let groups = groups.max(1);
        let (gx, gy) = grid(groups);
        let uni = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid reduce params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.ctx
            .queue
            .write_buffer(&uni, 0, bytemuck::cast_slice(&[count, gx, 0u32, 0]));
        let out_size = groups as u64 * vec4s * 16;
        let out = storage(d, "fluid partials", out_size, wgpu::BufferUsages::empty());
        let mut e = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uni.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: out_binding,
                resource: out.as_entire_binding(),
            },
        ];
        for (binding, buf) in inputs {
            e.push(wgpu::BindGroupEntry {
                binding: *binding,
                resource: buf.as_entire_binding(),
            });
        }
        let layout = pipe.get_bind_group_layout(0);
        let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid reduce"),
            layout: &layout,
            entries: &e,
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fluid reduce"),
        });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fluid reduce"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(gx, gy, 1);
        }
        self.ctx.queue.submit([enc.finish()]);
        self.read(&out, out_size)
    }

    fn reduce(&self) -> Result<([f64; 3], [f64; 3]), EngineError> {
        if let Some(r) = *self.reduced.borrow() {
            return Ok(r);
        }
        let mut f = [0.0; 3];
        let mut t = [0.0; 3];
        if self.slot_count > 0 {
            let groups = (self.slot_count as u32).div_ceil(RW);
            let partial = self.reduction(
                &self.slots_pipe,
                self.slot_count as u32,
                groups,
                &[(1, &self.slots)],
                (2, 2),
            )?;
            for p in partial.as_chunks::<8>().0 {
                for a in 0..3 {
                    f[a] += p[a] as f64;
                    t[a] += p[4 + a] as f64;
                }
            }
        }
        self.reduced.replace(Some((f, t)));
        Ok((f, t))
    }

    /// Copies the first `size` bytes of `buf` back to the host (waits for the device).
    fn read(&self, buf: &wgpu::Buffer, size: u64) -> Result<Vec<f32>, EngineError> {
        let d = &self.ctx.device;
        let staging = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fluid readback"),
        });
        enc.copy_buffer_to_buffer(buf, 0, &staging, 0, size);
        self.ctx.queue.submit([enc.finish()]);
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely())
            .map_err(gpu_err)?;
        rx.recv().map_err(gpu_err)?.map_err(gpu_err)?;
        // Copied value by value: the mapped bytes carry no f32 alignment guarantee.
        let data = slice
            .get_mapped_range()
            .map_err(gpu_err)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        staging.unmap();
        Ok(data)
    }
}

/// Grows `buf` to at least `bytes` (doubling); true when it was replaced.
fn ensure(device: &wgpu::Device, buf: &mut wgpu::Buffer, label: &str, bytes: u64) -> bool {
    if buf.size() >= bytes {
        return false;
    }
    *buf = storage(
        device,
        label,
        bytes.max(2 * buf.size()),
        wgpu::BufferUsages::empty(),
    );
    true
}

fn entry(binding: u32, buf: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buf.as_entire_binding(),
    }
}

/// Per-body loads from the reduction partials (`groups` workgroups, four vec4 per body), summed
/// in f64 in workgroup order.
fn loads_from(partial: &[f32], groups: u32, counts: &[(usize, usize)]) -> Vec<BodyLoad> {
    let nb = counts.len();
    let mut acc = vec![[0.0f64; 14]; nb];
    // Never more groups than the partials hold (an empty buffer reads as zero loads).
    let groups = (groups as usize).min(partial.len() / (16 * nb.max(1)));
    for g in 0..groups {
        for (b, a) in acc.iter_mut().enumerate() {
            let o = 16 * (g * nb + b);
            for k in 0..4 {
                for c in 0..3 {
                    a[3 * k + c] += partial[o + 4 * k + c] as f64;
                }
            }
            // Covered and refilled cells counted in the w lanes.
            a[12] += partial[o + 11] as f64;
            a[13] += partial[o + 15] as f64;
        }
    }
    acc.iter()
        .zip(counts)
        .map(|(a, &c)| (a, if c == voxel::COUNTS_ON_DEVICE {
            (a[12].round() as usize, a[13].round() as usize)
        } else {
            c
        }))
        .map(|(a, (covered, refilled))| BodyLoad {
            force: [a[0], a[1], a[2]],
            torque: [a[3], a[4], a[5]],
            exchange_force: [a[6], a[7], a[8]],
            exchange_torque: [a[9], a[10], a[11]],
            covered,
            refilled,
        })
        .collect()
}

/// Moving rigid bodies (see `bodies.rs` and docs/fluid/ENGINE.md).
impl GpuSolver {
    /// Adds a moving rigid body, as [`Solver::add_body`]: voxelized at once at the pose of the
    /// coming step, no momentum accounting for the fluid it displaces; static solids keep their
    /// cells; where bodies overlap the lower index owns the cell. The inside test is the
    /// body's own, one call per cell of the swept box each step (rayon).
    pub fn add_body(&mut self, body: Body) -> Result<usize, EngineError> {
        let st = body.motion.state(self.steps as f64 + 0.5);
        self.add_body_at(body, None, st)
    }

    /// Adds a mesh body on the fast path: the same body as [`MeshBody::body`] on the CPU, but
    /// re-voxelized each step by the mesh's row voxeliser over the swept box instead of one
    /// winding number per cell. The wall distances still come from the mesh's ray hits.
    pub fn add_mesh_body(&mut self, mb: &MeshBody) -> Result<usize, EngineError> {
        let body = mb.body();
        let st = body.motion.state(self.steps as f64 + 0.5);
        self.add_body_at(body, Some(MeshVox::new(mb)), st)
    }

    fn add_body_at(
        &mut self,
        body: Body,
        vox: Option<MeshVox>,
        st: RigidState,
    ) -> Result<usize, EngineError> {
        if body.wall == crate::motion::WallModel::Psm {
            return Err(EngineError::new(
                "not_available",
                "partially saturated walls (wall psm) run on the CPU solver only",
            ));
        }
        let g = self.grid_info();
        let first = self.movers.slots.is_empty();
        self.sync_owner();
        self.drop_prepared();
        let b = self.movers.add(body, vox, st, &self.solid, g)?;
        // The device update is rebuilt with the new body (its owners come from the host).
        self.dev = None;
        if first {
            self.gb.mcell = storage(
                &self.ctx.device,
                "fluid mcell",
                (self.n * 4) as u64,
                wgpu::BufferUsages::empty(),
            );
            self.binds = None;
        }
        if self.body_pipes.is_none() {
            let d = &self.ctx.device;
            let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fluid bodies"),
                source: wgpu::ShaderSource::Wgsl(BODIES_WGSL.into()),
            });
            let pipe = |entry: &str| {
                d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            };
            self.body_pipes = Some(BodyPipes {
                scatter: pipe("scatter"),
                covered: pipe("covered"),
                refill: pipe("refill"),
                reduce: pipe("reduce_bodies"),
            });
        }
        self.dirty = true;
        self.last_partials = None;
        self.last_loads.replace(None);
        Ok(b)
    }

    /// Host cost of the bodies so far.
    pub fn body_stats(&self) -> BodyStats {
        self.stats
    }

    /// Number of moving bodies.
    pub fn body_count(&self) -> usize {
        self.movers.slots.len()
    }

    /// Body `i`.
    pub fn body(&self, i: usize) -> &Body {
        &self.movers.slots[i].body
    }

    /// Pose and velocity of body `i` used by the last step (mid-step time).
    pub fn body_state(&self, i: usize) -> RigidState {
        self.movers.slots[i].state
    }

    /// Replaces the motion of body `i` from the next step on, as [`Solver::set_body_motion`].
    pub fn set_body_motion(&mut self, i: usize, motion: Motion) -> Result<(), EngineError> {
        motion.validate()?;
        self.movers.slots[i].body.motion = motion;
        self.drop_prepared();
        Ok(())
    }

    /// Whether a cell is solid, static or covered by a body (as of the last step).
    pub fn is_solid(&self, x: usize, y: usize, z: usize) -> bool {
        let i = self.index(x, y, z);
        self.solid[i] || self.with_owner(|o| o.get(i).is_some_and(|o| *o != 0))
    }

    /// Loads on every body during the last step (one small readback, cached until the next
    /// step), with the same meaning as [`Solver::body_load`].
    pub fn body_loads(&self) -> Result<Vec<BodyLoad>, EngineError> {
        if let Some(l) = self.last_loads.borrow().as_ref() {
            return Ok(l.clone());
        }
        let counts: Vec<(usize, usize)> = self
            .movers
            .slots
            .iter()
            .map(|s| (s.covered, s.refilled))
            .collect();
        let loads = match &self.last_partials {
            Some((buf, groups)) => loads_from(&self.read(buf, buf.size())?, *groups, &counts),
            None => loads_from(&[], 0, &counts),
        };
        self.last_loads.replace(Some(loads.clone()));
        Ok(loads)
    }

    /// Loads on body `i` during the last step.
    pub fn body_load(&self, i: usize) -> Result<BodyLoad, EngineError> {
        Ok(self.body_loads()?[i])
    }

    /// Torque of the fluid on body `i` about its own rotation axis (through its reference
    /// point), last step; `None` for a motion without an axis.
    pub fn body_axis_torque(&self, i: usize) -> Result<Option<f64>, EngineError> {
        let Some(a) = self.movers.slots[i].body.motion.axis() else {
            return Ok(None);
        };
        let t = self.body_load(i)?.torque;
        Ok(Some(t[0] * a[0] + t[1] * a[1] + t[2] * a[2]))
    }

    /// Runs `n` steps and returns the loads of every body at every step (`[step][body]`),
    /// read back once at the end, so the device never waits for the host.
    pub fn run_with_loads(&mut self, n: u64) -> Result<Vec<Vec<BodyLoad>>, EngineError> {
        if self.movers.slots.is_empty() {
            self.run(n);
            return Ok(vec![Vec::new(); n as usize]);
        }
        self.recording = Some(Vec::new());
        self.run(n);
        let rec = self.recording.take().unwrap_or_default();
        let total: u64 = rec
            .iter()
            .map(|(b, _, _)| b.as_ref().map_or(0, |b| b.size()))
            .sum();
        let data = if total > 0 {
            let d = &self.ctx.device;
            let all = storage(d, "fluid load history", total, wgpu::BufferUsages::empty());
            let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fluid load history"),
            });
            let mut off = 0;
            for (b, _, _) in &rec {
                if let Some(b) = b {
                    enc.copy_buffer_to_buffer(b, 0, &all, off, b.size());
                    off += b.size();
                }
            }
            self.ctx.queue.submit([enc.finish()]);
            self.read(&all, total)?
        } else {
            Vec::new()
        };
        let mut out = Vec::with_capacity(rec.len());
        let mut off = 0usize;
        for (b, groups, counts) in &rec {
            let len = b.as_ref().map_or(0, |b| b.size() as usize / 4);
            out.push(loads_from(&data[off..off + len], *groups, counts));
            off += len;
        }
        Ok(out)
    }

    /// Total momentum `sum rho u` of the fluid cells, as [`Solver::fluid_momentum`] (one
    /// readback of the macroscopic field).
    pub fn fluid_momentum(&self) -> Result<[f64; 3], EngineError> {
        let mac = self.macroscopic()?;
        let solid = &self.solid;
        Ok(self.with_owner(|owner| {
            bodies::momentum(
                &mac,
                |i| solid[i] || owner.get(i).is_some_and(|o| *o != 0),
                self.nx * self.ny,
            )
        }))
    }

    /// Hands the body state over when the update moves between host and device: the owners
    /// to the side that runs next, the cell words and moving slots rebuilt from them.
    fn switch_body_update(&mut self) {
        if self.movers.slots.is_empty() {
            return;
        }
        let active = self.device_active();
        if active == self.dev_was_active {
            return;
        }
        self.sync_owner();
        self.drop_prepared();
        if let Some(d) = self.dev.as_mut() {
            d.upload_owner = true;
        }
        self.dirty = true;
        self.dev_was_active = active;
    }

    /// Writes one step's body data, growing buffers as needed.
    fn upload_bodies(&mut self, data: &StepData) {
        let d = &self.ctx.device;
        let gb = &mut self.gb;
        let mut grew = false;
        let nb = data.states.len();
        grew |= ensure(d, &mut gb.states, "fluid body states", (nb * 48) as u64);
        grew |= ensure(
            d,
            &mut gb.mslot,
            "fluid mslot",
            (data.mslots.len() * 8) as u64,
        );
        grew |= ensure(
            d,
            &mut gb.entries,
            "fluid body entries",
            (data.entries.len() * 8) as u64,
        );
        grew |= ensure(
            d,
            &mut gb.lout,
            "fluid body loads",
            (data.entries.len() * 64) as u64,
        );
        ensure(
            d,
            &mut gb.scatter,
            "fluid body scatter",
            (data.scatter.len() * 16) as u64,
        );
        ensure(
            d,
            &mut gb.covered,
            "fluid covered",
            (data.covered.len() * 16) as u64,
        );
        ensure(
            d,
            &mut gb.fill,
            "fluid refill",
            (data.fill.len() * 16) as u64,
        );
        if grew {
            self.binds = None;
        }
        let q = &self.ctx.queue;
        let put = |buf: &wgpu::Buffer, bytes: &[u8]| {
            if !bytes.is_empty() {
                q.write_buffer(buf, 0, bytes);
            }
        };
        put(&gb.states, bytemuck::cast_slice(&data.states));
        put(&gb.mslot, bytemuck::cast_slice(&data.mslots));
        put(&gb.entries, bytemuck::cast_slice(&data.entries));
        put(&gb.scatter, bytemuck::cast_slice(&data.scatter));
        put(&gb.covered, bytemuck::cast_slice(&data.covered));
        put(&gb.fill, bytemuck::cast_slice(&data.fill));
    }

    /// Writes a body kernel's uniform and returns its dispatch grid.
    fn body_uniform(&self, k: usize, count: usize, base: usize) -> (u32, u32) {
        let groups = (count as u32).div_ceil(RW).max(1);
        let (gx, gy) = grid(groups);
        let w = [
            count as u32,
            gx,
            base as u32,
            self.movers.slots.len() as u32,
            self.nx as u32,
            self.ny as u32,
            self.nz as u32,
            self.n as u32,
        ];
        self.ctx
            .queue
            .write_buffer(&self.gb.uni[k], 0, bytemuck::cast_slice(&w));
        (gx, gy)
    }

    /// One step with moving bodies: host update, uploads, then scatter, covered, refill, step
    /// and load reduction in one command buffer.
    fn body_step(&mut self) {
        self.switch_body_update();
        if self.dirty {
            self.rebuild();
        }
        if self.device_active() {
            self.body_step_device();
            return;
        }
        let g = self.grid_info();
        let t = self.steps as f64 + 0.5;
        let clock = std::time::Instant::now();
        let data = self
            .movers
            .update(t, &self.solid, &mut self.kind, &mut self.info_host, g);
        self.stats.host_seconds += clock.elapsed().as_secs_f64();
        self.stats.voxelize_seconds += data.voxelize_seconds;
        self.stats.link_seconds += data.link_seconds;
        self.stats.steps += 1;
        self.stats.links = data.links;
        self.stats.scattered = data.scatter.len();
        self.stats.uploaded_bytes += (data.states.len() * 48
            + data.mslots.len() * 8
            + data.entries.len() * 8
            + data.scatter.len() * 16
            + (data.covered.len() + data.fill.len()) * 16)
            as u64;
        self.upload_bodies(&data);
        if self.binds.is_none() {
            self.binds = Some(self.make_binds());
        }
        let nb = self.movers.slots.len();
        let (nl, nc, nf) = (data.links, data.covered.len(), data.fill.len() / 3);
        let ne = data.entries.len();
        let gsc = self.body_uniform(0, data.scatter.len(), 0);
        let gcov = self.body_uniform(1, nc, nl);
        let gfill = self.body_uniform(2, nf, nl + nc);
        let gred = self.body_uniform(3, ne, 0);
        let d = &self.ctx.device;
        let pipes = self.body_pipes.as_ref().expect("made by add_body");
        let gb = &self.gb;
        let pops = &self.pops[self.cur];
        let bind = |pipe: &wgpu::ComputePipeline, e: &[wgpu::BindGroupEntry]| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluid bodies"),
                layout: &pipe.get_bind_group_layout(0),
                entries: e,
            })
        };
        let partial = (ne > 0).then(|| {
            storage(
                d,
                "fluid body partials",
                (gred.0 * gred.1) as u64 * nb as u64 * 64,
                wgpu::BufferUsages::empty(),
            )
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fluid body step"),
        });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fluid body step"),
                timestamp_writes: None,
            });
            if !data.scatter.is_empty() {
                let b = bind(
                    &pipes.scatter,
                    &[
                        entry(0, &gb.uni[0]),
                        entry(1, &gb.scatter),
                        entry(2, &self.info),
                        entry(3, &gb.mcell),
                    ],
                );
                pass.set_pipeline(&pipes.scatter);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(gsc.0, gsc.1, 1);
            }
            if nc > 0 {
                let b = bind(
                    &pipes.covered,
                    &[
                        entry(0, &gb.uni[1]),
                        entry(4, pops),
                        entry(6, &gb.covered),
                        entry(8, &gb.lout),
                    ],
                );
                pass.set_pipeline(&pipes.covered);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(gcov.0, gcov.1, 1);
            }
            if nf > 0 {
                let b = bind(
                    &pipes.refill,
                    &[
                        entry(0, &gb.uni[2]),
                        entry(4, pops),
                        entry(5, &self.mac),
                        entry(7, &gb.fill),
                        entry(8, &gb.lout),
                    ],
                );
                pass.set_pipeline(&pipes.refill);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(gfill.0, gfill.1, 1);
            }
            let groups = (self.n as u32).div_ceil(WG);
            let (gx, gy) = grid(groups);
            let binds = self.binds.as_ref().expect("bind groups made above");
            pass.set_pipeline(&self.step_pipe);
            pass.set_bind_group(0, &binds[self.cur], &[]);
            pass.dispatch_workgroups(gx, gy, 1);
            if let Some(p) = &partial {
                let b = bind(
                    &pipes.reduce,
                    &[
                        entry(0, &gb.uni[3]),
                        entry(8, &gb.lout),
                        entry(9, &gb.entries),
                        entry(10, p),
                    ],
                );
                pass.set_pipeline(&pipes.reduce);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(gred.0, gred.1, 1);
            }
        }
        let idx = self.ctx.queue.submit([enc.finish()]);
        self.cur ^= 1;
        self.steps += 1;
        // No entries, no partials: a step without links, covered or refilled cells (a body
        // inside a static solid, or one that has not met the fluid yet) reads zero groups.
        let groups = if partial.is_some() { gred.0 * gred.1 } else { 0 };
        let counts: Vec<(usize, usize)> = self
            .movers
            .slots
            .iter()
            .map(|s| (s.covered, s.refilled))
            .collect();
        if let Some(rec) = self.recording.as_mut() {
            rec.push((partial.clone(), groups, counts));
        }
        self.last_partials = partial.map(|p| (p, groups));
        self.last_loads.replace(None);
        self.inflight.push_back(idx);
        if self.inflight.len() > IN_FLIGHT
            && let Some(old) = self.inflight.pop_front()
        {
            let _ = self.ctx.device.poll(wgpu::PollType::Wait {
                submission_index: Some(old),
                timeout: None,
            });
        }
    }
}

/// `f_eq_q - w_q` at density `rho` and velocity `u`, in f64.
fn shifted_equilibrium(q: usize, rho: f64, u: [f64; 3]) -> f64 {
    let uu = 1.5 * (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]);
    let cu = CF[q][0] * u[0] + CF[q][1] * u[1] + CF[q][2] * u[2];
    W[q] * ((rho - 1.0) + rho * (3.0 * cu + 4.5 * cu * cu - uu))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lattice::equilibrium;

    #[test]
    fn shifted_equilibrium_matches_equilibrium() {
        let mut e = [0.0; Q];
        equilibrium(1.01, [0.03, -0.02, 0.01], &mut e);
        for q in 0..Q {
            let s = shifted_equilibrium(q, 1.01, [0.03, -0.02, 0.01]);
            assert!((s + W[q] - e[q]).abs() < 1e-15);
        }
    }
}
