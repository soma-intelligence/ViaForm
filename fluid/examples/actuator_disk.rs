//! Actuator disk cross-check of a propeller's hover loads in the LBM solver.
//!
//! `cargo run --release -p viaform-fluid --example actuator_disk [results.json] [d=24]
//! [steps=40000] [out=docs/generative/prop5] [vi=0.04] [tau=0.53]`
//!
//! Reads `chosen.hover_loads` (radius `r`, thrust per unit span `dt` in N/m and torque per unit
//! span `dq` in N m/m, one blade, at the BEMT stations) and `chosen.geometry` (blade count,
//! diameter, hub radius) from a prop5 `results.json`, spreads the rotor's thrust and torque as a
//! per-cell body force on a disk of voxels and runs to a steady slipstream. The comparison is
//! made in ratios, so only the reporting depends on the physical scaling:
//! - far-wake velocity against momentum theory `w = sqrt(2 T / (rho A))` (Glauert; Leishman,
//!   Principles of Helicopter Aerodynamics, 2006, ch. 2),
//! - slipstream contraction `r_w / R` against `1 / sqrt(2)` (same source),
//! - mean axial velocity over the disk against the BEMT annulus momentum mean from the same
//!   loads, `v(r) = sqrt(B dt / (4 pi rho r))` averaged over the disk area,
//! - and the axial momentum balance (momentum and pressure flux between two planes against the
//!   applied thrust), a pure conservation check of the forcing.
//!
//! Set-up: a disk one cell thick of diameter `d` cells (24 by default), the loads of each BEMT
//! annulus spread uniformly over its area (8 x 8 samples per cell), then regularised with a
//! Gaussian of 1.5 cells, `exp(-(s / eps)^2)` per axis, the projection used by actuator line
//! models (Sorensen and Shen 2002). Domain `4D x 4D x 8D`, rotor axis z, disk 2D from the
//! upstream face, pressure outlets (density 1) on both z faces with a density sponge, free slip
//! on the four sides. The force ramps in over 1,000 steps (sin^2).
//!
//! Handedness: the disk's rotation sense is +z with the axis along +z, the mirror of the loft's
//! handedness (the loft spins the other way about its own axis). That flips only the sign of the
//! swirl; the compared quantities (axial velocity, contraction, momentum balance) are
//! axisymmetric and do not depend on it.
//!
//! Lattice scaling: `dx = R / (d / 2)`, the velocity scale is chosen so that the momentum theory
//! induced velocity `v_i = sqrt(T / (2 rho A))` maps to `vi` lattice units (0.04 by default, far
//! wake 0.08, Mach 0.14). The lattice viscosity is set by `tau` for stability, not by air: the
//! lattice Reynolds number is a few hundred where the real slipstream runs near 1e5.

use std::f64::consts::PI;
use std::time::Instant;

use serde_json::{Value, json};
use viaform_fluid::{Collision, Config, Face, Solver, Units};

const RHO: f64 = 1.225;
const MU: f64 = 1.81e-5;
const EPS: f64 = 1.5;
const SPONGE: usize = 12;

fn arg<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::args()
        .skip(1)
        .find_map(|a| a.strip_prefix(&format!("{key}=")).and_then(|v| v.parse().ok()))
        .unwrap_or(default)
}

struct Rotor {
    blades: usize,
    radius: f64,
    hub: f64,
    r: Vec<f64>,
    dt: Vec<f64>,
    dq: Vec<f64>,
    /// Annulus bounds of each station.
    lo: Vec<f64>,
    hi: Vec<f64>,
    thrust: f64,
    torque: f64,
    bemt_thrust: f64,
    bemt_torque: f64,
}

fn num(v: &Value, path: &[&str]) -> f64 {
    let mut x = v;
    for p in path {
        x = &x[*p];
    }
    x.as_f64()
        .unwrap_or_else(|| panic!("results.json: {} is not a number", path.join(".")))
}

fn list(v: &Value) -> Vec<f64> {
    v.as_array()
        .expect("hover_loads: arrays")
        .iter()
        .map(|x| x.as_f64().expect("hover_loads: numbers"))
        .collect()
}

