//! GPU backend (feature `gpu`): the CPU validation cases rerun on [`GpuSolver`], and a direct
//! comparison with the CPU f64 solver on a 3D block with every boundary rule.
//!
//! `cargo test --release -p viaform-fluid --features gpu --test gpu -- --nocapture`

#![cfg(feature = "gpu")]

use std::sync::OnceLock;

use viaform_fluid::cases::{GHIA_U, GHIA_V};
use viaform_fluid::geometry::Shape;
use viaform_fluid::gpu::{GpuContext, GpuSolver};
use viaform_fluid::lattice::CS2;
use viaform_fluid::{Collision, Config, Face, Profile, Solver};

fn ctx() -> &'static GpuContext {
    static CTX: OnceLock<GpuContext> = OnceLock::new();
    CTX.get_or_init(|| {
        let c = GpuContext::new().expect("a GPU adapter (Metal on Apple)");
        println!("GPU: {}", c.adapter_name());
        c
    })
}

/// Trilinear sample of a macroscopic field, as [`Solver::sample`].
fn sample(mac: &[[f64; 4]], d: [usize; 3], p: [f64; 3]) -> [f64; 4] {
    let mut i0 = [0usize; 3];
    let mut t = [0.0; 3];
    for a in 0..3 {
        let v = p[a].clamp(0.0, (d[a] - 1) as f64);
        let fl = v.floor().min((d[a].max(2) - 2) as f64).max(0.0);
        i0[a] = fl as usize;
        t[a] = if d[a] == 1 { 0.0 } else { v - fl };
    }
    let mut out = [0.0; 4];
    for corner in 0..8 {
        let mut w = 1.0;
        let mut c = [0usize; 3];
        for a in 0..3 {
            let hi = corner >> a & 1 == 1;
            c[a] = if hi { (i0[a] + 1).min(d[a] - 1) } else { i0[a] };
            w *= if hi { t[a] } else { 1.0 - t[a] };
        }
        if w == 0.0 {
            continue;
        }
        let m = mac[(c[2] * d[1] + c[1]) * d[0] + c[0]];
        for k in 0..4 {
            out[k] += w * m[k];
        }
    }
    out
}

/// Body-force Poiseuille at `h` cells, the same set-up as `tests/analytic.rs`, run on the GPU and
/// on the CPU for the same number of steps. Returns the L2 relative errors against the parabola
/// (GPU, CPU) and the L2 relative difference between the two profiles.
fn poiseuille(h: usize, collision: Collision) -> (f64, f64, f64) {
    let tau = 0.8;
    let nu = (tau - 0.5) / 3.0;
    let hf = h as f64;
    let umax = 0.01;
    let g = 8.0 * nu * umax / (hf * hf);
    let wall = Face::Wall { velocity: [0.0; 3] };
    let cfg = Config {
        dims: [1, h, 1],
        tau,
        collision,
        smagorinsky: None,
        body_force: [g, 0.0, 0.0],
        faces: [
            Face::Periodic,
            Face::Periodic,
            wall,
            wall,
            Face::Periodic,
            Face::Periodic,
        ],
    };
    // e^-40 of the slowest mode: 40 h^2 / (nu pi^2) steps.
    let steps = (40.0 * hf * hf / (nu * 9.87)) as u64;
    let mut s = GpuSolver::with_context(ctx(), cfg.clone()).unwrap();
    s.run(steps);
    let m = s.macroscopic().unwrap();
    let mut cpu = Solver::new(cfg).unwrap();
    cpu.run(steps);
    let (mut eg, mut ec, mut d, mut n) = (0.0, 0.0, 0.0, 0.0);
    for (y, my) in m.iter().enumerate() {
        let sy = y as f64 + 0.5;
        let ua = g / (2.0 * nu) * sy * (hf - sy);
        let (u, uc) = (my[1], cpu.velocity(0, y, 0)[0]);
        eg += (u - ua) * (u - ua);
        ec += (uc - ua) * (uc - ua);
        d += (u - uc) * (u - uc);
        n += ua * ua;
    }
    ((eg / n).sqrt(), (ec / n).sqrt(), (d / n).sqrt())
}

