//! Aeroacoustics checks (VF-49): FW-H formulation 1A on permeable and solid surfaces against
//! analytic fields (stationary monopole and dipole, rotating monopole, convected monopole in
//! flight), the Gutin tone of rotating compact loads, and the post-processing (FFT, Welch,
//! third octaves, A-weighting table, ISO 532-1 loudness of the 1 kHz 40 dB tone, sharpness,
//! tonality, annoyance). Run with `--nocapture` to see the tables recorded in
//! `docs/fluid/ENGINE.md`.

use std::f64::consts::PI;
use viaform_fluid::acoustics::*;

const RHO0: f64 = 1.2;
const C0: f64 = 340.0;
const P0: f64 = 100_000.0;

fn medium(flight: [f64; 3]) -> Medium {
    Medium { rho0: RHO0, c0: C0, p0: P0, flight }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// Wraps a phase difference to (-180, 180] degrees.
fn wrap_deg(d: f64) -> f64 {
    let mut x = d.to_degrees() % 360.0;
    if x > 180.0 {
        x -= 360.0;
    }
    if x <= -180.0 {
        x += 360.0;
    }
    x
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
}

// ------------------------------------------------------------------------------------------
// Stationary sources, closed form. Potential phi, u = grad phi, p' = -rho0 dphi/dt,
// rho' = p' / c^2. g(tau) = A sin(w tau), tau = t - r / c.

#[derive(Clone, Copy)]
enum Pole {
    Monopole,
    /// Dipole along the unit vector e: phi = e . grad(g(tau) / r).
    Dipole([f64; 3]),
}

/// (rho, u, p') of the stationary pole at the origin.
fn pole_field(pole: Pole, amp: f64, w: f64, x: [f64; 3], t: f64) -> (f64, [f64; 3], f64) {
    let r = norm(x);
    let n = [x[0] / r, x[1] / r, x[2] / r];
    let tau = t - r / C0;
    let (s, c) = (w * tau).sin_cos();
    let g = amp * s;
    let g1 = amp * w * c;
    let g2 = -amp * w * w * s;
    let (u, p) = match pole {
        Pole::Monopole => {
            let fr = -g1 / (C0 * r) - g / (r * r);
            ([n[0] * fr, n[1] * fr, n[2] * fr], -RHO0 * g1 / r)
        }
        Pole::Dipole(e) => {
            let fr = -g1 / (C0 * r) - g / (r * r);
            let frr = g2 / (C0 * C0 * r) + 2.0 * g1 / (C0 * r * r) + 2.0 * g / (r * r * r);
            let ne = dot(n, e);
            let mut u = [0.0; 3];
            for i in 0..3 {
                u[i] = (e[i] - n[i] * ne) * fr / r + n[i] * ne * frr;
            }
            (u, -RHO0 * ne * (-g2 / (C0 * r) - g1 / (r * r)))
        }
    };
    (RHO0 + p / (C0 * C0), u, p)
}

/// Amplitude error (dB) and phase error (deg) of the FW-H signal at f against the analytic
/// pressure on the same grid, and the rms error relative to the analytic rms.
fn compare(sig: &Signal, f: f64, exact: impl Fn(f64) -> f64) -> (f64, f64, f64) {
    let p = sig.total();
    let pa: Vec<f64> = sig.times().iter().map(|&t| exact(t)).collect();
    let a = tones(&p, sig.t0, sig.dt, &[f])[0];
    let b = tones(&pa, sig.t0, sig.dt, &[f])[0];
    let err: Vec<f64> = p.iter().zip(&pa).map(|(x, y)| x - y).collect();
    (20.0 * (a.amplitude / b.amplitude).log10(), wrap_deg(a.phase - b.phase), rms(&err) / rms(&pa))
}

fn stationary_case(pole: Pole, n: usize) -> Vec<(f64, f64, f64)> {
    let f = 500.0;
    let w = 2.0 * PI * f;
    let amp = 2.5e-4;
    let dt = 1.0 / (f * 32.0);
    let panels = permeable_box([0.0; 3], [0.3; 3], [n; 3]);
    let surf = sample_permeable(panels, Motion::Fixed, 0.0, dt, 8 * 32, |x, t| {
        let (rho, u, p) = pole_field(pole, amp, w, x, t);
        (rho, u, P0 + p)
    });
    let obs = [Observer::body([5.0, 0.0, 0.0]), Observer::body([2.0, 3.0, 2.5])];
    let sig = fwh(&surf, &medium([0.0; 3]), &obs, None).unwrap();
    sig.iter().zip(&obs).map(|(s, o)| compare(s, f, |t| pole_field(pole, amp, w, o.position, t).2)).collect()
}

#[test]
fn stationary_monopole_and_dipole_through_a_permeable_box() {
    let e = {
        let v = [1.0, 0.6, 0.3];
        let l = norm(v);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    println!("stationary poles, permeable box half 0.3 m, 500 Hz (lambda 0.68 m), observers at 5 m");
    println!("pole      n/edge panels  obs  amp err dB  phase err deg  rms err");
    for (name, pole) in [("monopole", Pole::Monopole), ("dipole", Pole::Dipole(e))] {
        let mut last = 0.0;
        for n in [4, 8, 16, 32] {
            let res = stationary_case(pole, n);
            for (o, (da, dp, er)) in res.iter().enumerate() {
                println!("{name:9} {n:6} {:6} {o:4} {da:11.5} {dp:14.4} {er:9.2e}", 6 * n * n);
                if n >= 16 {
                    assert!(da.abs() < 0.02 && dp.abs() < 0.3 && *er < 6e-3, "{name} n={n}: {da} dB {dp} deg {er}");
                }
                if n == 32 {
                    assert!(*er < last, "error must fall with panel count");
                }
            }
            last = res.iter().map(|r| r.2).fold(0.0, f64::max);
        }
    }
}

// ------------------------------------------------------------------------------------------
// Moving monopole: phi = [s(tau) / (4 pi r (1 - M_r))]_ret, the Lienard-Wiechert potential of
// a point source on any subsonic path, an exact solution of the linear wave equation in the
// medium frame. u and p' by central differences of phi.

struct Moving<P: Fn(f64) -> ([f64; 3], [f64; 3]), S: Fn(f64) -> f64> {
    path: P,
    s: S,
}

impl<P: Fn(f64) -> ([f64; 3], [f64; 3]), S: Fn(f64) -> f64> Moving<P, S> {
    fn phi(&self, x: [f64; 3], t: f64) -> f64 {
        let (y0, _) = (self.path)(t);
        let mut tau = t - norm(sub(x, y0)) / C0;
        for _ in 0..50 {
            let (y, v) = (self.path)(tau);
            let rv = sub(x, y);
            let r = norm(rv);
            let g = t - tau - r / C0;
            let dg = -1.0 + dot(rv, v) / (r * C0);
            let step = g / dg;
            tau -= step;
            if step.abs() < 1e-15 {
                break;
            }
        }
        let (y, v) = (self.path)(tau);
        let rv = sub(x, y);
        let r = norm(rv);
        let mr = dot(rv, v) / (r * C0);
        (self.s)(tau) / (4.0 * PI * r * (1.0 - mr))
    }
    /// Medium-frame (rho, u, p') at x, t.
    fn field(&self, x: [f64; 3], t: f64) -> (f64, [f64; 3], f64) {
        let h = 1e-4;
        let mut u = [0.0; 3];
        for i in 0..3 {
            let (mut a, mut b) = (x, x);
            a[i] += h;
            b[i] -= h;
            u[i] = (self.phi(a, t) - self.phi(b, t)) / (2.0 * h);
        }
        let ht = h / C0;
        let p = -RHO0 * (self.phi(x, t + ht) - self.phi(x, t - ht)) / (2.0 * ht);
        (RHO0 + p / (C0 * C0), u, p)
    }
}

#[test]
fn rotating_monopole_through_fixed_and_spinning_permeable_cylinders() {
    let (rs, mach) = (0.2, 0.3);
    let omega = mach * C0 / rs;
    let f = 400.0;
    let src = Moving {
        path: |t: f64| {
            let (s, c) = (omega * t).sin_cos();
            ([rs * c, rs * s, 0.0], [-rs * omega * s, rs * omega * c, 0.0])
        },
        s: |t: f64| 1e-3 * (2.0 * PI * f * t).sin(),
    };
    let dt = 1.0 / (f * 40.0);
    let steps = 480;
    let obs = [Observer::body([4.0, 0.0, 0.5]), Observer::body([1.0, -0.5, 4.0])];
    println!("rotating monopole, r 0.2 m, M 0.3 (Omega {omega:.0} rad/s), s(t) at 400 Hz, cylinder R 0.35 m L 0.3 m");
    println!("surface    n_theta panels obs  amp err dB @400Hz  rms err");
    for spin in [false, true] {
        for nt in [32, 64] {
            let panels = permeable_cylinder([0.0; 3], [0.0, 0.0, 1.0], 0.35, 0.3, nt, nt / 8, nt / 16);
            let np = panels.len();
            let motion = if spin { Motion::Spin { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], omega, angle0: 0.0 } } else { Motion::Fixed };
            let surf = sample_permeable(panels, motion, 0.0, dt, steps, |x, t| {
                let (rho, u, p) = src.field(x, t);
                (rho, u, P0 + p)
            });
            let sig = fwh(&surf, &medium([0.0; 3]), &obs, None).unwrap();
            for (o, s) in sig.iter().enumerate() {
                let (da, _, er) = compare(s, f, |t| src.field(obs[o].position, t).2);
                println!("{:10} {nt:7} {np:6} {o:3} {da:18.4} {er:9.2e}", if spin { "spinning" } else { "fixed" });
                if nt == 64 {
                    assert!(er < 1.5e-2 && da.abs() < 0.1, "spin={spin} obs {o}: rms err {er}, {da} dB");
                }
            }
        }
    }
}

#[test]
fn convected_monopole_in_flight() {
    let v = 0.3 * C0;
    let flight = [v, 0.0, 0.0];
    let f = 500.0;
    // The source sits at the body origin, so it moves at +v along x in the medium frame.
    let src = Moving { path: |t: f64| ([v * t, 0.0, 0.0], [v, 0.0, 0.0]), s: |t: f64| 1e-3 * (2.0 * PI * f * t).sin() };
    let dt = 1.0 / (f * 32.0);
    let panels = permeable_box([0.0; 3], [0.3; 3], [16; 3]);
    // Body-frame data: probe the medium-frame field at x + flight t, velocity minus flight.
    let surf = sample_permeable(panels, Motion::Fixed, 0.0, dt, 320, |x, t| {
        let xm = [x[0] + v * t, x[1], x[2]];
        let (rho, u, p) = src.field(xm, t);
        (rho, [u[0] - v, u[1], u[2]], P0 + p)
    });
    let obs = [
        Observer::body([4.0, 0.0, 1.0]),
        Observer::body([-4.0, 0.0, 1.0]),
        Observer::body([0.0, 4.0, 0.0]),
        Observer::medium([1.0, 3.0, 0.0]),
    ];
    let sig = fwh(&surf, &medium(flight), &obs, None).unwrap();
    println!("monopole at 500 Hz in flight at M 0.3, permeable box half 0.3 m, 16 panels per edge");
    println!("observer                 level dB  rms err");
    for (o, s) in sig.iter().enumerate() {
        let ob = obs[o];
        let exact = |t: f64| {
            let x = if ob.frame == Frame::Body { [ob.position[0] + v * t, ob.position[1], ob.position[2]] } else { ob.position };
            src.field(x, t).2
        };
        let pa: Vec<f64> = s.times().iter().map(|&t| exact(t)).collect();
        let p = s.total();
        let err: Vec<f64> = p.iter().zip(&pa).map(|(x, y)| x - y).collect();
        let er = rms(&err) / rms(&pa);
        println!("{:?} {:?} {:8.2} {er:9.2e}", ob.frame, ob.position, oaspl(&p));
        assert!(er < 5e-3, "observer {o}: rms err {er}");
    }
    // Ahead of the source the level is higher than behind (convective amplification).
    assert!(oaspl(&sig[0].total()) > oaspl(&sig[1].total()) + 3.0);
}

// ------------------------------------------------------------------------------------------
// Gutin: B compact forces rotating at 0.8 R, solid panels, against Gutin's far-field tone.

fn bessel_j(n: usize, x: f64) -> f64 {
    let k = 128 + 2 * (n + x.abs().ceil() as usize);
    let mut s = 0.0;
    for i in 0..k {
        let tau = -PI + 2.0 * PI * i as f64 / k as f64;
        s += (n as f64 * tau - x * tau.sin()).cos();
    }
    s / k as f64
}

#[test]
fn rotating_point_forces_match_gutin() {
    let (b, radius, re) = (3usize, 1.0, 0.8);
    let (thrust, torque) = (50.0, 3.0);
    let d = 100.0;
    let area = 1e-6;
    println!("Gutin check: B = {b}, loads at 0.8 R, R = 1 m, T = {thrust} N, Q = {torque} N m, observer at {d} m");
    println!("M_tip theta  m   Gutin dB   FW-H dB    err dB");
    let mut worst: f64 = 0.0;
    for mt in [0.2, 0.3, 0.4, 0.5] {
        let omega = mt * C0 / radius;
        let period = 2.0 * PI / omega;
        let dt = period / 600.0;
        let drag = torque / (b as f64 * re);
        let fb = [0.0, drag, -thrust / b as f64];
        let fm = norm(fb);
        let panels: Vec<Panel> = (0..b)
            .map(|k| {
                let psi = 2.0 * PI * k as f64 / b as f64;
                let (s, c) = psi.sin_cos();
                let rot = |v: [f64; 3]| [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]];
                Panel { centroid: rot([re, 0.0, 0.0]), normal: rot([fb[0] / fm, fb[1] / fm, fb[2] / fm]), area }
            })
            .collect();
        let mut surf = Surface::new(panels, Motion::Spin { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], omega, angle0: 0.0 }, Kind::Solid, 0.0, dt);
        for _ in 0..(3 * 600 + 20) {
            surf.record_solid(|_| P0 + fm / area);
        }
        for theta_deg in [60.0f64, 105.0] {
            let th = theta_deg.to_radians();
            let obs = [Observer::body([d * th.sin(), 0.0, d * th.cos()])];
            let sig = &fwh(&surf, &medium([0.0; 3]), &obs, None).unwrap()[0];
            let bpf = b as f64 * omega / (2.0 * PI);
            let freqs: Vec<f64> = (1..=12).map(|m| m as f64 * bpf).collect();
            let fit = tones(&sig.loading, sig.t0, sig.dt, &freqs);
            for m in 1..=5usize {
                let mb = m * b;
                let k = mb as f64 * omega / C0;
                let p = k / (2.0 * 2f64.sqrt() * PI * d) * (-thrust * th.cos() + torque * C0 / (omega * re * re)).abs() * bessel_j(mb, k * re * th.sin()).abs();
                let lg = spl(p);
                let lf = fit[m - 1].spl;
                let err = lf - lg;
                println!("{mt:5.1} {theta_deg:5.0} {m:3} {lg:10.3} {lf:10.3} {err:9.4}");
                if lg > -20.0 {
                    worst = worst.max(err.abs());
                }
            }
        }
    }
    println!("worst error above -20 dB: {worst:.4} dB");
    assert!(worst < 0.05, "Gutin mismatch {worst} dB");
}

