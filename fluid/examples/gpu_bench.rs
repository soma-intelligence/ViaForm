//! MLUPS of the CPU solver and the GPU solver (feature `gpu`) on the same cases.
//!
//! `cargo run --release -p viaform-fluid --features gpu --example gpu_bench [sizes] [cpu=0]`
//! (sizes default `128,256`; `cpu=0` skips the CPU runs). MLUPS = million cell updates per
//! second, wall clock, after warm-up steps.

use std::time::Instant;

use viaform_fluid::geometry::Shape;
use viaform_fluid::gpu::{GpuContext, GpuSolver};
use viaform_fluid::{Collision, Config, Face, Solver};

/// The two cases: a periodic box (bulk cells only) and a sphere in a wind tunnel (LES, slip
/// sides, inlet, outlet with sponge, interpolated bounce-back).
fn case(n: usize, tunnel: bool) -> (Config, Option<Shape>) {
    if !tunnel {
        return (Config::periodic([n, n, n], 0.6), None);
    }
    let cfg = Config {
        dims: [n, n, n],
        tau: 0.51,
        collision: Collision::Regularized,
        smagorinsky: Some(0.14),
        body_force: [0.0; 3],
        faces: [
            Face::Velocity {
                velocity: [0.05, 0.0, 0.0],
                profile: Default::default(),
            },
            Face::Pressure { density: 1.0 },
            Face::Slip,
            Face::Slip,
            Face::Slip,
            Face::Slip,
        ],
    };
    let c = n as f64 / 2.0;
    (
        cfg,
        Some(Shape::Sphere {
            center: [n as f64 / 4.0, c, c],
            radius: n as f64 / 10.0,
        }),
    )
}

fn mask(n: usize, s: &Shape) -> Vec<bool> {
    let mut m = vec![false; n * n * n];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                m[(z * n + y) * n + x] = s.contains([x as f64, y as f64, z as f64]);
            }
        }
    }
    m
}

fn cpu_mlups(n: usize, tunnel: bool, steps: u64) -> f64 {
    let (cfg, shape) = case(n, tunnel);
    let mut s = Solver::new(cfg).expect("cpu solver");
    if let Some(sh) = &shape {
        s.set_solid_mask(&mask(n, sh)).expect("mask");
        s.set_wall_distance(|p, d| sh.ray_hit(p, d).filter(|t| *t <= 1.0));
        s.set_sponge(n / 8, 0.1);
        s.init(|_, _, _| (1.0, [0.05, 0.0, 0.0]));
    }
    s.run(2);
    let t = Instant::now();
    s.run(steps);
    (n * n * n) as f64 * steps as f64 / t.elapsed().as_secs_f64() / 1e6
}

fn gpu_mlups(ctx: &GpuContext, n: usize, tunnel: bool, steps: u64) -> f64 {
    let (cfg, shape) = case(n, tunnel);
    let mut s = GpuSolver::with_context(ctx, cfg).expect("gpu solver");
    if let Some(sh) = &shape {
        s.set_solid_mask(&mask(n, sh)).expect("mask");
        s.set_wall_distance(|p, d| sh.ray_hit(p, d).filter(|t| *t <= 1.0));
        s.set_sponge(n / 8, 0.1);
        s.init(|_, _, _| (1.0, [0.05, 0.0, 0.0]));
    }
    s.run(10);
    s.sync().expect("sync");
    let t = Instant::now();
    s.run(steps);
    s.sync().expect("sync");
    let r = (n * n * n) as f64 * steps as f64 / t.elapsed().as_secs_f64() / 1e6;
    // Any NaN would show in the first cell's density.
    let m = s.macroscopic().expect("readback");
    assert!(m.iter().all(|v| v[0].is_finite()), "diverged");
    r
}

fn main() {
    let mut sizes = vec![128usize, 256];
    let mut cpu = true;
    for a in std::env::args().skip(1) {
        if a == "cpu=0" {
            cpu = false;
        } else {
            sizes = a.split(',').filter_map(|v| v.parse().ok()).collect();
        }
    }
    let ctx = GpuContext::new().expect("GPU");
    println!(
        "GPU: {}, CPU threads: {}",
        ctx.adapter_name(),
        rayon::current_num_threads()
    );
    if let Ok(o) = std::process::Command::new("uptime").output() {
        print!("load: {}", String::from_utf8_lossy(&o.stdout));
    }
    println!("| Case | Cells | CPU MLUPS | GPU MLUPS | GPU / CPU |");
    println!("|---|---|---|---|---|");
    for &n in &sizes {
        for tunnel in [false, true] {
            let name = if tunnel {
                "sphere tunnel, regularized + LES"
            } else {
                "periodic box, regularized"
            };
            let gpu_steps = if n >= 256 { 100 } else { 300 };
            let g = gpu_mlups(&ctx, n, tunnel, gpu_steps);
            let c = if cpu {
                cpu_mlups(n, tunnel, if n >= 256 { 5 } else { 20 })
            } else {
                f64::NAN
            };
            println!("| {name} | {n}^3 | {c:.1} | {g:.0} | {:.0}x |", g / c);
        }
    }
    if let Ok(o) = std::process::Command::new("uptime").output() {
        print!("load after: {}", String::from_utf8_lossy(&o.stdout));
    }
}
