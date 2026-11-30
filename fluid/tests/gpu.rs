//! GPU backend (feature `gpu`): the CPU validation cases rerun on [`GpuSolver`], and a direct
//! comparison with the CPU f64 solver on a 3D block with every boundary rule; grid refinement
//! ([`GpuHierarchy`]) against the CPU [`Hierarchy`] on the cases of `tests/multigrid.rs`.
//!
//! `cargo test --release -p viaform-fluid --features gpu --test gpu -- --nocapture`

#![cfg(feature = "gpu")]

use std::sync::OnceLock;

use viaform_fluid::cases::{GHIA_U, GHIA_V};
use viaform_fluid::geometry::{Shape, wall_distance};
use viaform_fluid::gpu::{BodyUpdate, GpuContext, GpuHierarchy, GpuSolver, MeshBody};
use viaform_fluid::lattice::CS2;
use viaform_fluid::mesh::{Mesh, MeshRef, Transform};
use viaform_fluid::motion::{Body, Motion};
use viaform_fluid::multigrid::{Block, Frame, Hierarchy};
use viaform_fluid::solver::Refill;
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

/// The absorbing layer with a filtered velocity target (VF-49) on the 3D block, with the
/// outlet at a non-unit density so the face density reaches the target: CPU f64 against GPU f32.
#[test]
fn gpu_absorbing_layer_matches_cpu() {
    let steps = 400;
    let (mut cfg, mask, _, _, _) = block(Collision::Regularized, false, false);
    cfg.faces[1] = Face::Pressure { density: 1.002 };
    cfg.faces[2] = Face::Pressure { density: 1.0 };
    let mut cpu = Solver::new(cfg.clone()).unwrap();
    let mut gpu = GpuSolver::with_context(ctx(), cfg).unwrap();
    cpu.set_solid_mask(&mask).unwrap();
    gpu.set_solid_mask(&mask).unwrap();
    let init = |x: usize, y: usize, z: usize| {
        (
            1.0 + 1e-3 * (z as f64 * 0.3).sin() * (y as f64 * 0.2).cos(),
            [0.03 + 5e-3 * (x as f64 * 0.2).cos(), 2e-3 * (z as f64 * 0.4).sin(), 0.0],
        )
    };
    cpu.init(init);
    gpu.init(init);
    cpu.set_absorbing_layer(8, 0.1, Some(40.0));
    gpu.set_absorbing_layer(8, 0.1, Some(40.0));
    cpu.run(steps);
    gpu.run(steps);
    let (du, dr, umax) = max_diff(cpu.macroscopic(), &gpu.macroscopic().unwrap());
    let rf = cpu.force();
    let ef = rel3(rf, gpu.force().unwrap());
    println!("absorbing layer, CPU vs GPU after {steps} steps: max |du| / umax {du:.3e} (umax {umax:.4}), max |drho| {dr:.3e}, force rel {ef:.3e}");
    assert!(du < 1e-4, "velocity difference {du}");
    assert!(dr < 1e-5, "density difference {dr}");
    assert!(ef < 1e-3, "force difference {ef}");
    // The layer did act: without it the field differs by far more than the tolerance.
    let mut bare = Solver::new(cpu.config().clone()).unwrap();
    bare.set_solid_mask(&mask).unwrap();
    bare.init(init);
    bare.run(steps);
    let (dl, _, _) = max_diff(cpu.macroscopic(), bare.macroscopic());
    println!("  layer against no layer (CPU): max |du| / umax {dl:.3e}");
    assert!(dl > 100.0 * du.max(1e-6), "{dl}");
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

// Moving rigid bodies on the GPU: the cases of `tests/motion.rs`, on the GPU and against the CPU.

const ZAX: [f64; 3] = [0.0, 0.0, 1.0];

fn zcyl(c: [f64; 3], r: f64) -> Shape {
    Shape::Cylinder {
        center: c,
        axis: ZAX,
        radius: r,
        length: None,
    }
}

struct Couette {
    profile_l2: f64,
    torque_ratio: f64,
    /// L2 of the GPU profile minus the CPU one, relative to the analytic profile.
    vs_cpu: f64,
    /// Relative difference of the GPU and CPU torques.
    torque_vs_cpu: f64,
    steps: u64,
}

/// `tests/motion.rs`'s Taylor-Couette case (inner cylinder of radius `r2 / 2` turning at wall
/// speed `uw` inside a fixed cylinder of radius `r2`, 2D), on the GPU for the number of steps
/// the CPU needs to converge to 1e-10, and on the CPU.
fn gpu_taylor_couette(r2: f64, uw: f64, tau: f64) -> Couette {
    let r1 = 0.5 * r2;
    let n = (2.0 * r2).ceil() as usize + 6;
    let c = (n as f64 - 1.0) / 2.0;
    let center = [c, c, 0.0];
    let omega = uw / r1;
    let cfg = Config {
        collision: Collision::Regularized,
        ..Config::periodic([n, n, 1], tau)
    };
    let mut mask = vec![false; n * n];
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            mask[y * n + x] = dx * dx + dy * dy > r2 * r2;
        }
    }
    let outer = zcyl(center, r2);
    let dist = |p: [f64; 3], d: [f64; 3]| outer.ray_hit(p, d).filter(|t| *t <= 1.0);
    let body = || {
        Body::new(zcyl(center, r1), Motion::rotation(center, ZAX, omega))
            .with_bounds([c - r1, c - r1, 0.0], [c + r1, c + r1, 0.0])
    };
    let mut cpu = Solver::new(cfg.clone()).unwrap();
    cpu.set_solid_mask(&mask).unwrap();
    cpu.set_wall_distance(dist);
    cpu.add_body(body()).unwrap();
    let (steps, ok) = cpu.run_to_steady(400_000, 500, 1e-10);
    assert!(ok, "CPU Taylor-Couette R2 = {r2} did not converge");
    let mut gpu = GpuSolver::with_context(ctx(), cfg).unwrap();
    gpu.set_solid_mask(&mask).unwrap();
    gpu.set_wall_distance(dist);
    gpu.add_body(body()).unwrap();
    gpu.run(steps);
    let m = gpu.macroscopic().unwrap();
    let nu = gpu.viscosity();
    let k = r1 * r1 / (r2 * r2 - r1 * r1);
    let a = -omega * k;
    let b = omega * r2 * r2 * k;
    let (mut e, mut d, mut s) = (0.0, 0.0, 0.0);
    for y in 0..n {
        for x in 0..n {
            assert_eq!(gpu.is_solid(x, y, 0), cpu.is_solid(x, y, 0), "masks differ");
            if gpu.is_solid(x, y, 0) {
                continue;
            }
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            let r = (dx * dx + dy * dy).sqrt();
            if r <= r1 || r >= r2 {
                continue;
            }
            let u = m[y * n + x];
            let ut = (-dy * u[1] + dx * u[2]) / r;
            let uc = cpu.velocity(x, y, 0);
            let utc = (-dy * uc[0] + dx * uc[1]) / r;
            let ua = a * r + b / r;
            e += (ut - ua) * (ut - ua);
            d += (ut - utc) * (ut - utc);
            s += ua * ua;
        }
    }
    let torque = gpu.body_axis_torque(0).unwrap().unwrap();
    let tc = cpu.body_axis_torque(0).unwrap();
    let analytic =
        4.0 * std::f64::consts::PI * nu * omega * r1 * r1 * r2 * r2 / (r2 * r2 - r1 * r1);
    Couette {
        profile_l2: (e / s).sqrt(),
        torque_ratio: -torque / analytic,
        vs_cpu: (d / s).sqrt(),
        torque_vs_cpu: (torque / tc - 1.0).abs(),
        steps,
    }
}

