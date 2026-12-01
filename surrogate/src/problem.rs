//! The spatial cahier des charges (supports, loads, volume target, process) and its encoding
//! as input channels on a grid; density grids and their resampling.
//!
//! A `viaform.learn/1` record summarises its brief (box, material, peak force) but does not keep
//! where the supports and loads sit, and that is what decides the shape. The field files next to
//! the store carry it as a [`Problem`]; boxes are world mm like `generative::solid::Region`.

use serde::{Deserialize, Serialize};
use viaform_learn::mirror::Process;

use crate::nn::Tensor;

pub const PROBLEM_SCHEMA: &str = "viaform.surrogate.problem/1";

/// Input channels of the encoding: coordinates (3), fixed axes (3), load direction (3), volume
/// target (1), process one-hot (4).
pub const CHANNELS: usize = 14;

/// Same cap as `generative::solid::optimize::MAX_ELEMENTS`.
pub const MAX_ELEMENTS: usize = 6_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub fn center(&self) -> [f64; 3] {
        [0, 1, 2].map(|a| 0.5 * (self.min[a] + self.max[a]))
    }
}

fn all_axes() -> [bool; 3] {
    [true; 3]
}

/// A support: the nodes in `region` are held along the `fixed` axes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Support {
    pub region: Aabb,
    #[serde(default = "all_axes")]
    pub fixed: [bool; 3],
}

/// A force spread over the nodes of `region`, N.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Load {
    pub region: Aabb,
    pub force_n: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    /// Design space, world mm.
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Voxel edge asked for, mm (the grid rounds it as `generative::solid::Grid::new` does).
    pub voxel_mm: f64,
    pub supports: Vec<Support>,
    pub loads: Vec<Load>,
    /// Share of the design space to fill, 0..1.
    pub volume_target: f64,
    #[serde(default)]
    pub process: Process,
}

/// The voxel grid of a problem: same rule and layout as `generative::solid::Grid`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridSpec {
    pub dims: [usize; 3],
    pub h: f64,
    pub origin: [f64; 3],
}

impl Problem {
    pub fn size(&self) -> [f64; 3] {
        [0, 1, 2].map(|a| self.max[a] - self.min[a])
    }

    /// `generative::solid::Grid::new`, rule for rule: a thin side (8 voxels or fewer) sets the
    /// edge, otherwise the longest side does.
    pub fn grid(&self) -> GridSpec {
        let size = self.size();
        let voxel = self.voxel_mm;
        let n = size.map(|s| ((s / voxel).round() as usize).max(1));
        let thin = (0..3).filter(|&a| n[a] <= 8).min_by_key(|&a| n[a]);
        let h = match thin {
            Some(a) => size[a] / n[a] as f64,
            None => (0..3).map(|a| size[a] / n[a] as f64).fold(0.0, f64::max),
        };
        let dims = size.map(|s| ((s / h).round() as usize).max(1));
        GridSpec { dims, h, origin: self.min }
    }

    pub fn validate(&self) -> Result<(), String> {
        let size = self.size();
        if size.iter().any(|s| !(s.is_finite() && *s > 0.0)) {
            return Err("problem: the design space must have positive, finite sides".into());
        }
        if !(self.voxel_mm.is_finite() && self.voxel_mm > 0.0) {
            return Err("problem: voxel_mm must be positive".into());
        }
        if !(self.volume_target > 0.0 && self.volume_target <= 1.0) {
            return Err("problem: volume_target must be in (0, 1]".into());
        }
        if self.supports.is_empty() || self.loads.is_empty() {
            return Err("problem: at least one support and one load are needed".into());
        }
        let boxes = self.supports.iter().map(|s| &s.region).chain(self.loads.iter().map(|l| &l.region));
        if boxes.flat_map(|b| b.min.iter().chain(&b.max)).any(|v| !v.is_finite()) {
            return Err("problem: region bounds must be finite".into());
        }
        if self.loads.iter().flat_map(|l| l.force_n).any(|v| !v.is_finite()) {
            return Err("problem: forces must be finite".into());
        }
        let g = self.grid();
        if g.dims.iter().product::<usize>() > MAX_ELEMENTS {
            return Err(format!("problem: {:?} voxels is over the engine cap of {MAX_ELEMENTS}", g.dims));
        }
        Ok(())
    }

