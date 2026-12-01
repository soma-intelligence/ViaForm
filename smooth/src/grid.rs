//! The density grid from the optimiser, and the voxel tools the surface level runs on:
//! exact Euclidean distance transform, separable Gaussian filter, face-connected components.

use serde::{Deserialize, Serialize};

use crate::SmoothError;

/// Largest grid accepted, in voxels.
pub const MAX_VOXELS: usize = 1 << 28;

/// Densities 0..1 per voxel, as the optimiser leaves them (`generative::solid::Grid` with the
/// element densities): `dims[0] × dims[1] × dims[2]` cubic voxels of edge `voxel_mm`, the
/// grid's corner at `origin`, voxel `(i, j, k)` at index `i + nx * (j + ny * k)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DensityGrid {
    pub dims: [usize; 3],
    pub voxel_mm: f64,
    #[serde(default)]
    pub origin: [f64; 3],
    pub values: Vec<f32>,
}

impl DensityGrid {
    /// An empty grid (every density 0).
    pub fn new(dims: [usize; 3], voxel_mm: f64, origin: [f64; 3]) -> Self {
        let n = dims.iter().product();
        Self { dims, voxel_mm, origin, values: vec![0.0; n] }
    }

    /// A grid whose density at each voxel centre is `f(centre)`.
    pub fn from_fn(dims: [usize; 3], voxel_mm: f64, origin: [f64; 3], f: impl Fn([f64; 3]) -> f32) -> Self {
        let mut g = Self::new(dims, voxel_mm, origin);
        for k in 0..dims[2] {
            for j in 0..dims[1] {
                for i in 0..dims[0] {
                    let idx = g.index(i, j, k);
                    g.values[idx] = f(g.center(i, j, k));
                }
            }
        }
        g
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn index(&self, i: usize, j: usize, k: usize) -> usize {
        i + self.dims[0] * (j + self.dims[1] * k)
    }

    pub fn center(&self, i: usize, j: usize, k: usize) -> [f64; 3] {
        let h = self.voxel_mm;
        [self.origin[0] + (i as f64 + 0.5) * h, self.origin[1] + (j as f64 + 0.5) * h, self.origin[2] + (k as f64 + 0.5) * h]
    }

    /// Volume of the voxels at or over `level`, mm³.
    pub fn solid_volume(&self, level: f64) -> f64 {
        self.values.iter().filter(|&&v| v as f64 >= level).count() as f64 * self.voxel_mm.powi(3)
    }

    pub fn validate(&self) -> Result<(), SmoothError> {
        if self.dims.contains(&0) {
            return Err(SmoothError::Input(format!("grid dims {:?} has an empty side", self.dims)));
        }
        let n = self.dims.iter().try_fold(1usize, |a, &d| a.checked_mul(d)).filter(|&n| n <= MAX_VOXELS);
        let Some(n) = n else {
            return Err(SmoothError::Input(format!("grid dims {:?} pass {MAX_VOXELS} voxels", self.dims)));
        };
        if self.values.len() != n {
            return Err(SmoothError::Input(format!("grid has {} values for {n} voxels", self.values.len())));
        }
        if !(self.voxel_mm.is_finite() && self.voxel_mm > 0.0) {
            return Err(SmoothError::Input("voxel_mm must be a number over 0".into()));
        }
        if self.origin.iter().any(|x| !x.is_finite()) {
            return Err(SmoothError::Input("origin is not a number".into()));
        }
        if self.values.iter().any(|v| !v.is_finite()) {
            return Err(SmoothError::Input("a density is not a number".into()));
        }
        Ok(())
    }
}

/// Index helper for a box of `n` cells.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dims {
    pub n: [usize; 3],
}

impl Dims {
    pub fn len(&self) -> usize {
        self.n[0] * self.n[1] * self.n[2]
    }

    pub fn idx(&self, i: usize, j: usize, k: usize) -> usize {
        i + self.n[0] * (j + self.n[1] * k)
    }

    pub fn ijk(&self, v: usize) -> [usize; 3] {
        [v % self.n[0], (v / self.n[0]) % self.n[1], v / (self.n[0] * self.n[1])]
    }

    pub fn strides(&self) -> [usize; 3] {
        [1, self.n[0], self.n[0] * self.n[1]]
    }

    /// First index of every line of cells along `axis`.
    pub fn line_starts(&self, axis: usize) -> Vec<usize> {
        let (b, c) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let s = self.strides();
        let mut out = Vec::with_capacity(self.n[b] * self.n[c]);
        for y in 0..self.n[c] {
            for x in 0..self.n[b] {
                out.push(x * s[b] + y * s[c]);
            }
        }
        out
    }

    /// Face neighbours of cell `v`.
    pub fn neighbours(&self, v: usize) -> impl Iterator<Item = usize> + '_ {
        let p = self.ijk(v);
        let s = self.strides();
        (0..6).filter_map(move |d| {
            let a = d / 2;
            if d % 2 == 0 {
                (p[a] > 0).then(|| v - s[a])
            } else {
                (p[a] + 1 < self.n[a]).then(|| v + s[a])
            }
        })
    }

    pub fn on_border(&self, v: usize) -> bool {
        let p = self.ijk(v);
        (0..3).any(|a| p[a] == 0 || p[a] + 1 == self.n[a])
    }
}

/// Stand-in for "no seed on this line" in the distance transform.
const FAR: f64 = 1e20;

