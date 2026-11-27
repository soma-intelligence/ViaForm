//! Step E2 acceptance: synthetic truth recovered, Laplace uncertainty, identifiability, and the
//! aluminium bar against ASTM E1876.

use std::collections::BTreeMap;

use viaform_testlab::astm;
use viaform_testlab::signal::synth::{SynthMode, SynthOptions, tap_signal};
use viaform_testlab::signal::{IdentifyOptions, identify};
use viaform_testlab::update::beam::{BeamLoad, BeamModel, BeamSupport, Theory};
use viaform_testlab::update::*;

fn bar(support: BeamSupport) -> BeamModel {
    BeamModel {
        theory: Theory::Timoshenko,
        support,
        length_mm: 120.0,
        width_mm: 20.0,
        thickness_mm: 4.0,
        mass_g: Some(12.4),
        density_kg_m3: None,
        nu: 0.38,
        flex_thickness: 3,
        flex_width: 0,
        torsion: 2,
        loads: Vec::new(),
    }
}

fn params(e: f64, g: Option<f64>) -> BTreeMap<String, f64> {
    let mut p = BTreeMap::new();
    p.insert("e_gpa".to_string(), e);
    p.insert("g_gpa".to_string(), g.unwrap_or(f64::NAN));
    p
}

/// Measured modes from the model at the truth, with a fixed relative perturbation per mode
/// (within one standard uncertainty of 0.1 %).
fn observe(model: &BeamModel, truth: &BTreeMap<String, f64>) -> Vec<ModeObs> {
    let r = model.evaluate(truth).unwrap();
    let wiggle = [0.0006, -0.0008, 0.0004, -0.0005, 0.0007, -0.0003];
    r.modes
        .iter()
        .enumerate()
        .map(|(i, m)| ModeObs {
            order: i as u32 + 1,
            f_hz: m.f_hz * (1.0 + wiggle[i % wiggle.len()]),
            sigma_hz: m.f_hz * 1e-3,
            model_mode: Some(m.label.clone()),
        })
        .collect()
}

#[test]
fn recovers_e_and_g_within_half_a_percent() {
    // Printed PETG-like bar, shear modulus not tied to E (anisotropic print).
    let model = bar(BeamSupport::Free);
    let truth = params(2.05, Some(0.62));
    let req = CalibrationRequest {
        params: vec![
            ParamSpec {
                name: "e_gpa".into(),
                initial: Some(3.5),
                free: true,
                prior: None,
            },
            ParamSpec {
                name: "g_gpa".into(),
                initial: Some(1.4),
                free: true,
                prior: None,
            },
        ],
        modes: observe(&model, &truth),
        deflections: Vec::new(),
        max_iter: None,
    };
    let cal = calibrate(&model, &req).unwrap();
    assert!(cal.converged, "{:?}", cal.warnings);
    let e = cal.param("e_gpa").unwrap();
    let g = cal.param("g_gpa").unwrap();
    assert!((e.value - 2.05).abs() / 2.05 < 0.005, "E {}", e.value);
    assert!((g.value - 0.62).abs() / 0.62 < 0.005, "G {}", g.value);
    assert!(e.identifiable && g.identifiable);
    assert!(
        e.interval95[0] < 2.05 && 2.05 < e.interval95[1],
        "{:?}",
        e.interval95
    );
    assert!(
        g.interval95[0] < 0.62 && 0.62 < g.interval95[1],
        "{:?}",
        g.interval95
    );
    assert!(cal.rms_pct_after < 0.1 && cal.rms_pct_before > 10.0);
    assert_eq!(cal.dof, 3);
    assert!(cal.warnings.is_empty(), "{:?}", cal.warnings);
}

#[test]
fn laplace_matches_the_closed_form_for_one_mode() {
    // f is proportional to sqrt(E): sigma_E / E = 2 sigma_f / f.
    let mut model = bar(BeamSupport::Free);
    model.torsion = 0;
    model.flex_thickness = 1;
    let r = model.evaluate(&params(2.0, None)).unwrap();
    let f = r.modes[0].f_hz;
    let req = CalibrationRequest {
        params: vec![ParamSpec {
            name: "e_gpa".into(),
            initial: Some(1.0),
            free: true,
            prior: None,
        }],
        modes: vec![ModeObs {
            order: 1,
            f_hz: f,
            sigma_hz: 0.005 * f,
            model_mode: None,
        }],
        deflections: Vec::new(),
        max_iter: None,
    };
    let cal = calibrate(&model, &req).unwrap();
    let e = cal.param("e_gpa").unwrap();
    assert!((e.value - 2.0).abs() < 1e-6);
    let expect = 2.0 * 0.005 * 2.0;
    assert!(
        (e.sigma - expect).abs() / expect < 0.01,
        "{} vs {expect}",
        e.sigma
    );
    assert!(cal.warnings.iter().any(|w| w.contains("cannot be checked")));
}