/// Loads and annuli. The stations of `prop::blade::Blade::stations` sit at the middle of the
/// bounds `Rh + sin(pi j / (2 n)) (R - Rh)`; the bounds are rebuilt from that law and checked
/// against the stored radii, else they fall back to midpoints between the stations.
fn rotor(v: &Value) -> Rotor {
    let c = &v["chosen"];
    let hl = &c["hover_loads"];
    let (r, dt, dq) = (list(&hl["r"]), list(&hl["dt"]), list(&hl["dq"]));
    assert!(!r.is_empty() && r.len() == dt.len() && r.len() == dq.len(), "hover_loads lengths");
    let blades = c["geometry"]["blades"].as_u64().expect("geometry.blades") as usize;
    let radius = 0.5 * num(c, &["geometry", "diameter_m"]);
    let hub = num(c, &["geometry", "hub_radius_m"]);
    let n = r.len();
    let span = radius - hub;
    let b = |j: usize| hub + (0.5 * PI * j as f64 / n as f64).sin() * span;
    let mut lo: Vec<f64> = (0..n).map(b).collect();
    let mut hi: Vec<f64> = (0..n).map(|i| b(i + 1)).collect();
    let fits = (0..n).all(|i| (0.5 * (lo[i] + hi[i]) - r[i]).abs() < 1e-9 * radius);
    if !fits {
        eprintln!("station law does not match the stored radii: midpoint annuli");
        for i in 0..n {
            lo[i] = if i == 0 { hub } else { 0.5 * (r[i - 1] + r[i]) };
            hi[i] = if i + 1 == n { radius } else { 0.5 * (r[i] + r[i + 1]) };
        }
    }
    let bf = blades as f64;
    let thrust = bf * (0..n).map(|i| dt[i] * (hi[i] - lo[i])).sum::<f64>();
    let torque = bf * (0..n).map(|i| dq[i] * (hi[i] - lo[i])).sum::<f64>();
    Rotor {
        blades,
        radius,
        hub,
        r,
        dt,
        dq,
        lo,
        hi,
        thrust,
        torque,
        bemt_thrust: c["hover"]["thrust_n"].as_f64().unwrap_or(f64::NAN),
        bemt_torque: c["hover"]["torque_nm"].as_f64().unwrap_or(f64::NAN),
    }
}

/// Mean induced velocity over the disk from annulus momentum theory on the same loads,
/// `dT = 4 pi r rho v^2 dr` per annulus, area weighted over pi R^2 (the hub carries none).
fn bemt_mean_induced(ro: &Rotor) -> f64 {
    let bf = ro.blades as f64;
    let mut s = 0.0;
    for i in 0..ro.r.len() {
        let v = (bf * ro.dt[i].max(0.0) / (4.0 * PI * RHO * ro.r[i])).sqrt();
        s += v * PI * (ro.hi[i] * ro.hi[i] - ro.lo[i] * ro.lo[i]);
    }
    s / (PI * ro.radius * ro.radius)
}

/// Disk plane force map in N per column (axial, tangential x, tangential y), before smoothing.
fn disk_map(ro: &Rotor, n: usize, dx: f64, c: f64) -> Vec<[f64; 3]> {
    let bf = ro.blades as f64;
    let ns = ro.r.len();
    // Pressure jump and torque per unit area of each annulus.
    let dp: Vec<f64> = (0..ns)
        .map(|i| bf * ro.dt[i] * (ro.hi[i] - ro.lo[i]) / (PI * (ro.hi[i].powi(2) - ro.lo[i].powi(2))))
        .collect();
    let tq: Vec<f64> = (0..ns)
        .map(|i| bf * ro.dq[i] * (ro.hi[i] - ro.lo[i]) / (PI * (ro.hi[i].powi(2) - ro.lo[i].powi(2))))
        .collect();
    let sub = 8;
    let da = (dx / sub as f64).powi(2);
    let mut map = vec![[0.0; 3]; n * n];
    for y in 0..n {
        for x in 0..n {
            let mut acc = [0.0; 3];
            for j in 0..sub {
                for i in 0..sub {
                    let px = (x as f64 - 0.5 + (i as f64 + 0.5) / sub as f64 - c) * dx;
                    let py = (y as f64 - 0.5 + (j as f64 + 0.5) / sub as f64 - c) * dx;
                    let r = (px * px + py * py).sqrt();
                    if r < ro.lo[0] || r >= ro.hi[ns - 1] {
                        continue;
                    }
                    let k = ro.hi.partition_point(|h| *h <= r).min(ns - 1);
                    acc[0] += dp[k] * da;
                    // Tangential force (rotation sense +z): torque per area / r along e_theta.
                    let ft = tq[k] * da / r;
                    acc[1] += -ft * py / r;
                    acc[2] += ft * px / r;
                }
            }
            map[y * n + x] = acc;
        }
    }
    map
}

fn gauss_weights() -> Vec<f64> {
    let w: Vec<f64> = (-4..=4).map(|k: i32| (-(k as f64 / EPS).powi(2)).exp()).collect();
    let s: f64 = w.iter().sum();
    w.into_iter().map(|v| v / s).collect()
}