#[test]
fn gpu_taylor_couette_profile_and_torque() {
    let mut errs = vec![];
    for r2 in [8.0, 16.0, 32.0] {
        let r = gpu_taylor_couette(r2, 0.01, 0.8);
        println!(
            "GPU Taylor-Couette R2 = {r2}: {} steps, profile L2 {:.3e}, torque / analytic {:.5} ({:+.2} %), GPU vs CPU profile {:.2e}, torque {:.2e}",
            r.steps,
            r.profile_l2,
            r.torque_ratio,
            (r.torque_ratio - 1.0) * 100.0,
            r.vs_cpu,
            r.torque_vs_cpu
        );
        errs.push((r.profile_l2, (r.torque_ratio - 1.0).abs()));
        // f32 floor of a purely diffusive steady state (see the Poiseuille test): a few 1e-5
        // at these sizes, far under the discretisation error.
        assert!(
            r.vs_cpu < 1e-3,
            "GPU vs CPU profile at R2 = {r2}: {}",
            r.vs_cpu
        );
        assert!(
            r.torque_vs_cpu < 2e-3,
            "GPU vs CPU torque at R2 = {r2}: {}",
            r.torque_vs_cpu
        );
    }
    // Same tolerances as the CPU test.
    assert!(errs[1].0 < 0.02, "profile at R2 = 16: {}", errs[1].0);
    assert!(errs[1].1 < 0.03, "torque at R2 = 16: {}", errs[1].1);
    assert!(errs[2].0 < errs[0].0, "profile does not converge: {errs:?}");
    assert!(errs[2].1 < 0.02, "torque at R2 = 32: {}", errs[2].1);
}

/// `tests/motion.rs`'s Galilean case on the GPU: drag of a D = 10 cylinder moving at +U through
/// fluid at rest (force, exchange force per step), or fixed with the fluid starting at -U.
fn gpu_galilean_case(moving: bool, steps: usize) -> Vec<[f64; 2]> {
    let (nx, ny) = (96, 48);
    let u0 = 0.02;
    let c = [30.0, 23.5, 0.0];
    let r = 5.0;
    let mut s = GpuSolver::with_context(ctx(), Config::periodic([nx, ny, 1], 0.65)).unwrap();
    let shape = zcyl(c, r);
    if moving {
        let body = Body::new(shape, Motion::translation(c, [u0, 0.0, 0.0]))
            .with_bounds([c[0] - r, c[1] - r, 0.0], [c[0] + r, c[1] + r, 0.0]);
        s.add_body(body).unwrap();
        return s
            .run_with_loads(steps as u64)
            .unwrap()
            .iter()
            .map(|l| [l[0].force[0], l[0].exchange_force[0]])
            .collect();
    }
    let mut mask = vec![false; nx * ny];
    for y in 0..ny {
        for x in 0..nx {
            mask[y * nx + x] = shape.contains([x as f64, y as f64, 0.0]);
        }
    }
    s.set_solid_mask(&mask).unwrap();
    s.set_wall_distance(|p, d| shape.ray_hit(p, d));
    s.init(|_, _, _| (1.0, [-u0, 0.0, 0.0]));
    (0..steps)
        .map(|_| {
            s.step();
            [s.force().unwrap()[0]; 2]
        })
        .collect()
}

#[test]
fn gpu_moving_body_matches_fixed_body_in_a_stream() {
    let steps = 3000;
    let a = gpu_galilean_case(true, steps);
    let b = gpu_galilean_case(false, steps);
    let names = ["force (GI links)", "exchange_force (links + cells)"];
    let mut res = [(0.0f64, 0.0f64, 0.0f64); 2];
    for (v, name) in names.iter().enumerate() {
        let mut worst: f64 = 0.0;
        for w in 1..steps / 250 {
            let (lo, hi) = (w * 250, (w + 1) * 250);
            let ma: f64 = a[lo..hi].iter().map(|f| f[v]).sum::<f64>() / 250.0;
            let mb: f64 = b[lo..hi].iter().map(|f| f[v]).sum::<f64>() / 250.0;
            worst = worst.max((ma / mb - 1.0).abs());
        }
        let ia: f64 = a[250..].iter().map(|f| f[v]).sum();
        let ib: f64 = b[250..].iter().map(|f| f[v]).sum();
        let mut sc = 0.0;
        for k in 300..steps - 25 {
            let m: f64 = a[k - 25..k + 25].iter().map(|f| f[v]).sum::<f64>() / 50.0;
            sc += (a[k][v] - m).powi(2);
        }
        let sc = (sc / (steps - 325) as f64).sqrt() / (ib / (steps - 250) as f64).abs();
        println!(
            "GPU {name}: impulse 250..{steps} moving {ia:.6e}, fixed {ib:.6e}, {:+.3} %; worst 250-step window {:.3} %; step scatter {:.1} % of the mean drag",
            (ia / ib - 1.0) * 100.0,
            worst * 100.0,
            sc * 100.0
        );
        res[v] = ((ia / ib - 1.0).abs(), worst, sc);
    }
    assert!(b[250..].iter().map(|f| f[0]).sum::<f64>() < 0.0);
    assert!(res[0].0 < 0.03, "impulse {:?}", res[0]);
    assert!(res[0].1 < 0.05, "worst window {:?}", res[0]);
    assert!(res[1].0 < 0.03, "exchange impulse {:?}", res[1]);
    assert!(res[0].2 < 0.5 * res[1].2, "scatter {res:?}");
}

#[test]
fn gpu_momentum_balance_in_a_periodic_box() {
    // `tests/motion.rs`'s case: a sphere moving obliquely and spinning through a periodic box.
    let mut s = GpuSolver::with_context(ctx(), Config::periodic([32, 24, 24], 0.7)).unwrap();
    let c = [10.0, 12.0, 12.0];
    let motion = Motion::Steady {
        center: c,
        axis: [0.0, 1.0, 1.0],
        omega: 0.004,
        velocity: [0.03, 0.01, -0.005],
        ramp: 60.0,
    };
    let sphere = vec![Shape::Sphere {
        center: c,
        radius: 4.3,
    }];
    s.add_body(Body::shapes(sphere, motion)).unwrap();
    let p0 = s.fluid_momentum().unwrap();
    let loads = s.run_with_loads(1200).unwrap();
    let (mut ie, mut ig) = ([0.0; 3], [0.0; 3]);
    let (mut covered, mut refilled) = (0, 0);
    for l in &loads {
        for a in 0..3 {
            ie[a] += l[0].exchange_force[a];
            ig[a] += l[0].force[a];
        }
        covered += l[0].covered;
        refilled += l[0].refilled;
    }
    let p1 = s.fluid_momentum().unwrap();
    let dp = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let ex = [dp[0] + ie[0], dp[1] + ie[1], dp[2] + ie[2]];
    let gi = [dp[0] + ig[0], dp[1] + ig[1], dp[2] + ig[2]];
    println!(
        "GPU fluid momentum change {dp:?}, exchange impulse {ie:?}, GI impulse {ig:?}; residual exchange {:.3e} ({:.2e} of |dp|), GI {:.3e} ({:.2} % of |dp|); {covered} covered, {refilled} refilled",
        norm(ex),
        norm(ex) / norm(dp),
        norm(gi),
        norm(gi) / norm(dp) * 100.0
    );
    assert!(covered > 100 && refilled > 100);
    assert!(norm(dp) > 1e-2, "the body should push the fluid: {dp:?}");
    // In f32 the populations' own round-off does not conserve momentum to 1e-10.
    assert!(norm(ex) < 1e-4 * norm(dp), "exchange balance {ex:?}");
    assert!(norm(gi) < 0.01 * norm(dp), "GI balance {gi:?}");
}

#[test]
fn gpu_fixed_body_equals_static_solid() {
    // A body at rest takes the same rule as a static solid with the same wall distances: the
    // GPU populations are bit for bit those of the static case, the force equal to rounding.
    let cfg = Config {
        dims: [28, 16, 16],
        tau: 0.6,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [2e-6, 0.0, 0.0],
        faces: [Face::Periodic; 6],
    };
    let shape = Shape::Sphere {
        center: [11.3, 7.6, 8.2],
        radius: 4.1,
    };
    let mut a = GpuSolver::with_context(ctx(), cfg.clone()).unwrap();
    let mut mask = vec![false; 28 * 16 * 16];
    for z in 0..16 {
        for y in 0..16 {
            for x in 0..28 {
                mask[a.index(x, y, z)] = shape.contains([x as f64, y as f64, z as f64]);
            }
        }
    }
    a.set_solid_mask(&mask).unwrap();
    a.set_wall_distance(|p, d| shape.ray_hit(p, d));
    let mut b = GpuSolver::with_context(ctx(), cfg).unwrap();
    b.add_body(Body::shapes(vec![shape.clone()], Motion::Fixed))
        .unwrap();
    a.run(300);
    b.run(300);
    let (pa, pb) = (
        a.download_populations().unwrap(),
        b.download_populations().unwrap(),
    );
    assert!(pa == pb, "populations differ");
    let (fa, fb) = (a.force().unwrap(), b.body_load(0).unwrap().force);
    // The loads are the same per-link values summed in another order (slots against links),
    // so they agree to f32 summation round-off of the total.
    println!(
        "GPU fixed body vs static solid: populations bitwise equal, force {fa:?} vs {fb:?}, rel {:.2e}",
        rel3(fa, fb)
    );
    assert!(rel3(fa, fb) < 1e-4, "{fa:?} {fb:?}");
}