// ------------------------------------------------------------------------------------------
// Surfaces and post-processing.

#[test]
fn helper_surfaces_are_closed() {
    let check = |p: &[Panel], vol: f64, area: f64| {
        let mut s = [0.0; 3];
        let (mut a, mut v) = (0.0, 0.0);
        for q in p {
            for (si, ni) in s.iter_mut().zip(q.normal) {
                *si += ni * q.area;
            }
            a += q.area;
            v += dot(q.centroid, q.normal) * q.area / 3.0;
        }
        assert!(norm(s) < 1e-12 * a, "sum n dA = {s:?}");
        assert!((a - area).abs() < 1e-9 * area, "area {a} vs {area}");
        assert!((v - vol).abs() < 1e-9 * vol, "volume {v} vs {vol}");
    };
    check(&permeable_box([0.0; 3], [0.3, 0.2, 0.1], [6, 4, 2]), 8.0 * 0.006, 8.0 * (0.06 + 0.02 + 0.03));
    let (r, l) = (0.35, 0.3);
    check(&permeable_cylinder([0.0; 3], [0.0, 1.0, 1.0], r, l, 48, 6, 3), PI * r * r * l, 2.0 * PI * r * l + 2.0 * PI * r * r);
}

#[test]
fn open_cylinder_drops_only_the_chosen_cap() {
    let (r, l) = (0.35, 0.3);
    let ez = [0.0, 0.0, 1.0];
    let full = permeable_cylinder([0.0; 3], ez, r, l, 48, 6, 3);
    for (caps, missing) in [([false, true], 1.0), ([true, false], -1.0)] {
        let p = permeable_cylinder_caps([0.0; 3], ez, r, l, 48, 6, 3, caps);
        assert_eq!(p.len(), full.len() - 48 * 3);
        let mut s = [0.0; 3];
        for q in &p {
            for (si, ni) in s.iter_mut().zip(q.normal) {
                *si += ni * q.area;
            }
        }
        // The open cap's outward normal is missing from the sum: -n of the dropped cap.
        let want = missing * PI * r * r;
        assert!(s[0].abs() < 1e-12 && s[1].abs() < 1e-12 && (s[2] - want).abs() < 1e-9, "{s:?}");
        // The kept cap is on the expected side.
        let ends: Vec<f64> = p.iter().filter(|q| q.normal[2].abs() > 0.5).map(|q| q.centroid[2]).collect();
        assert!(ends.iter().all(|z| (z * missing - 0.5 * l).abs() < 1e-12));
    }
    assert_eq!(permeable_cylinder_caps([0.0; 3], ez, r, l, 48, 6, 3, [false, false]).len(), 48 * 6);
}