#[test]
fn gpu_poiseuille_second_order() {
    // f32 stagnation: the iteration stops moving once the slowest mode's correction per step
    // (its decay rate nu pi^2 / h^2 times the remaining error) falls under half an f32 ulp of the
    // populations, so the steady state sits about ulp / (2 rate) from the f64 one. Measured
    // L2 GPU vs CPU: 1.5e-6, 1.9e-5, 8e-5 at h = 8, 16, 32 (times 4 per doubling, as h^2). At
    // h = 32 that is a quarter of the discretisation error, so second order is asserted from
    // 8 to 16 and the f32 floor against the CPU at every h.
    for col in [Collision::Bgk, Collision::Regularized] {
        let r: Vec<(f64, f64, f64)> = [8, 16, 32].iter().map(|&h| poiseuille(h, col)).collect();
        let e: Vec<f64> = r.iter().map(|v| v.0).collect();
        let o1 = (e[0] / e[1]).log2();
        let o2 = (e[1] / e[2]).log2();
        let o = (e[0] / e[2]).log2() / 2.0;
        println!(
            "GPU {col:?} Poiseuille L2 errors {e:?} (CPU {:?}), orders {o1:.3} {o2:.3}, 8 to 32 {o:.3}, GPU vs CPU {:?}",
            r.iter().map(|v| v.1).collect::<Vec<_>>(),
            r.iter().map(|v| v.2).collect::<Vec<_>>()
        );
        assert!(e[2] < 2e-3, "error at h=32: {}", e[2]);
        assert!(o1 > 1.95, "order 8 to 16: {o1}");
        for v in &r {
            assert!(v.2 < 2e-4, "GPU vs CPU {}", v.2);
        }
    }
}

fn taylor_green(n: usize, tau: f64, collision: Collision) -> f64 {
    let u0 = 0.02;
    let k = 2.0 * std::f64::consts::PI / n as f64;
    let mut s = GpuSolver::with_context(
        ctx(),
        Config {
            collision,
            ..Config::periodic([n, 1, n], tau)
        },
    )
    .unwrap();
    s.init(|x, _, z| {
        let (x, z) = (x as f64 * k, z as f64 * k);
        let p = u0 * u0 / 4.0 * ((2.0 * x).cos() + (2.0 * z).cos());
        (
            1.0 + 3.0 * p,
            [u0 * x.sin() * z.cos(), 0.0, -u0 * x.cos() * z.sin()],
        )
    });
    let energy = |s: &GpuSolver| {
        s.macroscopic()
            .unwrap()
            .iter()
            .map(|m| m[1] * m[1] + m[2] * m[2] + m[3] * m[3])
            .sum::<f64>()
    };
    s.run(100);
    let e0 = energy(&s);
    let t = 600;
    s.run(t);
    let e1 = energy(&s);
    let nu = -(e1 / e0).ln() / (4.0 * k * k * t as f64);
    nu / s.viscosity() - 1.0
}

#[test]
fn gpu_taylor_green_viscosity() {
    for (tau, col) in [
        (0.8, Collision::Bgk),
        (0.8, Collision::Regularized),
        (0.56, Collision::Regularized),
    ] {
        let e = taylor_green(64, tau, col);
        println!(
            "GPU Taylor-Green N=64 tau={tau} {col:?}: viscosity error {:.4} %",
            e * 100.0
        );
        assert!(e.abs() < 5e-3, "{e}");
    }
}