#[test]
fn gpu_body_without_load_entries_reads_zero_loads() {
    // Regression (case `gpu_backend_matches_cpu`): a body with no link, covered or refilled
    // cell in a step (here buried in a static solid) records no partials; `run_with_loads`
    // and `body_loads` must read zero loads instead of indexing an empty buffer.
    let cfg = Config::periodic([16, 16, 16], 0.6);
    let mut s = GpuSolver::with_context(ctx(), cfg).unwrap();
    s.set_solid_mask(&vec![true; 16 * 16 * 16]).unwrap();
    s.add_body(Body::shapes(
        vec![Shape::Sphere {
            center: [8.0, 8.0, 8.0],
            radius: 3.0,
        }],
        Motion::rotation([8.0, 8.0, 8.0], [0.0, 0.0, 1.0], 0.01),
    ))
    .unwrap();
    let loads = s.run_with_loads(3).unwrap();
    assert_eq!(loads.len(), 3);
    for l in loads.iter().flatten() {
        assert_eq!(l.force, [0.0; 3]);
        assert_eq!((l.covered, l.refilled), (0, 0));
    }
    assert_eq!(s.body_load(0).unwrap().torque, [0.0; 3]);
}

#[test]
fn gpu_body_on_thin_and_box_long_periodic_axes_is_voxelized() {
    // Regression (case `gpu_backend_matches_cpu`, a 2D Taylor-Couette one cell thick): the
    // sweep window on a periodic axis must be the period where the geometry is, as the CPU's
    // since 2026-11-29. A finite cylinder (length 2 in a 1-cell box, length 6 in a 6-cell box)
    // moving at 0.02 must cover the CPU's cells every step and see drag.
    for (length, nz) in [(2.0, 1usize), (6.0, 6)] {
        let c = [20.0, 15.5, 0.5 * (nz as f64 - 1.0)];
        let body = || {
            Body::shapes(
                vec![Shape::Cylinder {
                    center: c,
                    axis: ZAX,
                    radius: 5.0,
                    length: Some(length),
                }],
                Motion::translation(c, [0.02, 0.0, 0.0]),
            )
        };
        let cfg = Config::periodic([48, 32, nz], 0.65);
        let mut cpu = Solver::new(cfg.clone()).unwrap();
        cpu.add_body(body()).unwrap();
        let mut gpu = GpuSolver::with_context(ctx(), cfg).unwrap();
        gpu.add_body(body()).unwrap();
        let mut cells = 0;
        for k in 0..60 {
            cpu.step();
            gpu.step();
            cells = 0;
            for z in 0..nz {
                for y in 0..32 {
                    for x in 0..48 {
                        let s = cpu.is_solid(x, y, z);
                        cells += usize::from(s);
                        assert_eq!(s, gpu.is_solid(x, y, z), "mask at {x} {y} {z}, step {k}, nz {nz}");
                    }
                }
            }
        }
        let (fc, fg) = (cpu.body_load(0).force[0], gpu.body_load(0).unwrap().force[0]);
        println!("periodic z of {nz}: {cells} body cells, drag CPU {fc:.5e}, GPU {fg:.5e}");
        assert!(cells > 60 * nz, "the body is missing: {cells} cells");
        assert!(fg < 0.0 && (fg / fc - 1.0).abs() < 1e-3, "{fg} vs {fc}");
    }
}

/// The CPU's determinism case (`tests/motion.rs`): two moving bodies, LES, inlet, outlet, a
/// static solid, one body crossing the periodic z faces.
/// Configuration, static solid cells, bodies, torque centre.
type DetCase = (Config, Vec<(usize, usize, usize)>, Vec<Body>, [f64; 3]);

fn det_case() -> DetCase {
    let cfg = Config {
        dims: [24, 18, 14],
        tau: 0.52,
        collision: Collision::Regularized,
        smagorinsky: Some(0.14),
        body_force: [1e-6, 0.0, 2e-7],
        faces: [
            Face::Velocity {
                velocity: [0.05, 0.0, 0.0],
                profile: Default::default(),
            },
            Face::Pressure { density: 1.0 },
            Face::Slip,
            Face::Slip,
            Face::Periodic,
            Face::Periodic,
        ],
    };
    let mut solid = vec![];
    for z in 0..14 {
        for y in 0..18 {
            if (y as f64 - 9.0).powi(2) + (z as f64 - 7.0).powi(2) < 4.0 {
                solid.push((18, y, z));
            }
        }
    }
    let c = [8.0, 9.0, 7.0];
    let bodies = vec![
        Body::shapes(
            vec![Shape::Box {
                min: [6.0, 5.5, 5.0],
                max: [10.0, 12.5, 9.0],
            }],
            Motion::Steady {
                center: c,
                axis: [0.2, 0.1, 1.0],
                omega: 0.03,
                velocity: [0.01, 0.0, 0.0],
                ramp: 20.0,
            },
        ),
        Body::shapes(
            vec![Shape::Sphere {
                center: [14.0, 9.0, 12.0],
                radius: 2.5,
            }],
            Motion::translation([14.0, 9.0, 12.0], [0.0, 0.0, 0.04]),
        ),
    ];
    (cfg, solid, bodies, c)
}

#[test]
fn gpu_moving_bodies_match_cpu_and_repeat_bitwise() {
    let (cfg, solid, bodies, c) = det_case();
    let steps = 120;
    let mut cpu = Solver::new(cfg.clone()).unwrap();
    let run_gpu = || {
        let mut g = GpuSolver::with_context(ctx(), cfg.clone()).unwrap();
        for &(x, y, z) in &solid {
            g.set_solid(x, y, z, true);
        }
        for b in &bodies {
            g.add_body(b.clone()).unwrap();
        }
        g.torque_center = c;
        let loads = g.run_with_loads(steps).unwrap();
        (g, loads)
    };
    for &(x, y, z) in &solid {
        cpu.set_solid(x, y, z, true);
    }
    for b in &bodies {
        cpu.add_body(b.clone()).unwrap();
    }
    cpu.torque_center = c;
    let mut cpu_loads = vec![];
    for _ in 0..steps {
        cpu.step();
        cpu_loads.push([cpu.body_load(0), cpu.body_load(1)]);
    }
    let (g1, l1) = run_gpu();
    let (g2, l2) = run_gpu();
    let bits = |g: &GpuSolver| -> Vec<u32> {
        g.download_populations()
            .unwrap()
            .iter()
            .map(|v| (*v as f32).to_bits())
            .collect()
    };
    assert!(bits(&g1) == bits(&g2), "two GPU runs differ");
    for (a, b) in l1.iter().zip(&l2) {
        for k in 0..2 {
            assert_eq!(a[k], b[k], "loads differ between two GPU runs");
        }
    }
    let (du, dr, umax) = max_diff(cpu.macroscopic(), &g1.macroscopic().unwrap());
    let mut mask_diff = 0;
    for z in 0..14 {
        for y in 0..18 {
            for x in 0..24 {
                mask_diff += usize::from(cpu.is_solid(x, y, z) != g1.is_solid(x, y, z));
            }
        }
    }
    // Loads over the last 60 steps, relative to their mean magnitude.
    let mut worst = 0.0f64;
    for k in 0..2 {
        let mut sc = [0.0; 3];
        let mut sg = [0.0; 3];
        for s in 60..steps as usize {
            for a in 0..3 {
                sc[a] += cpu_loads[s][k].force[a];
                sg[a] += l1[s][k].force[a];
            }
        }
        worst = worst.max(rel3(sc, sg));
        assert_eq!(
            cpu_loads[steps as usize - 1][k].covered,
            l1[steps as usize - 1][k].covered
        );
        assert_eq!(
            cpu_loads[steps as usize - 1][k].refilled,
            l1[steps as usize - 1][k].refilled
        );
    }
    let (fc, fg) = (cpu.force(), g1.force().unwrap());
    println!(
        "GPU vs CPU, two moving bodies, {steps} steps: masks differ in {mask_diff} cells, max |du| / umax {du:.3e}, max |drho| {dr:.3e} (umax {umax:.4}), body force sums rel {worst:.3e}, static force rel {:.3e}; two GPU runs bitwise equal",
        rel3(fc, fg)
    );
    assert_eq!(mask_diff, 0);
    assert!(du < 1e-4, "velocity difference {du}");
    assert!(dr < 1e-5, "density difference {dr}");
    assert!(worst < 1e-3, "body force difference {worst}");
    assert!(rel3(fc, fg) < 1e-3, "static force difference");
}