    /// Resultant of the loads, N; the sum of their sizes when they cancel out.
    pub fn peak_force(&self) -> f64 {
        let mut s = [0.0; 3];
        let mut total = 0.0;
        for l in &self.loads {
            for a in 0..3 {
                s[a] += l.force_n[a];
            }
            total += norm(l.force_n);
        }
        let r = norm(s);
        if r > 1e-9 * total.max(1e-300) { r } else { total }
    }

    /// Reference stress, MPa: the peak force over the cross-section of the two smallest sides.
    /// Stress fields are learned in this unit so the network sees no force magnitude.
    pub fn stress_scale(&self) -> f64 {
        let mut s = self.size();
        s.sort_by(f64::total_cmp);
        self.peak_force().max(1e-12) / (s[0] * s[1]).max(1e-12)
    }

    /// Cells of a `res` grid over the design space touched by `region` (cell centres within half
    /// a cell of the box); the nearest cell when none is, so a point load always lands.
    pub fn cells(&self, region: &Aabb, res: [usize; 3]) -> Vec<usize> {
        let size = self.size();
        let mut ranges = [(0usize, 0usize); 3];
        for a in 0..3 {
            let n = res[a];
            let lo = (region.min[a].min(region.max[a]) - self.min[a]) / size[a];
            let hi = (region.min[a].max(region.max[a]) - self.min[a]) / size[a];
            let half = 0.5 / n as f64;
            let inside: Vec<usize> = (0..n).filter(|&i| {
                let c = (i as f64 + 0.5) / n as f64;
                c >= lo - half - 1e-9 && c <= hi + half + 1e-9
            }).collect();
            ranges[a] = match (inside.first(), inside.last()) {
                (Some(&f), Some(&l)) => (f, l + 1),
                _ => {
                    let i = ((0.5 * (lo + hi) * n as f64).floor().max(0.0) as usize).min(n - 1);
                    (i, i + 1)
                }
            };
        }
        let mut out = Vec::new();
        for z in ranges[2].0..ranges[2].1 {
            for y in ranges[1].0..ranges[1].1 {
                for x in ranges[0].0..ranges[0].1 {
                    out.push(x + res[0] * (y + res[1] * z));
                }
            }
        }
        out
    }

    /// The input channels on a `res` grid spanning the design space.
    pub fn encode(&self, res: [usize; 3]) -> Tensor {
        let mut t = Tensor::zeros(CHANNELS, res);
        let p = t.plane();
        for z in 0..res[2] {
            for y in 0..res[1] {
                for x in 0..res[0] {
                    let i = x + res[0] * (y + res[1] * z);
                    t.data[i] = (x as f32 + 0.5) / res[0] as f32;
                    t.data[p + i] = (y as f32 + 0.5) / res[1] as f32;
                    t.data[2 * p + i] = if res[2] > 1 { (z as f32 + 0.5) / res[2] as f32 } else { 0.0 };
                }
            }
        }
        for s in &self.supports {
            for c in self.cells(&s.region, res) {
                for a in 0..3 {
                    if s.fixed[a] {
                        t.data[(3 + a) * p + c] = 1.0;
                    }
                }
            }
        }
        let peak = self.peak_force().max(1e-12);
        for l in &self.loads {
            for c in self.cells(&l.region, res) {
                for a in 0..3 {
                    t.data[(6 + a) * p + c] += (l.force_n[a] / peak) as f32;
                }
            }
        }
        t.channel_mut(9).fill(self.volume_target as f32);
        t.channel_mut(10 + process_index(&self.process)).fill(1.0);
        t
    }
}

pub fn process_index(p: &Process) -> usize {
    match p {
        Process::Free => 0,
        Process::Additive { .. } => 1,
        Process::Extrusion => 2,
        Process::Milling => 3,
    }
}

