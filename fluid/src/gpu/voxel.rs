//! Moving mesh bodies updated on the GPU (VF-49): the host half of `voxel.wgsl`.
//!
//! [`BodyUpdate::Device`] moves the per-step body update of [`super::bodies::Movers::update`]
//! to the device for mesh bodies ([`super::GpuSolver::add_mesh_body`]):
//!
//! - Once: every mesh in its lattice body frame, minus the centre of its box, axes permuted
//!   cyclically so that x is the thinnest axis (the ray axis of the inside test), as f32
//!   triangles with their vertex indices; a 2D bin grid over (y, z) for the inside test and a 3D
//!   grid for the link ray hits (CSR lists rebuilt here from the public triangles).
//! - Each step, on the device: the inside test of every cell of every body's sweep box (ray
//!   parity along the body's x axis, the CPU row voxeliser's canonical edge rule in f32), new
//!   owners, covered and uncovered cells, cell kinds, moving links with their wall distance by
//!   ray hits, and the covered and refill records, compacted by prefix sums (`voxel.wgsl`).
//! - Each step, on the host: only the cells whose f32 answer is within the rounding bound of the
//!   surface (an ambiguous list the device writes); they are decided by the body's own inside
//!   test (`Body::contains`, the winding number the CPU solver uses), so the mask is the CPU's.
//!
//! The inside test of step `n + 1` is submitted before the main kernels of step `n`, so the
//! host decides the ambiguous cells of the next step while the device runs this one.

use std::sync::OnceLock;
use std::sync::mpsc::Receiver;

use rayon::prelude::*;

use super::bodies::{Grid, MeshVox, Region, f64x, region_for};
use super::{GpuSolver, RW, entry, gpu_err, grid, storage};
use crate::EngineError;
use crate::lattice::{CF, Q, W};
use crate::motion::RigidState;
use crate::solver::Refill;

const VOXEL_WGSL: &str = include_str!("voxel.wgsl");

/// Where the moving bodies are re-voxelized each step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BodyUpdate {
    /// On the host (`bodies.rs`): the row voxeliser for mesh bodies, the body's inside test for
    /// the others, and uploads of the changed cells.
    Host,
    /// On the device (`voxel.rs`) when every body is a mesh body and there are at most 31 of
    /// them, on the host otherwise.
    #[default]
    Device,
}

/// Most bodies the device update takes (one bit each in a cell's inside word).
pub(super) const MAX_DEVICE_BODIES: usize = 31;
/// Covered and refilled counts of a device step: read from the reduction partials.
pub(super) const COUNTS_ON_DEVICE: (usize, usize) = (usize::MAX, usize::MAX);
/// Workgroups of the device step's load reduction.
pub(super) const PARTIAL_GROUPS: u32 = 64;
/// Bytes between the parameter records the device writes for the `bodies.wgsl` kernels.
const RECORD: u64 = 256;
/// Margin of the 2D bins around the mesh and of each triangle in them (lattice units).
const BIN_PAD: f64 = 0.05;
const BIN_GROW: f64 = 0.02;
/// The same for the 3D grid of the ray hits.
const GRID_PAD: f64 = 0.01;
const GRID_GROW: f64 = 1e-3;

/// Host side of one mesh on the device.
struct MeshData {
    perm: [usize; 3],
    anchor: [f64; 3],
    /// `MeshRec` of `voxel.wgsl` (28 words), offsets relative to this mesh.
    rec: [u32; 28],
    tri: Vec<[f32; 4]>,
    /// Bin starts, bin triangles, grid starts, grid triangles.
    idx: [Vec<u32>; 4],
    area: f64,
}