#[test]
fn fft_matches_a_direct_dft() {
    for n in [1usize, 2, 12, 64, 100, 127] {
        let x: Vec<f64> = (0..n).map(|i| ((i * 7 + 3) % 11) as f64 - 5.0 + 0.1 * i as f64).collect();
        let (mut re, mut im) = (x.clone(), vec![0.0; n]);
        fft(&mut re, &mut im);
        for k in 0..n {
            let (mut a, mut b) = (0.0, 0.0);
            for (j, &v) in x.iter().enumerate() {
                let ang = -2.0 * PI * (k * j % n) as f64 / n as f64;
                a += v * ang.cos();
                b += v * ang.sin();
            }
            assert!((re[k] - a).abs() < 1e-9 && (im[k] - b).abs() < 1e-9, "n={n} k={k}");
        }
    }
}

/// Deterministic Gaussian noise (xorshift and Box-Muller).
fn noise(n: usize, sigma: f64) -> Vec<f64> {
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..n)
        .map(|_| {
            let (u1, u2) = (next().max(1e-300), next());
            sigma * (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
        })
        .collect()
}

fn sine(fs: f64, secs: f64, f: f64, db: f64) -> Vec<f64> {
    let a = P_REF * 10f64.powf(db / 20.0) * 2f64.sqrt();
    (0..(fs * secs) as usize).map(|i| a * (2.0 * PI * f * i as f64 / fs).sin()).collect()
}