#[test]
fn gpu_lid_driven_cavity_re100_matches_ghia() {
    // Same set-up and tolerance as `cases::cavity` and `tests/benchmarks.rs`.
    let (n, re, u_lid) = (64usize, 100.0, 0.1);
    let tau = 3.0 * u_lid * n as f64 / re + 0.5;
    let wall = Face::Wall { velocity: [0.0; 3] };
    let cfg = Config {
        dims: [n, 1, n],
        tau,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [0.0; 3],
        faces: [
            wall,
            wall,
            Face::Periodic,
            Face::Periodic,
            wall,
            Face::Wall {
                velocity: [u_lid, 0.0, 0.0],
            },
        ],
    };
    let mut s = GpuSolver::with_context(ctx(), cfg).unwrap();
    // The CPU stops at 1e-7; in f32 the velocity change between checks levels off at a few
    // 1e-7 (round-off), so the GPU stops at 1e-6.
    let tol = 1e-6;
    let (steps, converged) = s.run_to_steady(200_000, 1000, tol).unwrap();
    let m = s.macroscopic().unwrap();
    let d = [n, 1, n];
    let nf = n as f64;
    let mid = 0.5 * nf - 0.5;
    let (mut worst, mut sq, mut cnt) = (0.0f64, 0.0, 0.0);
    for &(y, r) in &GHIA_U[1..16] {
        let e = (sample(&m, d, [mid, 0.0, y * nf - 0.5])[1] / u_lid - r[0]).abs();
        worst = worst.max(e);
        sq += e * e;
        cnt += 1.0;
    }
    for &(x, r) in &GHIA_V[1..16] {
        let e = (sample(&m, d, [x * nf - 0.5, 0.0, mid])[3] / u_lid - r[0]).abs();
        worst = worst.max(e);
        sq += e * e;
        cnt += 1.0;
    }
    let rms = (sq / cnt).sqrt();
    println!(
        "GPU cavity Re 100, 64^2: {steps} steps, converged {converged}, max err {worst:.4}, rms {rms:.4}"
    );
    assert!(converged);
    assert!(worst < 0.02, "{worst}");
}

/// The CPU result of the same case (`tests/benchmarks.rs`, docs/fluid/ENGINE.md):
/// Schafer-Turek 2D-1, D = 10, interpolated bounce-back, peak inflow 0.02.
const CPU_CD_D10: f64 = 5.7360;

#[test]
fn gpu_cylinder_schafer_turek_2d1() {
    // Same set-up as `cases::schafer_turek_2d1(10, 0.02, Regularized, true, ..)`.
    let (d, u_max) = (10usize, 0.02);
    let df = d as f64;
    let nx = 22 * d;
    let nz = (4.1 * df).round() as usize;
    let u_mean = 2.0 / 3.0 * u_max;
    let nu = u_mean * df / 20.0;
    let wall = Face::Wall { velocity: [0.0; 3] };
    let cfg = Config {
        dims: [nx, 1, nz],
        tau: 3.0 * nu + 0.5,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [0.0; 3],
        faces: [
            Face::Velocity {
                velocity: [u_max, 0.0, 0.0],
                profile: Profile::Parabolic,
            },
            Face::Pressure { density: 1.0 },
            Face::Periodic,
            Face::Periodic,
            wall,
            wall,
        ],
    };
    let mut s = GpuSolver::with_context(ctx(), cfg).unwrap();
    let (cx, cz, r) = (2.0 * df, 2.0 * df, 0.5 * df);
    let inside = |i: usize, k: usize| {
        let (x, z) = (i as f64 + 0.5 - cx, k as f64 + 0.5 - cz);
        x * x + z * z <= r * r
    };
    for k in 0..nz {
        for i in 0..nx {
            if inside(i, k) {
                s.set_solid(i, 0, k, true);
            }
        }
    }
    let circle = Shape::Cylinder {
        center: [cx - 0.5, 0.0, cz - 0.5],
        axis: [0.0, 1.0, 0.0],
        radius: r,
        length: None,
    };
    s.set_wall_distance(|p, dir| circle.ray_hit(p, dir).filter(|t| *t <= 1.0));
    let h = nz as f64;
    s.init(|i, _, k| {
        if inside(i, k) {
            return (1.0, [0.0; 3]);
        }
        let sz = k as f64 + 0.5;
        (1.0, [u_max * 4.0 * sz * (h - sz) / (h * h), 0.0, 0.0])
    });
    // The CPU stops at 1e-7; in f32 the velocity change between checks levels off at a few
    // 1e-7 (round-off), so the GPU stops at 1e-6.
    let tol = 1e-6;
    let (steps, converged) = s.run_to_steady(400_000, 500, tol).unwrap();
    let mut f = [0.0; 3];
    let avg = 100;
    for _ in 0..avg {
        s.step();
        let g = s.force().unwrap();
        f[0] += g[0] / avg as f64;
        f[2] += g[2] / avg as f64;
    }
    let cd = 2.0 * f[0] / (u_mean * u_mean * df);
    let cl = 2.0 * f[2] / (u_mean * u_mean * df);
    let m = s.macroscopic().unwrap();
    let rho = |i: usize, k: usize| m[k * nx + i][0];
    let (i_f, i_b, k) = ((3 * d) / 2 - 1, (5 * d) / 2, 2 * d);
    let pf = 0.5 * (rho(i_f, k - 1) + rho(i_f, k));
    let pb = 0.5 * (rho(i_b, k - 1) + rho(i_b, k));
    let scale = 0.2 / u_mean;
    let dp = (pf - pb) * CS2 * scale * scale;
    println!(
        "GPU Schafer-Turek 2D-1, D = 10, interpolated: {steps} steps, converged {converged}, cD {cd:.4} (CPU {CPU_CD_D10}, {:+.3} %), cL {cl:.4}, dp {dp:.4}",
        (cd / CPU_CD_D10 - 1.0) * 100.0
    );
    assert!(converged);
    assert!(
        (cd / CPU_CD_D10 - 1.0).abs() < 2e-3,
        "cD {cd} vs CPU {CPU_CD_D10}"
    );
    assert!((cd / 5.58 - 1.0).abs() < 0.04, "cD {cd}");
    assert!(cl > 0.005 && cl < 0.02, "cL {cl}");
    assert!((dp / 0.1174 - 1.0).abs() < 0.03, "dp {dp}");
}