#[test]
fn unidentifiable_parameter_is_flagged_and_a_prior_pins_it() {
    // A slender bar's bending modes barely feel G.
    let mut model = bar(BeamSupport::Free);
    model.torsion = 0;
    model.thickness_mm = 1.0;
    let truth = params(2.0, Some(0.7));
    let modes = observe(&model, &truth);
    let mut req = CalibrationRequest {
        params: vec![
            ParamSpec {
                name: "e_gpa".into(),
                initial: Some(1.5),
                free: true,
                prior: None,
            },
            ParamSpec {
                name: "g_gpa".into(),
                initial: Some(0.7),
                free: true,
                prior: None,
            },
        ],
        modes,
        deflections: Vec::new(),
        max_iter: None,
    };
    let cal = calibrate(&model, &req).unwrap();
    assert!(cal.param("e_gpa").unwrap().identifiable);
    assert!(!cal.param("g_gpa").unwrap().identifiable);
    assert!(cal.warnings.iter().any(|w| w.contains("g_gpa")));
    req.params[1].prior = Some(Prior {
        mean: 0.7,
        sigma: 0.05,
    });
    let cal = calibrate(&model, &req).unwrap();
    let g = cal.param("g_gpa").unwrap();
    // The data add little: the posterior stays close to the prior.
    assert!(
        (g.value - 0.7).abs() < 0.05 && g.sigma > 0.6 * 0.05,
        "{g:?}"
    );
    assert!((cal.param("e_gpa").unwrap().value - 2.0).abs() / 2.0 < 0.005);
}

#[test]
fn modal_and_static_together_on_a_cantilever() {
    let mut model = bar(BeamSupport::Clamped);
    model.torsion = 0;
    model.loads = vec![BeamLoad {
        id: "tip".into(),
        load_n: 0.5,
        at_mm: 110.0,
        read_mm: None,
    }];
    let truth = params(2.2, None);
    let r = model.evaluate(&truth).unwrap();
    let d = r.deflections[0].1;
    assert!(d > 0.0);
    let req = CalibrationRequest {
        params: vec![ParamSpec {
            name: "e_gpa".into(),
            initial: Some(5.0),
            free: true,
            prior: None,
        }],
        modes: observe(&model, &truth),
        deflections: vec![DeflectionObs {
            id: "tip".into(),
            disp_mm: d * 1.001,
            sigma_mm: d * 0.01,
        }],
        max_iter: None,
    };
    let cal = calibrate(&model, &req).unwrap();
    assert!((cal.param("e_gpa").unwrap().value - 2.2).abs() / 2.2 < 0.005);
    assert_eq!(cal.residuals.len(), 4);
    assert!(
        cal.residuals
            .iter()
            .any(|r| r.kind == ObsKind::Deflection && r.error_after_pct.abs() < 0.5)
    );
}

#[test]
fn cantilever_deflection_matches_textbook() {
    // Euler-Bernoulli tip deflection P L^3 / (3 E I).
    let mut model = bar(BeamSupport::Clamped);
    model.theory = Theory::EulerBernoulli;
    model.loads = vec![BeamLoad {
        id: "tip".into(),
        load_n: 1.0,
        at_mm: 120.0,
        read_mm: None,
    }];
    let r = model.evaluate(&params(2.0, None)).unwrap();
    let i = 0.020 * 0.004f64.powi(3) / 12.0;
    let expect = 1.0 * 0.12f64.powi(3) / (3.0 * 2.0e9 * i) * 1e3;
    assert!((r.deflections[0].1 - expect).abs() / expect < 1e-12);
}