#[test]
fn welch_third_octaves_and_oaspl() {
    let fs = 48_000.0;
    // 1 Pa rms sine: 93.98 dB.
    let x = sine(fs, 1.0, 1000.0, 93.979);
    assert!((oaspl(&x) - 93.979).abs() < 0.01);
    let psd = welch(&x, fs, 8192, 0.5);
    assert!((level(psd.mean_square()) - 93.979).abs() < 0.05, "Welch power {}", level(psd.mean_square()));
    let bands = third_octaves(&psd, -20, 13, BandFilter::Ideal);
    let b1k = bands.iter().find(|b| b.nominal == 1000.0).unwrap();
    assert!((b1k.level - 93.979).abs() < 0.05, "1 kHz band {}", b1k.level);
    assert!((overall_dba(&bands) - 93.979).abs() < 0.05);
    // White noise: flat PSD sigma^2 / (fs / 2), Parseval within the Welch variance.
    let w = noise(1 << 16, 0.5);
    let pw = welch(&w, fs, 4096, 0.5);
    let ms = w.iter().map(|v| v * v).sum::<f64>() / w.len() as f64;
    assert!((pw.mean_square() / ms - 1.0).abs() < 0.02);
    let mid = pw.psd[200..1800].iter().sum::<f64>() / 1600.0;
    assert!((mid / (0.25 / (fs / 2.0)) - 1.0).abs() < 0.03, "flat level {mid}");
    // Narrowband: the peak bin of the sine is at 1 kHz.
    let nb = psd.narrowband();
    let peak = nb.iter().cloned().fold((0.0, f64::NEG_INFINITY), |a, b| if b.1 > a.1 { b } else { a });
    assert!((peak.0 - 1000.0).abs() <= psd.df);
}

