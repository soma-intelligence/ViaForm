//! Static nested grid refinement: uniform states across interfaces, mass drift, Poiseuille
//! across an interface, Schafer-Turek cylinder with the near field refined, a rotating body
//! inside a refined block (Taylor-Couette), interface checks, a propeller plan, determinism.

use std::time::Instant;

use viaform_fluid::cases::schafer_turek_2d1;
use viaform_fluid::geometry::{Shape, wall_distance};
use viaform_fluid::motion::{Body, Motion};
use viaform_fluid::multigrid::{Block, Frame, Hierarchy, RefinementPlan, boxes_around};
use viaform_fluid::{Collision, Config, Face, Fluid, Profile};

const WALL: Face = Face::Wall { velocity: [0.0; 3] };
const Z: [f64; 3] = [0.0, 0.0, 1.0];

/// Largest deviation from the expected state over every cell of every level except the ghost
/// layers (whose own update is overwritten; what they stream out shows in their neighbours).
/// Under a uniform force `g` (level 0 units) level `l`'s velocity after `k` level 0 steps is
/// `u0 + (k - 2^-l) g`: the macroscopic field of a level is its state one of its own steps
/// back.
fn max_dev(h: &Hierarchy, rho: f64, u0: [f64; 3], g: [f64; 3]) -> (f64, f64) {
    let (mut dr, mut du) = (0.0f64, 0.0f64);
    let k = h.steps() as f64;
    for l in 0..h.levels() {
        let ghosts = h.ghosts(l);
        let t = k - 0.5f64.powi(l as i32);
        for (i, m) in h.level(l).macroscopic().iter().enumerate() {
            if ghosts.binary_search(&i).is_ok() {
                continue;
            }
            dr = dr.max((m[0] - rho).abs());
            for a in 0..3 {
                du = du.max((m[1 + a] - (u0[a] + t * g[a])).abs());
            }
        }
    }
    (dr, du)
}

#[test]
fn uniform_flow_and_rest_stay_uniform() {
    // Three levels in a periodic box, regularized + LES, with a uniform body force: every cell of
    // every level (ghosts included) must keep the level 0 state.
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
        let mut h = Hierarchy::new(cfg, Frame::LATTICE, &blocks).unwrap();
        h.init(|_| (1.0, u0));
        let m0 = h.mass();
        let p0 = h.momentum();
        let steps = 40;
        h.run(steps);
        let m1 = h.mass();
        let p1 = h.momentum();
        let (dr, du) = max_dev(&h, 1.0, u0, g);
        let n = (steps - 1) as f64;
        println!(
            "{name}: 3 levels, {} cells; after {steps} steps max |drho| {dr:.2e}, max |du| {du:.2e}, \
             mass change {:.2e} (relative), momentum change {:?} (expected {:?})",
            h.total_cells(),
            (m1 - m0) / m0,
            [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]],
            [g[0] * m0 * n, g[1] * m0 * n, 0.0]
        );
        // Under a force the steady stress carries an F^2 / omega term the transfer does not
        // rescale exactly (4e-12 here), which leaves a few 1e-13.
        let tol = if g == [0.0; 3] { 1e-13 } else { 1e-12 };
        assert!(dr < tol && du < tol, "{name}: {dr} {du}");
        assert!(((m1 - m0) / m0).abs() < tol, "{name}: mass {m0} -> {m1}");
        for a in 0..3 {
            // The owned cells' momentum mixes levels one of their own steps back.
            let dp = p1[a] - p0[a];
            assert!(
                (dp - g[a] * m0 * n).abs() < 0.02 * (g[a] * m0 * n).abs() + 1e-10,
                "{name}: momentum change {dp}"
            );
        }
    }
}

