//! Moving rigid bodies: Taylor-Couette (rotating inner cylinder), Galilean check (moving body
//! against a fixed body in a stream), momentum balance in a periodic box, a fixed body equal to
//! a static solid, and determinism across thread counts.

use viaform_fluid::geometry::Shape;
use viaform_fluid::motion::{Body, Motion};
use viaform_fluid::solver::Refill;
use viaform_fluid::{Collision, Config, Face, Solver};

const Z: [f64; 3] = [0.0, 0.0, 1.0];

fn cylinder(c: [f64; 3], r: f64) -> Shape {
    Shape::Cylinder {
        center: c,
        axis: Z,
        radius: r,
        length: None,
    }
}

struct Couette {
    profile_l2: f64,
    torque_ratio: f64,
    steps: u64,
}

/// Inner cylinder of radius `r2 / 2` turning at wall speed `uw` inside a fixed cylinder of
/// radius `r2`, 2D (one periodic cell along z).
fn taylor_couette(r2: f64, uw: f64, tau: f64) -> Couette {
    let r1 = 0.5 * r2;
    let n = (2.0 * r2).ceil() as usize + 6;
    let c = (n as f64 - 1.0) / 2.0;
    let center = [c, c, 0.0];
    let omega = uw / r1;
    let mut s = Solver::new(Config {
        collision: Collision::Regularized,
        ..Config::periodic([n, n, 1], tau)
    })
    .unwrap();
    let mut mask = vec![false; n * n];
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            mask[y * n + x] = dx * dx + dy * dy > r2 * r2;
        }
    }
    s.set_solid_mask(&mask).unwrap();
    let outer = cylinder(center, r2);
    s.set_wall_distance(|p, d| outer.ray_hit(p, d).filter(|t| *t <= 1.0));
    let body = Body::new(cylinder(center, r1), Motion::rotation(center, Z, omega))
        .with_bounds([c - r1, c - r1, 0.0], [c + r1, c + r1, 0.0]);
    s.add_body(body).unwrap();
    let (steps, ok) = s.run_to_steady(400_000, 500, 1e-10);
    assert!(ok, "Taylor-Couette R2 = {r2} did not converge");
    let nu = s.viscosity();
    let k = r1 * r1 / (r2 * r2 - r1 * r1);
    let a = -omega * k;
    let b = omega * r2 * r2 * k;
    let (mut e, mut m) = (0.0, 0.0);
    for y in 0..n {
        for x in 0..n {
            if s.is_solid(x, y, 0) {
                continue;
            }
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            let r = (dx * dx + dy * dy).sqrt();
            if r <= r1 || r >= r2 {
                continue;
            }
            let u = s.velocity(x, y, 0);
            let ut = (-dy * u[0] + dx * u[1]) / r;
            let ua = a * r + b / r;
            e += (ut - ua) * (ut - ua);
            m += ua * ua;
        }
    }
    let torque = s.body_axis_torque(0).unwrap();
    let analytic = 4.0 * std::f64::consts::PI * nu * omega * r1 * r1 * r2 * r2 / (r2 * r2 - r1 * r1);
    Couette {
        profile_l2: (e / m).sqrt(),
        torque_ratio: -torque / analytic,
        steps,
    }
}

#[test]
fn taylor_couette_profile_and_torque() {
    let mut errs = vec![];
    for r2 in [8.0, 16.0, 32.0] {
        let r = taylor_couette(r2, 0.01, 0.8);
        println!(
            "Taylor-Couette R2 = {r2}, R1 = {}: {} steps, profile L2 {:.3e}, torque / analytic {:.5} ({:+.2} %)",
            r2 / 2.0,
            r.steps,
            r.profile_l2,
            r.torque_ratio,
            (r.torque_ratio - 1.0) * 100.0
        );
        errs.push((r.profile_l2, (r.torque_ratio - 1.0).abs()));
    }
    // A few percent at modest resolution, and better with resolution.
    assert!(errs[1].0 < 0.02, "profile at R2 = 16: {}", errs[1].0);
    assert!(errs[1].1 < 0.03, "torque at R2 = 16: {}", errs[1].1);
    assert!(errs[2].0 < errs[0].0, "profile does not converge: {errs:?}");
    assert!(errs[2].1 < 0.02, "torque at R2 = 32: {}", errs[2].1);
}