/// Spreads the disk map (one cell thick at plane `zd`) with the separable Gaussian.
fn spread(map: &[[f64; 3]], n: usize, dims: [usize; 3], zd: usize) -> Vec<[f64; 3]> {
    let w = gauss_weights();
    let blur = |src: &[[f64; 3]], along_x: bool| {
        let mut out = vec![[0.0; 3]; n * n];
        for y in 0..n {
            for x in 0..n {
                let mut a = [0.0; 3];
                for (k, wk) in w.iter().enumerate() {
                    let o = k as isize - 4;
                    let (sx, sy) = if along_x { (x as isize + o, y as isize) } else { (x as isize, y as isize + o) };
                    if sx < 0 || sy < 0 || sx >= n as isize || sy >= n as isize {
                        continue;
                    }
                    let v = src[sy as usize * n + sx as usize];
                    for c in 0..3 {
                        a[c] += wk * v[c];
                    }
                }
                out[y * n + x] = a;
            }
        }
        out
    };
    let plane = blur(&blur(map, true), false);
    let [nx, ny, nz] = dims;
    let mut field = vec![[0.0; 3]; nx * ny * nz];
    for (k, wk) in w.iter().enumerate() {
        let z = zd + k - 4;
        for y in 0..ny {
            for x in 0..nx {
                let v = plane[y * n + x];
                field[(z * ny + y) * nx + x] = [wk * v[1], wk * v[2], wk * v[0]];
            }
        }
    }
    field
}

/// Everything measured at one check, lattice units.
#[derive(Clone, Copy, Default, Debug)]
struct Sample {
    step: u64,
    /// Mean axial velocity over the disk cells (centre within R) at the disk plane.
    disk_mean: f64,
    /// Mass flux through the disk cells.
    disk_flux: f64,
    /// Flux-weighted axial velocity `sum u^2 / sum u` inside the slipstream, primary plane.
    far_w: f64,
    /// Area-equivalent slipstream radius over R at the primary plane.
    far_contraction: f64,
    /// Plane (z) of the vena contracta: the smallest slipstream radius downstream.
    far_z: usize,
    /// Same at the fixed plane 4R downstream.
    w_4r: f64,
    contraction_4r: f64,
    /// Momentum plus pressure flux difference between the downstream and upstream planes.
    momentum_thrust: f64,
    /// Axial momentum between the two planes (for the unsteady term of the balance).
    box_momentum: f64,
    /// Mean axial velocity over the whole upstream plane: the net flow the disk drives
    /// through the slip-walled box (zero for a rotor in open air).
    throughflow: f64,
    /// Largest velocity anywhere.
    umax: f64,
}

/// Slipstream at plane z: cells sorted by radius, the tube is the smallest set of central cells
/// that carries the disk's mass flux. Returns (area-equivalent radius, flux-weighted u, mean
/// swirl speed inside, centreline u).
fn radial_order(n: usize, c: f64) -> Vec<(f64, usize, usize)> {
    let mut cells: Vec<(f64, usize, usize)> = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n {
            let r = ((x as f64 - c).powi(2) + (y as f64 - c).powi(2)).sqrt();
            cells.push((r, x, y));
        }
    }
    cells.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)).then(a.1.cmp(&b.1)));
    cells
}

fn slipstream(
    s: &Solver,
    cells: &[(f64, usize, usize)],
    z: usize,
    c: f64,
    flux: f64,
) -> (f64, f64, f64, f64) {
    let (mut m, mut mu2, mut sw) = (0.0, 0.0, 0.0);
    let mut area = 0.0;
    for (r, x, y) in cells {
        let rho = s.density(*x, *y, z);
        let u = s.velocity(*x, *y, z);
        let f = rho * u[2];
        if m + f >= flux && f > 0.0 {
            // Fraction of this cell needed to reach the flux.
            let t = (flux - m) / f;
            area += t;
            mu2 += t * f * u[2];
            m = flux;
            if *r > 0.0 {
                sw += t * (-(u[0]) * (*y as f64 - c) + u[1] * (*x as f64 - c)).abs() / r;
            }
            break;
        }
        m += f;
        mu2 += f * u[2];
        area += 1.0;
        if *r > 0.0 {
            sw += (-(u[0]) * (*y as f64 - c) + u[1] * (*x as f64 - c)).abs() / r;
        }
    }
    let centre = s.sample([c, c, z as f64])[3];
    ((area / PI).sqrt(), mu2 / m.max(1e-300), sw / area.max(1e-300), centre)
}

fn momentum_flux(s: &Solver, z: usize) -> f64 {
    let [nx, ny, _] = s.dims();
    let mut j = 0.0;
    for y in 0..ny {
        for x in 0..nx {
            let rho = s.density(x, y, z);
            let u = s.velocity(x, y, z)[2];
            j += rho * u * u + rho / 3.0;
        }
    }
    j
}