#[test]
fn mass_drift_of_a_shear_wave_crossing_interfaces() {
    // A decaying shear wave u_x = U sin(2 pi y / L) in a periodic 2D box, a block in the middle:
    // the coupling is not conservative by construction; record its drift.
    let n = 48;
    let cfg = Config {
        collision: Collision::Regularized,
        ..Config::periodic([n, n, 1], 0.6)
    };
    let mut h =
        Hierarchy::new(cfg, Frame::LATTICE, &[Block::new([12, 12, 0], [36, 36, 1])]).unwrap();
    let u = 0.03;
    let l = n as f64;
    h.init(|p| {
        let k = 2.0 * std::f64::consts::PI / l;
        (1.0, [u * (k * p[1]).sin(), 0.5 * u * (k * p[0]).cos(), 0.0])
    });
    let m0 = h.mass();
    let mut worst = 0.0f64;
    let steps = 600;
    for _ in 0..steps {
        h.step();
        worst = worst.max(((h.mass() - m0) / m0).abs());
    }
    let m1 = h.mass();
    println!(
        "shear wave 48 x 48, block 24 x 24, {steps} steps: mass change {:.3e} relative, worst {:.3e}",
        (m1 - m0) / m0,
        worst
    );
    assert!(worst < 1e-5, "mass drift {worst}");
}

/// Body-force Poiseuille in a periodic channel of height `h` (walls on the y faces, flow along
/// x, 2D): `refine` puts a block over the middle half of the channel's length and its whole
/// height; `fine` runs the whole channel at half the cell size instead. Returns the L2 error
/// over the owned cells and the per-level L2 errors.
fn poiseuille(h: usize, refine: bool, fine: bool) -> (f64, Vec<f64>) {
    let tau = 0.8;
    let nu = (tau - 0.5) / 3.0;
    let hf = h as f64;
    let umax = 0.01;
    let g = 8.0 * nu * umax / (hf * hf);
    let nx = 4 * h;
    let k = if fine { 2 } else { 1 };
    let kf = k as f64;
    let cfg = Config {
        dims: [nx * k, h * k, 1],
        tau: kf * (tau - 0.5) + 0.5,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [g / kf, 0.0, 0.0],
        faces: [
            Face::Periodic,
            Face::Periodic,
            WALL,
            WALL,
            Face::Periodic,
            Face::Periodic,
        ],
    };
    let frame = Frame {
        dx: 1.0 / kf,
        dt: 1.0 / kf,
        origin: [0.0; 3],
    };
    let blocks = if refine {
        vec![Block::new([nx / 4, 0, 0], [3 * nx / 4, h, 1])]
    } else {
        vec![]
    };
    let mut s = Hierarchy::new(cfg, frame, &blocks).unwrap();
    // A closed channel: hold the mass (the coupling's drift would keep the density falling).
    s.set_mass_correction(refine);
    let (steps, ok) = s.run_to_steady(2_000_000, 200, 1e-11);
    assert!(ok, "Poiseuille h={h} did not converge in {steps}");
    let (mut e, mut m) = (0.0, 0.0);
    let mut per = vec![];
    for l in 0..s.levels() {
        let geo = s.geometry(l).clone();
        let vol = geo.dx * geo.dx;
        let (mut el, mut ml) = (0.0, 0.0);
        for (i, mac) in s.level(l).macroscopic().iter().enumerate() {
            if !s.owned(l)[i] {
                continue;
            }
            let c = s.level(l).cell_coords(i);
            let p = geo.to_physical([c[0] as f64, c[1] as f64, c[2] as f64]);
            let ua = g / (2.0 * nu) * p[1] * (hf - p[1]);
            el += vol * (mac[1] - ua) * (mac[1] - ua);
            ml += vol * ua * ua;
        }
        per.push((el / ml).sqrt());
        e += el;
        m += ml;
    }
    ((e / m).sqrt(), per)
}

#[test]
fn poiseuille_across_a_refinement_interface() {
    let hs = [8, 16, 32];
    let mut rows = vec![];
    for &h in &hs {
        let (coarse, _) = poiseuille(h, false, false);
        let (fine, _) = poiseuille(h, false, true);
        let (refined, per) = poiseuille(h, true, false);
        println!(
            "Poiseuille H = {h}: uniform H {coarse:.3e}, uniform 2H {fine:.3e}, refined middle half {refined:.3e} (level 0 owned {:.3e}, level 1 owned {:.3e})",
            per[0], per[1]
        );
        rows.push((coarse, fine, refined, per));
    }
    let order = |a: f64, b: f64| (a / b).log2();
    let ou = [order(rows[0].0, rows[1].0), order(rows[1].0, rows[2].0)];
    let or = [order(rows[0].2, rows[1].2), order(rows[1].2, rows[2].2)];
    println!(
        "orders: uniform {:.3} {:.3}, refined {:.3} {:.3}",
        ou[0], ou[1], or[0], or[1]
    );
    for r in &rows {
        // The refined error sits between the two uniform grids (or below the coarse one).
        assert!(r.2 < 1.05 * r.0, "refined {} coarse {}", r.2, r.0);
        assert!(r.3[0] < 1.3 * r.0, "level 0 part {} coarse {}", r.3[0], r.0);
    }
    assert!(or[0] > 1.8 && or[1] > 1.8, "refined orders {or:?}");
}

