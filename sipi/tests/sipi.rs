//! End-to-end checks against closed-form answers.

use std::f64::consts::PI;
use viaform_sipi::channel::{Block, FreqChain};
use viaform_sipi::math::{C64, linspace, logspace};
use viaform_sipi::pdn::{Capacitor, DecapRequest, Pdn, Vrm, choose_decaps};
use viaform_sipi::sparams::{self, SParams, abcd_to_s, cascade};
use viaform_sipi::tline::{Conductor, CoupledSpec, Dielectric, LineSpec, COPPER_SIGMA};
use viaform_sipi::touchstone::{self, Format, FreqUnit, WriteOptions};
use viaform_sipi::transient::{Chain, Driver, Segment, Stimulus, Termination, gamma};

fn lossy(z0: f64, len: f64) -> LineSpec {
    LineSpec {
        z0,
        delay_per_m: 6.8e-9,
        length: len,
        conductor: Conductor::from_trace(120e-6, 35e-6, COPPER_SIGMA),
        dielectric: Some(Dielectric { df: 0.018, f_ref: 1e9, m1: 4.0, m2: 12.0 }),
    }
}

fn chain(rs: f64, z0: f64, rl: Option<f64>, delay: f64) -> Chain {
    Chain {
        driver: Driver::Resistive { r: rs, v_low: 0.0, v_high: 1.0 },
        segments: vec![Segment { z0, delay }],
        termination: Termination { r: rl, vtt: 0.0, c: 0.0 },
    }
}

#[test]
fn matched_lossless_line_has_no_reflection() {
    // Time domain: source, line and load all 50 ohm; the near end never moves off V/2.
    let w = chain(50.0, 50.0, Some(50.0), 1e-9).simulate(&Stimulus::Step { delay: 0.0 }, 50e-12, 6e-9, Some(5e-12)).unwrap();
    let after_edge = (60e-12 / w.dt) as usize;
    for v in &w.near[after_edge..] {
        assert!((v - 0.5).abs() < 1e-12, "near end moved: {v}");
    }
    let at = |t: f64| w.far[(t / w.dt).round() as usize];
    assert!(at(0.95e-9).abs() < 1e-12);
    assert!((at(1.1e-9) - 0.5).abs() < 1e-12);
    // Frequency domain: S11 = 0 at every frequency.
    let sp = LineSpec::lossless(50.0, 6.7e-9, 0.3).sparams(&logspace(1e6, 4e10, 300), 50.0);
    for m in &sp.data {
        assert!(m.get(0, 0).abs() < 1e-12 && (m.get(1, 0).abs() - 1.0).abs() < 1e-12);
    }
}

#[test]
fn mismatch_gives_the_right_reflection_coefficient() {
    // 150 ohm load on a 50 ohm line: gamma = 0.5, so the far end steps to 0.75 V and the
    // reflection reaches the near end after one round trip.
    assert!((gamma(150.0, 50.0) - 0.5).abs() < 1e-15);
    let w = chain(50.0, 50.0, Some(150.0), 1e-9).simulate(&Stimulus::Step { delay: 0.0 }, 20e-12, 5e-9, Some(5e-12)).unwrap();
    let at = |v: &Vec<f64>, t: f64| v[(t / w.dt).round() as usize];
    assert!((at(&w.far, 1.5e-9) - 0.75).abs() < 1e-12);
    assert!((at(&w.near, 1.5e-9) - 0.5).abs() < 1e-12);
    assert!((at(&w.near, 2.5e-9) - 0.75).abs() < 1e-12);
    // Bounce diagram with a 25 ohm source: gamma_s = -1/3, gamma_l = 1/3.
    let w = chain(25.0, 50.0, Some(100.0), 1e-9).simulate(&Stimulus::Step { delay: 0.0 }, 20e-12, 8e-9, Some(5e-12)).unwrap();
    let v_inc = 50.0 / 75.0;
    let first = v_inc * (1.0 + 1.0 / 3.0);
    let second = first + v_inc * (1.0 / 3.0) * (-1.0 / 3.0) * (1.0 + 1.0 / 3.0);
    let at = |t: f64| w.far[(t / w.dt).round() as usize];
    assert!((at(1.5e-9) - first).abs() < 1e-12);
    assert!((at(3.5e-9) - second).abs() < 1e-12);
    // DC: 100 / 125.
    assert!((w.far.last().unwrap() - 0.8).abs() < 1e-3);
}