/// Drag history of a cylinder of diameter 10 in a periodic 96 x 48 box: `moving` = the body
/// moves at +U through fluid at rest; otherwise the body is a static solid and the fluid starts
/// at -U. Returns the x force per step: for the moving body, the force (Galilean-invariant
/// links) and the exchange force (plain links plus covered and refilled cells).
fn galilean_case(moving: bool, steps: usize, refill: Refill) -> Vec<[f64; 2]> {
    let (nx, ny) = (96, 48);
    let u0 = 0.02;
    let c = [30.0, 23.5, 0.0];
    let r = 5.0;
    let mut s = Solver::new(Config::periodic([nx, ny, 1], 0.65)).unwrap();
    s.set_refill(refill);
    let shape = cylinder(c, r);
    if moving {
        let body = Body::new(shape, Motion::translation(c, [u0, 0.0, 0.0]))
            .with_bounds([c[0] - r, c[1] - r, 0.0], [c[0] + r, c[1] + r, 0.0]);
        s.add_body(body).unwrap();
    } else {
        let mut mask = vec![false; nx * ny];
        for y in 0..ny {
            for x in 0..nx {
                mask[y * nx + x] = shape.contains([x as f64, y as f64, 0.0]);
            }
        }
        s.set_solid_mask(&mask).unwrap();
        s.set_wall_distance(|p, d| shape.ray_hit(p, d));
        s.init(|_, _, _| (1.0, [-u0, 0.0, 0.0]));
    }
    let mut out = Vec::with_capacity(steps);
    for _ in 0..steps {
        s.step();
        out.push(if moving {
            let l = s.body_load(0);
            [l.force[0], l.exchange_force[0]]
        } else {
            [s.force()[0]; 2]
        });
    }
    out
}

/// Step-to-step jitter of a load history from `k0` on: rms of the second difference
/// `f(k+1) - 2 f(k) + f(k-1)` over the mean. Slow waves (the acoustic ringing of a periodic box
/// after an impulsive start) hardly enter it; a jump at one step does.
fn jitter(a: &[f64], k0: usize) -> f64 {
    let n = a.len();
    let mean = a[k0..].iter().sum::<f64>() / (n - k0) as f64;
    let d2: f64 = (k0 + 1..n - 1)
        .map(|k| (a[k + 1] - 2.0 * a[k] + a[k - 1]).powi(2))
        .sum();
    (d2 / (n - k0 - 2) as f64).sqrt() / mean.abs()
}

/// Impulse error against the fixed body, worst 250-step window, scatter about a 50-step running
/// mean and step-to-step jitter (both in mean drag) of the moving body's `force` and
/// `exchange_force`.
fn galilean_stats(a: &[[f64; 2]], b: &[[f64; 2]], label: &str) -> [[f64; 4]; 2] {
    let steps = a.len();
    let names = ["force (GI links)", "exchange_force (links + cells)"];
    let mut res = [[0.0f64; 4]; 2];
    for (v, name) in names.iter().enumerate() {
        // Windows of 250 steps after the start-up (the body crosses 5 cells per window).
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
        let series: Vec<f64> = a.iter().map(|f| f[v]).collect();
        let jt = jitter(&series, 300);
        println!(
            "{label} refill, {name}: impulse 250..{steps} moving {ia:.6e}, fixed {ib:.6e}, {:+.3} %; worst 250-step window {:.3} %; scatter about a 50-step mean {:.1} %, step jitter {:.2} % of the mean drag",
            (ia / ib - 1.0) * 100.0,
            worst * 100.0,
            sc * 100.0,
            jt * 100.0
        );
        res[v] = [(ia / ib - 1.0).abs(), worst, sc, jt];
    }
    res
}