struct CylRun {
    cd: f64,
    cl: f64,
    steps: u64,
    seconds: f64,
    cells: usize,
    updates: f64,
}

/// Schafer-Turek 2D-1 at `d` level 0 cells per diameter (setup of `cases::schafer_turek_2d1`),
/// with the near field (x from 0.5 d to 5 d, z from 0.5 d to 3.6 d) on a level of 2 d cells per
/// diameter.
fn cylinder_refined(d: usize, u_max: f64) -> CylRun {
    let df = d as f64;
    let nx = 22 * d;
    let nz = (4.1 * df).round() as usize;
    let u_mean = 2.0 / 3.0 * u_max;
    let nu = u_mean * df / 20.0;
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
            WALL,
            WALL,
        ],
    };
    let block = Block::new([d / 2, 0, d / 2], [5 * d, 1, nz - d / 2]);
    let mut h = Hierarchy::new(cfg, Frame::LATTICE, &[block]).unwrap();
    let (cx, cz, r) = (2.0 * df, 2.0 * df, 0.5 * df);
    let shape = Shape::Cylinder {
        center: [cx, 0.5, cz],
        axis: [0.0, 1.0, 0.0],
        radius: r,
        length: None,
    };
    let l = h
        .add_solid(
            shape,
            Some([[cx - r, 0.0, cz - r], [cx + r, 1.0, cz + r]]),
            true,
        )
        .unwrap();
    assert_eq!(l, 1);
    let hh = nz as f64;
    h.init(|p| {
        (
            1.0,
            [u_max * 4.0 * p[2] * (hh - p[2]) / (hh * hh), 0.0, 0.0],
        )
    });
    let t0 = Instant::now();
    let (steps, ok) = h.run_to_steady(1_500_000, 250, 1e-7);
    assert!(ok, "refined cylinder did not converge");
    let avg = 50;
    let mut f = [0.0; 3];
    for _ in 0..avg {
        h.step();
        let g = h.force();
        f[0] += g[0] / avg as f64;
        f[2] += g[2] / avg as f64;
    }
    let seconds = t0.elapsed().as_secs_f64();
    let per_step: usize = (0..h.levels())
        .map(|l| h.level(l).dims().iter().product::<usize>() << l)
        .sum();
    CylRun {
        cd: 2.0 * f[0] / (u_mean * u_mean * df),
        cl: 2.0 * f[2] / (u_mean * u_mean * df),
        steps: steps + avg,
        seconds,
        cells: h.total_cells(),
        updates: per_step as f64 * (steps + avg) as f64,
    }
}

#[test]
#[ignore = "about 11 min on the loaded machine; numbers in docs/fluid/ENGINE.md"]
fn cylinder_near_field_refinement_matches_the_fine_grid() {
    let (d, u) = (8, 0.05);
    let t0 = Instant::now();
    let fine = schafer_turek_2d1(2 * d, u, Collision::Regularized, true, 1_500_000);
    let tf = t0.elapsed().as_secs_f64();
    let coarse = schafer_turek_2d1(d, u, Collision::Regularized, true, 1_500_000);
    let r = cylinder_refined(d, u);
    let fine_updates = fine.cells as f64 * fine.steps as f64;
    println!(
        "Schafer-Turek 2D-1, peak inflow {u}: uniform D = {d}: cD {:.4} cL {:.4}; uniform D = {}: cD {:.4} cL {:.4} ({} steps, {} cells, {tf:.0} s); \
         refined near field D = {d} / {}: cD {:.4} cL {:.4} ({} level 0 steps, {} cells, {:.0} s); \
         refined vs fine: cD {:+.3} %, cL {:+.3} %; cell updates fine / refined {:.2}, wall time {:.2}",
        coarse.cd,
        coarse.cl,
        2 * d,
        fine.cd,
        fine.cl,
        fine.steps,
        fine.cells,
        2 * d,
        r.cd,
        r.cl,
        r.steps,
        r.cells,
        r.seconds,
        (r.cd / fine.cd - 1.0) * 100.0,
        (r.cl / fine.cl - 1.0) * 100.0,
        fine_updates / r.updates,
        tf / r.seconds,
    );
    assert!(
        (r.cd / fine.cd - 1.0).abs() < 0.01,
        "cD {} vs {}",
        r.cd,
        fine.cd
    );
    assert!(
        (r.cl / fine.cl - 1.0).abs() < 0.03,
        "cL {} vs {}",
        r.cl,
        fine.cl
    );
}

