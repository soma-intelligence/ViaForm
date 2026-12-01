//! Inverse synthesis finds the target.

use viaform_ecadpro::impedance::{
    Geometry, Method, Variable, analyze_formula, analyze_solver, solver, synthesize,
};

fn opt() -> solver::Options {
    solver::Options::default()
}

#[test]
fn width_for_50_ohm_microstrip_formula() {
    let g = Geometry::Microstrip {
        width: 0.1,
        h: 0.2104,
        thickness: 0.035,
        er: 4.4,
        mask: None,
    };
    let (gg, a) = synthesize(&g, 50.0, Variable::Width, Method::Formula, 1e9, &opt()).unwrap();
    assert!((a.z0 - 50.0).abs() < 1e-6, "{}", a.z0);
    assert!((analyze_formula(&gg, 1e9).unwrap().z0 - 50.0).abs() < 1e-6);
    assert!(gg.width() > 0.3 && gg.width() < 0.45, "{}", gg.width());
}

#[test]
fn width_for_50_ohm_stripline_solver() {
    let g = Geometry::Stripline {
        width: 0.1,
        h_above: 0.2,
        h_below: 0.25,
        thickness: 0.018,
        er: 4.2,
        er_below: Some(4.6),
    };
    let (gg, a) = synthesize(&g, 50.0, Variable::Width, Method::Solver, 1e9, &opt()).unwrap();
    assert!((a.z0 - 50.0).abs() < 0.005 * 50.0, "{}", a.z0);
    assert!((analyze_solver(&gg, &opt()).unwrap().z0 - 50.0).abs() < 0.0005 * 50.0);
}

#[test]
fn gap_for_100_ohm_pair_and_cpwg() {
    let g = Geometry::DiffStripline {
        width: 0.12,
        gap: 0.1,
        h_above: 0.2,
        h_below: 0.2,
        thickness: 0.018,
        er: 4.0,
        er_below: None,
    };
    let (gg, a) = synthesize(&g, 100.0, Variable::Gap, Method::Formula, 1e9, &opt()).unwrap();
    assert!((a.z_diff.unwrap() - 100.0).abs() < 1e-6, "{:?}", a.z_diff);
    assert!(gg.gap().unwrap() > 0.0);
    let c = Geometry::Cpwg {
        width: 0.3,
        gap: 0.1,
        h: 0.2,
        thickness: 0.0,
        er: 4.4,
        mask: None,
    };
    let (_, a) = synthesize(&c, 50.0, Variable::Gap, Method::Formula, 1e9, &opt()).unwrap();
    assert!((a.z0 - 50.0).abs() < 1e-6);
}

#[test]
fn diff_microstrip_width_solver() {
    let g = Geometry::DiffMicrostrip {
        width: 0.1,
        gap: 0.15,
        h: 0.2,
        thickness: 0.035,
        er: 4.4,
        mask: None,
    };
    let (_, a) = synthesize(&g, 90.0, Variable::Width, Method::Solver, 1e9, &opt()).unwrap();
    assert!(
        (a.z_diff.unwrap() - 90.0).abs() < 0.0005 * 90.0,
        "{:?}",
        a.z_diff
    );
}

#[test]
fn unreachable_targets_are_refused() {
    let g = Geometry::Microstrip {
        width: 0.1,
        h: 0.2,
        thickness: 0.035,
        er: 4.4,
        mask: None,
    };
    assert!(synthesize(&g, 1000.0, Variable::Width, Method::Formula, 1e9, &opt()).is_err());
    assert!(synthesize(&g, 50.0, Variable::Gap, Method::Formula, 1e9, &opt()).is_err());
}
