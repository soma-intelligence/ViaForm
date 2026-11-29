//! D3Q7 passive temperature: conduction, heat source, advection-diffusion.

use viaform_fluid::{Thermal, ThermalConfig, ThermalFace};

fn plates(h: usize, tau: f64, t0: f64, t1: f64) -> Thermal {
    Thermal::new(
        ThermalConfig {
            dims: [1, 1, h],
            tau,
            faces: [
                ThermalFace::Periodic,
                ThermalFace::Periodic,
                ThermalFace::Periodic,
                ThermalFace::Periodic,
                ThermalFace::Fixed { temperature: t0 },
                ThermalFace::Fixed { temperature: t1 },
            ],
        },
        0.0,
    )
    .unwrap()
}

#[test]
fn conduction_between_plates_is_linear() {
    let h = 20;
    let mut th = plates(h, 0.9, 0.0, 1.0);
    for _ in 0..40_000 {
        th.step(None);
    }
    let worst = (0..h)
        .map(|z| (th.at(0, 0, z) - (z as f64 + 0.5) / h as f64).abs())
        .fold(0.0, f64::max);
    println!("conduction max error {worst:e}");
    assert!(worst < 1e-10, "{worst}");
    // Fourier: flux kappa dT/dz in through the hot plate, out through the cold one.
    let flux = th.heat_through_faces();
    assert!(flux.abs() < 1e-10, "net heat at steady state {flux}");
}

#[test]
fn uniform_source_gives_a_parabola() {
    let h = 32;
    let tau = 0.8;
    let mut th = plates(h, tau, 0.0, 0.0);
    let s = 1e-5;
    th.set_source(Some(vec![s; h])).unwrap();
    for _ in 0..100_000 {
        th.step(None);
    }
    let kappa = th.diffusivity();
    let hf = h as f64;
    let (mut e, mut n) = (0.0, 0.0);
    for z in 0..h {
        let sz = z as f64 + 0.5;
        let ta = s / (2.0 * kappa) * sz * (hf - sz);
        e += (th.at(0, 0, z) - ta).powi(2);
        n += ta * ta;
    }
    let rel = (e / n).sqrt();
    println!("heat source L2 error {rel:e}");
    assert!(rel < 2e-3, "{rel}");
    // Energy balance: what the source puts in leaves through the walls.
    let out = -th.heat_through_faces();
    assert!((out / (s * hf) - 1.0).abs() < 1e-6, "{out}");
}

#[test]
fn advection_diffusion_of_a_wave() {
    let n = 64;
    let tau = 0.7;
    let u = 0.05;
    let mut th = Thermal::new(
        ThermalConfig {
            dims: [n, 1, 1],
            tau,
            faces: [ThermalFace::Periodic; 6],
        },
        0.0,
    )
    .unwrap();
    let k = 2.0 * std::f64::consts::PI / n as f64;
    // Initial wave through the source-free equilibrium: run from a sine set by one source pulse.
    let src: Vec<f64> = (0..n).map(|x| (k * x as f64).sin()).collect();
    th.set_source(Some(src)).unwrap();
    let flow = vec![[1.0, u, 0.0, 0.0]; n];
    th.step(Some(&flow));
    th.set_source(None).unwrap();
    let amp_phase = |th: &Thermal| {
        let (mut a, mut b) = (0.0, 0.0);
        for x in 0..n {
            a += th.at(x, 0, 0) * (k * x as f64).sin();
            b += th.at(x, 0, 0) * (k * x as f64).cos();
        }
        ((a * a + b * b).sqrt(), b.atan2(a))
    };
    for _ in 0..50 {
        th.step(Some(&flow));
    }
    let (a0, p0) = amp_phase(&th);
    let t = 400;
    for _ in 0..t {
        th.step(Some(&flow));
    }
    let (a1, p1) = amp_phase(&th);
    let kappa = -(a1 / a0).ln() / (k * k * t as f64);
    let mut dp = p0 - p1;
    while dp < 0.0 {
        dp += 2.0 * std::f64::consts::PI;
    }
    let speed = dp / (k * t as f64);
    println!(
        "advection-diffusion: kappa {kappa:.6} vs {:.6}, speed {speed:.6} vs {u}",
        th.diffusivity()
    );
    assert!((kappa / th.diffusivity() - 1.0).abs() < 0.01);
    assert!((speed / u - 1.0).abs() < 0.005);
}