/// Taylor-Couette: inner cylinder of radius 6 turning at wall speed `uw` inside a fixed
/// cylinder of radius 20 (level 0 units), 2D. `refined` puts the inner cylinder on a level 1
/// block of half-width 11 around the axis; otherwise the whole box runs at the level 1 cell
/// size. Returns the torque per unit length on the inner cylinder (physical, density 1) and
/// the analytic value.
fn couette(refined: bool, uw: f64) -> (f64, f64, u64) {
    let (r1, r2) = (6.0, 20.0);
    let n0 = 46;
    let c = n0 as f64 / 2.0;
    let tau0 = 0.8;
    let nu = (tau0 - 0.5) / 3.0;
    let omega = uw / r1;
    let k = if refined { 1 } else { 2 };
    let kf = k as f64;
    let n = n0 * k;
    let cfg = Config {
        collision: Collision::Regularized,
        ..Config::periodic([n, n, 1], kf * (tau0 - 0.5) + 0.5)
    };
    let frame = Frame {
        dx: 1.0 / kf,
        dt: 1.0 / kf,
        origin: [0.0; 3],
    };
    let lo = (c - 11.0) as usize;
    let blocks = if refined {
        vec![Block::new([lo, lo, 0], [n0 - lo, n0 - lo, 1])]
    } else {
        vec![]
    };
    let mut h = Hierarchy::new(cfg, frame, &blocks).unwrap();
    let geo = h.geometry(0).clone();
    let outer = Shape::Cylinder {
        center: [c, c, 0.0],
        axis: Z,
        radius: r2,
        length: None,
    };
    let mut mask = vec![false; n * n];
    for y in 0..n {
        for x in 0..n {
            let p = geo.to_physical([x as f64, y as f64, 0.0]);
            mask[y * n + x] = (p[0] - c).powi(2) + (p[1] - c).powi(2) > r2 * r2;
        }
    }
    {
        let s = h.level_mut(0);
        s.set_solid_mask(&mask).unwrap();
        s.set_wall_distance(wall_distance(
            std::slice::from_ref(&outer),
            geo.dx,
            geo.origin,
        ));
    }
    h.check_interfaces().unwrap();
    let inner = Shape::Cylinder {
        center: [c, c, 0.0],
        axis: Z,
        radius: r1,
        length: None,
    };
    let body = Body::new(inner, Motion::rotation([c, c, 0.5], Z, omega))
        .with_bounds([c - r1, c - r1, 0.0], [c + r1, c + r1, 1.0]);
    // The swept box of the bounds' corners is loose for a body of revolution: give the
    // cylinder itself.
    let env = [[c - r1, c - r1, 0.0], [c + r1, c + r1, 1.0]];
    let b = h.add_body(body, Some(env)).unwrap();
    assert_eq!(h.body_level(b), if refined { 1 } else { 0 });
    let (steps, ok) = h.run_to_steady(400_000, 200, 1e-9);
    assert!(ok, "Taylor-Couette did not converge");
    // Level 0 units to physical, per unit length (2D): dx^4 / dt^2.
    let t = h.body_axis_torque(b).unwrap() * frame.dx.powi(4) / (frame.dt * frame.dt);
    let analytic =
        4.0 * std::f64::consts::PI * nu * omega * r1 * r1 * r2 * r2 / (r2 * r2 - r1 * r1);
    (-t, analytic, steps)
}

