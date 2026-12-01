//! The 2D field solver against closed-form models inside their validity ranges.

use viaform_ecadpro::impedance::{
    Geometry, MaskSpec, analyze_formula, analyze_solver, formulas, solver,
};

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

fn opt() -> solver::Options {
    solver::Options::default()
}

#[test]
fn microstrip_within_2_percent_of_hammerstad_jensen() {
    for w in [0.1, 0.3, 0.6] {
        let g = Geometry::Microstrip {
            width: w,
            h: 0.2,
            thickness: 0.035,
            er: 4.4,
            mask: None,
        };
        let s = analyze_solver(&g, &opt()).unwrap();
        let f = analyze_formula(&g, 0.0).unwrap();
        assert!(
            rel(s.z0, f.z0) < 0.02,
            "w {w}: solver {} formula {}",
            s.z0,
            f.z0
        );
        assert!(
            rel(s.eps_eff, f.eps_eff) < 0.02,
            "w {w}: eeff solver {} formula {}",
            s.eps_eff,
            f.eps_eff
        );
    }
}

#[test]
fn stripline_within_2_percent_of_wheeler_and_cohn() {
    let g = Geometry::Stripline {
        width: 0.2,
        h_above: 0.2,
        h_below: 0.2,
        thickness: 0.035,
        er: 4.0,
        er_below: None,
    };
    let s = analyze_solver(&g, &opt()).unwrap();
    let w = formulas::stripline_wheeler(0.2, 0.435, 0.035, 4.0);
    assert!(rel(s.z0, w) < 0.02, "solver {} wheeler {w}", s.z0);
    assert!(rel(s.eps_eff, 4.0) < 1e-6, "homogeneous: eeff = er");
    let thin = Geometry::Stripline {
        width: 0.2,
        h_above: 0.2,
        h_below: 0.2,
        thickness: 1e-4,
        er: 4.0,
        er_below: None,
    };
    let s = analyze_solver(&thin, &opt()).unwrap();
    let c = formulas::stripline_cohn(0.2, 0.4001, 4.0);
    assert!(rel(s.z0, c) < 0.02, "solver {} cohn {c}", s.z0);
}

#[test]
fn offset_stripline_within_3_percent_of_cohn_parallel_model() {
    let g = Geometry::Stripline {
        width: 0.15,
        h_above: 0.15,
        h_below: 0.3,
        thickness: 0.018,
        er: 4.2,
        er_below: None,
    };
    let s = analyze_solver(&g, &opt()).unwrap();
    let f = analyze_formula(&g, 0.0).unwrap();
    assert!(rel(s.z0, f.z0) < 0.03, "solver {} formula {}", s.z0, f.z0);
}

#[test]
fn cpwg_within_2_5_percent_of_ghione_naldi() {
    for gap in [0.1, 0.2] {
        let g = Geometry::Cpwg {
            width: 0.3,
            gap,
            h: 0.2,
            thickness: 0.001,
            er: 4.4,
            mask: None,
        };
        let s = analyze_solver(&g, &opt()).unwrap();
        let f = analyze_formula(&g, 0.0).unwrap();
        assert!(
            rel(s.z0, f.z0) < 0.025,
            "gap {gap}: solver {} formula {}",
            s.z0,
            f.z0
        );
    }
}

#[test]
fn coupled_stripline_within_2_percent_of_cohn() {
    let g = Geometry::DiffStripline {
        width: 0.15,
        gap: 0.2,
        h_above: 0.2,
        h_below: 0.2,
        thickness: 1e-4,
        er: 4.0,
        er_below: None,
    };
    let s = analyze_solver(&g, &opt()).unwrap();
    let p = formulas::coupled_stripline_cohn(0.15, 0.2, 0.4001, 4.0);
    assert!(
        rel(s.z_odd.unwrap(), p.z_odd) < 0.02,
        "odd {} vs {}",
        s.z_odd.unwrap(),
        p.z_odd
    );
    assert!(
        rel(s.z_even.unwrap(), p.z_even) < 0.02,
        "even {} vs {}",
        s.z_even.unwrap(),
        p.z_even
    );
}

/// IPC-2141A's coupling term is a fit; the solver stays within 8 % of it in range.
#[test]
fn coupled_microstrip_within_ipc_accuracy() {
    for (w, gap) in [(0.2, 0.2), (0.15, 0.3), (0.3, 0.15)] {
        let g = Geometry::DiffMicrostrip {
            width: w,
            gap,
            h: 0.2,
            thickness: 0.035,
            er: 4.4,
            mask: None,
        };
        let s = analyze_solver(&g, &opt()).unwrap();
        let f = analyze_formula(&g, 0.0).unwrap();
        assert!(
            rel(s.z_diff.unwrap(), f.z_diff.unwrap()) < 0.08,
            "w {w} s {gap}: {} vs {}",
            s.z_diff.unwrap(),
            f.z_diff.unwrap()
        );
        assert!(s.z_odd.unwrap() < s.z0 && s.z0 < s.z_even.unwrap());
    }
}

#[test]
fn refining_the_grid_moves_less_than_1_percent() {
    let g = Geometry::Microstrip {
        width: 0.25,
        h: 0.2,
        thickness: 0.035,
        er: 4.4,
        mask: None,
    };
    let a = analyze_solver(&g, &opt()).unwrap().z0;
    let b = analyze_solver(
        &g,
        &solver::Options {
            quality: 2.0,
            ..opt()
        },
    )
    .unwrap()
    .z0;
    assert!(rel(a, b) < 0.01, "{a} {b}");
}

/// Cases with no closed form: solder mask, and two dielectrics around a stripline.
#[test]
fn cases_without_formula() {
    let bare = Geometry::Microstrip {
        width: 0.3,
        h: 0.2,
        thickness: 0.035,
        er: 4.4,
        mask: None,
    };
    let coated = Geometry::Microstrip {
        width: 0.3,
        h: 0.2,
        thickness: 0.035,
        er: 4.4,
        mask: Some(MaskSpec {
            thickness: 0.015,
            er: 3.8,
        }),
    };
    let (zb, zc) = (
        analyze_solver(&bare, &opt()).unwrap().z0,
        analyze_solver(&coated, &opt()).unwrap().z0,
    );
    assert!(zc < zb && zc > 0.94 * zb, "mask: {zb} -> {zc}");
    let mixed = Geometry::Stripline {
        width: 0.2,
        h_above: 0.2,
        h_below: 0.2,
        thickness: 0.035,
        er: 4.0,
        er_below: Some(4.6),
    };
    let s = analyze_solver(&mixed, &opt()).unwrap();
    assert!(s.eps_eff > 4.0 && s.eps_eff < 4.6, "{}", s.eps_eff);
}

#[test]
fn section_errors() {
    let mut s = solver::microstrip(0.3, None, 0.2, 0.035, 4.4, None);
    s.conductors.clear();
    assert!(solver::solve(&s, &opt()).is_err());
}
