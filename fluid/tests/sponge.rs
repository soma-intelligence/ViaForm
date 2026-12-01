//! Absorbing layer in front of pressure faces (VF-49): a sound pulse leaving the domain is
//! absorbed instead of reflected, and a jet leaving through a far-field face is not blocked.
//!
//! `cargo test --release -p viaform-fluid --test sponge -- --nocapture`

use viaform_fluid::lattice::CS2;
use viaform_fluid::{Collision, Config, Face, Solver};

const FAR: Face = Face::Pressure { density: 1.0 };

/// Plane sound pulse along x (periodic y and z, one cell each) moving toward the +x face:
/// largest density deviation seen at a probe after the incident pulse has passed, over the
/// incident peak. `layer` is `(cells, strength, filter_steps)`.
fn plane_pulse_reflection(layer: Option<(usize, f64, Option<f64>)>) -> f64 {
    let nx = 400;
    let cfg = Config {
        dims: [nx, 1, 1],
        tau: 0.51,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [0.0; 3],
        faces: [FAR, FAR, Face::Periodic, Face::Periodic, Face::Periodic, Face::Periodic],
    };
    let mut s = Solver::new(cfg).unwrap();
    if let Some((cells, strength, filter)) = layer {
        s.set_absorbing_layer(cells, strength, filter);
    }
    let (x0, sigma, amp) = (200.0, 6.0, 1e-3);
    let cs = CS2.sqrt();
    // Right-moving simple wave: u' = cs rho' / rho.
    s.init(|x, _, _| {
        let d = amp * (-((x as f64 - x0).powi(2)) / (2.0 * sigma * sigma)).exp();
        (1.0 + d, [cs * d / (1.0 + d), 0.0, 0.0])
    });
    let probe = 300;
    let (mut incident, mut reflected) = (0.0f64, 0.0f64);
    for t in 1..=1000 {
        s.step();
        let d = (s.density(probe, 0, 0) - 1.0).abs();
        // The incident pulse passes the probe near t = 100 / cs = 173; anything after 330 has
        // come back from the face (99 cells further) or the layer.
        if t < 300 {
            incident = incident.max(d);
        } else {
            reflected = reflected.max(d);
        }
    }
    reflected / incident
}

#[test]
fn sound_pulse_is_absorbed_by_the_layer() {
    let bare = plane_pulse_reflection(None);
    let density = plane_pulse_reflection(Some((32, 0.1, None)));
    // The case default: filter of 10 / strength steps (`case::SPONGE_INERTIA`).
    let full = plane_pulse_reflection(Some((32, 0.1, Some(100.0))));
    let thin = plane_pulse_reflection(Some((16, 0.1, Some(100.0))));
    let long = plane_pulse_reflection(Some((32, 0.1, Some(1000.0))));
    println!("  16-cell layer {thin:.5} ({:.1} dB), 32 cells with a 1000-step filter {long:.5} ({:.1} dB)", 20.0 * thin.log10(), 20.0 * long.log10());
    let db = |r: f64| 20.0 * r.log10();
    println!(
        "plane pulse reflection: bare far-field face {bare:.4} ({:.1} dB), density-only layer {density:.5} ({:.1} dB), layer with filtered velocity {full:.5} ({:.1} dB); gain {:.1} dB",
        db(bare),
        db(density),
        db(full),
        db(bare) - db(full)
    );
    assert!(bare > 0.5, "the bare pressure face should reflect: {bare}");
    assert!(db(bare) - db(full) >= 20.0, "layer gain {:.1} dB", db(bare) - db(full));
    assert!(full <= density, "filtered velocity should absorb at least as well: {full} {density}");
}

/// 2D jet (periodic z, one cell) in a co-flow: a uniform inlet on +y at `-co` (lattice),
/// free-slip sides, a far-field face on -y. A force strip `ahead` cells below the inlet adds
/// the jet, which runs `len` cells to the -y face. Returns the jet's centreline velocity `v`
/// (positive downward) at `depths` cells below the strip, averaged over the last `avg` of
/// `steps` steps.
fn jet(len: usize, layer: Option<(usize, f64, Option<f64>)>, depths: &[usize], steps: u64, avg: u64) -> Vec<f64> {
    let (nx, ahead, w) = (64usize, 16usize, 8usize);
    let ny = len + ahead;
    let co = 0.01;
    let cfg = Config {
        dims: [nx, ny, 1],
        tau: 0.53,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [0.0; 3],
        faces: [
            Face::Slip,
            Face::Slip,
            FAR,
            Face::Velocity { velocity: [0.0, -co, 0.0], profile: Default::default() },
            Face::Periodic,
            Face::Periodic,
        ],
    };
    let mut s = Solver::new(cfg).unwrap();
    let ys = ny - ahead;
    let g = 4e-4;
    let xc = nx / 2;
    let mut ff = vec![[0.0; 3]; nx * ny];
    for y in ys..ys + 2 {
        for x in xc - w / 2..xc + w / 2 {
            ff[y * nx + x] = [0.0, -g, 0.0];
        }
    }
    s.set_force_field(ff);
    s.init(|_, _, _| (1.0, [0.0, -co, 0.0]));
    if let Some((cells, strength, filter)) = layer {
        s.set_absorbing_layer(cells, strength, filter);
    }
    s.run(steps - avg);
    let mut sum = vec![0.0; depths.len()];
    for _ in 0..avg {
        s.step();
        for (k, &d) in depths.iter().enumerate() {
            let y = ys - d;
            sum[k] -= 0.5 * (s.velocity(xc - 1, y, 0)[1] + s.velocity(xc, y, 0)[1]);
        }
    }
    sum.iter().map(|v| v / avg as f64).collect()
}