#[test]
fn frequency_domain_matches_characteristics_on_a_lossless_chain() {
    let ch = chain(25.0, 50.0, Some(100.0), 1e-9);
    let dt = 5e-12;
    let rise = 100e-12;
    let tw = ch.simulate(&Stimulus::Step { delay: 0.0 }, rise, 10e-9, Some(dt)).unwrap();
    let fc = FreqChain { rs: 25.0, blocks: vec![Block::Line(LineSpec::lossless(50.0, 1e-9 / 0.15, 0.15))], load_r: Some(100.0), load_c: 0.0 };
    let fw = fc.ramp_response(rise, dt, 10e-9).unwrap();
    assert!(fw.causality.causal);
    let worst = tw.far.iter().zip(&fw.far).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(worst < 0.01, "far-end gap {worst}");
    let worst = tw.near.iter().zip(&fw.near).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(worst < 0.01, "near-end gap {worst}");
}

#[test]
fn cascade_matches_abcd_product() {
    let a = lossy(50.0, 0.07);
    let b = lossy(62.0, 0.04);
    let c = LineSpec::lossless(43.0, 6.0e-9, 0.02);
    let freqs = logspace(1e7, 3e10, 120);
    let nets: Vec<SParams> = [&a, &b, &c].iter().map(|l| l.sparams(&freqs, 50.0)).collect();
    let cas = cascade(&nets).unwrap();
    for (k, &f) in freqs.iter().enumerate() {
        let abcd = a.abcd(f).mul(&b.abcd(f)).mul(&c.abcd(f));
        let s = abcd_to_s(&abcd, 50.0);
        assert!(cas.data[k].max_abs_diff(&s) < 1e-10, "at {f} Hz: {}", cas.data[k].max_abs_diff(&s));
    }
}

#[test]
fn touchstone_reads_back_identically() {
    let freqs = logspace(1e6, 5e10, 57);
    let two = lossy(48.0, 0.12).sparams(&freqs, 50.0);
    let pair = CoupledSpec {
        z_even: 61.0,
        z_odd: 43.5,
        delay_even_per_m: 7.1e-9,
        delay_odd_per_m: 6.5e-9,
        length: 0.08,
        conductor: Conductor { r_dc: 4.0, r_ac_1ghz: 18.0, roughness: None },
        dielectric: Some(Dielectric { df: 0.01, f_ref: 1e9, m1: 4.0, m2: 12.0 }),
    };
    let four = pair.sparams(&freqs, 50.0);
    for (sp, n) in [(&two, 2), (&four, 4)] {
        let text = touchstone::write(sp, &WriteOptions { comment: Some("viaform sipi test".into()), ..Default::default() });
        let back = touchstone::read(&text, n).unwrap();
        assert_eq!(&back, sp, "{n}-port RI/Hz round trip is not bit exact");
        // Rewriting gives the same text.
        assert_eq!(touchstone::write(&back, &WriteOptions { comment: Some("viaform sipi test".into()), ..Default::default() }), text);
        // Other formats and units read back within rounding.
        for (format, unit) in [(Format::Ma, FreqUnit::Ghz), (Format::Db, FreqUnit::Mhz)] {
            let t = touchstone::write(sp, &WriteOptions { format, unit, comment: None });
            let b = touchstone::read(&t, n).unwrap();
            for (x, y) in b.data.iter().zip(&sp.data) {
                assert!(x.max_abs_diff(y) < 1e-12);
            }
            for (x, y) in b.freqs.iter().zip(&sp.freqs) {
                assert!((x - y).abs() <= 1e-12 * y);
            }
        }
    }
}