#[test]
fn rotating_body_inside_a_refined_block() {
    let uw = 0.01;
    let (tf, a, sf) = couette(false, uw);
    let (tr, _, sr) = couette(true, uw);
    println!(
        "Taylor-Couette R1 = 6, R2 = 20 (level 0 cells), wall speed {uw}: uniform fine torque {tf:.6e} ({:+.3} % of analytic, {sf} steps), \
         inner cylinder on a refined block {tr:.6e} ({:+.3} % of analytic, {sr} steps); refined vs fine {:+.3} %",
        (tf / a - 1.0) * 100.0,
        (tr / a - 1.0) * 100.0,
        (tr / tf - 1.0) * 100.0
    );
    assert!((tr / tf - 1.0).abs() < 0.01, "torque {tr} vs {tf}");
}

#[test]
fn bodies_must_not_cross_interfaces() {
    let cfg = Config::periodic([32, 32, 32], 0.6);
    let mut h =
        Hierarchy::new(cfg.clone(), Frame::LATTICE, &[Block::new([8; 3], [24; 3])]).unwrap();
    // Straddling the block face at 8.
    let s = Shape::Sphere {
        center: [8.0, 16.0, 16.0],
        radius: 2.0,
    };
    let e = h.add_solid(s, None, true).unwrap_err();
    assert_eq!(e.code, "crosses_interface");
    // Inside the block but within the body margin of its face.
    let s = Shape::Sphere {
        center: [10.5, 16.0, 16.0],
        radius: 2.0,
    };
    assert_eq!(
        h.add_solid(s, None, true).unwrap_err().code,
        "crosses_interface"
    );
    // A spinning bar whose sweep reaches the face, though the bar itself does not.
    let bar = Body::shapes(
        vec![Shape::Box {
            min: [10.0, 15.5, 15.5],
            max: [22.0, 16.5, 16.5],
        }],
        Motion::rotation([16.0, 16.0, 16.0], Z, 0.01),
    );
    assert_eq!(h.add_body(bar, None).unwrap_err().code, "crosses_interface");
    // A translating body needs an envelope.
    let moving = Body::shapes(
        vec![Shape::Sphere {
            center: [16.0; 3],
            radius: 2.0,
        }],
        Motion::translation([16.0; 3], [0.01, 0.0, 0.0]),
    );
    assert_eq!(
        h.add_body(moving.clone(), None).unwrap_err().code,
        "bad_parameter"
    );
    assert_eq!(
        h.add_body(moving, Some([[13.0; 3], [19.0; 3]]))
            .map(|b| h.body_level(b)),
        Ok(1)
    );
    // Well inside: level 1; far outside: level 0.
    assert_eq!(
        h.add_solid(
            Shape::Sphere {
                center: [16.0, 16.0, 19.0],
                radius: 1.0
            },
            None,
            true
        ),
        Ok(1)
    );
    assert_eq!(
        h.add_solid(
            Shape::Sphere {
                center: [2.0, 2.0, 2.0],
                radius: 1.0
            },
            None,
            true
        ),
        Ok(0)
    );
    // Block geometry checks.
    assert!(
        Hierarchy::new(
            cfg.clone(),
            Frame::LATTICE,
            &[Block::new([0, 8, 8], [20, 24, 24])]
        )
        .is_err()
    );
    assert!(Hierarchy::new(cfg.clone(), Frame::LATTICE, &[Block::new([8; 3], [12; 3])]).is_err());
    assert!(
        Hierarchy::new(
            cfg,
            Frame::LATTICE,
            &[Block::new([8; 3], [24; 3]), Block::new([2; 3], [20; 3])]
        )
        .is_err()
    );
}

