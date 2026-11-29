//! MLUPS of the CPU solver and the GPU solver (feature `gpu`) on the same cases.
//!
//! `cargo run --release -p viaform-fluid --features gpu --example gpu_bench [sizes] [cpu=0]
//! [static=0] [prop=0] [body=none|mesh|generic] [steps=N]` (sizes default `128,256`; `cpu=0`
//! skips the CPU runs, `static=0` the static cases, `prop=0` the spinning prop5 cases, `body=`
//! runs one prop5 variant only, `steps=` sets the timed prop5 steps; one variant per process
//! under `/usr/bin/time` gives the host CPU time apart from the wall time). MLUPS = million cell updates per second,
//! wall clock, after warm-up steps.
//!
//! The prop5 cases: docs/generative/prop5/prop5.stl spinning about its axis in a periodic box,
//! 0.6 of the box across, tip speed 0.04, regularized + LES, on the GPU with the body on the mesh
//! fast path (row voxeliser), on the generic path (winding number per cell) and without the body;
//! the host update time per step is split into inside tests, link ray hits and the rest.

use std::time::Instant;

use viaform_fluid::geometry::Shape;
use viaform_fluid::gpu::{GpuContext, GpuSolver, MeshBody};
use viaform_fluid::mesh::{MeshRef, Transform};
use viaform_fluid::motion::Motion;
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

fn prop5(n: usize) -> MeshBody {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docs/generative/prop5/prop5.stl"
    );
    let mesh = MeshRef::from_path(path).expect("prop5.stl");
    let (lo, hi) = mesh.mesh.bbox();
    let diameter = 0.6 * n as f64;
    let h = (hi[0] - lo[0]).max(hi[1] - lo[1]) / diameter;
    let c = [(n as f64 - 1.0) / 2.0; 3];
    let mid = [0, 1, 2].map(|a| 0.5 * (lo[a] + hi[a]));
    MeshBody {
        mesh,
        transform: Transform::IDENTITY,
        motion: Motion::Steady {
            center: c,
            axis: [0.0, 0.0, 1.0],
            omega: 0.04 / (0.5 * diameter),
            velocity: [0.0; 3],
            ramp: 0.0,
        },
        h,
        origin: [0, 1, 2].map(|a| mid[a] - (c[a] + 0.5) * h),
    }
}

/// (body = 0 none, 1 mesh path, 2 generic path) -> (MLUPS, host ms per step split as
/// (total, inside tests, links), links, scatter records and kB uploaded per step).
fn prop_mlups(
    ctx: &GpuContext,
    n: usize,
    body: u8,
    steps: u64,
) -> (f64, [f64; 3], usize, usize, f64) {
    let cfg = Config {
        collision: Collision::Regularized,
        smagorinsky: Some(0.14),
        ..Config::periodic([n, n, n], 0.51)
    };
    let mut s = GpuSolver::with_context(ctx, cfg).expect("gpu solver");
    let mb = prop5(n);
    match body {
        1 => {
            s.add_mesh_body(&mb).expect("body");
        }
        2 => {
            s.add_body(mb.body()).expect("body");
        }
        _ => {}
    }
    s.run(5);
    s.sync().expect("sync");
    let before = s.body_stats();
    let t = Instant::now();
    s.run(steps);
    s.sync().expect("sync");
    let r = (n * n * n) as f64 * steps as f64 / t.elapsed().as_secs_f64() / 1e6;
    let st = s.body_stats();
    let k = 1e3 / steps as f64;
    let host = [
        (st.host_seconds - before.host_seconds) * k,
        (st.voxelize_seconds - before.voxelize_seconds) * k,
        (st.link_seconds - before.link_seconds) * k,
    ];
    let kb = (st.uploaded_bytes - before.uploaded_bytes) as f64 / steps as f64 / 1e3;
    if body > 0 {
        let l = s.body_load(0).expect("load");
        assert!(l.force.iter().all(|v| v.is_finite()), "diverged");
    }
    (r, host, st.links, st.scattered, kb)
}

fn main() {
    let mut sizes = vec![128usize, 256];
    let mut cpu = true;
    let mut statics = true;
    let mut prop = true;
    let mut only: Option<u8> = None;
    let mut steps_arg: Option<u64> = None;
    for a in std::env::args().skip(1) {
        if let Some(v) = a.strip_prefix("body=") {
            only = Some(match v {
                "none" => 0,
                "mesh" => 1,
                _ => 2,
            });
            continue;
        }
        if let Some(v) = a.strip_prefix("steps=") {
            steps_arg = v.parse().ok();
            continue;
        }
        if a == "cpu=0" {
            cpu = false;
        } else if a == "static=0" {
            statics = false;
        } else if a == "prop=0" {
            prop = false;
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
    if prop {
        println!(
            "| Spinning prop5, GPU | Cells | MLUPS | host ms / step (all, inside, links) | links | changed cells | kB / step |"
        );
        println!("|---|---|---|---|---|---|---|");
        for &n in &sizes {
            let steps = steps_arg.unwrap_or(if n >= 256 { 40 } else { 100 });
            for (body, name) in [(0u8, "no body"), (1, "mesh path"), (2, "generic path")] {
                if only.is_some_and(|o| o != body) {
                    continue;
                }
                let k = if body == 2 && steps_arg.is_none() {
                    steps / 4
                } else {
                    steps
                };
                let (r, h, l, sc, kb) = prop_mlups(&ctx, n, body, k);
                println!(
                    "| {name} | {n}^3 | {r:.0} | {:.1}, {:.1}, {:.1} | {l} | {sc} | {kb:.0} |",
                    h[0], h[1], h[2]
                );
            }
        }
    }
    if !statics {
        if let Ok(o) = std::process::Command::new("uptime").output() {
            print!("load after: {}", String::from_utf8_lossy(&o.stdout));
        }
        return;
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
