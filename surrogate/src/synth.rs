//! Synthetic training data: 2D cantilever plates solved by a small SIMP (the 88-line method:
//! Q4 plane stress, density filter, optimality criteria) with a banded Cholesky solve.
//!
//! This is a test and demo bench, not the engine: one load case, compliance only, a clamped
//! left edge, a point load somewhere on the bottom-right edges. It writes `viaform.learn/1`
//! records and field files exactly as a real run would, so the whole training path is exercised.

use std::fs;
use std::io;
use std::path::Path;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use viaform_learn::mirror::{Brief, Material, ResultSummary, Settings};
use viaform_learn::record::{Draft, Fnv128, Geometry};
use viaform_learn::{Consent, GenerationRecord, Panel, Smoothing, Store};

use crate::dataset::{FIELD_SCHEMA, FieldFile};
use crate::problem::{Aabb, DensityGrid, Load, Problem, Support};
use crate::rng::Rng;

/// One cantilever case.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Case {
    /// Position of the load along the path from mid-bottom to the bottom-right corner, then up
    /// the right edge, 0..1.
    pub load_t: f64,
    /// Load direction from straight down, degrees (positive tilts toward +x).
    pub angle_deg: f64,
    pub volume_fraction: f64,
    pub force_n: f64,
}

/// What a solved case gives.
#[derive(Clone, Debug)]
pub struct Solved {
    pub problem: Problem,
    pub density: Vec<f32>,
    /// Von Mises stress of the solid, MPa, in voxels of density 0.5 and over; 0 elsewhere.
    pub stress: Vec<f32>,
    pub compliance_nmm: f64,
    pub max_stress_mpa: f64,
    pub mass_g: f64,
    pub iterations: usize,
}

const NU: f64 = 0.3;
const PENAL: f64 = 3.0;
const RMIN: f64 = 1.5;
const EMIN: f64 = 1e-9;

/// Load point on the path, mm.
pub fn load_point(t: f64, nelx: usize, nely: usize) -> [f64; 2] {
    let l1 = 0.5 * nelx as f64;
    let s = t.clamp(0.0, 1.0) * (l1 + nely as f64);
    if s <= l1 { [0.5 * nelx as f64 + s, 0.0] } else { [nelx as f64, s - l1] }
}

/// The problem of a case on an `nelx × nely` plate of 1 mm voxels, 1 mm thick.
pub fn problem(case: &Case, nelx: usize, nely: usize) -> Problem {
    let [x, y] = load_point(case.load_t, nelx, nely);
    let a = case.angle_deg.to_radians();
    Problem {
        min: [0.0; 3],
        max: [nelx as f64, nely as f64, 1.0],
        voxel_mm: 1.0,
        supports: vec![Support { region: Aabb { min: [0.0, 0.0, 0.0], max: [0.0, nely as f64, 1.0] }, fixed: [true; 3] }],
        loads: vec![Load { region: Aabb { min: [x, y, 0.0], max: [x, y, 1.0] }, force_n: [case.force_n * a.sin(), -case.force_n * a.cos(), 0.0] }],
        volume_target: case.volume_fraction,
        process: Default::default(),
    }
}

/// Element stiffness of a unit Q4 in plane stress, E = 1, nodes counter-clockwise from the
/// bottom left (top88).
pub fn ke(nu: f64) -> [[f64; 8]; 8] {
    let a11 = [[12., 3., -6., -3.], [3., 12., 3., 0.], [-6., 3., 12., -3.], [-3., 0., -3., 12.]];
    let a12 = [[-6., -3., 0., 3.], [-3., -6., -3., -6.], [0., -3., -6., 3.], [3., -6., 3., -6.]];
    let b11 = [[-4., 3., -2., 9.], [3., -4., -9., 4.], [-2., -9., -4., -3.], [9., 4., -3., -4.]];
    let b12 = [[2., -3., 4., -9.], [-3., 2., 9., -2.], [4., 9., 2., 3.], [-9., -2., 3., 2.]];
    let mut k = [[0.0; 8]; 8];
    let s = 1.0 / (1.0 - nu * nu) / 24.0;
    for i in 0..8 {
        for j in 0..8 {
            let v = match (i < 4, j < 4) {
                (true, true) => a11[i][j] + nu * b11[i][j],
                (true, false) => a12[i][j - 4] + nu * b12[i][j - 4],
                (false, true) => a12[j][i - 4] + nu * b12[j][i - 4],
                (false, false) => a11[i - 4][j - 4] + nu * b11[i - 4][j - 4],
            };
            k[i][j] = s * v;
        }
    }
    k
}