#[test]
fn propeller_plan_in_physical_units() {
    // A 5-inch propeller disk (127 mm, blades within +-6 mm of the disk) in a 0.5 m box.
    let size = [0.5; 3];
    let c = 0.25;
    let (min, max) = (
        [c - 0.0635, c - 0.0635, c - 0.006],
        [c + 0.0635, c + 0.0635, c + 0.006],
    );
    for (finest, refined) in [(0.25e-3, 4), (0.3e-3, 4), (0.25e-3, 5)] {
        let boxes = boxes_around(min, max, finest, refined, 8.0);
        let plan = RefinementPlan::new(size, [0.0; 3], finest, &boxes, [false; 3]).unwrap();
        let (u, taus) = plan.units(Fluid::AIR, 30.0, 0.1).unwrap();
        println!(
            "prop plan, finest {} mm, {} levels: dx0 {} mm, cells per level {:?}, total {} ({:.1} M), uniform at finest {:.2e}, memory {:.2} GB, dt0 {:.3e} s, tau per level {:?}",
            finest * 1e3,
            plan.levels.len(),
            plan.dx0 * 1e3,
            plan.cells(),
            plan.total_cells(),
            plan.total_cells() as f64 / 1e6,
            plan.uniform_cells(),
            plan.memory_bytes() as f64 / 1e9,
            u.dt,
            taus.iter()
                .map(|t| (t * 1e5).round() / 1e5)
                .collect::<Vec<_>>()
        );
        assert_eq!(plan.levels.len(), refined + 1);
        assert!((plan.levels.last().unwrap().dx - finest).abs() < 1e-15);
        assert!(plan.total_cells() as f64 * 50.0 < plan.uniform_cells());
    }
    // A small plan builds a hierarchy with a spinning bar on the finest level.
    let finest = 2e-3;
    let c = 0.16;
    let (bmin, bmax) = (
        [c - 0.03, c - 0.002, c - 0.002],
        [c + 0.03, c + 0.002, c + 0.002],
    );
    let boxes = boxes_around(
        [c - 0.03, c - 0.03, c - 0.002],
        [c + 0.03, c + 0.03, c + 0.002],
        finest,
        2,
        8.0,
    );
    let plan = RefinementPlan::new([2.0 * c; 3], [0.0; 3], finest, &boxes, [true; 3]).unwrap();
    let mut h = Hierarchy::from_plan(&plan, Config::periodic([1; 3], 0.6), 1e-4).unwrap();
    let bar = Body::shapes(
        vec![Shape::Box {
            min: bmin,
            max: bmax,
        }],
        Motion::rotation([c; 3], Z, 50.0),
    );
    let b = h.add_body(bar, None).unwrap();
    assert_eq!(h.body_level(b), 2);
    h.run(3);
    assert!(h.body_load(b).torque.iter().all(|t| t.is_finite()));
    println!("small plan: {:?}", h.report());
}

fn det_case() -> Hierarchy {
    let cfg = Config {
        dims: [24, 16, 16],
        tau: 0.52,
        collision: Collision::Regularized,
        smagorinsky: Some(0.14),
        body_force: [1e-6, 0.0, 2e-7],
        faces: [
            Face::Velocity {
                velocity: [0.04, 0.0, 0.0],
                profile: Profile::Uniform,
            },
            Face::Pressure { density: 1.0 },
            Face::Slip,
            Face::Slip,
            Face::Periodic,
            Face::Periodic,
        ],
    };
    let mut h =
        Hierarchy::new(cfg, Frame::LATTICE, &[Block::new([3, 0, 0], [21, 16, 16])]).unwrap();
    h.set_torque_center([12.0, 8.0, 8.0]);
    let c = [12.0, 8.0, 8.0];
    let body = Body::shapes(
        vec![Shape::Sphere {
            center: c,
            radius: 2.0,
        }],
        Motion::rotation(c, [0.3, 0.2, 1.0], 0.02).with_ramp(5.0),
    );
    let b = h.add_body(body, None).unwrap();
    assert_eq!(h.body_level(b), 1);
    let l = h
        .add_solid(
            Shape::Box {
                min: [13.0, 12.5, 3.0],
                max: [15.0, 14.0, 5.0],
            },
            None,
            false,
        )
        .unwrap();
    assert_eq!(l, 1);
    h
}

#[test]
fn hierarchy_bitwise_identical_on_any_thread_count() {
    let mut runs = vec![];
    for threads in [1, 2, 5, 16] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let r = pool.install(|| {
            let mut h = det_case();
            h.run(12);
            let mut pops: Vec<u64> = vec![];
            for l in 0..h.levels() {
                pops.extend(h.level(l).populations().iter().map(|v| v.to_bits()));
            }
            let l = h.body_load(0);
            let loads: Vec<u64> = [l.force, l.torque, l.exchange_force, h.force(), h.torque()]
                .into_iter()
                .flatten()
                .chain([h.mass()])
                .map(f64::to_bits)
                .collect();
            (pops, loads)
        });
        runs.push(r);
    }
    for r in &runs[1..] {
        assert!(r.0 == runs[0].0, "populations differ");
        assert_eq!(r.1, runs[0].1);
    }
    assert!(runs[0].0.iter().all(|b| f64::from_bits(*b).is_finite()));
}