/// A step entering a 1D channel through an inlet face at temperature 1, uniform flow `u`, cell
/// Peclet `pe = u / kappa`, outflow face downstream. Returns the lowest and highest
/// temperatures seen after the first 50 steps and the L1 distance (sum over cells) of the
/// final profile to `erfc((x - u t) / (2 sqrt(kappa t))) / 2`.
fn inlet_step(pe: f64, u: f64, n: usize, steps: usize) -> (f64, f64, f64) {
    let kappa = u / pe;
    let mut th = Thermal::new(
        ThermalConfig {
            dims: [n, 1, 1],
            tau: 4.0 * kappa + 0.5,
            faces: [
                ThermalFace::Fixed { temperature: 1.0 },
                ThermalFace::Outflow,
                ThermalFace::Periodic,
                ThermalFace::Periodic,
                ThermalFace::Periodic,
                ThermalFace::Periodic,
            ],
        },
        0.0,
    )
    .unwrap();
    let flow = vec![[1.0, u, 0.0, 0.0]; n];
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for k in 0..steps {
        th.step(Some(&flow));
        if k >= 50 {
            for &t in th.temperature() {
                lo = lo.min(t);
                hi = hi.max(t);
            }
        }
    }
    let t = steps as f64;
    let l1: f64 = (0..n)
        .map(|x| {
            let xi = (x as f64 + 0.5 - u * t) / (2.0 * (kappa * t).sqrt());
            (th.at(x, 0, 0) - 0.5 * erfc(xi)).abs()
        })
        .sum();
    (lo, hi, l1)
}

/// Complementary error function (Numerical Recipes erfcc, relative error under 1.2e-7).
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let r = t * (-z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07
                            + t * (-1.135_203_98
                                + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77)))))))))
        .exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

#[test]
fn step_at_high_peclet_stays_within_its_bounds() {
    for pe in [50.0, 100.0, 200.0] {
        let (lo, hi, l1) = inlet_step(pe, 0.05, 300, 3000);
        println!("inlet step, cell Peclet {pe}: min {lo:+.3e}, max - 1 {:+.3e}, L1 to erfc {l1:.3}", hi - 1.0);
        assert!(lo > -1e-6, "undershoot {lo} at Peclet {pe}");
        assert!(hi < 1.0 + 1e-6, "overshoot {hi} at Peclet {pe}");
        // The front stays sharp: the profile is within about one cell of the analytic one.
        assert!(l1 < 1.5, "L1 {l1} at Peclet {pe}");
    }
}

#[test]
fn hot_block_in_a_fast_stream_has_no_undershoot() {
    // Uniform flow at cell Peclet 100 past a block held at temperature 1, inlet at 0: the
    // temperature must stay within [0, 1] around the block's corners.
    let (nx, ny) = (80, 40);
    let u = 0.05;
    let kappa = u / 100.0;
    let mut th = Thermal::new(
        ThermalConfig {
            dims: [nx, ny, 1],
            tau: 4.0 * kappa + 0.5,
            faces: [
                ThermalFace::Fixed { temperature: 0.0 },
                ThermalFace::Outflow,
                ThermalFace::Adiabatic,
                ThermalFace::Adiabatic,
                ThermalFace::Periodic,
                ThermalFace::Periodic,
            ],
        },
        0.0,
    )
    .unwrap();
    let mut solid = vec![false; nx * ny];
    let mut fixed = vec![f64::NAN; nx * ny];
    for y in 15..25 {
        for x in 15..25 {
            solid[y * nx + x] = true;
            fixed[y * nx + x] = 1.0;
        }
    }
    th.set_solids(&solid, &fixed).unwrap();
    let flow = vec![[1.0, u, 0.0, 0.0]; nx * ny];
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for _ in 0..2000 {
        th.step(Some(&flow));
        for (i, &t) in th.temperature().iter().enumerate() {
            if !solid[i] {
                lo = lo.min(t);
                hi = hi.max(t);
            }
        }
    }
    println!("hot block at cell Peclet 100: fluid temperature in [{lo:+.3e}, {hi:.6}]");
    assert!(lo > -1e-6, "undershoot {lo}");
    assert!(hi < 1.0 + 1e-6, "overshoot {hi}");
    assert!(hi > 0.5, "the block should heat its wake: {hi}");
}