/// Symmetric banded matrix, lower band stored row by row.
struct Band {
    n: usize,
    bw: usize,
    a: Vec<f64>,
}

impl Band {
    fn new(n: usize, bw: usize) -> Self {
        Self { n, bw, a: vec![0.0; n * (bw + 1)] }
    }
    fn at(&mut self, i: usize, j: usize) -> &mut f64 {
        let (i, j) = if i >= j { (i, j) } else { (j, i) };
        &mut self.a[i * (self.bw + 1) + (i - j)]
    }
    fn get(&self, i: usize, j: usize) -> f64 {
        self.a[i * (self.bw + 1) + (i - j)]
    }
    fn solve(mut self, b: &mut [f64]) -> Result<(), String> {
        let (n, bw) = (self.n, self.bw);
        for i in 0..n {
            let j0 = i.saturating_sub(bw);
            for j in j0..=i {
                let mut s = self.get(i, j);
                for k in j0.max(j.saturating_sub(bw))..j {
                    s -= self.get(i, k) * self.get(j, k);
                }
                if i == j {
                    if s <= 0.0 {
                        return Err("synthetic SIMP: stiffness matrix not positive definite".into());
                    }
                    *self.at(i, i) = s.sqrt();
                } else {
                    *self.at(i, j) = s / self.get(j, j);
                }
            }
        }
        for i in 0..n {
            let mut s = b[i];
            for k in i.saturating_sub(bw)..i {
                s -= self.get(i, k) * b[k];
            }
            b[i] = s / self.get(i, i);
        }
        for i in (0..n).rev() {
            let mut s = b[i];
            for k in i + 1..(i + bw + 1).min(n) {
                s -= self.get(k, i) * b[k];
            }
            b[i] = s / self.get(i, i);
        }
        Ok(())
    }
}