#[test]
fn moving_body_matches_fixed_body_in_a_stream() {
    let steps = 3000;
    let b = galilean_case(false, steps, Refill::default());
    // Drag points along -x in both frames.
    assert!(b[250..].iter().map(|f| f[0]).sum::<f64>() < 0.0);
    // The fixed body has the same slow scatter (the periodic box rings after the impulsive
    // start) but almost no step jitter: that part is the moving body's own.
    let fixed: Vec<f64> = b.iter().map(|f| f[0]).collect();
    let fj = jitter(&fixed, 300);
    println!("fixed body: step jitter {:.2} % of the mean drag", fj * 100.0);
    let old = galilean_stats(&galilean_case(true, steps, Refill::Equilibrium), &b, "equilibrium");
    let res = galilean_stats(&galilean_case(true, steps, Refill::NonEquilibrium), &b, "non-equilibrium");
    for r in [old, res] {
        assert!(r[0][0] < 0.03, "impulse {:?}", r[0]);
        assert!(r[0][1] < 0.05, "worst window {:?}", r[0]);
        assert!(r[1][0] < 0.03, "exchange impulse {:?}", r[1]);
        // The Galilean-invariant force is the smooth one.
        assert!(r[0][2] < 0.5 * r[1][2], "scatter {r:?}");
        assert!(r[0][3] < 0.5 * r[1][3], "jitter {r:?}");
    }
    // The non-equilibrium refill takes most of the step jitter out of the force.
    assert!(res[0][3] < 0.5 * old[0][3], "jitter {:.4} against {:.4}", res[0][3], old[0][3]);
    assert!(fj < 0.5 * res[0][3]);
}

#[test]
fn momentum_balance_in_a_periodic_box() {
    // A sphere moving obliquely and spinning through a periodic box: the fluid's momentum
    // change equals minus the impulse on the body.
    let mut s = Solver::new(Config::periodic([32, 24, 24], 0.7)).unwrap();
    let c = [10.0, 12.0, 12.0];
    let motion = Motion::Steady {
        center: c,
        axis: [0.0, 1.0, 1.0],
        omega: 0.004,
        velocity: [0.03, 0.01, -0.005],
        ramp: 60.0,
    };
    s.add_body(Body::shapes(
        vec![Shape::Sphere {
            center: c,
            radius: 4.3,
        }],
        motion,
    ))
    .unwrap();
    let p0 = s.fluid_momentum();
    let (mut ie, mut ig) = ([0.0; 3], [0.0; 3]);
    let (mut covered, mut refilled) = (0, 0);
    for _ in 0..1200 {
        s.step();
        let l = s.body_load(0);
        for a in 0..3 {
            ie[a] += l.exchange_force[a];
            ig[a] += l.force[a];
        }
        covered += l.covered;
        refilled += l.refilled;
    }
    let p1 = s.fluid_momentum();
    let dp = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let ex = [dp[0] + ie[0], dp[1] + ie[1], dp[2] + ie[2]];
    let gi = [dp[0] + ig[0], dp[1] + ig[1], dp[2] + ig[2]];
    println!(
        "fluid momentum change {dp:?}, exchange impulse {ie:?}, GI impulse {ig:?}; \
         residual exchange {:.3e}, GI {:.3e} ({:.2} % of |dp|); {covered} covered, {refilled} refilled",
        norm(ex),
        norm(gi),
        norm(gi) / norm(dp) * 100.0
    );
    assert!(covered > 100 && refilled > 100);
    assert!(norm(dp) > 1e-2, "the body should push the fluid: {dp:?}");
    assert!(norm(ex) < 1e-10 * (1.0 + norm(dp)), "exchange balance {ex:?}");
    assert!(norm(gi) < 0.01 * norm(dp), "GI balance {gi:?}");
}

#[test]
fn fixed_body_equals_static_solid() {
    // A body with zero motion takes the same interpolated bounce-back as a static solid with
    // the same wall distances: identical populations and force.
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
    let mut a = Solver::new(cfg.clone()).unwrap();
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
    let mut b = Solver::new(cfg).unwrap();
    b.add_body(Body::shapes(vec![shape.clone()], Motion::Fixed))
        .unwrap();
    a.run(300);
    b.run(300);
    assert!(a.populations() == b.populations(), "populations differ");
    let (fa, fb) = (a.force(), b.body_load(0).force);
    for k in 0..3 {
        assert!((fa[k] - fb[k]).abs() < 1e-12 * (1.0 + fa[k].abs()), "{fa:?} {fb:?}");
    }
}