/// Squared Euclidean distance, in cells, from every cell to the nearest `seed` cell
/// (Felzenszwalb and Huttenlocher, separable and exact). Cells with no seed anywhere get a huge
/// value (about 1e20).
pub(crate) fn edt_sq(d: Dims, seed: &[bool]) -> Vec<f64> {
    let mut out: Vec<f64> = seed.iter().map(|&s| if s { 0.0 } else { FAR }).collect();
    let longest = d.n.iter().copied().max().unwrap_or(1);
    let mut f = vec![0.0; longest];
    let mut r = vec![0.0; longest];
    let mut v = vec![0usize; longest];
    let mut z = vec![0.0; longest + 1];
    let s = d.strides();
    for a in 0..3 {
        let len = d.n[a];
        for base in d.line_starts(a) {
            for q in 0..len {
                f[q] = out[base + q * s[a]];
            }
            dt1(&f[..len], &mut r[..len], &mut v[..len], &mut z[..=len]);
            for q in 0..len {
                out[base + q * s[a]] = r[q];
            }
        }
    }
    out
}

/// One-dimensional squared distance transform of sampled function `f`.
fn dt1(f: &[f64], d: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let qf = q as f64;
        let mut s;
        loop {
            let p = v[k] as f64;
            s = ((f[q] + qf * qf) - (f[v[k]] + p * p)) / (2.0 * qf - 2.0 * p);
            if s > z[k] || k == 0 {
                break;
            }
            k -= 1;
        }
        if s <= z[k] {
            // k == 0 and the new parabola is lower everywhere.
            v[0] = q;
            z[1] = f64::INFINITY;
            continue;
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k] as f64;
        d[q] = (q as f64 - p) * (q as f64 - p) + f[v[k]];
    }
}

/// Gaussian filter of standard deviation `sigma` cells, separable, edges clamped.
pub(crate) fn blur(d: Dims, values: &mut [f64], sigma: f64) {
    if sigma.is_nan() || sigma <= 0.0 {
        return;
    }
    let r = (3.0 * sigma).ceil() as isize;
    let mut kernel: Vec<f64> = (-r..=r).map(|x| (-(x * x) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f64 = kernel.iter().sum();
    kernel.iter_mut().for_each(|w| *w /= total);
    let s = d.strides();
    let longest = d.n.iter().copied().max().unwrap_or(1);
    let mut line = vec![0.0; longest];
    for a in 0..3 {
        let len = d.n[a];
        for base in d.line_starts(a) {
            for q in 0..len {
                line[q] = values[base + q * s[a]];
            }
            for q in 0..len {
                let mut acc = 0.0;
                for (o, w) in (-r..=r).zip(&kernel) {
                    let src = (q as isize + o).clamp(0, len as isize - 1) as usize;
                    acc += w * line[src];
                }
                values[base + q * s[a]] = acc;
            }
        }
    }
}

/// Face-connected components of the cells in `mask`: a label per cell (`u32::MAX` outside the
/// mask) and each component's size.
pub(crate) fn components(d: Dims, mask: &[bool]) -> (Vec<u32>, Vec<usize>) {
    let mut label = vec![u32::MAX; mask.len()];
    let mut sizes = Vec::new();
    let mut stack = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || label[start] != u32::MAX {
            continue;
        }
        let id = sizes.len() as u32;
        let mut size = 0;
        label[start] = id;
        stack.push(start);
        while let Some(v) = stack.pop() {
            size += 1;
            for w in d.neighbours(v) {
                if mask[w] && label[w] == u32::MAX {
                    label[w] = id;
                    stack.push(w);
                }
            }
        }
        sizes.push(size);
    }
    (label, sizes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edt_matches_brute_force() {
        let d = Dims { n: [7, 5, 6] };
        let seed: Vec<bool> = (0..d.len()).map(|v| v % 17 == 3 || v == 100).collect();
        let fast = edt_sq(d, &seed);
        for v in 0..d.len() {
            let p = d.ijk(v);
            let brute = (0..d.len())
                .filter(|&w| seed[w])
                .map(|w| {
                    let q = d.ijk(w);
                    (0..3).map(|a| (p[a] as f64 - q[a] as f64).powi(2)).sum::<f64>()
                })
                .fold(f64::INFINITY, f64::min);
            assert!((fast[v] - brute).abs() < 1e-9, "cell {p:?}: {} vs {brute}", fast[v]);
        }
    }

    #[test]
    fn blur_keeps_constants_and_mass() {
        let d = Dims { n: [9, 9, 9] };
        let mut flat = vec![2.5; d.len()];
        blur(d, &mut flat, 1.2);
        assert!(flat.iter().all(|v| (v - 2.5).abs() < 1e-12));
        let mut spike = vec![0.0; d.len()];
        spike[d.idx(4, 4, 4)] = 1.0;
        blur(d, &mut spike, 1.0);
        let total: f64 = spike.iter().sum();
        assert!((total - 1.0).abs() < 1e-3, "{total}");
    }

    #[test]
    fn components_are_face_connected() {
        let d = Dims { n: [4, 4, 1] };
        let mut mask = vec![false; d.len()];
        mask[d.idx(0, 0, 0)] = true;
        mask[d.idx(1, 1, 0)] = true; // corner touch only
        mask[d.idx(2, 1, 0)] = true;
        let (_, sizes) = components(d, &mask);
        assert_eq!(sizes, vec![1, 2]);
    }
}