fn csr(n: usize, items: impl Iterator<Item = (u32, Vec<usize>)> + Clone) -> (Vec<u32>, Vec<u32>) {
    let mut start = vec![0u32; n + 1];
    for (_, cells) in items.clone() {
        for c in cells {
            start[c + 1] += 1;
        }
    }
    for i in 0..n {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut list = vec![0u32; start[n] as usize];
    for (t, cells) in items {
        for c in cells {
            list[fill[c] as usize] = t;
            fill[c] += 1;
        }
    }
    (start, list)
}

fn mesh_data(v: &MeshVox) -> MeshData {
    let b: Vec<[f64; 3]> = v
        .mesh
        .vertices()
        .par_iter()
        .map(|p| v.to_lattice.apply(*p))
        .collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &b {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let ax = (0..3)
        .min_by(|&a, &c| ext[a].total_cmp(&ext[c]))
        .unwrap_or(0);
    let perm = [ax, (ax + 1) % 3, (ax + 2) % 3];
    let anchor = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]), 0.5 * (lo[2] + hi[2])];
    let loc: Vec<[f32; 3]> = b
        .iter()
        .map(|p| perm.map(|a| (p[a] - anchor[a]) as f32))
        .collect();
    let tris = v.mesh.triangles();
    let mut tri = Vec::with_capacity(3 * tris.len());
    let (mut bmin, mut bmax) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut big = 0f64;
    for t in tris {
        for &i in t {
            let p = loc[i as usize];
            tri.push([p[0], p[1], p[2], f32::from_bits(i)]);
        }
    }
    for p in &loc {
        for a in 0..3 {
            let x = p[a] as f64;
            bmin[a] = bmin[a].min(x);
            bmax[a] = bmax[a].max(x);
            big = big.max(x.abs());
        }
    }
    let corner = |t: &[u32; 3]| t.map(|i| loc[i as usize].map(|x| x as f64));
    let nt = tris.len().max(1);
    let area: f64 = tris
        .iter()
        .map(|t| {
            let [a, b, c] = corner(t);
            let (e1, e2) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
        })
        .sum();

    // 2D bins over (y, z), about one triangle per bin.
    let (y0, z0) = (bmin[1] - BIN_PAD, bmin[2] - BIN_PAD);
    let (ey, ez) = (bmax[1] - bmin[1] + 2.0 * BIN_PAD, bmax[2] - bmin[2] + 2.0 * BIN_PAD);
    let mut s = (ey * ez / nt as f64).sqrt().max(0.5);
    while (ey / s).ceil() * (ez / s).ceil() > 4.0e6 {
        s *= 1.25;
    }
    let (b1, b2) = (
        ((ey / s).ceil() as usize).max(1),
        ((ez / s).ceil() as usize).max(1),
    );
    let span = |lo: f64, hi: f64, o: f64, h: f64, n: usize| {
        let a = ((lo - o) / h).floor().clamp(0.0, (n - 1) as f64) as usize;
        let b = ((hi - o) / h).floor().clamp(0.0, (n - 1) as f64) as usize;
        a..=b
    };
    let bins = tris.iter().enumerate().map(|(k, t)| {
        let c = corner(t);
        let ylo = c[0][1].min(c[1][1]).min(c[2][1]) - BIN_GROW;
        let yhi = c[0][1].max(c[1][1]).max(c[2][1]) + BIN_GROW;
        let zlo = c[0][2].min(c[1][2]).min(c[2][2]) - BIN_GROW;
        let zhi = c[0][2].max(c[1][2]).max(c[2][2]) + BIN_GROW;
        let mut cells = Vec::new();
        for j in span(zlo, zhi, z0, s, b2) {
            for i in span(ylo, yhi, y0, s, b1) {
                cells.push(j * b1 + i);
            }
        }
        (k as u32, cells)
    });
    let (bstart, blist) = csr(b1 * b2, bins);

    // 3D grid of the link ray hits, about two triangles per voxel.
    let g0 = [bmin[0] - GRID_PAD, bmin[1] - GRID_PAD, bmin[2] - GRID_PAD];
    let ge = [
        bmax[0] - bmin[0] + 2.0 * GRID_PAD,
        bmax[1] - bmin[1] + 2.0 * GRID_PAD,
        bmax[2] - bmin[2] + 2.0 * GRID_PAD,
    ];
    let mut vs = (2.0 * area / nt as f64).sqrt().clamp(1.0, 16.0);
    while ge.iter().map(|e| (e / vs).ceil()).product::<f64>() > 8.0e6 {
        vs *= 1.25;
    }
    let gd = ge.map(|e| ((e / vs).ceil() as usize).max(1));
    let vox = tris.iter().enumerate().map(|(k, t)| {
        let c = corner(t);
        let mut r = [0..=0, 0..=0, 0..=0];
        for a in 0..3 {
            let l = c[0][a].min(c[1][a]).min(c[2][a]) - GRID_GROW;
            let h = c[0][a].max(c[1][a]).max(c[2][a]) + GRID_GROW;
            r[a] = span(l, h, g0[a], vs, gd[a]);
        }
        let mut cells = Vec::new();
        for z in r[2].clone() {
            for y in r[1].clone() {
                for x in r[0].clone() {
                    cells.push((z * gd[1] + y) * gd[0] + x);
                }
            }
        }
        (k as u32, cells)
    });
    let (gstart, glist) = csr(gd[0] * gd[1] * gd[2], vox);

    let f = |x: f64| (x as f32).to_bits();
    let mut rec = [0u32; 28];
    rec[5] = b1 as u32;
    rec[6] = b2 as u32;
    rec[8..11].copy_from_slice(&[gd[0] as u32, gd[1] as u32, gd[2] as u32]);
    rec[12..16].copy_from_slice(&[f(bmin[0]), f(bmin[1]), f(bmin[2]), f(big)]);
    rec[16..19].copy_from_slice(&[f(bmax[0]), f(bmax[1]), f(bmax[2])]);
    rec[20..23].copy_from_slice(&[f(y0), f(z0), f(s)]);
    rec[24..28].copy_from_slice(&[f(g0[0]), f(g0[1]), f(g0[2]), f(vs)]);
    MeshData {
        perm,
        anchor,
        rec,
        tri,
        idx: [bstart, blist, gstart, glist],
        area,
    }
}

/// For every mask of solid neighbours (bit `q - 1`), the 18 directions sorted by decreasing
/// `c.n / |c|` (`n` the host's discrete wall normal), ties by increasing `q`: the first one in
/// the old-fluid mask is the host's choice of non-equilibrium source. Three words per mask, six
/// five-bit directions each, scores in f64 exactly as the host computes them.
fn rank_table() -> &'static [u32] {
    static TABLE: OnceLock<Vec<u32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0u32..1 << 18)
            .into_par_iter()
            .flat_map_iter(|sm| {
                let mut nrm = [0.0; 3];
                for q in 1..Q {
                    if (sm >> (q - 1)) & 1 == 1 {
                        for a in 0..3 {
                            nrm[a] -= W[q] * CF[q][a];
                        }
                    }
                }
                let mut order: Vec<(f64, usize)> = (1..Q)
                    .map(|q| {
                        let len = if q < 7 { 1.0 } else { std::f64::consts::SQRT_2 };
                        let c = CF[q];
                        ((c[0] * nrm[0] + c[1] * nrm[1] + c[2] * nrm[2]) / len, q)
                    })
                    .collect();
                // `partial_cmp`: -0 and +0 tie, as the host's strict `>`.
                order.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.1.cmp(&b.1))
                });
                let mut w = [0u32; 3];
                for (r, &(_, q)) in order.iter().enumerate() {
                    w[r / 6] |= (q as u32) << (5 * (r % 6));
                }
                w
            })
            .collect()
    })
}

/// Box of cells covering every body's previous and new sweep box plus one cell.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WBox {
    lo: [i64; 3],
    w: [usize; 3],
    count: usize,
}

impl WBox {
    fn of(old: &[Region], new: &[Region], g: Grid) -> WBox {
        let mut lo = [i64::MAX; 3];
        let mut hi = [i64::MIN; 3];
        let mut any = false;
        for r in old.iter().chain(new) {
            if r.len() == 0 {
                continue;
            }
            any = true;
            for a in 0..3 {
                lo[a] = lo[a].min(r.lo[a] - 1);
                hi[a] = hi[a].max(r.hi[a] + 1);
            }
        }
        if !any {
            return WBox::default();
        }
        let mut w = [0usize; 3];
        for a in 0..3 {
            let n = g.dims[a] as i64;
            if g.periodic[a] {
                w[a] = (hi[a] - lo[a] + 1).min(n) as usize;
            } else {
                lo[a] = lo[a].max(0);
                hi[a] = hi[a].min(n - 1);
                w[a] = (hi[a] - lo[a] + 1).max(0) as usize;
            }
        }
        WBox {
            lo,
            w,
            count: w[0] * w[1] * w[2],
        }
    }