/// prop5 (docs/generative/prop5/prop5.stl, 131.7 mm across, 6 mm thick) spinning about its
/// axis in a periodic box, 77 cells across (h 1.71 mm), tip speed 0.04 after a 100-step ramp.
fn prop5_body(n: usize, nz: usize, diameter: f64, tip: f64, ramp: f64) -> MeshBody {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docs/generative/prop5/prop5.stl"
    );
    let mesh = MeshRef::from_path(path).unwrap();
    let (lo, hi) = mesh.mesh.bbox();
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let h = span / diameter;
    let c = [
        (n as f64 - 1.0) / 2.0,
        (n as f64 - 1.0) / 2.0,
        (nz as f64 - 1.0) / 2.0,
    ];
    let mid = [0, 1, 2].map(|a| 0.5 * (lo[a] + hi[a]));
    MeshBody {
        mesh,
        transform: Transform::IDENTITY,
        motion: Motion::Steady {
            center: c,
            axis: ZAX,
            omega: tip / (0.5 * diameter),
            velocity: [0.0; 3],
            ramp,
        },
        h,
        // The mesh's bounding box centre sits on the lattice point c.
        origin: [0, 1, 2].map(|a| mid[a] - (c[a] + 0.5) * h),
    }
}

#[test]
fn gpu_spinning_prop5_matches_cpu() {
    let (n, nz, steps) = (96usize, 24usize, 300u64);
    let mb = prop5_body(n, nz, 77.0, 0.04, 100.0);
    let cfg = Config {
        collision: Collision::Regularized,
        smagorinsky: Some(0.14),
        ..Config::periodic([n, n, nz], 0.52)
    };
    let t = std::time::Instant::now();
    let mut cpu = Solver::new(cfg.clone()).unwrap();
    cpu.add_body(mb.body()).unwrap();
    let mut lc = Vec::with_capacity(steps as usize);
    for _ in 0..steps {
        cpu.step();
        lc.push(cpu.body_load(0));
    }
    let t_cpu = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let mut generic = GpuSolver::with_context(ctx(), cfg.clone()).unwrap();
    generic.add_body(mb.body()).unwrap();
    let lg = generic.run_with_loads(steps).unwrap();
    let t_gen = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let mut fast = GpuSolver::with_context(ctx(), cfg.clone()).unwrap();
    fast.set_body_update(BodyUpdate::Host);
    fast.add_mesh_body(&mb).unwrap();
    let lf = fast.run_with_loads(steps).unwrap();
    let t_fast = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let mut dev = GpuSolver::with_context(ctx(), cfg).unwrap();
    dev.add_mesh_body(&mb).unwrap();
    let ld = dev.run_with_loads(steps).unwrap();
    let t_dev = t.elapsed().as_secs_f64();
    assert!(dev.body_update_on_device());
    let (mut mask_gen, mut mask_fast, mut mask_dev) = (0, 0, 0);
    let mut solid = 0;
    for z in 0..nz {
        for y in 0..n {
            for x in 0..n {
                let s = cpu.is_solid(x, y, z);
                solid += usize::from(s);
                mask_gen += usize::from(s != generic.is_solid(x, y, z));
                mask_fast += usize::from(s != fast.is_solid(x, y, z));
                mask_dev += usize::from(s != dev.is_solid(x, y, z));
            }
        }
    }
    let axis = |l: &viaform_fluid::solver::BodyLoad| l.torque[2];
    let mean = |v: &dyn Fn(usize) -> f64| (150..steps as usize).map(v).sum::<f64>() / 150.0;
    let (fz_c, tq_c) = (mean(&|s| lc[s].force[2]), mean(&|s| axis(&lc[s])));
    let (fz_g, tq_g) = (mean(&|s| lg[s][0].force[2]), mean(&|s| axis(&lg[s][0])));
    let (fz_f, tq_f) = (mean(&|s| lf[s][0].force[2]), mean(&|s| axis(&lf[s][0])));
    let (fz_d, tq_d) = (mean(&|s| ld[s][0].force[2]), mean(&|s| axis(&ld[s][0])));
    let rel = |a: f64, b: f64| (a / b - 1.0).abs();
    let counts_ok = (0..steps as usize)
        .all(|s| ld[s][0].covered == lc[s].covered && ld[s][0].refilled == lc[s].refilled);
    let sd = dev.body_stats();
    println!(
        "prop5 spinning, device update: thrust {fz_d:.5e} ({:.2e} from the CPU), axis torque {tq_d:.5e} ({:.2e}); mask differs in {mask_dev} cells; covered and refilled counts equal the CPU's every step: {counts_ok}; {} ambiguous cells decided on the host ({} per step); wall time {t_dev:.1} s (host {:.2} s, of which waiting {:.2} s)",
        rel(fz_d, fz_c),
        rel(tq_d, tq_c),
        sd.ambiguous_total,
        sd.ambiguous_total as f64 / sd.device_steps as f64,
        sd.host_seconds,
        sd.wait_seconds,
    );
    // Largest step-to-step deviation of the GPU thrust from the CPU's, relative to the mean.
    let worst = (150..steps as usize)
        .map(|s| (lg[s][0].force[2] - lc[s].force[2]).abs())
        .fold(0.0, f64::max)
        / fz_c.abs();
    let st = fast.body_stats();
    println!(
        "prop5 spinning, {n} x {n} x {nz}, {solid} solid cells, {} links: mean thrust (z) CPU {fz_c:.5e}, GPU generic {fz_g:.5e} ({:.2e}), GPU mesh path {fz_f:.5e} ({:.2e}); axis torque CPU {tq_c:.5e}, generic {tq_g:.5e} ({:.2e}), mesh path {tq_f:.5e} ({:.2e}); worst step thrust deviation (generic) {worst:.2e} of the mean; masks differ from the CPU in {mask_gen} (generic) and {mask_fast} (mesh path) cells; wall time CPU {t_cpu:.1} s, GPU generic {t_gen:.1} s, GPU mesh path {t_fast:.1} s (host update {:.1} s, {:.0} kB per step)",
        st.links,
        rel(fz_g, fz_c),
        rel(fz_f, fz_c),
        rel(tq_g, tq_c),
        rel(tq_f, tq_c),
        st.host_seconds,
        st.uploaded_bytes as f64 / st.steps as f64 / 1e3
    );
    assert_eq!(mask_gen, 0, "the generic GPU path voxelizes as the CPU");
    assert_eq!(mask_dev, 0, "the device update voxelizes as the CPU");
    assert!(counts_ok, "covered and refilled counts of the device update");
    assert!(
        rel(fz_d, fz_c) < 1e-3 && rel(tq_d, tq_c) < 1e-3,
        "device update GPU vs CPU"
    );
    assert!(
        mask_fast <= solid / 200,
        "row voxeliser against the winding number: {mask_fast}"
    );
    assert!(
        rel(fz_g, fz_c) < 1e-3 && rel(tq_g, tq_c) < 1e-3,
        "generic GPU vs CPU"
    );
    assert!(
        rel(fz_f, fz_c) < 2e-2 && rel(tq_f, tq_c) < 2e-2,
        "mesh path GPU vs CPU"
    );
}