#[test]
fn single_capacitor_pdn_is_a_series_rlc() {
    let c = Capacitor { name: "1u".into(), c: 1e-6, esr: 0.01, esl: 0.5e-9, mount_l: 0.3e-9, count: 1 };
    let pdn = Pdn { vrm: None, plane: None, caps: vec![c.clone()] };
    for f in logspace(1e3, 1e10, 200) {
        let w = 2.0 * PI * f;
        let l = 0.8e-9;
        let expect = (0.01f64.powi(2) + (w * l - 1.0 / (w * 1e-6)).powi(2)).sqrt();
        let got = pdn.z(f).abs();
        assert!((got - expect).abs() <= 1e-9 * expect, "at {f} Hz: {got} vs {expect}");
    }
    // At resonance only the ESR is left.
    let f0 = 1.0 / (2.0 * PI * (0.8e-9f64 * 1e-6).sqrt());
    assert!((c.srf() - f0).abs() < 1e-6 * f0);
    assert!((pdn.z(f0).abs() - 0.01).abs() < 1e-9);
    // Ten in parallel: a tenth of the impedance.
    let ten = Pdn { caps: vec![Capacitor { count: 10, ..c }], ..Default::default() };
    assert!((ten.z(1e6).abs() - pdn.z(1e6).abs() / 10.0).abs() < 1e-12);
}

#[test]
fn decap_choice_stays_under_target() {
    let req = DecapRequest {
        base: Pdn { vrm: Some(Vrm { r: 0.003, l: 30e-9 }), plane: None, caps: vec![] },
        library: vec![
            Capacitor { name: "22u".into(), c: 22e-6, esr: 0.004, esl: 0.9e-9, mount_l: 0.5e-9, count: 1 },
            Capacitor { name: "1u".into(), c: 1e-6, esr: 0.012, esl: 0.4e-9, mount_l: 0.4e-9, count: 1 },
            Capacitor { name: "100n".into(), c: 100e-9, esr: 0.03, esl: 0.25e-9, mount_l: 0.3e-9, count: 1 },
        ],
        target: 0.02,
        f_lo: 1e4,
        f_hi: 5e7,
        points: 150,
        max_parts: 300,
    };
    let r = choose_decaps(&req).unwrap();
    assert!(r.pass, "worst ratio {} at {} Hz", r.worst_ratio, r.worst_freq);
    assert!(r.total_parts > 0);
    // Re-evaluate the chosen network independently on a denser grid inside the band.
    let mut pdn = req.base.clone();
    pdn.caps.extend(r.added.iter().cloned());
    let dense = logspace(1e4, 5e7, 151);
    for f in dense {
        assert!(pdn.z(f).abs() <= req.target * 1.0 + 1e-12, "{} ohm at {f} Hz", pdn.z(f).abs());
    }
    // An unreachable target fails cleanly instead of looping.
    let hard = DecapRequest { target: 1e-5, max_parts: 20, ..req };
    let r = choose_decaps(&hard).unwrap();
    assert!(!r.pass && r.total_parts <= 20);
}

#[test]
fn passivity_is_checked() {
    let freqs = logspace(1e7, 4e10, 200);
    let line = lossy(50.0, 0.25).sparams(&freqs, 50.0);
    let p = line.passivity(1e-9);
    assert!(p.ok && p.worst < 1.0, "{p:?}");
    assert!(line.reciprocity(1e-12).ok);
    let pair = CoupledSpec {
        z_even: 60.0,
        z_odd: 42.0,
        delay_even_per_m: 7.0e-9,
        delay_odd_per_m: 6.6e-9,
        length: 0.1,
        conductor: Conductor { r_dc: 3.0, r_ac_1ghz: 15.0, roughness: None },
        dielectric: Some(Dielectric { df: 0.02, f_ref: 1e9, m1: 4.0, m2: 12.0 }),
    };
    let four = pair.sparams(&freqs, 50.0);
    assert!(four.passivity(1e-9).ok);
    assert!(four.reciprocity(1e-9).ok);
    // A lossless line sits on the boundary: singular value 1.
    let ll = LineSpec::lossless(70.0, 6e-9, 0.1).sparams(&freqs, 50.0);
    let p = ll.passivity(1e-9);
    assert!(p.ok && (p.worst - 1.0).abs() < 1e-9);
    // Gain makes it active.
    let mut amp = line.clone();
    for m in &mut amp.data {
        let v = m.get(1, 0).scale(1.6);
        m.set(1, 0, v);
    }
    let p = amp.passivity(1e-9);
    assert!(!p.ok && p.worst > 1.0);
}