fn det_case() -> Solver {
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
    let mut s = Solver::new(cfg).unwrap();
    for z in 0..14 {
        for y in 0..18 {
            if (y as f64 - 9.0).powi(2) + (z as f64 - 7.0).powi(2) < 4.0 {
                s.set_solid(18, y, z, true);
            }
        }
    }
    // A spinning, drifting box and a sphere crossing the periodic z faces.
    let c = [8.0, 9.0, 7.0];
    s.add_body(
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
    )
    .unwrap();
    s.add_body(Body::shapes(
        vec![Shape::Sphere {
            center: [14.0, 9.0, 12.0],
            radius: 2.5,
        }],
        Motion::translation([14.0, 9.0, 12.0], [0.0, 0.0, 0.04]),
    ))
    .unwrap();
    s.torque_center = c;
    s
}

#[test]
fn moving_bodies_bitwise_identical_on_any_thread_count() {
    let mut runs = vec![];
    for threads in [1, 2, 5, 16] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let r = pool.install(|| {
            let mut s = det_case();
            s.run(120);
            let pops: Vec<u64> = s.populations().iter().map(|v| v.to_bits()).collect();
            let loads: Vec<u64> = (0..2)
                .flat_map(|b| {
                    let l = s.body_load(b);
                    [l.force, l.torque, l.exchange_force]
                        .into_iter()
                        .flatten()
                        .map(f64::to_bits)
                        .collect::<Vec<_>>()
                })
                .collect();
            let f = s.force().map(f64::to_bits);
            (pops, loads, f)
        });
        runs.push(r);
    }
    for r in &runs[1..] {
        assert!(r.0 == runs[0].0, "populations differ");
        assert_eq!(r.1, runs[0].1);
        assert_eq!(r.2, runs[0].2);
    }
    assert!(runs[0].0.iter().all(|b| f64::from_bits(*b).is_finite()));
}

/// Cylinder of radius 5 at `c` moving at 0.02 along x through a box periodic on every axis
/// and `nz` cells along z: a finite cylinder of length `len` (bounds from its bounding sphere,
/// so the solver sweeps a window along z) or an unbounded one (no bounds, whole-grid sweep).
fn periodic_z_case(finite: Option<f64>, nz: usize) -> Solver {
    let c = [20.0, 15.5, 0.5 * (nz as f64 - 1.0)];
    let mut s = Solver::new(Config::periodic([48, 32, nz], 0.65)).unwrap();
    let shape = Shape::Cylinder {
        center: c,
        axis: Z,
        radius: 5.0,
        length: finite,
    };
    s.add_body(Body::shapes(
        vec![shape],
        Motion::translation(c, [0.02, 0.0, 0.0]),
    ))
    .unwrap();
    s
}

#[test]
fn body_on_a_thin_periodic_axis_is_voxelized() {
    // One cell along a periodic z: the finite cylinder (length 2) covers the same cells as the
    // unbounded one, so the two runs agree bit for bit.
    let mut a = periodic_z_case(Some(2.0), 1);
    let mut b = periodic_z_case(None, 1);
    let mut cells = 0;
    for _ in 0..200 {
        a.step();
        b.step();
    }
    for y in 0..32 {
        for x in 0..48 {
            cells += usize::from(a.is_solid(x, y, 0));
            assert_eq!(a.is_solid(x, y, 0), b.is_solid(x, y, 0), "mask at {x} {y}");
        }
    }
    let (fa, fb) = (a.body_load(0).force, b.body_load(0).force);
    println!("thin periodic axis: {cells} body cells, force finite {fa:?}, unbounded {fb:?}");
    assert!(cells > 60, "the body is missing: {cells} cells");
    assert!(fa[0] < 0.0, "no drag: {fa:?}");
    assert!(a.populations() == b.populations(), "populations differ");
}

