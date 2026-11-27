//! Growing the structural cores with viaform-generative: least mass at a safety factor of 2 on
//! PETG with an FDM knockdown, printed along the part's build direction with 45 deg overhangs.
//! A study's result (densities on its voxel grid) is cached by the study's hash, then turned
//! into a smooth field that the part's exact features (bores, grooves, channels) are cut from.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use serde_json::{Value, json};
use viaform_generative::Material;
use viaform_generative::solid::{self, Region, Study};

use crate::geom::*;
use crate::sdf::*;

/// PETG, Bambu PETG Basic class: yield 45 MPa, E 2.0 GPa, 1.27 g/cm3.
pub const PETG_YIELD: f64 = 45.0;
pub const PETG_E: f64 = 2000.0;
pub const PETG_DENSITY: f64 = 1.27e-3;
pub const TPU_DENSITY: f64 = 1.21e-3;
/// FDM knockdown on strength: the bond between layers carries about 60 % of the in-plane
/// strength in PETG (z-direction tensile tests on 0.2 mm layers report 50 to 70 %); the cores
/// are oriented so the main bending runs along the strands, but the loads are three
/// dimensional, so the weaker figure is taken everywhere: 45 x 0.6 = 27 MPa allowable before
/// the safety factor of 2 (13.5 MPa working stress). Stiffness knockdown 0.9 (E 1.8 GPa):
/// 100 % infill, 0.4 mm lines, about 10 % voids between beads.
pub const FDM_STRENGTH_KNOCKDOWN: f64 = 0.6;
pub const FDM_STIFFNESS_KNOCKDOWN: f64 = 0.9;
pub const SAFETY_FACTOR: f64 = 2.0;

pub fn petg() -> Material {
    Material {
        name: "PETG (FDM, 100 % infill, knocked down)".into(),
        e: PETG_E * FDM_STIFFNESS_KNOCKDOWN,
        nu: 0.38,
        density: PETG_DENSITY,
        allowable: PETG_YIELD * FDM_STRENGTH_KNOCKDOWN,
        color: "#2b2d31".into(),
    }
}

#[derive(Clone)]
pub struct GrowSpec {
    pub study: Study,
    /// Exact keep-in features unioned back after the grown field.
    pub keep: Shape,
    /// The result once grown (densities), if the cache has it.
    pub result: Option<Arc<Grown>>,
}

/// A study's result as kept in the cache.
pub struct Grown {
    pub grid: solid::Grid,
    /// Blurred densities per node of the grid (nx+1 x ny+1 x nz+1).
    pub nodal: Vec<f32>,
    pub summary: Value,
    /// Per-node normalised stress (0..1) for grading the lattice.
    pub stress: Vec<f32>,
}

impl Grown {
    fn sample(&self, v: &[f32], p: V3) -> Option<f64> {
        let g = &self.grid;
        let [nx, ny, nz] = g.n;
        let f = [0, 1, 2].map(|i| (p[i] - g.origin[i]) / g.h);
        if f.iter().zip([nx, ny, nz]).any(|(f, n)| *f < 0.0 || *f > n as f64) {
            return None;
        }
        let i0 = [0, 1, 2].map(|i| (f[i].floor() as usize).min([nx, ny, nz][i] - 1));
        let t = [0, 1, 2].map(|i| f[i] - i0[i] as f64);
        let at = |i: usize, j: usize, k: usize| v[i + (nx + 1) * (j + (ny + 1) * k)] as f64;
        let mut s = 0.0;
        for c in 0..8 {
            let (a, b, d) = (c & 1, (c >> 1) & 1, (c >> 2) & 1);
            let w = (if a == 1 { t[0] } else { 1.0 - t[0] }) * (if b == 1 { t[1] } else { 1.0 - t[1] }) * (if d == 1 { t[2] } else { 1.0 - t[2] });
            s += w * at(i0[0] + a, i0[1] + b, i0[2] + d);
        }
        Some(s)
    }
    pub fn density_at(&self, p: V3) -> f64 {
        self.sample(&self.nodal, p).unwrap_or(0.0)
    }
    pub fn stress_at(&self, p: V3) -> f64 {
        if self.stress.is_empty() {
            return 0.0;
        }
        self.sample(&self.stress, p).unwrap_or(0.0)
    }
}

impl GrowSpec {
    /// The part: the grown field inside the design space, the keep-in features, the cuts.
    pub fn apply(&self, space: Shape, cuts: &Shape) -> Shape {
        match &self.result {
            Some(g) => {
                let g2 = g.clone();
                let h = g.grid.h;
                let field = Shape::new(space.b, move |p| (0.5 - g2.density_at(p)) * 2.2 * h);
                field.and(&space).smooth_union(&self.keep, 0.8).minus(cuts)
            }
            None => space.union(&self.keep).minus(cuts),
        }
    }
}

pub fn cache_dir() -> PathBuf {
    crate::root().join("target").join("hk-cad").join("grow-cache")
}

fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// Runs (or loads from the cache) the study, and writes its record next to the part files.
pub fn run(study: &Study, out: &Path, allow_run: bool) -> Option<Arc<Grown>> {
    let text = serde_json::to_string(study).unwrap();
    let key = format!("{}-{:016x}", study.name, hash(&text));
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{key}.json"));
    std::fs::create_dir_all(out.join("studies")).unwrap();
    std::fs::write(out.join("studies").join(format!("{}.json", study.name)), serde_json::to_string_pretty(study).unwrap()).unwrap();
    let cached: Option<Value> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let v = match cached {
        Some(v) => v,
        None => {
            if !allow_run {
                return None;
            }
            let t = std::time::Instant::now();
            eprintln!("  growing {} ({} keep-outs, voxel {} mm) ...", study.name, study.keep_out.len(), study.voxel);
            let outcome = match solid::generate(study) {
                Ok(o) => o,
                Err(e) => {
                    eprintln!("  {}: study failed: {e}", study.name);
                    return None;
                }
            };
            let c = &outcome.candidates[outcome.best];
            let a = &c.analysis;
            let limit = study.max_stress.unwrap_or(study.material.allowable / study.safety_factor);
            let summary = json!({
                "name": study.name,
                "seconds": t.elapsed().as_secs_f64(),
                "mass_g_as_built_voxels": c.mass_g,
                "feasible": c.feasible,
                "max_stress_mpa_per_case": a.max_stress,
                "max_stress_mpa": a.max_stress.iter().copied().fold(0.0, f64::max),
                "stress_limit_mpa": limit,
                "allowable_mpa": study.material.allowable,
                "safety_factor_on_knocked_down_yield": a.safety_factor * study.safety_factor,
                "safety_factor_vs_limit": a.safety_factor,
                "max_displacement_mm_per_case": a.max_displacement,
                "max_displacement_mm": a.max_displacement.iter().copied().fold(0.0, f64::max),
                "first_mode_hz": a.modes.first().map(|m| m.frequency),
                "bodies": a.bodies,
                "unsupported": a.unsupported,
                "issues": c.issues,
                "warnings": outcome.warnings,
                "voxels": c.grid.elements(),
                "cases": study.cases.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
            });
            eprintln!(
                "  {}: {:.1} g, stress {:.2} / {:.2} MPa, SF {:.2}, disp {:.3} mm, {:.0} s{}",
                study.name,
                c.mass_g,
                summary["max_stress_mpa"].as_f64().unwrap_or(0.0),
                limit,
                summary["safety_factor_on_knocked_down_yield"].as_f64().unwrap_or(0.0),
                summary["max_displacement_mm"].as_f64().unwrap_or(0.0),
                t.elapsed().as_secs_f64(),
                if c.feasible { "" } else { "  NOT FEASIBLE" }
            );
            // Per-vertex stress of the engine's surface, carried to the grid as a coarse field.
            let stress_nodes = stress_to_nodes(&c.grid, &c.mesh);
            let v = json!({
                "summary": summary,
                "grid": {"min": c.grid.origin, "h": c.grid.h, "n": c.grid.n},
                "density": c.density,
                "stress_nodes": stress_nodes,
            });
            std::fs::write(&file, serde_json::to_vec(&v).unwrap()).unwrap();
            // The engine's own surface of the as-built voxels, for the record.
            std::fs::create_dir_all(out.join("grown")).unwrap();
            let _ = solid::export::write(&c.mesh, "stl", &study.name, &out.join("grown").join(format!("{}.stl", study.name)));
            v
        }
    };
    let gmin: [f64; 3] = serde_json::from_value(v["grid"]["min"].clone()).unwrap();
    let h = v["grid"]["h"].as_f64().unwrap();
    let n: [usize; 3] = serde_json::from_value(v["grid"]["n"].clone()).unwrap();
    let grid = solid::Grid { origin: gmin, h, n };
    let density: Vec<f32> = serde_json::from_value(v["density"].clone()).unwrap();
    let stress: Vec<f32> = serde_json::from_value(v["stress_nodes"].clone()).unwrap_or_default();
    let nodal = blur_to_nodes(&grid, &density);
    Some(Arc::new(Grown { grid, nodal, summary: v["summary"].clone(), stress }))
}