    /// Index in the box of the unwrapped cell `u`, `None` outside.
    fn index(&self, g: Grid, u: [i64; 3]) -> Option<u32> {
        let mut k = [0usize; 3];
        for a in 0..3 {
            let n = g.dims[a] as i64;
            let mut c = u[a];
            if g.periodic[a] {
                c = c.rem_euclid(n);
            } else if c < 0 || c >= n {
                return None;
            }
            let mut d = c - self.lo[a];
            if g.periodic[a] {
                d = d.rem_euclid(n);
            }
            if d < 0 || d as usize >= self.w[a] {
                return None;
            }
            k[a] = d as usize;
        }
        Some(((k[2] * self.w[1] + k[1]) * self.w[0] + k[0]) as u32)
    }
}

/// The inside test of one step, submitted, its ambiguous list on the way back.
pub(super) struct Prepared {
    step: u64,
    parity: usize,
    states: Vec<RigidState>,
    regions: Vec<Region>,
    w: WBox,
    sub: wgpu::SubmissionIndex,
    rx: Receiver<Result<(), wgpu::BufferAsyncError>>,
}

struct Pipes {
    inside: wgpu::ComputePipeline,
    fix: wgpu::ComputePipeline,
    finalize: wgpu::ComputePipeline,
    kinds: wgpu::ComputePipeline,
    scan_block: wgpu::ComputePipeline,
    scan_add: wgpu::ComputePipeline,
    setup: wgpu::ComputePipeline,
    emit: wgpu::ComputePipeline,
    unmark: wgpu::ComputePipeline,
    links: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
}

/// Device state of the body update.
pub(super) struct DeviceBodies {
    perm: Vec<[usize; 3]>,
    anchor: Vec<[f64; 3]>,
    pipes: Pipes,
    meshes: wgpu::Buffer,
    tri: wgpu::Buffer,
    idx: wgpu::Buffer,
    rank: wgpu::Buffer,
    step_uni: [wgpu::Buffer; 2],
    poses: [wgpu::Buffer; 2],
    lv: [wgpu::Buffer; 4],
    ins: [wgpu::Buffer; 2],
    amb: [wgpu::Buffer; 2],
    stage: [wgpu::Buffer; 2],
    owner: wgpu::Buffer,
    ssolid: wgpu::Buffer,
    ev: wgpu::Buffer,
    pre: wgpu::Buffer,
    /// Inputs and outputs of scan levels 1 to 3.
    sin: [wgpu::Buffer; 3],
    sout: [wgpu::Buffer; 3],
    top: wgpu::Buffer,
    tot: wgpu::Buffer,
    dp: wgpu::Buffer,
    ind: wgpu::Buffer,
    fixes: wgpu::Buffer,
    /// Links, moving slots, covered, refilled.
    cap: [u32; 4],
    amb_cap: u32,
    pub(super) prepared: Option<Prepared>,
    /// The device's owners are newer than the host's.
    pub(super) owner_on_device: bool,
    pub(super) upload_owner: bool,
    pub(super) upload_solid: bool,
    /// Host decision of the ambiguous cells (off: the f32 answer, for measurements).
    pub(super) resolve: bool,
    /// Inside test of the next step submitted before this step's kernels.
    pub(super) pipeline: bool,
}

fn uniform(d: &wgpu::Device, label: &str, words: usize) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (words * 4).max(16) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn stage(d: &wgpu::Device, amb_cap: u32) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fluid ambiguous readback"),
        size: 32 + 8 + 8 * amb_cap as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn scan_counts(count: usize) -> ([usize; 4], usize) {
    let mut c = [0usize; 4];
    c[0] = count;
    let mut m = 1;
    while c[m - 1] > RW as usize {
        c[m] = c[m - 1].div_ceil(RW as usize);
        m += 1;
    }
    (c, m)
}

fn state_words(st: &RigidState) -> [f32; 12] {
    let p = st.position;
    [
        p[0] as f32,
        p[1] as f32,
        p[2] as f32,
        0.0,
        st.velocity[0] as f32,
        st.velocity[1] as f32,
        st.velocity[2] as f32,
        0.0,
        st.omega[0] as f32,
        st.omega[1] as f32,
        st.omega[2] as f32,
        0.0,
    ]
}