/// Solves a case with SIMP: `iterations` at most, stops when no density moves more than 0.01.
pub fn solve(case: &Case, nelx: usize, nely: usize, iterations: usize) -> Result<Solved, String> {
    let prob = problem(case, nelx, nely);
    let material = Material::default();
    let ne = nelx * nely;
    let node = |i: usize, j: usize| j + (nely + 1) * i;
    let ndof = 2 * (nelx + 1) * (nely + 1);
    let bw = 2 * nely + 5;
    let edof = |ex: usize, ey: usize| -> [usize; 8] {
        let n = [node(ex, ey), node(ex + 1, ey), node(ex + 1, ey + 1), node(ex, ey + 1)];
        [2 * n[0], 2 * n[0] + 1, 2 * n[1], 2 * n[1] + 1, 2 * n[2], 2 * n[2] + 1, 2 * n[3], 2 * n[3] + 1]
    };
    let k0 = ke(NU);
    let mut fixed = vec![false; ndof];
    for j in 0..=nely {
        fixed[2 * node(0, j)] = true;
        fixed[2 * node(0, j) + 1] = true;
    }
    // Unit load at the nearest node; scaled to physical units at the end.
    let [lx, ly] = load_point(case.load_t, nelx, nely);
    let ln = node((lx.round() as usize).min(nelx), (ly.round() as usize).min(nely));
    let a = case.angle_deg.to_radians();
    let mut f = vec![0.0; ndof];
    f[2 * ln] = a.sin();
    f[2 * ln + 1] = -a.cos();
    // Density filter weights (grid layout: e = ex + nelx * ey).
    let r = RMIN.ceil() as isize - 1;
    let mut nbr: Vec<Vec<(usize, f64)>> = vec![Vec::new(); ne];
    let mut hs = vec![0.0; ne];
    for ey in 0..nely {
        for ex in 0..nelx {
            let e = ex + nelx * ey;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (x, y) = (ex as isize + dx, ey as isize + dy);
                    if x < 0 || y < 0 || x >= nelx as isize || y >= nely as isize {
                        continue;
                    }
                    let w = RMIN - ((dx * dx + dy * dy) as f64).sqrt();
                    if w > 0.0 {
                        nbr[e].push((x as usize + nelx * y as usize, w));
                        hs[e] += w;
                    }
                }
            }
        }
    }
    let filter = |x: &[f64]| -> Vec<f64> { (0..ne).map(|e| nbr[e].iter().map(|&(j, w)| w * x[j]).sum::<f64>() / hs[e]).collect() };
    let vf = case.volume_fraction;
    let mut x = vec![vf; ne];
    let mut phys = filter(&x);
    let mut u = vec![0.0; ndof];
    let mut c;
    let mut it = 0;
    let mut done = 0;
    let ue = |u: &[f64], ex: usize, ey: usize| -> [f64; 8] { edof(ex, ey).map(|d| u[d]) };
    let energy = |v: &[f64; 8]| -> f64 { (0..8).map(|i| v[i] * (0..8).map(|j| k0[i][j] * v[j]).sum::<f64>()).sum() };
    loop {
        // Assemble and solve.
        let mut k = Band::new(ndof, bw);
        for ey in 0..nely {
            for ex in 0..nelx {
                let s = EMIN + phys[ex + nelx * ey].powf(PENAL) * (1.0 - EMIN);
                let d = edof(ex, ey);
                for i in 0..8 {
                    for j in 0..=i {
                        if !fixed[d[i]] && !fixed[d[j]] {
                            *k.at(d[i], d[j]) += s * k0[i][j];
                        }
                    }
                }
            }
        }
        for (dof, &fx) in fixed.iter().enumerate() {
            if fx {
                *k.at(dof, dof) = 1.0;
            }
        }
        u.copy_from_slice(&f);
        k.solve(&mut u)?;
        // Compliance and sensitivities.
        let mut dc = vec![0.0; ne];
        c = 0.0;
        for ey in 0..nely {
            for ex in 0..nelx {
                let e = ex + nelx * ey;
                let ce = energy(&ue(&u, ex, ey));
                c += (EMIN + phys[e].powf(PENAL) * (1.0 - EMIN)) * ce;
                dc[e] = -PENAL * phys[e].powf(PENAL - 1.0) * (1.0 - EMIN) * ce;
            }
        }
        it += 1;
        if it > iterations {
            break;
        }
        let dc: Vec<f64> = (0..ne).map(|e| nbr[e].iter().map(|&(j, w)| w * dc[j] / hs[j]).sum()).collect();
        let dv: Vec<f64> = (0..ne).map(|e| nbr[e].iter().map(|&(j, w)| w / hs[j]).sum()).collect();
        // Optimality criteria with bisection on the volume multiplier.
        let (mut l1, mut l2) = (0.0f64, 1e9f64);
        let mv = 0.2;
        let mut xnew = x.clone();
        while (l2 - l1) / (l1 + l2) > 1e-3 {
            let lm = 0.5 * (l1 + l2);
            for e in 0..ne {
                let b = x[e] * (-dc[e] / dv[e] / lm).max(0.0).sqrt();
                xnew[e] = b.clamp((x[e] - mv).max(0.0), (x[e] + mv).min(1.0));
            }
            let ph = filter(&xnew);
            if ph.iter().sum::<f64>() > vf * ne as f64 {
                l1 = lm;
            } else {
                l2 = lm;
            }
        }
        let change = x.iter().zip(&xnew).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        x = xnew;
        phys = filter(&x);
        if change < 0.01 {
            // Converged: solve once more on the final design at the top of the loop, then stop.
            done = it;
            it = iterations;
        }
    }
    // Physical units: E in MPa, 1 mm voxels and thickness, force in N.
    let e_mpa = material.e_mpa;
    let fscale = case.force_n;
    let compliance_nmm = fscale * fscale / e_mpa * c;
    let dnx = [-0.5, 0.5, 0.5, -0.5];
    let dny = [-0.5, -0.5, 0.5, 0.5];
    let mut stress = vec![0.0f32; ne];
    let mut max_stress = 0.0f64;
    for ey in 0..nely {
        for ex in 0..nelx {
            let e = ex + nelx * ey;
            if phys[e] < 0.5 {
                continue;
            }
            let v = ue(&u, ex, ey);
            let (mut exx, mut eyy, mut gxy) = (0.0, 0.0, 0.0);
            for n in 0..4 {
                exx += dnx[n] * v[2 * n];
                eyy += dny[n] * v[2 * n + 1];
                gxy += dny[n] * v[2 * n] + dnx[n] * v[2 * n + 1];
            }
            let s = 1.0 / (1.0 - NU * NU);
            let (sx, sy, txy) = (s * (exx + NU * eyy), s * (NU * exx + eyy), s * 0.5 * (1.0 - NU) * gxy);
            let vm = fscale * (sx * sx - sx * sy + sy * sy + 3.0 * txy * txy).sqrt();
            stress[e] = vm as f32;
            max_stress = max_stress.max(vm);
        }
    }
    let mass_g = phys.iter().sum::<f64>() * material.density_g_mm3;
    Ok(Solved { problem: prob, density: phys.iter().map(|&v| v as f32).collect(), stress, compliance_nmm, max_stress_mpa: max_stress, mass_g, iterations: if done > 0 { done } else { iterations } })
}

