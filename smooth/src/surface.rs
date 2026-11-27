//! Level 2: a continuous surface from the densities.
//!
//! 1. Threshold at `level`; drop solid islands under `island_share` of the largest piece (and
//!    under `min_island_voxels`), fill closed cavities up to `max_hole_mm3`. Pieces and
//!    cavities that reach a frozen box are kept as they are.
//! 2. Signed distance field of the clean solid (exact distance transform, zero on the voxel
//!    faces), filtered by a Gaussian of `sigma_voxels`. Inside frozen boxes the raw field is
//!    kept, blended to the filtered one over two filter widths, so held and loaded faces stay
//!    flat and in place; their edges still round off a little so no lip of raw material hangs
//!    past a rounded side.
//! 3. Minimum thickness: a member whose ridge (the voxels midway through it) is thinner than
//!    `min_thickness_mm` gets a tube of that diameter around its ridge, unioned into the field.
//! 4. Marching tetrahedra on the voxel centres, shells under the island share dropped, optional
//!    Taubin passes, and an even offset of the free vertices so the volume matches the clean
//!    solid's (frozen vertices never move).

use serde::{Deserialize, Serialize};

use crate::extract::tetra_surface;
use crate::grid::{Dims, DensityGrid, blur, components, edt_sq};
use crate::mesh::{Mesh, signed_volume};
use crate::taubin::{TaubinParams, taubin};
use crate::{Aabb, SmoothError, frozen_mask};

/// Largest even offset the volume correction may apply, in voxels: more would fold the mesh
/// in concave creases.
const MAX_OFFSET: f64 = 0.25;

/// How far the filter may sit inside the raw field on a frozen face before it rounds the
/// face's edge, in voxels (a flat face filtered moves by less).
const FROZEN_SLACK: f64 = 0.25;

/// Extra tube radius past half the minimum thickness, in voxels.
const TUBE_EXTRA: f64 = 0.0371;

/// Parameters of level 2.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceParams {
    /// Standard deviation of the filter on the distance field, voxels (0: no filter).
    pub sigma_voxels: f64,
    /// Thinnest member allowed, mm; thinner ones are thickened.
    pub min_thickness_mm: Option<f64>,
    /// Solid pieces smaller than this share of the largest are islands.
    pub island_share: f64,
    /// ... and so are pieces under this many voxels.
    pub min_island_voxels: usize,
    /// Closed cavities up to this volume are filled, mm³; `None`: up to 8 voxels.
    pub max_hole_mm3: Option<f64>,
    /// Taubin passes on the extracted mesh (0.5, -0.53), frozen vertices kept.
    pub post_passes: usize,
    /// Offset the surface so its volume is the clean solid's (thickening included).
    pub preserve_volume: bool,
}

impl Default for SurfaceParams {
    fn default() -> Self {
        Self { sigma_voxels: 1.0, min_thickness_mm: None, island_share: 0.01, min_island_voxels: 8, max_hole_mm3: None, post_passes: 0, preserve_volume: true }
    }
}

impl SurfaceParams {
    pub fn validate(&self) -> Result<(), SmoothError> {
        if !(self.sigma_voxels.is_finite() && (0.0..=8.0).contains(&self.sigma_voxels)) {
            return Err(SmoothError::Input("sigma_voxels must lie in 0..8".into()));
        }
        if let Some(t) = self.min_thickness_mm
            && !(t.is_finite() && t >= 0.0)
        {
            return Err(SmoothError::Input("min_thickness_mm must be a number at or over 0".into()));
        }
        if !(self.island_share.is_finite() && (0.0..1.0).contains(&self.island_share)) {
            return Err(SmoothError::Input("island_share must lie in 0..1".into()));
        }
        if let Some(v) = self.max_hole_mm3
            && !(v.is_finite() && v >= 0.0)
        {
            return Err(SmoothError::Input("max_hole_mm3 must be a number at or over 0".into()));
        }
        if self.post_passes > 1000 {
            return Err(SmoothError::Input("post_passes must be at most 1000".into()));
        }
        Ok(())
    }
}

/// What level 2 removed, filled and thickened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cleanup {
    pub islands_removed: usize,
    pub island_voxels: usize,
    pub holes_filled: usize,
    pub hole_voxels: usize,
    /// Ridge voxels of members thinner than the minimum, thickened.
    pub thin_ridge_voxels: usize,
    /// Shells dropped from the mesh after extraction (slivers the filter split off).
    pub shells_removed: usize,
    /// Volume of the clean solid the surface was fitted to, mm³.
    pub target_volume_mm3: f64,
}