#[test]
fn gpu_moving_bodies_hand_over_from_cpu() {
    // CPU state with moving bodies onto the GPU after 60 steps, then 60 more steps on both, with
    // each refill scheme (`from_solver` takes the CPU's).
    for refill in [Refill::NonEquilibrium, Refill::Equilibrium] {
        let (cfg, solid, bodies, c) = det_case();
        let mut cpu = Solver::new(cfg).unwrap();
        cpu.set_refill(refill);
        for &(x, y, z) in &solid {
            cpu.set_solid(x, y, z, true);
        }
        for b in &bodies {
            cpu.add_body(b.clone()).unwrap();
        }
        cpu.torque_center = c;
        cpu.run(60);
        let mut g = GpuSolver::from_solver(ctx(), &cpu).unwrap();
        assert_eq!(g.body_count(), 2);
        assert_eq!(g.refill(), refill);
        cpu.run(60);
        g.run(60);
        let (du, dr, _) = max_diff(cpu.macroscopic(), &g.macroscopic().unwrap());
        let f = rel3(cpu.body_load(0).force, g.body_load(0).unwrap().force);
        println!(
            "hand-over with moving bodies ({refill:?} refill), 60 + 60 steps: max |du| / umax {du:.3e}, max |drho| {dr:.3e}, body 0 force rel {f:.3e}"
        );
        assert!(du < 1e-4 && dr < 1e-5 && f < 1e-3, "{du} {dr} {f}");
    }
}

// Grid refinement on the GPU: `GpuHierarchy` against the CPU `Hierarchy` on the cases of
// `tests/multigrid.rs`.

const HWALL: Face = Face::Wall { velocity: [0.0; 3] };

/// Largest deviation of the CPU and GPU macroscopic fields over every level except the ghost
/// layers: `(max |du|, max |drho|)`.
fn hier_diff(c: &Hierarchy, g: &GpuHierarchy) -> (f64, f64) {
    let (mut du, mut dr) = (0.0f64, 0.0f64);
    for l in 0..c.levels() {
        let gm = g.macroscopic(l).unwrap();
        let ghosts = c.ghosts(l);
        for (i, (a, b)) in c.level(l).macroscopic().iter().zip(&gm).enumerate() {
            if ghosts.binary_search(&i).is_ok() || c.level(l).is_solid_cell(i) {
                continue;
            }
            dr = dr.max((a[0] - b[0]).abs());
            for k in 1..4 {
                du = du.max((a[k] - b[k]).abs());
            }
        }
    }
    (du, dr)
}

#[test]
fn gpu_hierarchy_uniform_states_match_cpu() {
    // tests/multigrid.rs's three-level periodic box, regularized + LES: every owned or overlap
    // cell keeps the level 0 state, on the GPU as on the CPU.
    for (name, u0, g) in [
        ("rest", [0.0; 3], [0.0; 3]),
        ("uniform flow", [0.05, 0.02, -0.01], [0.0; 3]),
        (
            "uniform flow + body force",
            [0.05, 0.02, -0.01],
            [2e-6, -1e-6, 0.0],
        ),
    ] {
        let cfg = Config {
            smagorinsky: Some(0.14),
            body_force: g,
            ..Config::periodic([24, 24, 24], 0.52)
        };
        let blocks = [Block::new([6; 3], [18; 3]), Block::new([6; 3], [18; 3])];
        let mut c = Hierarchy::new(cfg.clone(), Frame::LATTICE, &blocks).unwrap();
        let mut h = GpuHierarchy::new(ctx(), cfg, Frame::LATTICE, &blocks).unwrap();
        c.init(|_| (1.0, u0));
        h.init(|_| (1.0, u0));
        let m0 = h.mass().unwrap();
        let steps = 40;
        c.run(steps);
        h.run(steps).unwrap();
        let m1 = h.mass().unwrap();
        // Expected `u0 + (k - 2^-l) g` on level `l`.
        let (mut dr, mut du) = (0.0f64, 0.0f64);
        for l in 0..h.levels() {
            let t = steps as f64 - 0.5f64.powi(l as i32);
            let ghosts = h.ghosts(l).to_vec();
            for (i, m) in h.macroscopic(l).unwrap().iter().enumerate() {
                if ghosts.binary_search(&i).is_ok() {
                    continue;
                }
                dr = dr.max((m[0] - 1.0).abs());
                for a in 0..3 {
                    du = du.max((m[1 + a] - (u0[a] + t * g[a])).abs());
                }
            }
        }
        let (cu, cr) = hier_diff(&c, &h);
        let (mc, pc) = (c.mass(), c.momentum());
        let pg = h.momentum().unwrap();
        println!(
            "GPU hierarchy, {name}: 3 levels, {} cells, {steps} steps: max |drho| {dr:.2e}, max |du| {du:.2e} from the expected state; \
             vs CPU max |du| {cu:.2e}, max |drho| {cr:.2e}; mass change {:.2e} relative (CPU mass {mc:.10e}, GPU {m1:.10e}); momentum GPU {pg:?}, CPU {pc:?}",
            h.total_cells(),
            (m1 - m0) / m0
        );
        assert!(dr < 1e-6 && du < 1e-6, "{name}: {dr} {du}");
        assert!(cu < 1e-6 && cr < 1e-6, "{name}: vs CPU {cu} {cr}");
        assert!(((m1 - m0) / m0).abs() < 1e-6, "{name}: mass {m0} -> {m1}");
        assert!((m1 / mc - 1.0).abs() < 1e-6, "{name}: mass vs CPU");
    }
}

/// tests/multigrid.rs's body-force Poiseuille in a periodic channel of height `h` with the
/// middle half of its length refined, mass correction on; the L2 velocity error over the owned
/// cells. On the GPU when `gpu`, otherwise on the CPU, converged to `tol`.
fn hier_poiseuille(h: usize, gpu: bool, tol: f64) -> (f64, u64) {
    let tau = 0.8;
    let nu = (tau - 0.5) / 3.0;
    let hf = h as f64;
    let umax = 0.01;
    let g = 8.0 * nu * umax / (hf * hf);
    let nx = 4 * h;
    let cfg = Config {
        dims: [nx, h, 1],
        tau,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [g, 0.0, 0.0],
        faces: [
            Face::Periodic,
            Face::Periodic,
            HWALL,
            HWALL,
            Face::Periodic,
            Face::Periodic,
        ],
    };
    let blocks = [Block::new([nx / 4, 0, 0], [3 * nx / 4, h, 1])];
    let error = |levels: usize,
                 geo: &dyn Fn(usize) -> viaform_fluid::multigrid::LevelGeometry,
                 owned: &dyn Fn(usize) -> Vec<bool>,
                 mac: &dyn Fn(usize) -> Vec<[f64; 4]>| {
        let (mut e, mut m) = (0.0, 0.0);
        for l in 0..levels {
            let gl = geo(l);
            let vol = gl.dx * gl.dx;
            let own = owned(l);
            for (i, v) in mac(l).iter().enumerate() {
                if !own[i] {
                    continue;
                }
                let k = [i % gl.dims[0], (i / gl.dims[0]) % gl.dims[1], 0];
                let p = gl.to_physical([k[0] as f64, k[1] as f64, k[2] as f64]);
                let ua = g / (2.0 * nu) * p[1] * (hf - p[1]);
                e += vol * (v[1] - ua) * (v[1] - ua);
                m += vol * ua * ua;
            }
        }
        (e / m).sqrt()
    };
    if gpu {
        let mut s = GpuHierarchy::new(ctx(), cfg, Frame::LATTICE, &blocks).unwrap();
        s.set_mass_correction(true).unwrap();
        let (steps, ok) = s.run_to_steady(2_000_000, 200, tol).unwrap();
        assert!(ok, "GPU Poiseuille h={h} did not converge in {steps}");
        let e = error(
            s.levels(),
            &|l| s.geometry(l).clone(),
            &|l| s.owned(l).to_vec(),
            &|l| s.macroscopic(l).unwrap(),
        );
        (e, steps)
    } else {
        let mut s = Hierarchy::new(cfg, Frame::LATTICE, &blocks).unwrap();
        s.set_mass_correction(true);
        let (steps, ok) = s.run_to_steady(2_000_000, 200, tol);
        assert!(ok, "CPU Poiseuille h={h} did not converge in {steps}");
        let e = error(
            s.levels(),
            &|l| s.geometry(l).clone(),
            &|l| s.owned(l).to_vec(),
            &|l| s.level(l).macroscopic().to_vec(),
        );
        (e, steps)
    }
}