struct Planes {
    zd: usize,
    z4r: usize,
    scan: std::ops::RangeInclusive<usize>,
    zup: usize,
    zdown: usize,
}

fn measure(s: &Solver, cells: &[(f64, usize, usize)], c: f64, rl: f64, pl: &Planes) -> Sample {
    let [nx, ny, _] = s.dims();
    let zd = pl.zd;
    let (mut sum, mut flux, mut cnt) = (0.0, 0.0, 0usize);
    for y in 0..ny {
        for x in 0..nx {
            let r = ((x as f64 - c).powi(2) + (y as f64 - c).powi(2)).sqrt();
            if r < rl {
                let u = s.velocity(x, y, zd)[2];
                sum += u;
                flux += s.density(x, y, zd) * u;
                cnt += 1;
            }
        }
    }
    let req = (cnt as f64 / PI).sqrt();
    // Vena contracta: the plane of smallest stream tube radius downstream of the disk.
    let (mut far_z, mut best) = (pl.zd, (f64::MAX, 0.0));
    for z in pl.scan.clone() {
        let (rw, w, _, _) = slipstream(s, cells, z, c, flux);
        if rw < best.0 {
            best = (rw, w);
            far_z = z;
        }
    }
    let (r4, w4, _, _) = slipstream(s, cells, pl.z4r, c, flux);
    let (mut p, mut tf) = (0.0, 0.0);
    for z in pl.zup + 1..pl.zdown {
        for y in 0..ny {
            for x in 0..nx {
                p += s.density(x, y, z) * s.velocity(x, y, z)[2];
            }
        }
    }
    for y in 0..ny {
        for x in 0..nx {
            tf += s.velocity(x, y, pl.zup)[2];
        }
    }
    Sample {
        step: s.steps(),
        disk_mean: sum / cnt as f64,
        disk_flux: flux,
        far_w: best.1,
        far_contraction: best.0 / req,
        far_z,
        w_4r: w4,
        contraction_4r: r4 / req,
        momentum_thrust: momentum_flux(s, pl.zdown) - momentum_flux(s, pl.zup),
        box_momentum: p,
        throughflow: tf / (nx * ny) as f64,
        umax: s.max_velocity(),
    }
}