/// The grid on a lattice padded by `pad` empty voxels each side.
struct Padded {
    d: Dims,
    pad: usize,
    h: f64,
    /// Position of lattice point 0 (a voxel centre).
    origin: [f64; 3],
}

impl Padded {
    fn new(g: &DensityGrid, pad: usize) -> Self {
        let d = Dims { n: g.dims.map(|n| n + 2 * pad) };
        let h = g.voxel_mm;
        let origin = std::array::from_fn(|a| g.origin[a] + (0.5 - pad as f64) * h);
        Self { d, pad, h, origin }
    }

    fn point(&self, v: usize) -> [f64; 3] {
        let p = self.d.ijk(v);
        std::array::from_fn(|a| self.origin[a] + p[a] as f64 * self.h)
    }

    /// `grid ≥ level` on the padded lattice.
    fn solid(&self, g: &DensityGrid, level: f64) -> Vec<bool> {
        let mut s = vec![false; self.d.len()];
        for k in 0..g.dims[2] {
            for j in 0..g.dims[1] {
                for i in 0..g.dims[0] {
                    if g.values[g.index(i, j, k)] as f64 >= level {
                        s[self.d.idx(i + self.pad, j + self.pad, k + self.pad)] = true;
                    }
                }
            }
        }
        s
    }
}

/// The unsmoothed surface of `grid ≥ level` (marching tetrahedra on the voxel centres).
pub(crate) fn raw(g: &DensityGrid, level: f64, pad: usize) -> Mesh {
    let p = Padded::new(g, pad.max(1));
    let mut values = vec![1.0; p.d.len()];
    for k in 0..g.dims[2] {
        for j in 0..g.dims[1] {
            for i in 0..g.dims[0] {
                let d = g.values[g.index(i, j, k)] as f64;
                // Inside is negative; a density exactly at the level counts as inside.
                values[p.d.idx(i + p.pad, j + p.pad, k + p.pad)] = if d >= level { (level - d).min(-1e-9) } else { level - d };
            }
        }
    }
    tetra_surface(p.d, p.origin, p.h, &values)
}