impl DeviceBodies {
    fn new(s: &GpuSolver) -> DeviceBodies {
        let d = &s.ctx.device;
        let none = wgpu::BufferUsages::empty();
        let datas: Vec<MeshData> = s
            .movers
            .slots
            .iter()
            .map(|sl| mesh_data(sl.vox.as_ref().expect("device bodies are mesh bodies")))
            .collect();
        let mut recs: Vec<u32> = Vec::new();
        let mut tri: Vec<[f32; 4]> = Vec::new();
        let mut idx: Vec<u32> = Vec::new();
        let mut area = 0.0;
        for m in &datas {
            let mut r = m.rec;
            r[0] = (tri.len() / 3) as u32;
            let mut offs = [0u32; 4];
            for (k, part) in m.idx.iter().enumerate() {
                offs[k] = idx.len() as u32;
                idx.extend_from_slice(part);
            }
            r[1] = offs[0];
            r[2] = offs[1];
            r[3] = offs[2];
            r[4] = offs[3];
            recs.extend_from_slice(&r);
            tri.extend_from_slice(&m.tri);
            area += m.area;
        }
        let upload = |label: &str, bytes: &[u8]| {
            let b = storage(d, label, bytes.len() as u64, none);
            if !bytes.is_empty() {
                s.ctx.queue.write_buffer(&b, 0, bytes);
            }
            b
        };
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid voxel"),
            source: wgpu::ShaderSource::Wgsl(VOXEL_WGSL.into()),
        });
        let bodies = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid bodies strided"),
            source: wgpu::ShaderSource::Wgsl(super::BODIES_WGSL.into()),
        });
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
        let cap = [
            (6.0 * area) as u32 + 65536,
            (3.0 * area) as u32 + 65536,
            (2.0 * area) as u32 + 16384,
            (2.0 * area) as u32 + 16384,
        ];
        let amb_cap = 65536;
        let lv = std::array::from_fn(|k| {
            let b = uniform(d, "fluid scan level", 4);
            s.ctx
                .queue
                .write_buffer(&b, 0, bytemuck::cast_slice(&[k as u32, 0, 0, 0]));
            b
        });
        let n = s.n;
        DeviceBodies {
            perm: datas.iter().map(|m| m.perm).collect(),
            anchor: datas.iter().map(|m| m.anchor).collect(),
            pipes: Pipes {
                inside: pipe(&module, "inside"),
                fix: pipe(&module, "fix"),
                finalize: pipe(&module, "finalize"),
                kinds: pipe(&module, "kinds"),
                scan_block: pipe(&module, "scan_block"),
                scan_add: pipe(&module, "scan_add"),
                setup: pipe(&module, "setup"),
                emit: pipe(&module, "emit"),
                unmark: pipe(&module, "unmark"),
                links: pipe(&module, "links"),
                reduce: pipe(&bodies, "reduce_strided"),
            },
            meshes: upload("fluid meshes", bytemuck::cast_slice(&recs)),
            tri: upload("fluid triangles", bytemuck::cast_slice(&tri)),
            idx: upload("fluid triangle lists", bytemuck::cast_slice(&idx)),
            rank: upload("fluid refill rank", bytemuck::cast_slice(rank_table())),
            step_uni: std::array::from_fn(|_| uniform(d, "fluid voxel step", 24)),
            poses: std::array::from_fn(|_| storage(d, "fluid poses", 192 * datas.len() as u64, none)),
            lv,
            ins: std::array::from_fn(|_| storage(d, "fluid inside", 16, none)),
            amb: std::array::from_fn(|_| storage(d, "fluid ambiguous", 8 + 8 * amb_cap as u64, none)),
            stage: std::array::from_fn(|_| stage(d, amb_cap)),
            owner: storage(d, "fluid owner", (n * 4) as u64, none),
            ssolid: storage(d, "fluid static solid", (n.div_ceil(32) * 4) as u64, none),
            ev: storage(d, "fluid events", 16, none),
            pre: storage(d, "fluid prefix", 16, none),
            sin: std::array::from_fn(|_| storage(d, "fluid scan in", 16, none)),
            sout: std::array::from_fn(|_| storage(d, "fluid scan out", 16, none)),
            top: storage(d, "fluid scan total", 16, none),
            tot: storage(d, "fluid totals", 32, none),
            dp: storage(d, "fluid body records", 8 * RECORD, none),
            ind: storage(d, "fluid indirect", 128, wgpu::BufferUsages::INDIRECT),
            fixes: storage(d, "fluid fixes", 16, none),
            cap,
            amb_cap,
            prepared: None,
            owner_on_device: false,
            upload_owner: true,
            upload_solid: true,
            resolve: true,
            pipeline: true,
        }
    }

    /// Bytes of the device buffers it holds.
    pub(super) fn bytes(&self) -> u64 {
        let mut b = [
            &self.meshes,
            &self.tri,
            &self.idx,
            &self.rank,
            &self.owner,
            &self.ssolid,
            &self.ev,
            &self.pre,
            &self.top,
            &self.tot,
            &self.dp,
            &self.ind,
            &self.fixes,
        ]
        .iter()
        .map(|b| b.size())
        .sum::<u64>();
        for k in 0..2 {
            b += self.poses[k].size() + self.ins[k].size() + self.amb[k].size() + self.stage[k].size();
        }
        for k in 0..3 {
            b += self.sin[k].size() + self.sout[k].size();
        }
        b
    }

    /// Grows the box-sized scratch buffers for `count` cells, the inside words of parity `par`
    /// only (the other parity holds the inside test of the step not yet run).
    fn fit(&mut self, d: &wgpu::Device, count: usize, par: usize) {
        let none = wgpu::BufferUsages::empty();
        let need = |b: &wgpu::Buffer, bytes: u64| b.size() < bytes;
        let grow = |bytes: u64| (bytes + bytes / 4).next_multiple_of(16);
        let c = count.max(1) as u64;
        if need(&self.ins[par], 4 * c) {
            self.ins[par] = storage(d, "fluid inside", grow(4 * c), none);
        }
        if need(&self.ev, 16 * c) {
            self.ev = storage(d, "fluid events", grow(16 * c), none);
            self.pre = storage(d, "fluid prefix", grow(16 * c), none);
        }
        let (sc, _) = scan_counts(count);
        for k in 1..4 {
            let b = (16 * sc[k].max(1)) as u64;
            if need(&self.sin[k - 1], b) {
                self.sin[k - 1] = storage(d, "fluid scan in", grow(b), none);
                self.sout[k - 1] = storage(d, "fluid scan out", grow(b), none);
            }
        }
    }
}

impl GpuSolver {
    /// Whether this step's body update runs on the device.
    pub(super) fn device_active(&self) -> bool {
        let s = &self.movers.slots;
        self.body_update == BodyUpdate::Device
            && !s.is_empty()
            && s.len() <= MAX_DEVICE_BODIES
            && s.iter().all(|b| b.vox.is_some())
    }

    /// Chooses where the bodies are re-voxelized (default [`BodyUpdate::Device`]). Both give
    /// the CPU's mask; the device update also computes the links and the refill records there.
    pub fn set_body_update(&mut self, mode: BodyUpdate) {
        self.body_update = mode;
    }

    /// Where the bodies are re-voxelized.
    pub fn body_update(&self) -> BodyUpdate {
        self.body_update
    }

    /// Whether the last body step ran on the device.
    pub fn body_update_on_device(&self) -> bool {
        self.dev_was_active
    }