#[test]
fn gpu_hierarchy_poiseuille_across_interfaces() {
    let hs = [8usize, 16, 32];
    let mut gpu = vec![];
    for &h in &hs {
        let t = std::time::Instant::now();
        let (e, steps) = hier_poiseuille(h, true, 1e-7);
        println!(
            "GPU hierarchy Poiseuille H = {h}, middle half refined: L2 {e:.4e} ({steps} level 0 steps, {:.1} s)",
            t.elapsed().as_secs_f64()
        );
        gpu.push(e);
    }
    let t = std::time::Instant::now();
    let (cpu8, s8) = hier_poiseuille(8, false, 1e-11);
    println!(
        "CPU hierarchy Poiseuille H = 8: L2 {cpu8:.4e} ({s8} steps, {:.1} s); GPU vs CPU {:+.3} %",
        t.elapsed().as_secs_f64(),
        (gpu[0] / cpu8 - 1.0) * 100.0
    );
    let order = |a: f64, b: f64| (a / b).log2();
    let o = [order(gpu[0], gpu[1]), order(gpu[1], gpu[2])];
    println!("GPU hierarchy Poiseuille orders: {:.3} {:.3}", o[0], o[1]);
    assert!(
        (gpu[0] / cpu8 - 1.0).abs() < 2e-3,
        "GPU {} CPU {cpu8}",
        gpu[0]
    );
    // The CPU errors (ENGINE.md): 1.79e-3, 4.24e-4, 1.03e-4.
    for (e, c) in gpu.iter().zip([1.79e-3, 4.24e-4, 1.03e-4]) {
        assert!((e / c - 1.0).abs() < 0.25, "GPU {e} against CPU {c}");
    }
    assert!(o[0] > 1.8 && o[1] > 1.8, "order {o:?}");
}

/// tests/multigrid.rs's Taylor-Couette case with the inner cylinder on a level 1 block, `steps`
/// level 0 steps; the axis torque per unit length on the inner cylinder (physical, density 1)
/// on the CPU and on the GPU, and the analytic value.
fn hier_couette(uw: f64, steps: u64) -> (f64, f64, f64) {
    let (r1, r2) = (6.0, 20.0);
    let n = 46;
    let c = n as f64 / 2.0;
    let tau0 = 0.8;
    let nu = (tau0 - 0.5) / 3.0;
    let omega = uw / r1;
    let cfg = Config {
        collision: Collision::Regularized,
        ..Config::periodic([n, n, 1], tau0)
    };
    let lo = (c - 11.0) as usize;
    let blocks = [Block::new([lo, lo, 0], [n - lo, n - lo, 1])];
    let outer = Shape::Cylinder {
        center: [c, c, 0.0],
        axis: ZAX,
        radius: r2,
        length: None,
    };
    let inner = Shape::Cylinder {
        center: [c, c, 0.0],
        axis: ZAX,
        radius: r1,
        length: None,
    };
    let body = || {
        Body::new(inner.clone(), Motion::rotation([c, c, 0.5], ZAX, omega))
            .with_bounds([c - r1, c - r1, 0.0], [c + r1, c + r1, 1.0])
    };
    let env = [[c - r1, c - r1, 0.0], [c + r1, c + r1, 1.0]];
    let mut cpu = Hierarchy::new(cfg.clone(), Frame::LATTICE, &blocks).unwrap();
    let mut gpu = GpuHierarchy::new(ctx(), cfg, Frame::LATTICE, &blocks).unwrap();
    let geo = cpu.geometry(0).clone();
    let mut mask = vec![false; n * n];
    for y in 0..n {
        for x in 0..n {
            let p = geo.to_physical([x as f64, y as f64, 0.0]);
            mask[y * n + x] = (p[0] - c).powi(2) + (p[1] - c).powi(2) > r2 * r2;
        }
    }
    let shapes = std::slice::from_ref(&outer);
    cpu.level_mut(0).set_solid_mask(&mask).unwrap();
    cpu.level_mut(0)
        .set_wall_distance(wall_distance(shapes, geo.dx, geo.origin));
    gpu.level_mut(0).set_solid_mask(&mask).unwrap();
    gpu.level_mut(0)
        .set_wall_distance(wall_distance(shapes, geo.dx, geo.origin));
    cpu.check_interfaces().unwrap();
    gpu.check_interfaces().unwrap();
    let bc = cpu.add_body(body(), Some(env)).unwrap();
    let bg = gpu.add_body(body(), Some(env)).unwrap();
    assert_eq!((cpu.body_level(bc), gpu.body_level(bg)), (1, 1));
    cpu.run(steps);
    gpu.run(steps).unwrap();
    let tc = -cpu.body_axis_torque(bc).unwrap();
    let tg = -gpu.body_axis_torque(bg).unwrap().unwrap();
    let analytic =
        4.0 * std::f64::consts::PI * nu * omega * r1 * r1 * r2 * r2 / (r2 * r2 - r1 * r1);
    (tc, tg, analytic)
}

#[test]
fn gpu_hierarchy_rotating_body_in_a_refined_block() {
    // The CPU test converges in 4000 level 0 steps to 1e-9.
    let steps = 4000;
    let t = std::time::Instant::now();
    let (tc, tg, a) = hier_couette(0.01, steps);
    println!(
        "Taylor-Couette, inner cylinder on a level 1 block, {steps} level 0 steps: torque CPU {tc:.6e} ({:+.3} % of analytic), GPU {tg:.6e} ({:+.3} %); GPU vs CPU {:+.2e} ({:.0} s for both)",
        (tc / a - 1.0) * 100.0,
        (tg / a - 1.0) * 100.0,
        tg / tc - 1.0,
        t.elapsed().as_secs_f64()
    );
    assert!((tg / tc - 1.0).abs() < 1e-3, "torque GPU {tg} CPU {tc}");
}

/// prop5 spinning in a three-level periodic hierarchy (level 0 lattice units): level 0 is
/// 44 x 44 x 24, level 1 the block [8, 36)^2 x [6, 18), level 2 the block [5, 51)^2 x [6, 18)
/// of level 1 (92 x 92 x 24 cells of 0.25), the propeller 16 level 0 units (64 level 2 cells)
/// across in its middle, tip speed 0.04 after a 25-step ramp, regularized + LES.
struct PropHier {
    cfg: Config,
    blocks: [Block; 2],
    mesh: MeshRef,
    transform: Transform,
    motion: Motion,
    bounds: ([f64; 3], [f64; 3]),
    envelope: [[f64; 3]; 2],
}

fn prop_hierarchy() -> PropHier {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docs/generative/prop5/prop5.stl"
    );
    let mesh = MeshRef::from_path(path).unwrap();
    let (lo, hi) = mesh.mesh.bbox();
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let diameter = 16.0;
    let s = diameter / span;
    let c = [22.0, 22.0, 12.0];
    let mid = [0, 1, 2].map(|a| 0.5 * (lo[a] + hi[a]));
    let transform = Transform {
        rotation: [1.0, 0.0, 0.0, 0.0],
        translation: [0, 1, 2].map(|a| c[a] - s * mid[a]),
        scale: s,
    };
    let bounds = mesh.mesh.bbox_transformed(&transform);
    let r = 0.5 * diameter + 0.3;
    let envelope = [
        [c[0] - r, c[1] - r, bounds.0[2] - 0.1],
        [c[0] + r, c[1] + r, bounds.1[2] + 0.1],
    ];
    PropHier {
        cfg: Config {
            collision: Collision::Regularized,
            smagorinsky: Some(0.14),
            ..Config::periodic([44, 44, 24], 0.51)
        },
        blocks: [
            Block::new([8, 8, 6], [36, 36, 18]),
            Block::new([5, 5, 6], [51, 51, 18]),
        ],
        motion: Motion::Steady {
            center: c,
            axis: ZAX,
            omega: 0.04 / (0.5 * diameter),
            velocity: [0.0; 3],
            ramp: 25.0,
        },
        mesh,
        transform,
        bounds,
        envelope,
    }
}