/// The level 2 surface of `grid`, what was cleaned, and the clean solid's unsmoothed surface
/// (islands and pinholes gone, not yet filtered nor thickened): the reference the smoothing's
/// deviation is measured against.
pub(crate) fn surface(g: &DensityGrid, level: f64, sp: &SurfaceParams, frozen: &[Aabb]) -> Result<(Mesh, Cleanup, Mesh), SmoothError> {
    g.validate()?;
    let h = g.voxel_mm;
    let t_min = sp.min_thickness_mm.unwrap_or(0.0);
    let pad = (3.0 * sp.sigma_voxels).ceil() as usize + (0.5 * t_min / h).ceil() as usize + 2;
    let p = Padded::new(g, pad);
    let d = p.d;
    let mut solid = p.solid(g, level);
    if !solid.iter().any(|&s| s) {
        return Err(SmoothError::Input(format!("no voxel reaches the level {level}")));
    }
    let frozen_cell: Vec<bool> = if frozen.is_empty() { vec![false; d.len()] } else { (0..d.len()).map(|v| frozen.iter().any(|b| b.contains(p.point(v)))).collect() };
    let mut cleanup = Cleanup::default();

    // 1. Islands.
    let (label, sizes) = components(d, &solid);
    let largest = sizes.iter().copied().max().unwrap_or(0);
    let mut held = vec![false; sizes.len()];
    for v in 0..d.len() {
        if frozen_cell[v] && label[v] != u32::MAX {
            held[label[v] as usize] = true;
        }
    }
    let cut = (sp.island_share * largest as f64).max(sp.min_island_voxels as f64);
    let drop: Vec<bool> = sizes.iter().zip(&held).map(|(&s, &h)| !h && s < largest && (s as f64) < cut).collect();
    for (s, &d) in sizes.iter().zip(&drop) {
        if d {
            cleanup.islands_removed += 1;
            cleanup.island_voxels += s;
        }
    }
    for v in 0..d.len() {
        if label[v] != u32::MAX && drop[label[v] as usize] {
            solid[v] = false;
        }
    }

    // Cavities.
    let max_hole = sp.max_hole_mm3.unwrap_or(8.0 * h.powi(3));
    let void: Vec<bool> = solid.iter().map(|s| !s).collect();
    let (vlabel, vsizes) = components(d, &void);
    let mut outside = vec![false; vsizes.len()];
    for v in 0..d.len() {
        if vlabel[v] != u32::MAX && (d.on_border(v) || frozen_cell[v]) {
            outside[vlabel[v] as usize] = true;
        }
    }
    let fill: Vec<bool> = vsizes.iter().zip(&outside).map(|(&s, &o)| !o && s as f64 * h.powi(3) <= max_hole).collect();
    for (s, &f) in vsizes.iter().zip(&fill) {
        if f {
            cleanup.holes_filled += 1;
            cleanup.hole_voxels += s;
        }
    }
    for v in 0..d.len() {
        if vlabel[v] != u32::MAX && fill[vlabel[v] as usize] {
            solid[v] = true;
        }
    }

    let steps: Vec<f64> = solid.iter().map(|&s| if s { -0.5 } else { 0.5 }).collect();
    let reference = tetra_surface(d, p.origin, h, &steps);

    // 2. Signed distance, zero on the voxel faces: -(distance to the nearest empty centre - h/2)
    // inside, distance to the nearest solid centre - h/2 outside.
    let void: Vec<bool> = solid.iter().map(|s| !s).collect();
    let to_void = edt_sq(d, &void);
    let to_solid = edt_sq(d, &solid);
    let raw_phi: Vec<f64> = (0..d.len()).map(|v| if solid[v] { -(to_void[v].sqrt() - 0.5) * h } else { (to_solid[v].sqrt() - 0.5) * h }).collect();
    let mut phi = raw_phi.clone();
    blur(d, &mut phi, sp.sigma_voxels);
    // How much each sample follows the volume offset: 1 where filtered, 0 where frozen or
    // thickened.
    let mut shift = vec![1.0; d.len()];
    if !frozen.is_empty() {
        let ramp = (2.0 * sp.sigma_voxels + 1.0) * h;
        for v in 0..d.len() {
            let dist = frozen.iter().map(|b| b.distance(p.point(v))).fold(f64::INFINITY, f64::min);
            let w = (1.0 - dist / ramp).clamp(0.0, 1.0);
            // The raw field holds the face; where the filter rounds the face's edge by more than
            // FROZEN_SLACK it takes that much material off, so no lip of raw material hangs
            // past the rounded side.
            let held = raw_phi[v].max(phi[v] - FROZEN_SLACK * h);
            phi[v] = w * held + (1.0 - w) * phi[v];
            shift[v] = 1.0 - w;
        }
    }

    // 3. Thin members: ridges are voxels where the distance to the empty side peaks along an
    // axis over one voxel (odd count through) or two (even count through).
    let mut unfiltered = raw_phi;
    if t_min > 0.0 {
        let s = d.strides();
        let depth = |v: usize| if solid[v] { to_void[v].sqrt() } else { 0.0 };
        let mut odd = vec![false; d.len()];
        let mut even = vec![false; d.len()];
        for v in 0..d.len() {
            if !solid[v] {
                continue;
            }
            let dv = depth(v);
            let ijk = d.ijk(v);
            for a in 0..3 {
                if ijk[a] < 1 || ijk[a] + 2 >= d.n[a] {
                    continue;
                }
                let (before, after, after2) = (depth(v - s[a]), depth(v + s[a]), depth(v + 2 * s[a]));
                // Half thicknesses in voxels: dv - 1/2 through an odd run, dv through an even one.
                if before < dv && after < dv && dv - 0.5 < 0.5 * t_min / h {
                    odd[v] = true;
                }
                if before < dv && after == dv && after2 < dv && dv < 0.5 * t_min / h {
                    even[v] = true;
                    even[v + s[a]] = true;
                }
            }
        }
        // A ridge has to belong to a member: a lone lump one voxel high is a ridge too, and is
        // left to the filter rather than blown up into a ball.
        let ridge: Vec<bool> = (0..d.len()).map(|v| odd[v] || even[v]).collect();
        let (label, sizes) = components(d, &ridge);
        for v in 0..d.len() {
            if ridge[v] && sizes[label[v] as usize] < sp.min_island_voxels.max(2) {
                odd[v] = false;
                even[v] = false;
            }
        }
        cleanup.thin_ridge_voxels = (0..d.len()).filter(|&v| odd[v] || even[v]).count();
        if cleanup.thin_ridge_voxels > 0 {
            let r_odd = edt_sq(d, &odd);
            let r_even = edt_sq(d, &even);
            for v in 0..d.len() {
                // TUBE_EXTRA keeps the tube's surface off the lattice points: a radius of a whole
                // number of voxels would put samples exactly on the level.
                let r = 0.5 * t_min + TUBE_EXTRA * h;
                let tube = (r_odd[v].sqrt() * h - r).min(r_even[v].sqrt() * h - (r - 0.5 * h));
                if tube <= phi[v] {
                    phi[v] = tube;
                    shift[v] = 0.0;
                }
                unfiltered[v] = unfiltered[v].min(tube);
            }
        }
    }
    // The volume to keep: the clean solid's, thickened members included, unfiltered.
    cleanup.target_volume_mm3 = if cleanup.thin_ridge_voxels > 0 { tetra_surface(d, p.origin, h, &unfiltered).volume() } else { reference.volume() };

    // 4. Mesh. Volume: the level is moved (an implicit, fold-free offset) where the field was
    // filtered, never on frozen faces nor on thickened members, until the volume is the target.
    let at = |c: f64| -> (Mesh, usize) {
        let values: Vec<f64> = if c == 0.0 { phi.clone() } else { phi.iter().zip(&shift).map(|(f, w)| f - c * w).collect() };
        let mut m = tetra_surface(d, p.origin, h, &values);
        let dropped = drop_slivers(&mut m, sp.island_share, max_hole, frozen);
        (m, dropped)
    };
    let (mut mesh, mut dropped) = at(0.0);
    if sp.preserve_volume && !mesh.triangles.is_empty() {
        let target = cleanup.target_volume_mm3;
        let limit = MAX_OFFSET * h;
        let (mut c0, mut v0) = (0.0, mesh.volume());
        let mut c1 = ((target - v0) / mesh.area().max(1e-12)).clamp(-limit, limit);
        for _ in 0..4 {
            if (v0 - target).abs() <= 1e-4 * target.abs() || (c1 - c0).abs() < 1e-6 * h {
                break;
            }
            let (m1, d1) = at(c1);
            let v1 = m1.volume();
            let better = (v1 - target).abs() < (mesh.volume() - target).abs();
            if better {
                mesh = m1;
                dropped = d1;
            }
            let slope = (v1 - v0) / (c1 - c0);
            let next = if slope.abs() > 1e-12 { c1 + (target - v1) / slope } else { c1 };
            (c0, v0) = (c1, v1);
            c1 = next.clamp(-limit, limit);
        }
    }
    cleanup.shells_removed = dropped;
    let frozen_v = frozen_mask(&mesh, frozen);
    if sp.post_passes > 0 {
        let tp = TaubinParams { passes: sp.post_passes, preserve_volume: false, ..TaubinParams::default() };
        taubin(&mut mesh, &tp, &frozen_v, &[]);
    }
    Ok((mesh, cleanup, reference))
}

/// Drops the shells the filter split off: bodies under `share` of the largest body's volume,
/// cavities up to `max_hole` mm³, unless they reach a frozen box. Answers how many.
fn drop_slivers(mesh: &mut Mesh, share: f64, max_hole: f64, frozen: &[Aabb]) -> usize {
    let shells = mesh.shells();
    let vols: Vec<f64> = shells.iter().map(|s| s.iter().map(|&t| signed_volume(mesh.tri(t))).sum()).collect();
    let biggest = vols.iter().copied().fold(0.0, f64::max);
    let mut keep = vec![true; mesh.triangles.len()];
    let mut dropped = 0;
    for (s, &v) in shells.iter().zip(&vols) {
        let sliver = if v >= 0.0 { v < share * biggest && v < biggest } else { -v <= max_hole };
        let held = !frozen.is_empty() && s.iter().any(|&t| mesh.triangles[t].iter().any(|&i| frozen.iter().any(|b| b.contains(mesh.positions[i as usize]))));
        if sliver && !held {
            dropped += 1;
            for &t in s {
                keep[t] = false;
            }
        }
    }
    if dropped > 0 {
        mesh.retain_triangles(&keep);
    }
    dropped
}