/// A 3D block with every rule at once: velocity inlet, pressure outlet with a sponge, slip
/// sides, periodic z, a sphere with Bouzidi links, a porous slab, LES and a body force (or a
/// per-cell force field), a moving wall instead of the slip on one side.
fn block(
    collision: Collision,
    field: bool,
    parabolic: bool,
) -> (Config, Vec<bool>, Vec<f64>, Vec<[f64; 3]>, Shape) {
    let dims = [40, 24, 18];
    let cfg = Config {
        dims,
        tau: 0.52,
        collision,
        smagorinsky: Some(0.14),
        body_force: [1e-6, 0.0, 2e-7],
        faces: [
            Face::Velocity {
                velocity: [0.05, 0.0, 0.0],
                profile: if parabolic {
                    Profile::Parabolic
                } else {
                    Profile::Uniform
                },
            },
            Face::Pressure { density: 1.0 },
            Face::Slip,
            Face::Wall {
                velocity: [0.02, 0.0, 0.01],
            },
            Face::Periodic,
            Face::Periodic,
        ],
    };
    let n = dims[0] * dims[1] * dims[2];
    let sphere = Shape::Sphere {
        center: [11.3, 11.6, 8.7],
        radius: 4.2,
    };
    let mut mask = vec![false; n];
    let mut ns = vec![0.0; n];
    let mut ff = vec![[0.0; 3]; n];
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let i = (z * dims[1] + y) * dims[0] + x;
                mask[i] = sphere.contains([x as f64, y as f64, z as f64]);
                if x == 24 && y > 4 && y < 18 {
                    ns[i] = 0.3;
                }
                if field && (28..30).contains(&x) {
                    ff[i] = [2e-5 * (y as f64 / 24.0), 1e-6, -3e-6];
                }
            }
        }
    }
    (cfg, mask, ns, ff, sphere)
}

fn max_diff(a: &[[f64; 4]], b: &[[f64; 4]]) -> (f64, f64, f64) {
    let umax = a
        .iter()
        .map(|m| (m[1] * m[1] + m[2] * m[2] + m[3] * m[3]).sqrt())
        .fold(0.0, f64::max);
    let (mut du, mut dr) = (0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        dr = dr.max((x[0] - y[0]).abs());
        for k in 1..4 {
            du = du.max((x[k] - y[k]).abs());
        }
    }
    (du / umax, dr, umax)
}

fn rel3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    d / n
}