#[test]
fn a_weighting_matches_the_iec_61672_table() {
    // IEC 61672-1:2013 table 3, nominal frequency and A-weighting (dB), at the exact base-ten
    // frequencies 1000 10^(k/10).
    let table: [(f64, f64); 34] = [
        (10.0, -70.4), (12.5, -63.4), (16.0, -56.7), (20.0, -50.5), (25.0, -44.7), (31.5, -39.4), (40.0, -34.6), (50.0, -30.2),
        (63.0, -26.2), (80.0, -22.5), (100.0, -19.1), (125.0, -16.1), (160.0, -13.4), (200.0, -10.9), (250.0, -8.6), (315.0, -6.6),
        (400.0, -4.8), (500.0, -3.2), (630.0, -1.9), (800.0, -0.8), (1000.0, 0.0), (1250.0, 0.6), (1600.0, 1.0), (2000.0, 1.2),
        (2500.0, 1.3), (3150.0, 1.2), (4000.0, 1.0), (5000.0, 0.5), (6300.0, -0.1), (8000.0, -1.1), (10000.0, -2.5), (12500.0, -4.3),
        (16000.0, -6.6), (20000.0, -9.3),
    ];
    let mut worst: f64 = 0.0;
    for (k, &(nom, a)) in table.iter().enumerate() {
        assert_eq!(nom, THIRD_OCTAVE_NOMINAL[k]);
        let f = 1000.0 * 10f64.powf((k as f64 - 20.0) / 10.0);
        worst = worst.max((a_weight(f) - a).abs());
    }
    println!("A-weighting: worst deviation from the IEC 61672-1 table (0.1 dB rounding) {worst:.4} dB");
    assert!(worst <= 0.051, "{worst}");
    assert!(a_weight(1000.0).abs() < 1e-3);
}