    /// Test switches of the device update: `resolve` off keeps the f32 answer of the cells near
    /// the surface instead of the host's decision; `pipeline` off submits each step's inside
    /// test with the step itself.
    #[doc(hidden)]
    pub fn set_device_body_options(&mut self, resolve: bool, pipeline: bool) {
        self.dev_options = (resolve, pipeline);
        if let Some(d) = self.dev.as_mut() {
            d.resolve = resolve;
            d.pipeline = pipeline;
        }
        self.drop_prepared();
    }

    /// Owner of cell `i` (0, or 1 + the body), as of the last step.
    pub(super) fn with_owner<R>(&self, f: impl FnOnce(&[u16]) -> R) -> R {
        if self.dev.as_ref().is_some_and(|d| d.owner_on_device) {
            if self.owner_cache.borrow().is_none() {
                let v = self.download_owner();
                self.owner_cache.replace(Some(v));
            }
            let c = self.owner_cache.borrow();
            return f(c.as_deref().expect("filled above"));
        }
        f(&self.movers.owner)
    }

    fn download_owner(&self) -> Vec<u16> {
        let d = self.dev.as_ref().expect("device bodies");
        match self.read(&d.owner, (self.n * 4) as u64) {
            Ok(v) => v.iter().map(|x| (x.to_bits() & 0xffff) as u16).collect(),
            Err(_) => self.movers.owner.clone(),
        }
    }

    /// Brings the host's owners up to date with the device's.
    pub(super) fn sync_owner(&mut self) {
        if self.dev.as_ref().is_some_and(|d| d.owner_on_device) {
            let v = self.download_owner();
            self.movers.owner = v;
            if let Some(d) = self.dev.as_mut() {
                d.owner_on_device = false;
            }
        }
        self.owner_cache.replace(None);
    }

    /// Forgets a submitted inside test (its pose or the bodies changed).
    pub(super) fn drop_prepared(&mut self) {
        let Some(d) = self.dev.as_mut() else {
            return;
        };
        if let Some(p) = d.prepared.take() {
            let _ = self.ctx.device.poll(wgpu::PollType::Wait {
                submission_index: Some(p.sub),
                timeout: None,
            });
            let _ = p.rx.recv();
            d.stage[p.parity].unmap();
        }
    }

    /// Wall distance links of the last step, `(cell, q, t, body)` sorted by cell and `q`, read
    /// back from the device (both update paths), for tests.
    #[doc(hidden)]
    pub fn body_links(&self) -> Result<Vec<(usize, usize, f32, u32)>, EngineError> {
        if self.movers.slots.is_empty() {
            return Ok(Vec::new());
        }
        let gb = &self.gb;
        let mcell = self.read(&gb.mcell, (self.n * 4) as u64)?;
        let mslot = self.read(&gb.mslot, gb.mslot.size())?;
        let ent = self.read(&gb.entries, gb.entries.size())?;
        let mut out = Vec::new();
        for (i, m) in mcell.iter().enumerate() {
            let m = m.to_bits() as usize;
            if m == 0 {
                continue;
            }
            let (first, mask) = (mslot[2 * (m - 1)].to_bits(), mslot[2 * (m - 1) + 1].to_bits());
            let mut k = first as usize;
            for q in 1..Q {
                if (mask >> q) & 1 == 1 {
                    out.push((i, q, ent[2 * k], ent[2 * k + 1].to_bits()));
                    k += 1;
                }
            }
        }
        Ok(out)
    }

    /// Owner of every cell (0, or 1 + the body) as of the last step, for tests.
    #[doc(hidden)]
    pub fn body_owners(&self) -> Vec<u16> {
        self.with_owner(|o| o.to_vec())
    }

    fn ensure_device(&mut self) {
        if self.dev.is_none() {
            let mut d = DeviceBodies::new(self);
            (d.resolve, d.pipeline) = self.dev_options;
            self.dev = Some(d);
        }
        let dev = self.dev.as_mut().expect("made above");
        let q = &self.ctx.queue;
        if dev.upload_owner {
            let o: Vec<u32> = self.movers.owner.iter().map(|&v| u32::from(v)).collect();
            q.write_buffer(&dev.owner, 0, bytemuck::cast_slice(&o));
            dev.upload_owner = false;
            dev.owner_on_device = false;
        }
        if dev.upload_solid {
            let mut bits = vec![0u32; self.n.div_ceil(32)];
            for (i, s) in self.solid.iter().enumerate() {
                if *s {
                    bits[i >> 5] |= 1 << (i & 31);
                }
            }
            q.write_buffer(&dev.ssolid, 0, bytemuck::cast_slice(&bits));
            dev.upload_solid = false;
        }
        // Per-step record buffers at the capacities.
        let d = &self.ctx.device;
        let gb = &mut self.gb;
        let c = dev.cap.map(|v| v as u64);
        let ne = c[0] + c[2] + c[3];
        let mut grew = false;
        grew |= super::ensure(d, &mut gb.mslot, "fluid mslot", c[1] * 8);
        grew |= super::ensure(d, &mut gb.entries, "fluid body entries", ne * 8);
        grew |= super::ensure(d, &mut gb.lout, "fluid body loads", ne * 64);
        grew |= super::ensure(d, &mut gb.states, "fluid body states", (self.movers.slots.len() * 48) as u64);
        super::ensure(d, &mut gb.covered, "fluid covered", c[2] * 16);
        super::ensure(d, &mut gb.fill, "fluid refill", c[3] * 48);
        if grew {
            self.binds = None;
        }
    }