fn main() {
    let input = std::env::args()
        .skip(1)
        .find(|a| !a.contains('='))
        .unwrap_or_else(|| "docs/generative/prop5/results.json".into());
    let out_dir = arg("out", "docs/generative/prop5".to_string());
    let d: usize = arg("d", 24);
    let max_steps: u64 = arg("steps", 40_000);
    let vi_lat: f64 = arg("vi", 0.04);
    let tau: f64 = arg("tau", 0.51);
    let check: u64 = arg("check", 250);
    let window: u64 = arg("window", 4000);
    let tol: f64 = arg("tol", 2e-3);
    let ramp: u64 = 1000;

    let text = std::fs::read_to_string(&input).unwrap_or_else(|e| panic!("{input}: {e}"));
    let v: Value = serde_json::from_str(&text).expect("results.json parses");
    let complete = v["run"]["complete"].as_bool().unwrap_or(false);
    let mode = v["run"]["mode"].as_str().unwrap_or("?").to_string();
    let ro = rotor(&v);
    let area = PI * ro.radius * ro.radius;
    let vi_phys = (ro.thrust / (2.0 * RHO * area)).sqrt();
    let w_mom_phys = 2.0 * vi_phys;
    let vb_phys = bemt_mean_induced(&ro);
    println!(
        "input {input} (mode {mode}, complete {complete}): B {}, D {:.2} mm, hub {:.2} mm, {} stations",
        ro.blades,
        2e3 * ro.radius,
        1e3 * ro.hub,
        ro.r.len()
    );
    println!(
        "loads: T {:.4} N (BEMT {:.4}), Q {:.5} N m (BEMT {:.5}); v_i {:.3} m/s, far wake {:.3} m/s, BEMT mean {:.3} m/s",
        ro.thrust, ro.bemt_thrust, ro.torque, ro.bemt_torque, vi_phys, w_mom_phys, vb_phys
    );

    // Lattice and scaling.
    let rl = 0.5 * d as f64;
    let dx = ro.radius / rl;
    let us = vi_phys / vi_lat; // m/s per lattice velocity unit
    let units = Units::new(dx, dx / us, RHO).expect("units");
    let n = 4 * d;
    let dims = [n, n, 8 * d];
    let zd = 2 * d;
    let c = 0.5 * (n as f64 - 1.0);
    let z4r = zd + 2 * d; // fixed plane 4R downstream, reported next to the vena contracta
    let zup = SPONGE + 4;
    let zdown = dims[2] - SPONGE - 5;
    let stations: Vec<f64> = [0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 10.0]
        .into_iter()
        .filter(|k| zd as f64 + k * rl < zdown as f64)
        .collect();

    let mut map = disk_map(&ro, n, dx, c);
    let sum_t: f64 = map.iter().map(|m| m[0]).sum();
    let mut sum_q = 0.0;
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f64 - c) * dx, (y as f64 - c) * dx);
            sum_q += px * map[y * n + x][2] - py * map[y * n + x][1];
        }
    }
    let (kt, kq) = (ro.thrust / sum_t, ro.torque / sum_q);
    for m in map.iter_mut() {
        m[0] *= kt;
        m[1] *= kq;
        m[2] *= kq;
    }
    let mut field = spread(&map, n, dims, zd);
    for f in field.iter_mut() {
        *f = f.map(|v| units.force_to_lattice(v));
    }
    let t_lat: f64 = field.iter().map(|f| f[2]).sum();
    let t_mom_lat = 2.0 * PI * rl * rl * vi_lat * vi_lat;
    let w_mom_lat = 2.0 * vi_lat;
    let vb_lat = vb_phys / us;
    println!(
        "grid {dims:?}, dx {:.4} mm, dt {:.3e} s, U {:.2} m/s per lattice unit; T_lattice {t_lat:.5} (momentum {t_mom_lat:.5}); discretisation factors T {kt:.5}, Q {kq:.5}",
        dx * 1e3,
        units.dt,
        us
    );

    let nu_lat = (tau - 0.5) / 3.0;
    let cfg = Config {
        dims,
        tau,
        collision: Collision::Regularized,
        smagorinsky: Some(0.14),
        body_force: [0.0; 3],
        faces: [
            Face::Slip,
            Face::Slip,
            Face::Slip,
            Face::Slip,
            Face::Pressure { density: 1.0 },
            Face::Pressure { density: 1.0 },
        ],
    };
    let mut s = Solver::new(cfg).expect("solver");
    s.set_sponge(SPONGE, 0.1);

    let t0 = Instant::now();
    // At least four passages of the far-wake speed through the box before convergence counts,
    // so the start-up vortex ring has left.
    let min_steps = ramp + window + (4.0 * dims[2] as f64 / w_mom_lat) as u64;
    let cells = radial_order(n, c);
    let pl = Planes {
        zd,
        z4r,
        scan: zd + d / 4..=zd + 2 * d,
        zup,
        zdown,
    };
    let mut hist: Vec<Sample> = Vec::new();
    // Full momentum balance per check: flux difference plus the growth of the momentum held
    // between the planes, (dJ + dP/dt) / T.
    let mut balance: Vec<f64> = Vec::new();
    let mut converged = false;
    let mut measure_val = f64::NAN;
    while s.steps() < max_steps {
        for _ in 0..check {
            let t = s.steps();
            if t <= ramp {
                let a = (0.5 * PI * t as f64 / ramp as f64).sin().powi(2);
                s.set_force_field(field.iter().map(|f| f.map(|v| v * a)).collect());
            }
            s.step();
        }
        let m = measure(&s, &cells, c, rl, &pl);
        let dpdt = hist
            .last()
            .map(|p: &Sample| (m.box_momentum - p.box_momentum) / (m.step - p.step) as f64)
            .unwrap_or(0.0);
        balance.push((m.momentum_thrust + dpdt) / t_lat);
        if !m.umax.is_finite() || m.umax > 0.4 {
            panic!("diverged at step {}: umax {}", s.steps(), m.umax);
        }
        hist.push(m);
        let k = (window / check) as usize;
        if hist.len() > k && s.steps() >= min_steps {
            let last = &hist[hist.len() - 1 - k..];
            let (lo, hi) = last
                .iter()
                .fold((f64::MAX, f64::MIN), |a, x| (a.0.min(x.far_w), a.1.max(x.far_w)));
            let mean = last.iter().map(|x| x.far_w).sum::<f64>() / last.len() as f64;
            measure_val = (hi - lo) / mean;
            if measure_val < tol {
                converged = true;
            }
        }
        eprintln!(
            "step {:6} {:7.0} s  disk {:.5}  far_w {:.5} at z {}  contr {:.4}  4R {:.5} {:.4}  dJ/T {:.4}  bal {:.4}  thru {:.5}  umax {:.4}  change {:.2e}",
            m.step,
            t0.elapsed().as_secs_f64(),
            m.disk_mean,
            m.far_w,
            m.far_z,
            m.far_contraction,
            m.w_4r,
            m.contraction_4r,
            m.momentum_thrust / t_lat,
            balance[balance.len() - 1],
            m.throughflow,
            m.umax,
            measure_val
        );
        if converged {
            break;
        }
    }
    let wall = t0.elapsed().as_secs_f64();
    // Final numbers: mean of the samples in the last window (the history is steady when
    // converged; otherwise the mean over the window is reported with its spread).
    let k = ((window / check) as usize + 1).min(hist.len());
    let last = &hist[hist.len() - k..];
    let avg = |f: &dyn Fn(&Sample) -> f64| last.iter().map(f).sum::<f64>() / last.len() as f64;
    let disk_mean = avg(&|x| x.disk_mean);
    let far_w = avg(&|x| x.far_w);
    let contraction = avg(&|x| x.far_contraction);
    let t_cfd = avg(&|x| x.momentum_thrust);
    let flux = avg(&|x| x.disk_flux);
    let w4 = avg(&|x| x.w_4r);
    let c4 = avg(&|x| x.contraction_4r);
    let thru = avg(&|x| x.throughflow);
    let far_z = last[last.len() - 1].far_z;
    let bal = balance[balance.len() - k..].iter().sum::<f64>() / k as f64;
    let umax = last.iter().map(|x| x.umax).fold(0.0, f64::max);

    // Axial table at the final state.
    let mut table = Vec::new();
    println!("| z/R | r_w/R | w flux-weighted / w_mom | centreline / w_mom | mean swirl / w_mom |");
    let mut req = 0usize;
    for y in 0..n {
        for x in 0..n {
            if ((x as f64 - c).powi(2) + (y as f64 - c).powi(2)).sqrt() < rl {
                req += 1;
            }
        }
    }
    let req = (req as f64 / PI).sqrt();
    for kz in &stations {
        let z = (zd as f64 + kz * rl).round() as usize;
        let (rw, w, sw, cl) = slipstream(&s, &cells, z, c, flux);
        println!(
            "| {kz} | {:.4} | {:.4} | {:.4} | {:.4} |",
            rw / req,
            w / w_mom_lat,
            cl / w_mom_lat,
            sw / w_mom_lat
        );
        table.push(json!({
            "z_over_r": kz,
            "contraction": rw / req,
            "w_flux_weighted_over_momentum": w / w_mom_lat,
            "centreline_over_momentum": cl / w_mom_lat,
            "mean_swirl_over_momentum": sw / w_mom_lat,
        }));
    }

    let r_far = far_w / w_mom_lat;
    let r_con = contraction * 2f64.sqrt();
    let r_disk = disk_mean / vb_lat;
    let r_disk_mom = disk_mean / vi_lat;
    let r_mom = t_cfd / t_lat;
    let far_z_r = (far_z - zd) as f64 / rl;
    let nu_air = MU / RHO;
    let re_phys = w_mom_phys * 2.0 * ro.radius / nu_air;
    let re_lat = w_mom_lat * d as f64 / nu_lat;
    let thin = (hist.len() / 40).max(1);
    let history: Vec<Value> = hist
        .iter()
        .enumerate()
        .filter(|(i, _)| i % thin == 0 || *i + 1 == hist.len())
        .map(|(_, h)| json!({"step": h.step, "far_w_over_momentum": h.far_w / w_mom_lat, "disk_mean_over_bemt": h.disk_mean / vb_lat, "contraction": h.far_contraction}))
        .collect();
    println!(
        "far wake {r_far:.4} of momentum at z/R {far_z_r:.2}, contraction {contraction:.4} ({r_con:.4} of 1/sqrt 2), at 4R {:.4} and {c4:.4}, disk mean {r_disk:.4} of BEMT ({r_disk_mom:.4} of v_i), flux balance {r_mom:.4}, full balance {bal:.4}, throughflow {:.4} of v_i, {} steps, converged {converged} (change {measure_val:.2e}), {wall:.0} s",
        w4 / w_mom_lat,
        thru / vi_lat,
        s.steps()
    );

    let out = json!({
        "source": input,
        "source_mode": mode,
        "source_complete": complete,
        "method": "actuator disk in viaform-fluid (D3Q19, regularized collision, Smagorinsky 0.14, per-cell Guo forcing)",
        "swirl_included": true,
        "rotor": {
            "blades": ro.blades,
            "diameter_m": 2.0 * ro.radius,
            "hub_radius_m": ro.hub,
            "stations": ro.r.len(),
            "thrust_n_from_loads": ro.thrust,
            "torque_nm_from_loads": ro.torque,
            "thrust_n_bemt": ro.bemt_thrust,
            "torque_nm_bemt": ro.bemt_torque,
        },
        "comparison": {
            "far_wake_over_momentum": r_far,
            "far_wake_plane_z_over_r": far_z_r,
            "far_wake_definition": "vena contracta: the downstream plane (scanned from R/2 to 4R) where the stream tube carrying the disk mass flux is narrowest; velocity flux-weighted, sum(rho u^2) / sum(rho u) inside that tube; radius area-equivalent",
            "far_wake_4r_over_momentum": w4 / w_mom_lat,
            "contraction_4r": c4,
            "contraction_4r_over_inv_sqrt2": c4 * 2f64.sqrt(),
            "momentum_far_wake_lattice": w_mom_lat,
            "far_wake_lattice": far_w,
            "far_wake_m_s": units.velocity_to_physical(far_w),
            "momentum_far_wake_m_s": w_mom_phys,
            "contraction": contraction,
            "contraction_over_inv_sqrt2": r_con,
            "disk_mean_over_bemt": r_disk,
            "disk_mean_over_momentum_vi": r_disk_mom,
            "disk_mean_m_s": units.velocity_to_physical(disk_mean),
            "bemt_mean_induced_m_s": vb_phys,
            "momentum_vi_m_s": vi_phys,
            "momentum_flux_thrust_ratio": r_mom,
            "momentum_balance_ratio": bal,
            "momentum_balance_definition": "(momentum and pressure flux out of the downstream plane minus in at the upstream plane, plus the rate of change of the axial momentum between them) / applied thrust",
            "box_throughflow_over_vi": thru / vi_lat,
            "axial_table": table,
        },
        "grid": {
            "dims": dims,
            "cells": dims[0] * dims[1] * dims[2],
            "disk_diameter_cells": d,
            "disk_plane_z": zd,
            "far_wake_plane_z": far_z,
            "plane_4r_z": z4r,
            "momentum_planes_z": [zup, zdown],
            "gaussian_eps_cells": EPS,
            "faces": "pressure outlets (density 1) on both z faces with a 12-cell density sponge, free slip on the four sides",
        },
        "run": {
            "steps": s.steps(),
            "step_cap": max_steps,
            "ramp_steps": ramp,
            "min_steps": min_steps,
            "check_every": check,
            "converged": converged,
            "convergence_measure": "(max - min) / mean of the far-wake velocity over the last window",
            "convergence_window_steps": window,
            "convergence_value": measure_val,
            "convergence_tolerance": tol,
            "wall_time_s": wall,
            "threads": rayon_threads(),
            "history": history,
        },
        "scaling": {
            "dx_m": dx,
            "dt_s": units.dt,
            "velocity_m_s_per_lattice": us,
            "force_n_per_lattice": units.force_to_physical(1.0),
            "vi_lattice": vi_lat,
            "max_velocity_lattice": umax,
            "max_mach_lattice": umax / (1.0f64 / 3.0).sqrt(),
            "tau": tau,
            "nu_lattice": nu_lat,
            "reynolds_lattice_far_wake_d": re_lat,
            "reynolds_physical_far_wake_d": re_phys,
            "thrust_lattice": t_lat,
            "discretisation_factor_thrust": kt,
            "discretisation_factor_torque": kq,
        },
    });
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let jpath = format!("{out_dir}/cfd.json");
    std::fs::write(&jpath, serde_json::to_string_pretty(&out).unwrap() + "\n").expect("write cfd.json");

    let conv = if converged {
        format!(
            "converged after {} steps: the far-wake velocity changed by {:.2} % over the last {window} steps",
            s.steps(),
            100.0 * measure_val
        )
    } else {
        format!(
            "stopped at the step cap of {} steps without reaching the tolerance: the slipstream velocity still moved by {:.2} % over the last {window} steps (tolerance {:.1} %), and the numbers are means over that window",
            s.steps(),
            100.0 * measure_val,
            100.0 * tol
        )
    };
    // Drift of the disk-plane ratio over the last half of the run: the window mean against the
    // sample halfway through, quoted as the uncertainty of that ratio (at least 0.01).
    let half = &hist[hist.len() / 2];
    let disk_drift = (disk_mean - half.disk_mean).abs() / disk_mean;
    let disk_pm = ((r_disk * disk_drift * 100.0).ceil() / 100.0).max(0.01);
    let conv = format!(
        "{conv}; the disk-plane ratio moved by {:.1} % over the last {} steps, so read it as {r_disk:.2} plus or minus {disk_pm:.2}",
        100.0 * disk_drift,
        s.steps() - half.step
    );
    let md = format!(
        "## CFD cross-check: actuator disk\n\n\
Source: `{input}` (mode {mode}{src_note}).\n\n\
Method. The chosen design's hover loads (thrust and torque per unit span at the {ns} BEMT stations, times {nb} blades, {thrust:.3} N and {torque:.4} N m) were spread as a body force on a disk of voxels in ViaForm's own lattice Boltzmann solver (`viaform-fluid`, D3Q19, regularized collision with Smagorinsky LES, Guo forcing per cell). The solver has no rotating geometry, so the rotor is an actuator disk: one cell thick, {d} cells across, regularised by a Gaussian of 1.5 cells. Domain 4D by 4D by 8D ({nx} by {ny} by {nz} cells), disk 2D from the upstream face, pressure outlets at both ends, free slip on the sides. The swirl from the torque is included, as a tangential force. Run with `cargo run --release -p viaform-fluid --example actuator_disk {input}`: {conv}, {steps_run} steps, {wall:.0} s wall time on a shared machine.\n\n\
Scaling. One cell is {dx_mm:.2} mm and one step {dt:.2e} s. The lattice velocity was chosen so that the momentum theory induced velocity ({vi_phys:.2} m/s) runs at {vi_lat} lattice units; the highest velocity in the box is {umax:.3} lattice units (Mach {mach:.2}). The comparison is in ratios, so the scaling only matters for the m/s values. The Reynolds number is not matched: about {re_lat:.0} on the disk diameter in the lattice against about {re_phys:.1e} for the real slipstream.\n\n\
Numbers. The far wake is read at the vena contracta, the downstream plane where the stream tube that carries the disk's mass flow is narrowest ({far_z_r:.2}R downstream here); the velocity is flux weighted inside that tube. Because that plane is picked as the narrowest one, it is not yet the far wake of momentum theory: the pressure there is still slightly below ambient, so even an inviscid jet would read a little under 1 at that plane. The 4R row brackets the result from the other side.\n\n\
| Check | Momentum theory or BEMT | Actuator disk | Ratio |\n\
|---|---|---|---|\n\
| Slipstream velocity at the vena contracta ({far_z_r:.2}R) | far-wake sqrt(2T / (rho A)) = {w_mom_phys:.2} m/s | {w_far_phys:.2} m/s | {r_far:.3} |\n\
| Slipstream contraction r_w / R | 1/sqrt(2) = 0.707 | {contraction:.3} | {r_con:.3} |\n\
| Same two, 4R downstream | {w_mom_phys:.2} m/s, 0.707 | {w4_phys:.2} m/s, {c4:.3} | {r_w4:.3}, {r_c4:.3} |\n\
| Mean axial velocity over the disk | BEMT annulus mean {vb_phys:.2} m/s | {disk_phys:.2} m/s | {r_disk:.3} |\n\
| Axial momentum balance (flux between two planes plus the change of momentum between them) | applied thrust | | {bal:.3} |\n\n\
Limits. This checks the induced flow and the momentum balance of the BEMT loads: that the thrust they add up to drives a slipstream of the speed and contraction momentum theory predicts, and that the BEMT inflow matches what the disk induces. It does not check the blade aerodynamics (section lift and drag, stall), the tip vortices or the noise, which an actuator disk cannot represent. The lattice Reynolds number is far below the real one, so the slipstream spreads and slows by viscosity faster than a real one would; past the vena contracta the velocity falls and the tube widens for that reason (see the 4R row). The Gaussian smoothing blurs the disk edge over about 1.5 of its {d} cells, which widens the tube. The slip-walled box is a short duct: the disk drives a net flow through it of {thru_pct:.0} % of the induced velocity, which a rotor in open air would not have, and which adds to the disk-plane velocity.\n",
        src_note = if complete { ", complete run" } else { ", not the complete full run" },
        ns = ro.r.len(),
        nb = ro.blades,
        thrust = ro.thrust,
        torque = ro.torque,
        nx = dims[0],
        ny = dims[1],
        nz = dims[2],
        steps_run = s.steps(),
        dx_mm = dx * 1e3,
        dt = units.dt,
        mach = umax / (1.0f64 / 3.0).sqrt(),
        w_far_phys = units.velocity_to_physical(far_w),
        w4_phys = units.velocity_to_physical(w4),
        r_w4 = w4 / w_mom_lat,
        r_c4 = c4 * 2f64.sqrt(),
        disk_phys = units.velocity_to_physical(disk_mean),
        thru_pct = 100.0 * thru / vi_lat,
    );
    let mpath = format!("{out_dir}/cfd.md");
    std::fs::write(&mpath, md).expect("write cfd.md");
    println!("wrote {jpath} and {mpath}");
}

fn rayon_threads() -> usize {
    std::env::var("RAYON_NUM_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1))
}