#[test]
fn iso_532_1_loudness_of_the_1_khz_40_db_tone_is_one_sone() {
    // The tone as one band, all others silent (ideal filter): the core plus upper slopes only.
    let mut lv = [f64::NEG_INFINITY; 28];
    lv[16] = 40.0; // 1 kHz is band 16 of 25 Hz .. 12.5 kHz.
    let ideal = loudness_iso532_1(&lv, SoundField::Free);
    // A synthesized tone through Welch and Butterworth third-octave bands (real filter skirts).
    let x = sine(48_000.0, 1.0, 1000.0, 40.0);
    let ps = psychoacoustics(&x, 48_000.0, SoundField::Free);
    let bands = loudness_bands(&welch(&x, 48_000.0, 24_000, 0.5));
    println!(
        "1 kHz 40 dB tone: N = {:.4} sone ({:.2} phon) through Butterworth bands (800 Hz band {:.1} dB, 1.25 kHz {:.1} dB); {:.4} sone with the tone in one ideal band",
        ps.loudness.sone, ps.loudness.phon, bands[15], bands[17], ideal.sone
    );
    assert!((ps.loudness.sone - 1.0).abs() < 0.05, "N = {}", ps.loudness.sone);
    assert!((ideal.sone - 0.927).abs() < 0.002);
    // Every 10 dB doubles the loudness above 40 phon (approximately, for a 1 kHz tone).
    let l60 = loudness_iso532_1(&loudness_bands(&welch(&sine(48_000.0, 1.0, 1000.0, 60.0), 48_000.0, 24_000, 0.5)), SoundField::Free);
    println!("1 kHz 60 dB tone: N = {:.3} sone ({:.2} phon)", l60.sone, l60.phon);
    assert!((l60.sone / 4.0 - 1.0).abs() < 0.15);
    // Integral of the specific loudness pattern equals N.
    let integral: f64 = l60.specific.iter().sum::<f64>() * 0.1;
    assert!((integral / l60.sone - 1.0).abs() < 0.03, "pattern integral {integral} vs {}", l60.sone);
}