#[test]
fn gpu_matches_cpu_on_a_3d_block() {
    let steps = 400;
    for (collision, field, parabolic) in [
        (Collision::Regularized, false, false),
        (Collision::Bgk, true, true),
    ] {
        let (cfg, mask, ns, ff, sphere) = block(collision, field, parabolic);
        let mut cpu = Solver::new(cfg.clone()).unwrap();
        let mut gpu = GpuSolver::with_context(ctx(), cfg).unwrap();
        cpu.set_solid_mask(&mask).unwrap();
        gpu.set_solid_mask(&mask).unwrap();
        let dist = |p: [f64; 3], d: [f64; 3]| sphere.ray_hit(p, d).filter(|t| *t <= 1.0);
        cpu.set_wall_distance(dist);
        gpu.set_wall_distance(dist);
        cpu.set_porosity(Some(ns.clone())).unwrap();
        gpu.set_porosity(Some(ns)).unwrap();
        if field {
            cpu.set_force_field(ff.clone());
            gpu.set_force_field(ff);
        }
        cpu.set_sponge(6, 0.05);
        gpu.set_sponge(6, 0.05);
        cpu.torque_center = [11.3, 11.6, 8.7];
        gpu.torque_center = cpu.torque_center;
        let init = |x: usize, _y: usize, z: usize| {
            (
                1.0 + 1e-4 * (z as f64 * 0.3).sin(),
                [0.03 + 1e-3 * (x as f64 * 0.2).cos(), 0.0, 0.0],
            )
        };
        cpu.init(init);
        gpu.init(init);
        cpu.run(steps);
        gpu.run(steps);
        let (du, dr, umax) = max_diff(cpu.macroscopic(), &gpu.macroscopic().unwrap());
        let (fc, fg) = (cpu.force(), gpu.force().unwrap());
        let (tc, tg) = (cpu.torque(), gpu.torque().unwrap());
        let (ef, et) = (rel3(fc, fg), rel3(tc, tg));
        let rc = cpu.relative_change();
        let rg = gpu.relative_change().unwrap();
        println!(
            "CPU vs GPU, {collision:?}, field {field}, parabolic {parabolic}, {steps} steps, {} boundary cells: max |du| / umax {du:.3e} (umax {umax:.4}), max |drho| {dr:.3e}, force {fc:?} vs {fg:?} rel {ef:.3e}, torque rel {et:.3e}, first relative_change {rc} {rg}",
            gpu.boundary_cells()
        );
        assert!(du < 1e-4, "velocity difference {du}");
        assert!(dr < 1e-5, "density difference {dr}");
        assert!(ef < 1e-3, "force difference {ef}");
        assert!(et < 1e-3, "torque difference {et}");

        // Hand-over: the GPU state back to the CPU layout, onto a fresh GPU solver, and on.
        let f = gpu.download_populations().unwrap();
        let mut worst = 0.0f64;
        for (a, b) in cpu.populations().iter().zip(&f) {
            worst = worst.max((a - b).abs());
        }
        println!("  populations max |f_cpu - f_gpu| {worst:.3e}");
        assert!(worst < 1e-5, "{worst}");
        let mut handed = GpuSolver::from_solver(ctx(), &cpu).unwrap();
        handed.set_wall_distance(dist);
        let (_, _, ns2, _, _) = block(collision, field, parabolic);
        handed.set_porosity(Some(ns2)).unwrap();
        handed.set_sponge(6, 0.05);
        cpu.run(50);
        handed.run(50);
        let (du2, dr2, _) = max_diff(cpu.macroscopic(), &handed.macroscopic().unwrap());
        println!("  after hand-over and 50 steps: max |du| / umax {du2:.3e}, max |drho| {dr2:.3e}");
        assert!(du2 < 1e-5 && dr2 < 1e-6, "{du2} {dr2}");
    }
}

#[test]
fn gpu_periodic_box_is_bitwise_repeatable() {
    let run = || {
        let mut s = GpuSolver::with_context(
            ctx(),
            Config {
                smagorinsky: Some(0.14),
                ..Config::periodic([32, 16, 16], 0.51)
            },
        )
        .unwrap();
        s.init(|x, y, z| {
            (
                1.0,
                [
                    0.05 * (y as f64 * 0.4).sin(),
                    0.01 * (z as f64 * 0.4).cos(),
                    0.02 * (x as f64 * 0.2).sin(),
                ],
            )
        });
        s.run(100);
        s.download_populations()
            .unwrap()
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<u64>>()
    };
    assert!(run() == run(), "two identical runs differ");
}