pub fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// A density grid, the shape `viaform-smooth` reads (`DensityGrid`): values 0..1 per voxel,
/// index `i + nx * (j + ny * k)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DensityGrid {
    pub dims: [usize; 3],
    pub voxel_mm: f64,
    #[serde(default)]
    pub origin: [f64; 3],
    pub values: Vec<f32>,
}

/// Trilinear resampling of cell-centred values between two grids over the same box.
pub fn resample(values: &[f32], from: [usize; 3], to: [usize; 3]) -> Vec<f32> {
    if from == to {
        return values.to_vec();
    }
    let axis = |a: usize, i: usize| -> (usize, usize, f32) {
        let n = from[a];
        let x = ((i as f64 + 0.5) / to[a] as f64 * n as f64 - 0.5).clamp(0.0, (n - 1) as f64);
        let i0 = x.floor() as usize;
        let i1 = (i0 + 1).min(n - 1);
        (i0, i1, (x - i0 as f64) as f32)
    };
    let ax: Vec<_> = (0..to[0]).map(|i| axis(0, i)).collect();
    let ay: Vec<_> = (0..to[1]).map(|i| axis(1, i)).collect();
    let az: Vec<_> = (0..to[2]).map(|i| axis(2, i)).collect();
    let at = |x: usize, y: usize, z: usize| values[x + from[0] * (y + from[1] * z)];
    let mut out = Vec::with_capacity(to.iter().product());
    for &(z0, z1, fz) in &az {
        for &(y0, y1, fy) in &ay {
            for &(x0, x1, fx) in &ax {
                let l = |y: usize, z: usize| at(x0, y, z) * (1.0 - fx) + at(x1, y, z) * fx;
                let p = |z: usize| l(y0, z) * (1.0 - fy) + l(y1, z) * fy;
                out.push(p(z0) * (1.0 - fz) + p(z1) * fz);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate() -> Problem {
        Problem {
            min: [0.0; 3],
            max: [32.0, 16.0, 1.0],
            voxel_mm: 1.0,
            supports: vec![Support { region: Aabb { min: [0.0, 0.0, 0.0], max: [0.0, 16.0, 1.0] }, fixed: [true; 3] }],
            loads: vec![Load { region: Aabb { min: [32.0, 8.0, 0.0], max: [32.0, 8.0, 1.0] }, force_n: [0.0, -100.0, 0.0] }],
            volume_target: 0.4,
            process: Process::Free,
        }
    }

    #[test]
    fn grid_follows_the_engine_rule() {
        let p = plate();
        assert_eq!(p.grid().dims, [32, 16, 1]);
        let q = Problem { max: [60.0, 20.0, 20.0], voxel_mm: 1.3, ..plate() };
        let g = q.grid();
        assert_eq!(g.dims, [45, 15, 15], "the coarser short side sets the edge");
        assert!((g.h - 20.0 / 15.0).abs() < 1e-12);
    }

    #[test]
    fn encoding_lands_supports_and_point_loads() {
        let p = plate();
        let t = p.encode([16, 8, 1]);
        let plane = t.plane();
        let fixed: usize = (0..plane).filter(|&i| t.data[3 * plane + i] > 0.0).count();
        assert_eq!(fixed, 8, "one column of cells along the clamped edge");
        let loaded: Vec<usize> = (0..plane).filter(|&i| t.data[7 * plane + i] != 0.0).collect();
        assert!(!loaded.is_empty() && loaded.iter().all(|&i| i % 16 == 15));
        assert!((t.channel(9)[0] - 0.4).abs() < 1e-6);
        assert_eq!(t.channel(10)[0], 1.0);
    }

    #[test]
    fn resampling_keeps_constants_and_identity() {
        let v = vec![0.3f32; 8 * 4];
        assert!(resample(&v, [8, 4, 1], [5, 3, 1]).iter().all(|x| (x - 0.3).abs() < 1e-6));
        let w: Vec<f32> = (0..12).map(|i| i as f32).collect();
        assert_eq!(resample(&w, [4, 3, 1], [4, 3, 1]), w);
    }
}