#[test]
fn gpu_hierarchy_spinning_prop5_matches_cpu() {
    let p = prop_hierarchy();
    let steps = 160u64;
    let body = || {
        Body::new(
            Shape::Mesh {
                mesh: p.mesh.clone(),
                transform: p.transform,
            },
            p.motion.clone(),
        )
        .with_bounds(p.bounds.0, p.bounds.1)
    };
    let t = std::time::Instant::now();
    let mut cpu = Hierarchy::new(p.cfg.clone(), Frame::LATTICE, &p.blocks).unwrap();
    let b = cpu.add_body(body(), Some(p.envelope)).unwrap();
    assert_eq!(cpu.body_level(b), 2);
    let mut lc = Vec::with_capacity(steps as usize);
    for _ in 0..steps {
        cpu.step();
        lc.push(cpu.body_load(0));
    }
    let t_cpu = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let mut generic = GpuHierarchy::new(ctx(), p.cfg.clone(), Frame::LATTICE, &p.blocks).unwrap();
    generic.add_body(body(), Some(p.envelope)).unwrap();
    let lg = generic.run_with_loads(steps).unwrap();
    let t_gen = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let mut fast = GpuHierarchy::new(ctx(), p.cfg.clone(), Frame::LATTICE, &p.blocks).unwrap();
    fast.set_body_update(BodyUpdate::Host);
    let bf = fast
        .add_mesh_body(
            p.mesh.clone(),
            p.transform,
            p.motion.clone(),
            Some(p.envelope),
        )
        .unwrap();
    assert_eq!(fast.body_level(bf), 2);
    let lf = fast.run_with_loads(steps).unwrap();
    let t_fast = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let mut dev = GpuHierarchy::new(ctx(), p.cfg.clone(), Frame::LATTICE, &p.blocks).unwrap();
    dev.add_mesh_body(
        p.mesh.clone(),
        p.transform,
        p.motion.clone(),
        Some(p.envelope),
    )
    .unwrap();
    let ld = dev.run_with_loads(steps).unwrap();
    let t_dev = t.elapsed().as_secs_f64();
    assert!(dev.level(2).body_update_on_device());
    let fine = cpu.level(2);
    let d = fine.dims();
    let (mut solid, mut mask_gen, mut mask_fast, mut mask_dev) = (0, 0, 0, 0);
    for z in 0..d[2] {
        for y in 0..d[1] {
            for x in 0..d[0] {
                let s = fine.is_solid(x, y, z);
                solid += usize::from(s);
                mask_gen += usize::from(s != generic.level(2).is_solid(x, y, z));
                mask_fast += usize::from(s != fast.level(2).is_solid(x, y, z));
                mask_dev += usize::from(s != dev.level(2).is_solid(x, y, z));
            }
        }
    }
    let (a, n) = (80usize, (steps - 80) as f64);
    let mean = |v: &dyn Fn(usize) -> f64| (a..steps as usize).map(v).sum::<f64>() / n;
    let (fz_c, tq_c) = (mean(&|s| lc[s].force[2]), mean(&|s| lc[s].torque[2]));
    let (fz_g, tq_g) = (mean(&|s| lg[s][0].force[2]), mean(&|s| lg[s][0].torque[2]));
    let (fz_f, tq_f) = (mean(&|s| lf[s][0].force[2]), mean(&|s| lf[s][0].torque[2]));
    let (fz_d, tq_d) = (mean(&|s| ld[s][0].force[2]), mean(&|s| ld[s][0].torque[2]));
    let rel = |x: f64, y: f64| (x / y - 1.0).abs();
    let counts_ok = (0..steps as usize)
        .all(|s| ld[s][0].covered == lc[s].covered && ld[s][0].refilled == lc[s].refilled);
    println!(
        "prop5 in a 3-level hierarchy, device update: thrust {fz_d:.5e} ({:.2e} from the CPU), axis torque {tq_d:.5e} ({:.2e}); level 2 mask differs in {mask_dev} cells; counts equal: {counts_ok}; wall time {t_dev:.1} s",
        rel(fz_d, fz_c),
        rel(tq_d, tq_c),
    );
    let worst = (a..steps as usize)
        .map(|s| (lg[s][0].force[2] - lc[s].force[2]).abs())
        .fold(0.0, f64::max)
        / fz_c.abs();
    let (du, dr) = hier_diff(&cpu, &generic);
    println!(
        "prop5 in a 3-level hierarchy ({} cells, {} cell updates per level 0 step, {solid} solid cells on level 2), {steps} level 0 steps, mean of the last {n}: \
         thrust (z) CPU {fz_c:.5e}, GPU generic {fz_g:.5e} ({:.2e}), GPU mesh path {fz_f:.5e} ({:.2e}); axis torque CPU {tq_c:.5e}, generic {tq_g:.5e} ({:.2e}), mesh path {tq_f:.5e} ({:.2e}); \
         worst step thrust deviation (generic) {worst:.2e} of the mean; fields GPU generic vs CPU max |du| {du:.2e}, max |drho| {dr:.2e}; level 2 masks differ in {mask_gen} (generic) and {mask_fast} (mesh path) cells; \
         wall time CPU {t_cpu:.1} s, GPU generic {t_gen:.1} s, GPU mesh path {t_fast:.1} s",
        cpu.total_cells(),
        generic.updates_per_step(),
        rel(fz_g, fz_c),
        rel(fz_f, fz_c),
        rel(tq_g, tq_c),
        rel(tq_f, tq_c),
    );
    assert_eq!(mask_gen, 0, "the generic GPU path voxelizes as the CPU");
    assert_eq!(mask_dev, 0, "the device update voxelizes as the CPU");
    assert!(counts_ok, "covered and refilled counts of the device update");
    assert!(
        rel(fz_d, fz_c) < 1e-3 && rel(tq_d, tq_c) < 1e-3,
        "device update GPU vs CPU"
    );
    assert!(mask_fast <= solid / 200, "row voxeliser: {mask_fast}");
    assert!(
        rel(fz_g, fz_c) < 1e-3 && rel(tq_g, tq_c) < 1e-3,
        "generic GPU vs CPU"
    );
    assert!(
        rel(fz_f, fz_c) < 2e-2 && rel(tq_f, tq_c) < 2e-2,
        "mesh path GPU vs CPU"
    );
}

/// Closed UV sphere of radius `r` about `c` (lattice units), `n` segments around.
fn sphere_mesh(c: [f64; 3], r: f64, n: usize) -> Mesh {
    let m = n / 2;
    let mut v = vec![[c[0], c[1], c[2] + r], [c[0], c[1], c[2] - r]];
    for i in 1..m {
        let th = std::f64::consts::PI * i as f64 / m as f64;
        for j in 0..n {
            let ph = 2.0 * std::f64::consts::PI * j as f64 / n as f64;
            v.push([
                c[0] + r * th.sin() * ph.cos(),
                c[1] + r * th.sin() * ph.sin(),
                c[2] + r * th.cos(),
            ]);
        }
    }
    let at = |i: usize, j: usize| (2 + (i - 1) * n + j % n) as u32;
    let mut t = Vec::new();
    for j in 0..n {
        t.push([0, at(1, j), at(1, j + 1)]);
        t.push([1, at(m - 1, j + 1), at(m - 1, j)]);
        for i in 1..m - 1 {
            t.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
            t.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
        }
    }
    Mesh::from_indexed(v, t).unwrap()
}

/// Closed cylinder of radius `r` and length `l` along z about `c`, `n` segments around.
fn cylinder_mesh(c: [f64; 3], r: f64, l: f64, n: usize) -> Mesh {
    let mut v = vec![[c[0], c[1], c[2] - 0.5 * l], [c[0], c[1], c[2] + 0.5 * l]];
    for k in 0..2 {
        for j in 0..n {
            let ph = 2.0 * std::f64::consts::PI * j as f64 / n as f64;
            v.push([
                c[0] + r * ph.cos(),
                c[1] + r * ph.sin(),
                c[2] + (k as f64 - 0.5) * l,
            ]);
        }
    }
    let at = |k: usize, j: usize| (2 + k * n + j % n) as u32;
    let mut t = Vec::new();
    for j in 0..n {
        t.push([0, at(0, j + 1), at(0, j)]);
        t.push([1, at(1, j), at(1, j + 1)]);
        t.push([at(0, j), at(0, j + 1), at(1, j + 1)]);
        t.push([at(0, j), at(1, j + 1), at(1, j)]);
    }
    Mesh::from_indexed(v, t).unwrap()
}