#[test]
fn sharpness_tonality_and_annoyance() {
    let fs = 48_000.0;
    // Sharpness: 1 kHz band at 60 dB is near 1 acum (DIN 45692 reference: critical-band noise).
    let mut lv = [f64::NEG_INFINITY; 28];
    lv[16] = 60.0;
    let s1k = sharpness_din45692(&loudness_iso532_1(&lv, SoundField::Free));
    // A 4 kHz band is sharper.
    let mut lv4 = [f64::NEG_INFINITY; 28];
    lv4[22] = 60.0;
    let s4k = sharpness_din45692(&loudness_iso532_1(&lv4, SoundField::Free));
    println!("sharpness: 1 kHz 60 dB band {s1k:.3} acum, 4 kHz band {s4k:.3} acum");
    assert!((s1k - 1.0).abs() < 0.15 && s4k > s1k + 0.8);
    // Tonality: 1 kHz pure tone = 1 by construction, white noise near 0, tone in noise between.
    let tone = sine(fs, 2.0, 1000.0, 60.0);
    let t_tone = psychoacoustics(&tone, fs, SoundField::Free).tonality.value;
    let wn = noise(2 * fs as usize, 0.02);
    let t_noise = psychoacoustics(&wn, fs, SoundField::Free).tonality.value;
    let mix: Vec<f64> = tone.iter().zip(&wn).map(|(a, b)| a + b).collect();
    let pm = psychoacoustics(&mix, fs, SoundField::Free);
    println!(
        "tonality: pure 1 kHz tone {t_tone:.3} tu, white noise {t_noise:.3} tu, tone + noise {:.3} tu ({} components)",
        pm.tonality.value,
        pm.tonality.components.len()
    );
    assert!((t_tone - 1.0).abs() < 0.05);
    assert!(t_noise < 0.15);
    assert!(pm.tonality.value > t_noise && pm.tonality.value < t_tone);
    // Annoyance: no sharpness or fluctuation term below 1.75 acum, PA = N.
    assert!((psychoacoustic_annoyance(4.0, 1.5, 0.0, 0.0) - 4.0).abs() < 1e-12);
    let pa = psychoacoustic_annoyance(4.0, 2.5, 0.2, 0.1);
    let expect = 4.0 * (1.0 + (((2.5 - 1.75) * 0.25 * 14f64.log10()).powi(2) + (2.18 / 4f64.powf(0.4) * (0.08 + 0.06)).powi(2)).sqrt());
    assert!((pa - expect).abs() < 1e-12);
    println!("noise+tone: OASPL {:.2} dB, {:.2} dB(A), N {:.3} sone, S {:.3} acum, PA {:.3}", pm.oaspl, pm.dba, pm.loudness.sone, pm.sharpness, pm.annoyance);
}

#[test]
fn bad_input_is_an_error() {
    let panels = permeable_box([0.0; 3], [0.3; 3], [2; 3]);
    let mut s = Surface::new(panels, Motion::Fixed, Kind::Permeable, 0.0, 1e-4);
    for _ in 0..5 {
        s.record_permeable(|_| (RHO0, [0.0; 3], P0));
    }
    assert!(fwh(&s, &medium([0.0; 3]), &[Observer::body([5.0, 0.0, 0.0])], None).is_err());
    assert!(fwh(&s, &medium([400.0, 0.0, 0.0]), &[Observer::body([5.0, 0.0, 0.0])], None).is_err());
}