#[test]
fn homogeneous_coupler_is_directional() {
    // With z_ref^2 = ze * zo and equal mode velocities, the far-end port is isolated and the
    // near-end coupling peaks at k = (ze - zo) / (ze + zo) at a quarter wave.
    let (ze, zo) = (60.0, 50.0 * 50.0 / 60.0);
    let pair = CoupledSpec {
        z_even: ze,
        z_odd: zo,
        delay_even_per_m: 6.7e-9,
        delay_odd_per_m: 6.7e-9,
        length: 0.05,
        conductor: Conductor::default(),
        dielectric: None,
    };
    let freqs = linspace(1e7, 1.5e9, 400);
    let sp = pair.sparams(&freqs, 50.0);
    let k = (ze - zo) / (ze + zo);
    let mut peak: f64 = 0.0;
    for m in &sp.data {
        assert!(m.get(3, 0).abs() < 1e-12, "FEXT {}", m.get(3, 0).abs());
        assert!(m.get(0, 0).abs() < 1e-12, "match {}", m.get(0, 0).abs());
        peak = peak.max(m.get(2, 0).abs());
    }
    assert!((peak - k).abs() < 1e-4, "peak NEXT {peak} vs k {k}");
    assert!((pair.crosstalk(50e-12).next - k / 2.0).abs() < 1e-15);
    // Mixed mode of a symmetric pair: differential through equals the odd-mode line alone.
    let odd = LineSpec::lossless(zo, 6.7e-9, 0.05);
    let f = 2.1e9;
    let mm = sparams::mixed_mode(&pair.s_at(f, 50.0));
    let sdd = abcd_to_s(&odd.abcd(f), 50.0);
    assert!((mm.get(1, 0) - sdd.get(1, 0)).abs() < 1e-12);
}

#[test]
fn longer_lossy_line_closes_the_eye() {
    use viaform_sipi::commands::{EyeParams, eye_run};
    let eye_for = |len: f64| {
        let p: EyeParams = serde_json::from_value(serde_json::json!({
            "channel": {"linear": {"rs": 50, "load_r": 50, "blocks": [{"line": serde_json::to_value(lossy(50.0, len)).unwrap()}]}},
            "bit_rate": 10e9
        }))
        .unwrap();
        eye_run(&p).unwrap()
    };
    let short = eye_for(0.02);
    let long = eye_for(0.4);
    assert!(short.height > 0.4 && short.height <= 0.5 + 1e-9, "short {}", short.height);
    assert!(long.height < short.height * 0.8, "long {} short {}", long.height, short.height);
    assert!(long.dj_pp > short.dj_pp);
}

#[test]
fn impulse_convolution_reproduces_a_delay() {
    // A matched lossless line: S21 is a pure delay, so convolving a ramp shifts it.
    let line = LineSpec::lossless(50.0, 5e-9, 0.1); // 500 ps
    let sp = line.sparams(&linspace(0.0, 50e9, 2001), 50.0);
    let dt = 5e-12;
    let imp = viaform_sipi::channel::impulse_from_sparams(&sp, 1, 0, dt, 4096, 1e-3).unwrap();
    assert!(imp.causality.causal, "{:?}", imp.causality);
    let x: Vec<f64> = (0..600).map(|i| ((i as f64 - 50.0) / 40.0).clamp(0.0, 1.0)).collect();
    let y = viaform_sipi::channel::convolve(&imp.h, &x);
    let shift = 100; // 500 ps / 5 ps
    for i in 200..600 {
        assert!((y[i] - x[i - shift]).abs() < 0.03, "at {i}: {} vs {}", y[i], x[i - shift]);
    }
    // A response pushed into negative time is flagged.
    let mut early = sp.clone();
    for (f, m) in early.freqs.clone().iter().zip(early.data.iter_mut()) {
        let v = m.get(1, 0) * C64::polar(1.0, 2.0 * PI * f * 1.5e-9);
        m.set(1, 0, v);
    }
    let bad = viaform_sipi::channel::impulse_from_sparams(&early, 1, 0, dt, 4096, 1e-3).unwrap();
    assert!(!bad.causality.causal, "{:?}", bad.causality);
}
