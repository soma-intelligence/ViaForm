//! Descriptors: the cahier des charges as a fixed vector of numbers, for the scalar surrogate,
//! the domain guard and the nearest-neighbour baseline.

use viaform_learn::mirror::{Brief, Method, Objective, Settings};

use crate::problem::{Problem, norm, process_index};

const PROCESSES: [&str; 4] = ["free", "additive", "extrusion", "milling"];

fn ln(x: f64) -> f64 {
    x.abs().max(1e-12).ln()
}

/// Names of [`brief_values`], in order.
pub fn brief_names() -> Vec<String> {
    let mut v: Vec<String> = ["ln_side_small", "ln_side_mid", "ln_side_large", "ln_voxel_mm", "ln_e_mpa", "ln_density", "ln_allowable_mpa", "ln_peak_force_n", "load_cases", "safety_factor", "volume_fraction", "objective_mass", "method_frame"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    v.extend(PROCESSES.iter().map(|p| format!("process_{p}")));
    v.extend(["penal", "ln_filter_radius_mm", "max_beta"].iter().map(|s| s.to_string()));
    v
}

/// The brief and the settings it ran with (the settings' volume fraction is the one the
/// optimiser aimed at).
pub fn brief_values(b: &Brief, s: &Settings) -> Vec<f64> {
    let mut sides: Vec<f64> = (0..3).map(|i| (b.max[i] - b.min[i]).abs()).collect();
    sides.sort_by(f64::total_cmp);
    let mut v = vec![
        ln(sides[0]),
        ln(sides[1]),
        ln(sides[2]),
        ln(b.voxel_mm),
        ln(b.material.e_mpa),
        ln(b.material.density_g_mm3),
        ln(b.material.allowable_mpa),
        ln(b.peak_force_n.max(1e-9)),
        b.load_cases as f64,
        b.safety_factor,
        s.volume_fraction,
        (b.objective == Objective::Mass) as u8 as f64,
        (b.method == Method::Frame) as u8 as f64,
    ];
    let mut proc = [0.0; 4];
    proc[process_index(&b.process)] = 1.0;
    v.extend(proc);
    v.extend([s.penal, ln(s.filter_radius_mm), s.max_beta]);
    v
}

/// Names of [`problem_values`], in order.
pub fn problem_names() -> Vec<String> {
    let mut v: Vec<String> = [
        "p_volume_target",
        "p_ln_aspect_yx",
        "p_ln_aspect_zx",
        "p_load_x",
        "p_load_y",
        "p_load_z",
        "p_load_dir_x",
        "p_load_dir_y",
        "p_load_dir_z",
        "p_support_x",
        "p_support_y",
        "p_support_z",
        "p_support_extent_x",
        "p_support_extent_y",
        "p_support_extent_z",
        "p_supports",
        "p_loads",
        "p_ln_peak_force_n",
        "p_three_d",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.extend(PROCESSES.iter().map(|p| format!("p_process_{p}")));
    v
}

/// Where the supports and loads sit, in design-space units (0..1 per axis).
pub fn problem_values(p: &Problem) -> Vec<f64> {
    let size = p.size();
    let norm01 = |c: [f64; 3]| [0, 1, 2].map(|a| (c[a] - p.min[a]) / size[a]);
    let mut lc = [0.0; 3];
    let mut wsum = 0.0;
    let mut dir = [0.0; 3];
    for l in &p.loads {
        let w = norm(l.force_n).max(1e-12);
        let c = norm01(l.region.center());
        for a in 0..3 {
            lc[a] += w * c[a];
            dir[a] += l.force_n[a];
        }
        wsum += w;
    }
    for v in &mut lc {
        *v /= wsum.max(1e-300);
    }
    let dn = norm(dir);
    if dn > 0.0 {
        dir.iter_mut().for_each(|v| *v /= dn);
    }
    let mut sc = [0.0; 3];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for s in &p.supports {
        let c = norm01(s.region.center());
        let (a0, a1) = (norm01(s.region.min), norm01(s.region.max));
        for a in 0..3 {
            sc[a] += c[a] / p.supports.len() as f64;
            lo[a] = lo[a].min(a0[a].min(a1[a]));
            hi[a] = hi[a].max(a0[a].max(a1[a]));
        }
    }
    let mut v = vec![
        p.volume_target,
        (size[1] / size[0]).ln(),
        (size[2] / size[0]).ln(),
        lc[0],
        lc[1],
        lc[2],
        dir[0],
        dir[1],
        dir[2],
        sc[0],
        sc[1],
        sc[2],
        hi[0] - lo[0],
        hi[1] - lo[1],
        hi[2] - lo[2],
        p.supports.len() as f64,
        p.loads.len() as f64,
        ln(p.peak_force()),
        (p.grid().dims[2] > 1) as u8 as f64,
    ];
    let mut proc = [0.0; 4];
    proc[process_index(&p.process)] = 1.0;
    v.extend(proc);
    v
}