/// Element densities to node values, averaged over the eight elements round each node, then
/// one more 3x3x3 box pass: the voxel steps soften into a smooth surface.
fn blur_to_nodes(g: &solid::Grid, d: &[f32]) -> Vec<f32> {
    let [nx, ny, nz] = g.n;
    let node = |i: usize, j: usize, k: usize| i + (nx + 1) * (j + (ny + 1) * k);
    let mut a = vec![0f32; (nx + 1) * (ny + 1) * (nz + 1)];
    a.par_chunks_mut((nx + 1) * (ny + 1)).enumerate().for_each(|(k, slab)| {
        for j in 0..=ny {
            for i in 0..=nx {
                let (mut s, mut c) = (0.0, 0.0);
                for (di, dj, dk) in [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
                    let (ii, jj, kk) = (i as isize - di, j as isize - dj, k as isize - dk);
                    if ii >= 0 && jj >= 0 && kk >= 0 && (ii as usize) < nx && (jj as usize) < ny && (kk as usize) < nz {
                        s += d[ii as usize + nx * (jj as usize + ny * kk as usize)];
                    }
                    c += 1.0;
                }
                slab[i + (nx + 1) * j] = s / c;
            }
        }
    });
    let b = a.clone();
    a.par_chunks_mut((nx + 1) * (ny + 1)).enumerate().for_each(|(k, slab)| {
        for j in 0..=ny {
            for i in 0..=nx {
                let (mut s, mut c) = (0.0, 0.0);
                for dk in -1i32..=1 {
                    for dj in -1i32..=1 {
                        for di in -1i32..=1 {
                            let (ii, jj, kk) = (i as i32 + di, j as i32 + dj, k as i32 + dk);
                            if ii >= 0 && jj >= 0 && kk >= 0 && ii as usize <= nx && jj as usize <= ny && kk as usize <= nz {
                                let w = if di == 0 && dj == 0 && dk == 0 { 2.0 } else { 1.0 };
                                s += w * b[node(ii as usize, jj as usize, kk as usize)];
                                c += w;
                            }
                        }
                    }
                }
                slab[i + (nx + 1) * j] = s / c;
            }
        }
    });
    a
}

fn stress_to_nodes(g: &solid::Grid, m: &solid::Mesh) -> Vec<f32> {
    if m.stress.is_empty() {
        return Vec::new();
    }
    let [nx, ny, nz] = g.n;
    let mut s = vec![0f32; (nx + 1) * (ny + 1) * (nz + 1)];
    let mut c = vec![0f32; s.len()];
    let peak = m.stress.iter().copied().fold(1e-9f32, f32::max);
    for (k, p) in m.positions.chunks(3).enumerate() {
        let i = [0, 1, 2].map(|a| (((p[a] as f64 - g.origin[a]) / g.h).round().max(0.0) as usize).min(g.n[a]));
        let idx = i[0] + (nx + 1) * (i[1] + (ny + 1) * i[2]);
        s[idx] += m.stress[k] / peak;
        c[idx] += 1.0;
    }
    // Spread a few passes so every node near the part has a value.
    for _ in 0..4 {
        let (s0, c0) = (s.clone(), c.clone());
        for k in 0..=nz {
            for j in 0..=ny {
                for i in 0..=nx {
                    let idx = i + (nx + 1) * (j + (ny + 1) * k);
                    if c0[idx] > 0.0 {
                        continue;
                    }
                    let (mut a, mut n) = (0.0, 0.0);
                    for (di, dj, dk) in [(-1i32, 0i32, 0i32), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
                        let (ii, jj, kk) = (i as i32 + di, j as i32 + dj, k as i32 + dk);
                        if ii >= 0 && jj >= 0 && kk >= 0 && ii as usize <= nx && jj as usize <= ny && kk as usize <= nz {
                            let o = ii as usize + (nx + 1) * (jj as usize + (ny + 1) * kk as usize);
                            if c0[o] > 0.0 {
                                a += s0[o] / c0[o];
                                n += 1.0;
                            }
                        }
                    }
                    if n > 0.0 {
                        s[idx] = a / n;
                        c[idx] = 1.0;
                    }
                }
            }
        }
    }
    s.iter().zip(&c).map(|(a, b)| if *b > 0.0 { a / b } else { 0.0 }).collect()
}

/// Boxes (on the voxel faces) covering every voxel of the study grid whose centre `out`
/// says is outside the design space: the space's shape as keep-outs the engine reads.
pub fn mask_boxes(study: &Study, out: &(dyn Fn(V3) -> bool + Sync)) -> Vec<Region> {
    let g = solid::Grid::new(study.min, study.max, study.voxel);
    let [nx, ny, nz] = g.n;
    let hit: Vec<bool> = (0..g.elements()).into_par_iter().map(|e| out(g.element_center(e))).collect();
    let half = 0.5 * g.h - 0.005 * g.h;
    let mut boxes = Vec::new();
    for k in 0..nz {
        // Runs along x per row, merged with the row before while they match.
        let mut open: Vec<(usize, usize, usize)> = Vec::new();
        for j in 0..=ny {
            let mut runs = Vec::new();
            if j < ny {
                let mut start = None;
                for i in 0..=nx {
                    let h = i < nx && hit[g.element(i, j, k)];
                    match (h, start) {
                        (true, None) => start = Some(i),
                        (false, Some(i0)) => {
                            runs.push((i0, i - 1));
                            start = None;
                        }
                        _ => {}
                    }
                }
            }
            let mut next = Vec::new();
            for &(i0, i1, j0) in &open {
                if runs.contains(&(i0, i1)) {
                    next.push((i0, i1, j0));
                } else {
                    let a = g.element_center(g.element(i0, j0, k));
                    let b = g.element_center(g.element(i1, j - 1, k));
                    boxes.push(Region::Box { min: sub(a, [half; 3]), max: add(b, [half; 3]) });
                }
            }
            for r in runs {
                if !next.iter().any(|&(i0, i1, _)| (i0, i1) == r) {
                    next.push((r.0, r.1, j));
                }
            }
            open = next;
        }
    }
    boxes
}