#[test]
fn body_spanning_a_periodic_axis_is_voxelized() {
    // Six cells along a periodic z, a finite cylinder exactly as long as the box: its sweep
    // window must cover the period where the geometry is, not the cells below the domain.
    let mut a = periodic_z_case(Some(6.0), 6);
    let mut b = periodic_z_case(None, 6);
    let (mut fa, mut fb) = (0.0, 0.0);
    for k in 0..150 {
        a.step();
        b.step();
        for z in 0..6 {
            for y in 0..32 {
                for x in 0..48 {
                    assert_eq!(a.is_solid(x, y, z), b.is_solid(x, y, z), "mask at {x} {y} {z}, step {k}");
                }
            }
        }
        if k >= 50 {
            fa += a.body_load(0).force[0];
            fb += b.body_load(0).force[0];
        }
    }
    println!("spanning periodic axis: mean drag finite {:.5e}, unbounded {:.5e}", fa / 100.0, fb / 100.0);
    assert!(fb < 0.0);
    assert!((fa / fb - 1.0).abs() < 0.02, "{fa} {fb}");
}

/// prop5 (docs/generative/prop5/prop5.stl) 56 cells across, spinning at a tip speed of 0.04
/// after a 100-step ramp in a periodic 72 x 72 x 20 box, regularized + LES at tau 0.52 (or
/// `VF_TAU`): thrust and axis torque jitter with both refills. A measurement, not a check
/// (`-- --ignored`, about 5 s).
#[test]
#[ignore]
fn spinning_prop5_load_jitter() {
    use viaform_fluid::mesh::{MeshRef, Transform};
    let (n, nz, steps) = (72usize, 20usize, 500usize);
    let diameter = 56.0;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/generative/prop5/prop5.stl");
    if !std::path::Path::new(path).exists() {
        eprintln!(
            "spinning_prop5_load_jitter: skipped, {path} is missing (regenerate it with the prop5 example)"
        );
        return;
    }
    let mesh = MeshRef::from_path(path).unwrap();
    let (lo, hi) = mesh.mesh.bbox();
    let h = (hi[0] - lo[0]).max(hi[1] - lo[1]) / diameter;
    let c = [(n as f64 - 1.0) / 2.0, (n as f64 - 1.0) / 2.0, (nz as f64 - 1.0) / 2.0];
    let mid = [0, 1, 2].map(|a| 0.5 * (lo[a] + hi[a]));
    let origin = [0, 1, 2].map(|a| mid[a] - (c[a] + 0.5) * h);
    let motion = Motion::Steady {
        center: c,
        axis: Z,
        omega: 0.04 / (0.5 * diameter),
        velocity: [0.0; 3],
        ramp: 100.0,
    };
    let body = Body::new(
        Shape::Mesh {
            mesh: mesh.clone(),
            transform: Transform::IDENTITY,
        },
        motion,
    )
    .on_grid(h, origin)
    .with_bounds(lo, hi);
    let tau: f64 = std::env::var("VF_TAU").ok().and_then(|v| v.parse().ok()).unwrap_or(0.52);
    for refill in [Refill::Equilibrium, Refill::NonEquilibrium] {
        let t = std::time::Instant::now();
        let mut s = Solver::new(Config {
            collision: Collision::Regularized,
            smagorinsky: Some(0.14),
            ..Config::periodic([n, n, nz], tau)
        })
        .unwrap();
        s.set_refill(refill);
        s.add_body(body.clone()).unwrap();
        let (mut fz, mut tq, mut flips) = (vec![], vec![], 0);
        for k in 0..steps {
            s.step();
            let l = s.body_load(0);
            fz.push(l.force[2]);
            tq.push(l.torque[2]);
            if k >= 250 {
                flips += l.covered + l.refilled;
            }
        }
        let mean = |a: &[f64]| a[250..].iter().sum::<f64>() / (steps - 250) as f64;
        println!(
            "prop5, tau {tau}, {refill:?} refill: thrust {:.4e}, step jitter {:.1} %; axis torque {:.4e}, step jitter {:.1} %; {:.1} cells flip per step ({:.1} s)",
            mean(&fz),
            jitter(&fz, 250) * 100.0,
            mean(&tq),
            jitter(&tq, 250) * 100.0,
            flips as f64 / (steps - 250) as f64,
            t.elapsed().as_secs_f64()
        );
    }
}
