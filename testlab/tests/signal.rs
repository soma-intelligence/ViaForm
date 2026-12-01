//! Step E1 acceptance: synthetic recordings with known modes.
//!
//! Criterion from the design (section 8, E1): three modes, 30 dB noise, frequencies within
//! 0.2 % and damping ratios within 20 %.

use viaform_testlab::signal::hits::RejectReason;
use viaform_testlab::signal::synth::*;
use viaform_testlab::signal::wav::{self, SampleFormat};
use viaform_testlab::signal::*;

fn three_modes() -> Vec<SynthMode> {
    vec![
        SynthMode {
            f_hz: 440.0,
            zeta: 0.010,
            amp: 0.25,
            phase: 0.0,
        },
        SynthMode {
            f_hz: 1210.0,
            zeta: 0.015,
            amp: 0.25,
            phase: 0.7,
        },
        SynthMode {
            f_hz: 2370.0,
            zeta: 0.020,
            amp: 0.25,
            phase: 1.9,
        },
    ]
}

fn take(seed: u64, snr: f64) -> Vec<f64> {
    let mut o = SynthOptions::evenly(48_000.0, three_modes(), 5, 0.5);
    o.snr_db = Some(snr);
    o.seed = seed;
    tap_signal(&o)
}

fn check(id: &Identification, f_tol: f64, z_tol: f64) {
    check_n(id, f_tol, z_tol, 5);
}

fn check_n(id: &Identification, f_tol: f64, z_tol: f64, hits: u32) {
    let truth = three_modes();
    assert_eq!(id.modes.len(), 3, "{:?}", id.modes);
    for (m, t) in id.modes.iter().zip(&truth) {
        let ef = (m.f_hz - t.f_hz).abs() / t.f_hz;
        let ez = (m.zeta - t.zeta).abs() / t.zeta;
        assert!(
            ef < f_tol,
            "f {} vs {}: {:.4} %",
            m.f_hz,
            t.f_hz,
            100.0 * ef
        );
        assert!(
            ez < z_tol,
            "zeta {} vs {}: {:.1} %",
            m.zeta,
            t.zeta,
            100.0 * ez
        );
        assert_eq!(m.hits, hits);
    }
}

#[test]
fn three_modes_at_30_db_fit() {
    for seed in [1, 2, 3, 4] {
        let x = take(seed, 30.0);
        let id = identify(&x, 48_000.0, 1.0, &IdentifyOptions::default()).unwrap();
        check(&id, 0.002, 0.20);
        assert_eq!(id.quality.hits_kept, 5);
        assert_eq!(id.quality.grade, Grade::Good);
        assert!(id.warnings.is_empty(), "{:?}", id.warnings);
        // The stated uncertainty covers the actual error (k = 3, generous for 5 hits).
        for (m, t) in id.modes.iter().zip(three_modes()) {
            assert!(
                (m.f_hz - t.f_hz).abs() < 3.0 * m.sigma_hz + 1e-6 * t.f_hz,
                "{m:?}"
            );
            assert_eq!(m.uncertainty, UncertaintyType::A);
        }
    }
}

#[test]
fn three_modes_at_30_db_half_power() {
    let x = take(7, 30.0);
    let opts = IdentifyOptions {
        method: Method::HalfPower,
        ..IdentifyOptions::default()
    };
    let id = identify(&x, 48_000.0, 1.0, &opts).unwrap();
    // The control method: same frequency target, looser damping.
    check(&id, 0.002, 0.30);
}

#[test]
fn single_hit_uses_fit_uncertainty() {
    let mut o = SynthOptions::evenly(48_000.0, three_modes(), 1, 0.5);
    o.snr_db = Some(30.0);
    let x = tap_signal(&o);
    let id = identify(&x, 48_000.0, 1.0, &IdentifyOptions::default()).unwrap();
    check_n(&id, 0.002, 0.20, 1);
    assert!(
        id.modes
            .iter()
            .all(|m| m.uncertainty == UncertaintyType::B && m.sigma_hz > 0.0)
    );
    assert!(id.warnings.iter().any(|w| w.contains("only 1 usable hit")));
}

