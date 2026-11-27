//! Synthetic density grids for tests and the demo: a voxel sphere, and a lumpy bracket that
//! looks like an optimiser's output (grey noise, a stray island, a pinhole cavity, a thin web).

use crate::grid::DensityGrid;

/// A solid sphere of `radius` mm voxelised at `voxel` mm, centred in a cube of `n` voxels.
pub fn sphere(n: usize, voxel: f64, radius: f64) -> DensityGrid {
    let c = 0.5 * n as f64 * voxel;
    DensityGrid::from_fn([n; 3], voxel, [0.0; 3], |p| {
        let r = ((p[0] - c).powi(2) + (p[1] - c).powi(2) + (p[2] - c).powi(2)).sqrt();
        if r <= radius { 1.0 } else { 0.0 }
    })
}

/// Deterministic noise in 0..1 for an integer cell.
fn hash(i: usize, j: usize, k: usize, seed: u64) -> f64 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (k as u64).wrapping_mul(0x1656_67B1_9E37_79F9) ^ seed;
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// A 60 × 24 × 30 mm bracket at 1 mm voxels: a base plate (the support face at z = 0), an arch
/// up to a load pad on top, a 1 mm web across the arch, grey noise on the surface, a small
/// floating island and a one-voxel cavity inside the pad.
pub fn lumpy_bracket(seed: u64) -> DensityGrid {
    let dims = [60, 24, 30];
    let mut g = DensityGrid::new(dims, 1.0, [0.0; 3]);
    for k in 0..dims[2] {
        for j in 0..dims[1] {
            for i in 0..dims[0] {
                let (x, y, z) = (i as f64 + 0.5, j as f64 + 0.5, k as f64 + 0.5);
                let base = z < 5.0 && (4.0..20.0).contains(&y);
                // Arch: a thick ring around (30, ·, 5), radius 14..20, upper half.
                let r = ((x - 30.0).powi(2) + (z - 5.0).powi(2)).sqrt();
                let arch = (14.0..20.0).contains(&r) && z >= 5.0 && (6.0..18.0).contains(&y);
                let pad = (24.0..36.0).contains(&x) && (23.0..28.0).contains(&z) && (4.0..20.0).contains(&y);
                let web = (11.5..12.5).contains(&y) && r < 14.0 && (5.0..20.0).contains(&z) && (16.0..44.0).contains(&x);
                let island = (4.0..6.0).contains(&x) && (2.0..4.0).contains(&y) && (20.0..22.0).contains(&z);
                let mut d = if base || arch || pad || web || island { 1.0 } else { 0.0 };
                if (29.0..30.0).contains(&x) && (11.0..12.0).contains(&y) && (25.0..26.0).contains(&z) {
                    d = 0.0; // pinhole cavity
                }
                // Grey, lumpy edges: noise around 0.5 on the surface layer.
                let n = hash(i, j, k, seed);
                if d > 0.5 && n < 0.08 {
                    d = 0.45;
                } else if d < 0.5 && n > 0.97 && near_solid(i, j, k, &g) {
                    d = 0.55;
                }
                let idx = g.index(i, j, k);
                g.values[idx] = d as f32;
            }
        }
    }
    g
}

/// Whether a lower-index face neighbour is already solid (the grid fills in index order).
fn near_solid(i: usize, j: usize, k: usize, g: &DensityGrid) -> bool {
    (i > 0 && g.values[g.index(i - 1, j, k)] > 0.5) || (j > 0 && g.values[g.index(i, j - 1, k)] > 0.5) || (k > 0 && g.values[g.index(i, j, k - 1)] > 0.5)
}