    /// Submits the inside test of step `n` (poses at `n + 1/2`), whose previous sweep boxes are
    /// `old`.
    fn prepare_inside(&mut self, dev: &mut DeviceBodies, n: u64, old: &[Region]) -> Prepared {
        let g = self.grid_info();
        let t = n as f64 + 0.5;
        let states: Vec<RigidState> = self.movers.slots.iter().map(|s| s.body.motion.state(t)).collect();
        let regions: Vec<Region> = self
            .movers
            .slots
            .iter()
            .zip(&states)
            .map(|(s, st)| region_for(&s.body, st, g))
            .collect();
        let w = WBox::of(old, &regions, g);
        let d = &self.ctx.device;
        let par = (n % 2) as usize;
        dev.fit(d, w.count, par);
        let nb = states.len();
        let (sc, _) = scan_counts(w.count);
        let mask: u32 = (0..3).map(|a| u32::from(g.periodic[a]) << a).sum();
        let mut sw = [0u32; 24];
        sw[0..4].copy_from_slice(&[self.nx as u32, self.ny as u32, self.nz as u32, self.n as u32]);
        sw[4..8].copy_from_slice(&[
            w.lo[0] as i32 as u32,
            w.lo[1] as i32 as u32,
            w.lo[2] as i32 as u32,
            mask,
        ]);
        sw[8..12].copy_from_slice(&[w.w[0] as u32, w.w[1] as u32, w.w[2] as u32, w.count as u32]);
        sw[12..16].copy_from_slice(&[
            nb as u32,
            u32::from(self.movers.refill == Refill::NonEquilibrium),
            u32::from(dev.resolve),
            dev.amb_cap,
        ]);
        sw[16..20].copy_from_slice(&dev.cap);
        sw[20..24].copy_from_slice(&sc.map(|v| v as u32));
        let mut pw: Vec<u32> = Vec::with_capacity(48 * nb);
        let f = |x: f64| (x as f32).to_bits();
        let mut groups = 1u32;
        for b in 0..nb {
            let (st, perm, o) = (&states[b], dev.perm[b], dev.anchor[b]);
            let r = &st.rotation;
            for k in 0..3 {
                let c = perm[k];
                pw.extend_from_slice(&[f(r[0][c]), f(r[1][c]), f(r[2][c]), 0]);
            }
            let p = st.position;
            let phi = p.map(|v| v as f32);
            pw.extend_from_slice(&[phi[0].to_bits(), phi[1].to_bits(), phi[2].to_bits(), 0]);
            pw.extend_from_slice(&[
                f(p[0] - phi[0] as f64),
                f(p[1] - phi[1] as f64),
                f(p[2] - phi[2] as f64),
                0,
            ]);
            let c = st.reference;
            pw.extend_from_slice(&[
                f(c[perm[0]] - o[perm[0]]),
                f(c[perm[1]] - o[perm[1]]),
                f(c[perm[2]] - o[perm[2]]),
                0,
            ]);
            pw.extend(state_words(st)[4..12].iter().map(|v| v.to_bits()));
            for reg in [&regions[b], &old[b]] {
                pw.extend_from_slice(&[
                    reg.lo[0] as i32 as u32,
                    reg.lo[1] as i32 as u32,
                    reg.lo[2] as i32 as u32,
                    0,
                ]);
                pw.extend_from_slice(&[reg.width(0) as u32, reg.width(1) as u32, reg.width(2) as u32, 0]);
            }
            groups = groups.max((regions[b].len() as u32).div_ceil(RW));
        }
        let q = &self.ctx.queue;
        q.write_buffer(&dev.step_uni[par], 0, bytemuck::cast_slice(&sw));
        q.write_buffer(&dev.poses[par], 0, bytemuck::cast_slice(&pw));
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fluid inside"),
        });
        if w.count > 0 {
            enc.clear_buffer(&dev.ins[par], 0, Some(4 * w.count as u64));
        }
        enc.clear_buffer(&dev.amb[par], 0, Some(8));
        if w.count > 0 {
            let b = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluid inside"),
                layout: &dev.pipes.inside.get_bind_group_layout(0),
                entries: &[
                    entry(0, &dev.step_uni[par]),
                    entry(1, &dev.meshes),
                    entry(2, &dev.tri),
                    entry(3, &dev.idx),
                    entry(4, &dev.poses[par]),
                    entry(6, &dev.ins[par]),
                    entry(7, &dev.amb[par]),
                ],
            });
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fluid inside"),
                timestamp_writes: None,
            });
            let (gx, gy) = grid(groups);
            pass.set_pipeline(&dev.pipes.inside);
            pass.set_bind_group(0, &b, &[]);
            pass.dispatch_workgroups(gx, gy, nb as u32);
        }
        enc.copy_buffer_to_buffer(&dev.tot, 0, &dev.stage[par], 0, 32);
        enc.copy_buffer_to_buffer(&dev.amb[par], 0, &dev.stage[par], 32, dev.amb[par].size().min(dev.stage[par].size() - 32));
        let sub = q.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        dev.stage[par].map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        Prepared {
            step: n,
            parity: par,
            states,
            regions,
            w,
            sub,
            rx,
        }
    }

    /// Waits for a submitted inside test and decides its ambiguous cells: `(box cell, body
    /// bits)` sorted by cell, or `None` when the list overflowed (the capacity is grown).
    fn collect(&mut self, dev: &mut DeviceBodies, p: &Prepared) -> Option<Vec<[u32; 2]>> {
        let _ = self.ctx.device.poll(wgpu::PollType::Wait {
            submission_index: Some(p.sub.clone()),
            timeout: None,
        });
        let ok = p.rx.recv().map_err(gpu_err).and_then(|r| r.map_err(gpu_err));
        let sb = &dev.stage[p.parity];
        let words: Vec<u32> = match ok.and_then(|_| sb.get_mapped_range(..).map_err(gpu_err)) {
            Ok(v) => v.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect(),
            Err(_) => vec![0; 10],
        };
        sb.unmap();
        if words[4] != 0 {
            // A main step overflowed a capacity: grow them for the next steps.
            dev.cap = dev.cap.map(|c| c.saturating_mul(2));
            self.stats.overflows += 1;
            self.ctx.queue.write_buffer(&dev.tot, 16, &[0u8; 4]);
        }
        let count = words[8];
        if count > dev.amb_cap {
            let d = &self.ctx.device;
            dev.amb_cap = count.next_power_of_two();
            let none = wgpu::BufferUsages::empty();
            for k in 0..2 {
                dev.amb[k] = storage(d, "fluid ambiguous", 8 + 8 * dev.amb_cap as u64, none);
                dev.stage[k] = stage(d, dev.amb_cap);
            }
            return None;
        }
        let g = self.grid_info();
        let pairs = &words[10..10 + 2 * count as usize];
        let slots = &self.movers.slots;
        let (regions, states, wb) = (&p.regions, &p.states, p.w);
        let mut fixes: Vec<[u32; 2]> = pairs
            .par_chunks(2)
            .filter_map(|e| {
                let (k, b) = (e[0] as usize, e[1] as usize);
                let u = regions[b].at(k);
                if !slots[b].body.contains(states[b].to_body(f64x(u))) {
                    return None;
                }
                wb.index(g, u).map(|w| [w, 1 << b])
            })
            .collect();
        self.stats.ambiguous = count as usize;
        self.stats.ambiguous_total += u64::from(count);
        fixes.sort_unstable();
        let mut merged: Vec<[u32; 2]> = Vec::with_capacity(fixes.len());
        for f in fixes {
            match merged.last_mut() {
                Some(m) if m[0] == f[0] => m[1] |= f[1],
                _ => merged.push(f),
            }
        }
        Some(merged)
    }

    /// One step with the body update on the device.
    pub(super) fn body_step_device(&mut self) {
        let clock = std::time::Instant::now();
        self.ensure_device();
        let mut dev = self.dev.take().expect("made by ensure_device");
        let n = self.steps;
        let old: Vec<Region> = self.movers.slots.iter().map(|s| s.region).collect();
        let mut prep = match dev.prepared.take() {
            Some(p) if p.step == n => p,
            Some(p) => {
                let _ = self.ctx.device.poll(wgpu::PollType::Wait {
                    submission_index: Some(p.sub),
                    timeout: None,
                });
                let _ = p.rx.recv();
                dev.stage[p.parity].unmap();
                self.prepare_inside(&mut dev, n, &old)
            }
            None => self.prepare_inside(&mut dev, n, &old),
        };
        let wait = std::time::Instant::now();
        let fixes = loop {
            if let Some(f) = self.collect(&mut dev, &prep) {
                break f;
            }
            prep = self.prepare_inside(&mut dev, n, &old);
        };
        self.stats.wait_seconds += wait.elapsed().as_secs_f64();
        if dev.pipeline {
            let next = self.prepare_inside(&mut dev, n + 1, &prep.regions);
            dev.prepared = Some(next);
        }
        let nb = self.movers.slots.len();
        let d = self.ctx.device.clone();
        let q = self.ctx.queue.clone();
        // Fixes: count, then (box cell, body bits).
        let mut fw: Vec<u32> = Vec::with_capacity(2 + 2 * fixes.len());
        fw.extend_from_slice(&[fixes.len() as u32, 0]);
        for f in &fixes {
            fw.extend_from_slice(f);
        }
        super::ensure(&d, &mut dev.fixes, "fluid fixes", (fw.len() * 4) as u64);
        q.write_buffer(&dev.fixes, 0, bytemuck::cast_slice(&fw));
        let states: Vec<f32> = prep.states.iter().flat_map(state_words).collect();
        q.write_buffer(&self.gb.states, 0, bytemuck::cast_slice(&states));
        if self.binds.is_none() {
            self.binds = Some(self.make_binds());
        }
        let par = prep.parity;
        let w = prep.w;
        let (sc, levels) = scan_counts(w.count);
        let partial = storage(
            &d,
            "fluid body partials",
            u64::from(PARTIAL_GROUPS) * nb as u64 * 64,
            wgpu::BufferUsages::empty(),
        );
        let bind = |pipe: &wgpu::ComputePipeline, e: &[wgpu::BindGroupEntry]| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluid voxel"),
                layout: &pipe.get_bind_group_layout(0),
                entries: e,
            })
        };
        let record = |rec: u64| wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &dev.dp,
                offset: rec * RECORD,
                size: wgpu::BufferSize::new(32),
            }),
        };
        let pp = &dev.pipes;
        let bp = self.body_pipes.as_ref().expect("made by add_body");
        let gb = &self.gb;
        let su = &dev.step_uni[par];
        let pops = &self.pops[self.cur];
        let wg = grid((w.count as u32).div_ceil(RW));
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fluid device body step"),
        });
        if w.count == 0 {
            enc.clear_buffer(&dev.top, 0, None);
        }
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fluid device body step"),
                timestamp_writes: None,
            });
            if !fixes.is_empty() {
                let b = bind(&pp.fix, &[entry(26, &dev.fixes), entry(28, &dev.ins[par])]);
                let g2 = grid((fixes.len() as u32).div_ceil(RW));
                pass.set_pipeline(&pp.fix);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(g2.0, g2.1, 1);
            }
            if w.count > 0 {
                let b = bind(
                    &pp.finalize,
                    &[
                        entry(0, su),
                        entry(8, &dev.owner),
                        entry(9, &dev.ssolid),
                        entry(11, &dev.ev),
                        entry(27, &dev.ins[par]),
                    ],
                );
                pass.set_pipeline(&pp.finalize);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(wg.0, wg.1, 1);
                let b = bind(
                    &pp.kinds,
                    &[
                        entry(0, su),
                        entry(8, &dev.owner),
                        entry(9, &dev.ssolid),
                        entry(10, &self.info),
                        entry(11, &dev.ev),
                    ],
                );
                pass.set_pipeline(&pp.kinds);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(wg.0, wg.1, 1);
                // Exclusive prefix sums: block scans up the levels, then the block offsets down.
                let input = |k: usize| if k == 0 { &dev.ev } else { &dev.sin[k - 1] };
                let output = |k: usize| if k == 0 { &dev.pre } else { &dev.sout[k - 1] };
                for k in 0..levels {
                    let sums = if k + 1 == levels { &dev.top } else { &dev.sin[k] };
                    let b = bind(
                        &pp.scan_block,
                        &[
                            entry(0, su),
                            entry(5, &dev.lv[k]),
                            entry(13, input(k)),
                            entry(14, output(k)),
                            entry(15, sums),
                        ],
                    );
                    let g2 = grid((sc[k] as u32).div_ceil(RW));
                    pass.set_pipeline(&pp.scan_block);
                    pass.set_bind_group(0, &b, &[]);
                    pass.dispatch_workgroups(g2.0, g2.1, 1);
                }
                for k in (0..levels.saturating_sub(1)).rev() {
                    let b = bind(
                        &pp.scan_add,
                        &[
                            entry(0, su),
                            entry(5, &dev.lv[k]),
                            entry(14, output(k)),
                            entry(16, output(k + 1)),
                        ],
                    );
                    let g2 = grid((sc[k] as u32).div_ceil(RW));
                    pass.set_pipeline(&pp.scan_add);
                    pass.set_bind_group(0, &b, &[]);
                    pass.dispatch_workgroups(g2.0, g2.1, 1);
                }
            }
            let b = bind(
                &pp.setup,
                &[
                    entry(0, su),
                    entry(17, &dev.tot),
                    entry(18, &dev.dp),
                    entry(19, &dev.ind),
                    entry(29, &dev.top),
                ],
            );
            pass.set_pipeline(&pp.setup);
            pass.set_bind_group(0, &b, &[]);
            pass.dispatch_workgroups(1, 1, 1);
            if w.count > 0 {
                let b = bind(
                    &pp.emit,
                    &[
                        entry(0, su),
                        entry(4, &dev.poses[par]),
                        entry(8, &dev.owner),
                        entry(9, &dev.ssolid),
                        entry(11, &dev.ev),
                        entry(12, &dev.pre),
                        entry(17, &dev.tot),
                        entry(20, &gb.mcell),
                        entry(21, &gb.mslot),
                        entry(22, &gb.entries),
                        entry(23, &gb.covered),
                        entry(24, &gb.fill),
                        entry(25, &dev.rank),
                    ],
                );
                pass.set_pipeline(&pp.emit);
                pass.set_bind_group(0, &b, &[]);
                pass.dispatch_workgroups(wg.0, wg.1, 1);
            }
            let b = bind(
                &pp.links,
                &[
                    entry(0, su),
                    entry(1, &dev.meshes),
                    entry(2, &dev.tri),
                    entry(3, &dev.idx),
                    entry(4, &dev.poses[par]),
                    entry(17, &dev.tot),
                    entry(22, &gb.entries),
                ],
            );
            pass.set_pipeline(&pp.links);
            pass.set_bind_group(0, &b, &[]);
            pass.dispatch_workgroups_indirect(&dev.ind, 64);
            let b = bind(
                &bp.covered,
                &[record(0), entry(4, pops), entry(6, &gb.covered), entry(8, &gb.lout)],
            );
            pass.set_pipeline(&bp.covered);
            pass.set_bind_group(0, &b, &[]);
            pass.dispatch_workgroups_indirect(&dev.ind, 0);
            let b = bind(
                &bp.refill,
                &[
                    record(1),
                    entry(4, pops),
                    entry(5, &self.mac),
                    entry(7, &gb.fill),
                    entry(8, &gb.lout),
                ],
            );
            pass.set_pipeline(&bp.refill);
            pass.set_bind_group(0, &b, &[]);
            pass.dispatch_workgroups_indirect(&dev.ind, 16);
            let b = bind(
                &pp.unmark,
                &[entry(8, &dev.owner), entry(17, &dev.tot), entry(24, &gb.fill)],
            );
            pass.set_pipeline(&pp.unmark);
            pass.set_bind_group(0, &b, &[]);
            pass.dispatch_workgroups_indirect(&dev.ind, 32);
            let groups = (self.n as u32).div_ceil(super::WG);
            let (gx, gy) = grid(groups);
            pass.set_pipeline(&self.step_pipe);
            pass.set_bind_group(0, &self.binds.as_ref().expect("made above")[self.cur], &[]);
            pass.dispatch_workgroups(gx, gy, 1);
            let b = bind(
                &pp.reduce,
                &[
                    record(3),
                    entry(8, &gb.lout),
                    entry(9, &gb.entries),
                    entry(10, &partial),
                ],
            );
            pass.set_pipeline(&pp.reduce);
            pass.set_bind_group(0, &b, &[]);
            pass.dispatch_workgroups(PARTIAL_GROUPS, 1, 1);
        }
        let idx = q.submit([enc.finish()]);
        dev.owner_on_device = true;
        self.dev = Some(dev);
        self.owner_cache.replace(None);
        for (b, s) in self.movers.slots.iter_mut().enumerate() {
            s.state = prep.states[b];
            s.region = prep.regions[b];
            (s.covered, s.refilled) = COUNTS_ON_DEVICE;
        }
        self.cur ^= 1;
        self.steps += 1;
        self.stats.steps += 1;
        self.stats.device_steps += 1;
        self.stats.host_seconds += clock.elapsed().as_secs_f64();
        let counts = vec![COUNTS_ON_DEVICE; nb];
        if let Some(rec) = self.recording.as_mut() {
            rec.push((Some(partial.clone()), PARTIAL_GROUPS, counts));
        }
        self.last_partials = Some((partial, PARTIAL_GROUPS));
        self.last_loads.replace(None);
        self.inflight.push_back(idx);
        if self.inflight.len() > super::IN_FLIGHT
            && let Some(old) = self.inflight.pop_front()
        {
            let _ = self.ctx.device.poll(wgpu::PollType::Wait {
                submission_index: Some(old),
                timeout: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_table_puts_the_wall_normal_first() {
        let t = rank_table();
        // A solid neighbour along -x (q = 2): the normal is +x, so q = 1 ranks first.
        let sm = 1u32 << (2 - 1);
        assert_eq!(t[3 * sm as usize] & 31, 1);
        // No solid neighbour: every score is zero, ties by increasing q.
        for r in 0..18 {
            assert_eq!((t[r / 6] >> (5 * (r % 6))) & 31, r as u32 + 1);
        }
    }

    #[test]
    fn scan_levels_cover_the_count() {
        assert_eq!(scan_counts(10).1, 1);
        assert_eq!(scan_counts(257).1, 2);
        let (c, m) = scan_counts(20_000_000);
        assert_eq!(m, 4);
        assert!(c[3] <= 256);
    }
}