/// `n` cases drawn from the training ranges: load anywhere on the path, tilted up to 45°,
/// volume 0.3 to 0.5, force 50 to 200 N.
pub fn cases(n: usize, seed: u64) -> Vec<Case> {
    let mut rng = Rng::new(seed);
    (0..n).map(|_| Case { load_t: rng.uniform(), angle_deg: rng.range(-45.0, 45.0), volume_fraction: rng.range(0.3, 0.5), force_n: rng.range(50.0, 200.0) }).collect()
}

/// The record a real run would store for a solved case.
pub fn record(s: &Solved, at_ms: u64) -> GenerationRecord {
    let p = &s.problem;
    let brief = Brief { min: p.min, max: p.max, voxel_mm: p.voxel_mm, load_cases: 1, peak_force_n: p.peak_force(), volume_target: Some(p.volume_target), ..Brief::default() };
    let settings = Settings { volume_fraction: p.volume_target, filter_radius_mm: RMIN, max_beta: 0.0, iterations: s.iterations, ..Settings::default() };
    let result = ResultSummary {
        mass_g: s.mass_g,
        volume_fraction: s.density.iter().map(|&v| v as f64).sum::<f64>() / s.density.len() as f64,
        compliance: s.compliance_nmm,
        max_stress_mpa: s.max_stress_mpa,
        bodies: 1,
        feasible: true,
        converged: true,
        ..ResultSummary::default()
    };
    let (notes, verdict) = Panel::standard().judge(&brief, &result);
    let mut h = Fnv128::new();
    for v in &s.density {
        h.write(&v.to_le_bytes());
    }
    let geometry = Geometry { fingerprint: h.hex(), triangles: 0, vertices: 0, mesh_path: None };
    GenerationRecord::new(
        Draft {
            engine_version: format!("surrogate-synth-{}", env!("CARGO_PKG_VERSION")),
            brief,
            settings,
            geometry,
            smoothing: Smoothing::None,
            result,
            notes,
            verdict,
            measure: None,
            consent: Consent::LocalOnly,
            label: None,
        },
        at_ms,
    )
}

/// The field file of a solved case.
pub fn field_file(s: &Solved, record_id: Option<String>) -> FieldFile {
    let g = s.problem.grid();
    FieldFile {
        schema: FIELD_SCHEMA.into(),
        record_id,
        problem: s.problem.clone(),
        density: Some(DensityGrid { dims: g.dims, voxel_mm: g.h, origin: g.origin, values: s.density.clone() }),
        stress_mpa: Some(s.stress.clone()),
    }
}

/// Solves `n` cases and writes them as a store in `dir` (records) plus `dir/fields`.
pub fn write_store(dir: &Path, n: usize, seed: u64, nelx: usize, nely: usize, iterations: usize) -> io::Result<usize> {
    let solved: Vec<Solved> = cases(n, seed).par_iter().map(|c| solve(c, nelx, nely, iterations)).collect::<Result<_, _>>().map_err(io::Error::other)?;
    let store = Store::open(dir)?;
    let fields = dir.join("fields");
    fs::create_dir_all(&fields)?;
    for (i, s) in solved.iter().enumerate() {
        let r = record(s, 1_764_000_000_000 + i as u64 * 1000);
        store.append(&r)?;
        let f = field_file(s, Some(r.id.clone()));
        fs::write(fields.join(format!("{}.json", r.id)), serde_json::to_string(&f).map_err(io::Error::other)?)?;
    }
    Ok(solved.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_stiffness_has_rigid_modes() {
        let k = ke(0.3);
        for mode in [[1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]] {
            for row in &k {
                let r: f64 = row.iter().zip(&mode).map(|(a, b)| a * b).sum();
                assert!(r.abs() < 1e-12);
            }
        }
    }

    #[test]
    fn simp_meets_the_volume_and_lowers_compliance() {
        let case = Case { load_t: 1.0, angle_deg: 0.0, volume_fraction: 0.4, force_n: 100.0 };
        let first = solve(&case, 32, 16, 0).unwrap();
        let s = solve(&case, 32, 16, 60).unwrap();
        let vf = s.density.iter().map(|&v| v as f64).sum::<f64>() / s.density.len() as f64;
        assert!((vf - 0.4).abs() < 0.01, "{vf}");
        assert!(s.compliance_nmm < 0.6 * first.compliance_nmm, "{} vs uniform {}", s.compliance_nmm, first.compliance_nmm);
        assert!(s.max_stress_mpa > 0.0 && s.mass_g > 0.0);
        let solid = s.density.iter().filter(|&&v| v > 0.9).count() as f64 / s.density.len() as f64;
        assert!(solid > 0.15, "a mostly black and white design: {solid}");
    }
}