/// A mesh given in lattice units moving with `motion`.
fn lattice_body(mesh: Mesh, motion: Motion) -> MeshBody {
    MeshBody {
        mesh: MeshRef::new(mesh),
        transform: Transform::IDENTITY,
        motion,
        h: 1.0,
        origin: [-0.5; 3],
    }
}

/// Device body update against the CPU mask and the generic GPU path's links, step by step
/// (each step a new pose): cells that differ, links that one side has and the other not,
/// worst wall distance difference, ambiguous cells per step; then the same with the f32 answer
/// kept near the surface (no host decision).
fn device_vox_case(name: &str, mb: &MeshBody, dims: [usize; 3], steps: usize) -> (usize, usize, f64, usize) {
    let cfg = Config::periodic(dims, 0.8);
    let mut cpu = Solver::new(cfg.clone()).unwrap();
    cpu.add_body(mb.body()).unwrap();
    let mut generic = GpuSolver::with_context(ctx(), cfg.clone()).unwrap();
    generic.add_body(mb.body()).unwrap();
    let mut dev = GpuSolver::with_context(ctx(), cfg.clone()).unwrap();
    dev.add_mesh_body(mb).unwrap();
    let mut raw = GpuSolver::with_context(ctx(), cfg).unwrap();
    raw.add_mesh_body(mb).unwrap();
    raw.set_device_body_options(false, true);
    let (mut mask, mut mask_raw, mut link_diff, mut worst, mut solid) = (0, 0, 0, 0.0f64, 0);
    for _ in 0..steps {
        cpu.step();
        generic.step();
        dev.step();
        raw.step();
        let (od, or) = (dev.body_owners(), raw.body_owners());
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let i = (z * dims[1] + y) * dims[0] + x;
                    let s = cpu.is_solid(x, y, z);
                    solid += usize::from(s);
                    mask += usize::from(s != (od[i] != 0));
                    mask_raw += usize::from(s != (or[i] != 0));
                }
            }
        }
        let lg = generic.body_links().unwrap();
        let ld = dev.body_links().unwrap();
        let (mut a, mut b) = (0, 0);
        while a < lg.len() || b < ld.len() {
            let ka = lg.get(a).map(|l| (l.0, l.1));
            let kb = ld.get(b).map(|l| (l.0, l.1));
            match (ka, kb) {
                (Some(x), Some(y)) if x == y => {
                    worst = worst.max((lg[a].2 - ld[b].2).abs() as f64);
                    a += 1;
                    b += 1;
                }
                (Some(x), Some(y)) if x < y => {
                    link_diff += 1;
                    a += 1;
                }
                (Some(_), None) => {
                    link_diff += 1;
                    a += 1;
                }
                _ => {
                    link_diff += 1;
                    b += 1;
                }
            }
        }
    }
    let st = dev.body_stats();
    println!(
        "{name}: {steps} poses, {} solid cells per pose; device mask differs from the CPU in {mask} cells ({mask_raw} with the f32 answer kept near the surface); links differ in {link_diff}, worst wall distance difference {worst:.2e}; {:.1} ambiguous cells per step",
        solid / steps,
        st.ambiguous_total as f64 / st.device_steps.max(1) as f64
    );
    (mask, link_diff, worst, mask_raw)
}

#[test]
fn gpu_device_voxelizer_matches_cpu_on_poses() {
    let n = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|x| x / l)
    };
    let c = [24.0, 24.0, 24.0];
    let cases = [
        (
            "sphere r 9.3, moving and spinning",
            lattice_body(
                sphere_mesh(c, 9.3, 48),
                Motion::Steady {
                    center: c,
                    axis: n([0.3, -0.5, 1.0]),
                    omega: 0.21,
                    velocity: [0.37, -0.23, 0.11],
                    ramp: 0.0,
                },
            ),
            [48, 48, 48],
        ),
        (
            "cylinder r 6.2 l 19, tumbling",
            lattice_body(
                cylinder_mesh(c, 6.2, 19.0, 40),
                Motion::Steady {
                    center: c,
                    axis: n([1.0, 0.4, 0.2]),
                    omega: 0.17,
                    velocity: [0.0, 0.13, 0.29],
                    ramp: 0.0,
                },
            ),
            [48, 48, 48],
        ),
    ];
    for (name, mb, dims) in &cases {
        let (mask, links, worst, _) = device_vox_case(name, mb, *dims, 12);
        assert_eq!(mask, 0, "{name}: mask");
        assert_eq!(links, 0, "{name}: links");
        assert!(worst < 1e-3, "{name}: wall distance {worst}");
    }
    // prop5 tumbling about a tilted axis, 7 degrees per step.
    let mut mb = prop5_body(96, 40, 77.0, 0.0, 0.0);
    if let Motion::Steady { center, .. } = mb.motion {
        mb.motion = Motion::Steady {
            center,
            axis: n([0.15, 0.1, 1.0]),
            omega: 0.123,
            velocity: [0.0; 3],
            ramp: 0.0,
        };
    }
    let (mask, links, worst, _) = device_vox_case("prop5 tumbling", &mb, [96, 96, 40], 12);
    assert_eq!(mask, 0, "prop5: mask");
    assert_eq!(links, 0, "prop5: links");
    assert!(worst < 1e-3, "prop5: wall distance {worst}");
}

/// A forced disk (actuator disk) on the finest of three levels in a periodic box, relaxation
/// time near 1/2 with the Smagorinsky model: once its turbulent jet crosses the level interfaces
/// the hierarchy's momentum must still grow by exactly the applied impulse. With the strain rate
/// of the restriction band taken from the cubic through 4 children per axis (negative weights),
/// the jet gained 20 % more momentum than the force gave it by step 5000 (75 % in the last
/// 500 steps), the same on the CPU; the hover bench's thrust swings came from that.
#[test]
fn gpu_hierarchy_forced_jet_conserves_momentum() {
    let (steps, tau2, g) = (5000u64, 0.5005, 2.5e-4);
    let tau0 = 0.5 + (tau2 - 0.5) / 4.0;
    let cfg = Config { collision: Collision::Regularized, smagorinsky: Some(0.14), ..Config::periodic([128, 128, 80], tau0) };
    let blocks = [Block::new([36, 36, 28], [92, 92, 52]), Block::new([8, 8, 16], [104, 104, 32])];
    let mut h = GpuHierarchy::new(ctx(), cfg, Frame::LATTICE, &blocks).unwrap();
    // Disk of radius 20 (level 0 cells) at the centre of the finest block, pushing along -z.
    let c = [64.0, 64.0, 40.0];
    let mut total = 0.0;
    for l in 0..h.levels() {
        let geo = h.geometry(l).clone();
        let owned = h.owned(l).to_vec();
        let d = geo.dims;
        let field: Vec<[f64; 3]> = (0..d[0] * d[1] * d[2])
            .map(|i| {
                let p = geo.to_physical([(i % d[0]) as f64, ((i / d[0]) % d[1]) as f64, (i / (d[0] * d[1])) as f64]);
                let rr = ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt() / 20.0;
                let zz = (p[2] - c[2]) / 0.5;
                let f = -g * (-(rr.powi(8))).exp() * (-(zz * zz)).exp();
                if owned[i] {
                    total += f * geo.dx.powi(3);
                }
                // A force density halves in lattice units per level (acoustic scaling).
                [0.0, 0.0, f * geo.dx]
            })
            .collect();
        h.level_mut(l).set_force_field(field);
    }
    h.init(|_| (1.0, [0.0; 3]));
    let p0 = h.momentum().unwrap();
    let m0 = h.mass().unwrap();
    let chunk = steps / 10;
    let mut prev = p0;
    let mut worst: f64 = 0.0;
    for k in 1..=10u64 {
        h.run(chunk).unwrap();
        let p = h.momentum().unwrap();
        let ratio = (p[2] - prev[2]) / (total * chunk as f64);
        println!(
            "step {}: momentum gained over the last {chunk} steps / impulse {ratio:.4}, since the start {:.4}, mass change {:+.2e}",
            k * chunk,
            (p[2] - p0[2]) / (total * (k * chunk) as f64),
            h.mass().unwrap() / m0 - 1.0
        );
        worst = worst.max((ratio - 1.0).abs());
        prev = p;
    }
    assert!(worst < 0.01, "momentum gained against the applied impulse, worst chunk off by {worst:.4}");
}