#[test]
fn saturated_and_bounced_hits_are_rejected() {
    let modes = three_modes();
    let mut o = SynthOptions::evenly(48_000.0, modes.clone(), 5, 0.5);
    o.snr_db = Some(30.0);
    o.hits[1].gain = 6.0; // clips
    // Hit 3 bounces: a second strike 15 ms after the first.
    o.hits.push(SynthHit {
        t_s: o.hits[3].t_s + 0.015,
        gain: 0.9,
    });
    let x: Vec<f64> = tap_signal(&o)
        .into_iter()
        .map(|v| v.clamp(-1.0, 1.0))
        .collect();
    // Through a 16-bit file, as a phone would record it.
    let bytes = wav::write(48_000, 16, SampleFormat::Pcm, &[x]);
    let w = wav::read(&bytes).unwrap();
    let id = identify(
        &w.channels[0],
        48_000.0,
        w.full_scale(),
        &IdentifyOptions::default(),
    )
    .unwrap();
    let hits = &id.detection.hits;
    assert_eq!(hits.len(), 5, "{hits:?}");
    assert!(hits[1].reasons.contains(&RejectReason::Saturated));
    assert!(hits[3].reasons.contains(&RejectReason::DoubleImpact));
    assert_eq!(id.quality.hits_kept, 3);
    assert_eq!(id.quality.hits_rejected, 2);
    assert!(id.warnings.iter().any(|w| w.contains("saturated")));
    assert!(id.warnings.iter().any(|w| w.contains("double impact")));
    check_modes_only(&id);
}

fn check_modes_only(id: &Identification) {
    for (m, t) in id.modes.iter().zip(three_modes()) {
        assert!((m.f_hz - t.f_hz).abs() / t.f_hz < 0.002);
    }
}

#[test]
fn every_wav_format_gives_the_same_modes() {
    let x = take(11, 30.0);
    let mut first: Option<Vec<f64>> = None;
    for (fmt, bits) in [
        (SampleFormat::Pcm, 16),
        (SampleFormat::Pcm, 24),
        (SampleFormat::Pcm, 32),
        (SampleFormat::Float, 32),
    ] {
        let w = wav::read(&wav::write(48_000, bits, fmt, &[x.clone(), x.clone()])).unwrap();
        let ch = w.channel(None).unwrap();
        let id = identify(
            &ch,
            w.rate_hz as f64,
            w.full_scale(),
            &IdentifyOptions::default(),
        )
        .unwrap();
        check(&id, 0.002, 0.20);
        let f: Vec<f64> = id.modes.iter().map(|m| m.f_hz).collect();
        if let Some(f0) = &first {
            for (a, b) in f.iter().zip(f0) {
                assert!((a - b).abs() / b < 1e-4, "{fmt:?} {bits}");
            }
        } else {
            first = Some(f);
        }
    }
}

#[test]
fn deterministic() {
    let x = take(5, 30.0);
    let a = identify(&x, 48_000.0, 1.0, &IdentifyOptions::default()).unwrap();
    let b = identify(&x, 48_000.0, 1.0, &IdentifyOptions::default()).unwrap();
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
}

#[test]
fn silence_and_noise_only_fail_cleanly() {
    assert!(
        identify(
            &vec![0.0; 48_000],
            48_000.0,
            1.0,
            &IdentifyOptions::default()
        )
        .is_err()
    );
    let mut rng = Rng::new(3);
    let noise: Vec<f64> = (0..96_000).map(|_| 0.01 * rng.gaussian()).collect();
    let e = identify(&noise, 48_000.0, 1.0, &IdentifyOptions::default()).unwrap_err();
    assert!(
        e.contains("no hit") || e.contains("no usable hit") || e.contains("no mode"),
        "{e}"
    );
}

#[test]
fn close_modes_beating_are_not_taken_for_bounces() {
    // Two equal modes 5 % apart beat at 50 Hz: the envelope dips and rises like a bounce.
    let modes = vec![
        SynthMode {
            f_hz: 1000.0,
            zeta: 0.003,
            amp: 0.25,
            phase: 0.0,
        },
        SynthMode {
            f_hz: 1050.0,
            zeta: 0.003,
            amp: 0.25,
            phase: 0.0,
        },
    ];
    let mut o = SynthOptions::evenly(48_000.0, modes.clone(), 3, 0.8);
    o.snr_db = Some(30.0);
    let id = identify(&tap_signal(&o), 48_000.0, 1.0, &IdentifyOptions::default()).unwrap();
    assert_eq!(id.quality.hits_kept, 3);
    assert_eq!(id.modes.len(), 2);
    for (m, t) in id.modes.iter().zip(&modes) {
        assert!((m.f_hz - t.f_hz).abs() / t.f_hz < 0.002);
        assert!((m.zeta - t.zeta).abs() / t.zeta < 0.2);
    }
}