#[test]
fn errors_are_explicit() {
    let model = bar(BeamSupport::Free);
    let base = CalibrationRequest {
        params: vec![ParamSpec {
            name: "e_gpa".into(),
            initial: None,
            free: true,
            prior: None,
        }],
        modes: vec![ModeObs {
            order: 1,
            f_hz: 100.0,
            sigma_hz: 1.0,
            model_mode: None,
        }],
        deflections: Vec::new(),
        max_iter: None,
    };
    let mut r = base.clone();
    r.params[0].name = "young".into();
    assert!(
        calibrate(&model, &r)
            .unwrap_err()
            .contains("unknown parameter")
    );
    let mut r = base.clone();
    r.modes[0].model_mode = Some("flex_w9".into());
    assert!(calibrate(&model, &r).unwrap_err().contains("no mode"));
    let mut r = base.clone();
    r.modes = (1..=9)
        .map(|o| ModeObs {
            order: o,
            f_hz: 100.0 * o as f64,
            sigma_hz: 1.0,
            model_mode: None,
        })
        .collect();
    assert!(calibrate(&model, &r).unwrap_err().contains("computes only"));
    let mut r = base;
    r.modes.clear();
    assert!(
        calibrate(&model, &r)
            .unwrap_err()
            .contains("nothing to calibrate")
    );
}

fn aluminium_bar() -> BeamModel {
    BeamModel {
        theory: Theory::Timoshenko,
        support: BeamSupport::Free,
        length_mm: 100.0,
        width_mm: 20.0,
        thickness_mm: 5.0,
        mass_g: Some(27.0),
        density_kg_m3: None,
        nu: 0.33,
        flex_thickness: 3,
        flex_width: 0,
        torsion: 0,
        loads: Vec::new(),
    }
}

#[test]
fn aluminium_bar_agrees_with_astm_e1876() {
    // 100 x 20 x 5 mm, 27 g (2700 kg/m3), E = 69 GPa. The Timoshenko first mode put through the
    // ASTM closed form gives back E: two independent routes to the same modulus.
    let b = aluminium_bar();
    let r = b.evaluate(&params(69.0, None)).unwrap();
    let f1 = r.modes[0].f_hz;
    let e = astm::flexural_modulus_pa(27.0, 100.0, 20.0, 5.0, f1, 0.33) * 1e-9;
    assert!(
        (e - 69.0).abs() / 69.0 < 0.002,
        "ASTM {e} GPa from f1 = {f1} Hz"
    );
    // Without the T1 correction (pure Euler-Bernoulli) the closed form is off by T1.
    let t1 = astm::t1(0.05, 0.33);
    assert!(t1 > 1.015 && t1 < 1.02, "{t1}");
}

#[test]
fn aluminium_bar_end_to_end_from_audio() {
    // Synthetic tap of the bar at 30 dB, identified, then calibrated: E within 0.5 % of 69 GPa
    // and the ASTM formula on the measured f1 within 0.5 % of the calibrated E.
    let b = aluminium_bar();
    let r = b.evaluate(&params(69.0, None)).unwrap();
    let modes: Vec<SynthMode> = r
        .modes
        .iter()
        .zip([0.002, 0.0025, 0.003])
        .map(|(m, z)| SynthMode {
            f_hz: m.f_hz,
            zeta: z,
            amp: 0.2,
            phase: 0.4,
        })
        .collect();
    let mut o = SynthOptions::evenly(48_000.0, modes, 5, 1.2);
    o.snr_db = Some(30.0);
    let id = identify(&tap_signal(&o), 48_000.0, 1.0, &IdentifyOptions::default()).unwrap();
    assert_eq!(id.modes.len(), 3);
    let req = CalibrationRequest {
        params: vec![ParamSpec {
            name: "e_gpa".into(),
            initial: Some(10.0),
            free: true,
            prior: None,
        }],
        modes: id
            .modes
            .iter()
            .map(|m| ModeObs {
                order: m.order,
                f_hz: m.f_hz,
                sigma_hz: m.sigma_hz,
                model_mode: None,
            })
            .collect(),
        deflections: Vec::new(),
        max_iter: None,
    };
    let cal = calibrate(&b, &req).unwrap();
    let e = cal.param("e_gpa").unwrap().value;
    assert!((e - 69.0).abs() / 69.0 < 0.005, "E {e}");
    let e_astm = astm::flexural_modulus_pa(27.0, 100.0, 20.0, 5.0, id.modes[0].f_hz, 0.33) * 1e-9;
    assert!((e_astm - e).abs() / e < 0.005, "ASTM {e_astm} vs {e}");
}