#[test]
fn jet_leaves_through_the_layer_unblocked() {
    // Short box: the -y face 64 cells below the strip, with a 16-cell layer. Reference: a box
    // four times longer with the same layer. The jet's centreline velocity, averaged over the
    // last 4000 of 16000 steps, is compared at the short box's last cell (on the face) and at
    // the inner edge of its layer.
    let short = 64;
    let depths = [short - 17, short - 1];
    let (steps, avg) = (16_000, 4000);
    // Filter 100 steps at strength 0.1 is the case default (inertia 10); 2000 steps shows what
    // a layer that resists the outflow does to the jet.
    let runs: Vec<(&str, usize, Option<(usize, f64, Option<f64>)>)> = vec![
        ("long, filter 100", 4 * short, Some((16, 0.1, Some(100.0)))),
        ("long, bare", 4 * short, None),
        ("short, bare", short, None),
        ("short, density only", short, Some((16, 0.1, None))),
        ("short, filter 100", short, Some((16, 0.1, Some(100.0)))),
        ("short, filter 400", short, Some((16, 0.1, Some(400.0)))),
        ("short, filter 2000", short, Some((16, 0.1, Some(2000.0)))),
    ];
    let out: Vec<Vec<f64>> = std::thread::scope(|sc| {
        let hs: Vec<_> = runs.iter().map(|(_, len, layer)| sc.spawn(|| jet(*len, *layer, &depths, steps, avg))).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let long = &out[0];
    for ((name, _, _), v) in runs.iter().zip(&out) {
        let rel: Vec<f64> = v.iter().zip(long).map(|(a, b)| (a - b) / b).collect();
        println!("jet centreline v at {depths:?} below the strip, {name}: {v:.5?} (rel to long {rel:.3?})");
    }
    assert!(long.iter().all(|v| *v > 0.012), "the jet should reach the face: {long:?}");
    for (a, b) in out[4].iter().zip(long) {
        let e = (a - b) / b;
        assert!(e.abs() <= 0.10, "blockage {e}");
    }
    // The comparison does see a blocking layer.
    let e = (out[6][1] - long[1]) / long[1];
    assert!(e < -0.10, "a 2000-step filter should block the jet: {e}");
}

#[test]
fn filtered_layer_restarts_with_init_and_follows_the_mean() {
    // A uniform outflow through a face: the time average starts at the flow, so the layer does
    // nothing to a steady stream (only the density relaxes, and it is already the face's).
    let cfg = Config {
        dims: [48, 1, 1],
        tau: 0.6,
        collision: Collision::Regularized,
        smagorinsky: None,
        body_force: [0.0; 3],
        faces: [
            Face::Velocity { velocity: [0.04, 0.0, 0.0], profile: Default::default() },
            FAR,
            Face::Periodic,
            Face::Periodic,
            Face::Periodic,
            Face::Periodic,
        ],
    };
    let mut a = Solver::new(cfg.clone()).unwrap();
    let mut b = Solver::new(cfg).unwrap();
    b.set_absorbing_layer(12, 0.2, Some(100.0));
    for s in [&mut a, &mut b] {
        s.init(|_, _, _| (1.0, [0.04, 0.0, 0.0]));
        s.run(3000);
    }
    let (ua, ub) = (a.velocity(46, 0, 0)[0], b.velocity(46, 0, 0)[0]);
    let m = b.sponge_mean()[46][0];
    println!("uniform outflow near the face: no layer {ua:.6}, layer {ub:.6}, layer mean {m:.6}");
    assert!((ua - ub).abs() < 1e-4 * ua.abs(), "{ua} {ub}");
    assert!((m - ub).abs() < 1e-4 * ub.abs(), "{m} {ub}");
}
