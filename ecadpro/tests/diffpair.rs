use viaform_ecadpro::diffpair::{Route, Rule, check};
use viaform_ecadpro::geom::P;
use viaform_ecadpro::impedance::Method;
use viaform_ecadpro::stackup::template;

fn rule() -> Rule {
    Rule {
        z_diff: None,
        z_tolerance_pct: 10.0,
        gap: 0.15,
        gap_tolerance: None,
        max_uncoupled: 1.0,
        max_skew: 0.1,
        max_phase_skew: Some(0.5),
    }
}

/// Lines 0.15 wide, 0.15 gap: centrelines 0.3 apart.
fn straight(len: f64) -> Route {
    Route {
        p: vec![P::new(0.0, 0.15), P::new(len, 0.15)],
        n: vec![P::new(0.0, -0.15), P::new(len, -0.15)],
        width: 0.15,
        width_n: None,
        layer: Some("F.Cu".into()),
    }
}

#[test]
fn clean_pair_passes() {
    let r = check(&straight(20.0), &rule(), None, Method::Formula, 1e9).unwrap();
    assert!(r.ok, "{:?}", r.violations);
    assert!(r.skew < 1e-12 && r.phase_skew < 1e-6);
    assert!((r.gap_mean - 0.15).abs() < 1e-9);
    assert!(r.uncoupled_length < 1e-9);
    assert!((r.coupled_length - 20.0).abs() < 1e-6);
}

#[test]
fn split_and_skew_are_flagged() {
    // N detours 1 mm away for 4 mm in the middle (split around a via): 2 mm extra on N.
    let mut route = straight(20.0);
    route.n = vec![
        P::new(0.0, -0.15),
        P::new(8.0, -0.15),
        P::new(8.0, -1.15),
        P::new(12.0, -1.15),
        P::new(12.0, -0.15),
        P::new(20.0, -0.15),
    ];
    let r = check(&route, &rule(), None, Method::Formula, 1e9).unwrap();
    assert!(!r.ok);
    let codes: Vec<_> = r.violations.iter().map(|v| v.code).collect();
    assert!(
        codes.contains(&"skew") && codes.contains(&"uncoupled") && codes.contains(&"phase_skew"),
        "{codes:?}"
    );
    assert!((r.skew - 2.0).abs() < 1e-9, "{}", r.skew);
    assert!(
        r.uncoupled_length > 3.9 && r.uncoupled_length < 6.1,
        "{}",
        r.uncoupled_length
    );
    assert!(r.longest_uncoupled > 3.9);
}

#[test]
fn width_asymmetry_and_narrow_gap() {
    let mut route = straight(10.0);
    route.width_n = Some(0.2);
    let r = check(&route, &rule(), None, Method::Formula, 1e9).unwrap();
    let codes: Vec<_> = r.violations.iter().map(|v| v.code).collect();
    assert!(
        codes.contains(&"asymmetric_width") && codes.contains(&"gap_low"),
        "{codes:?}"
    );
}

#[test]
fn impedance_is_checked_on_the_stackup() {
    let st = template("jlcpcb_4l_jlc04161h_7628").unwrap();
    let mut rl = rule();
    rl.z_diff = Some(100.0);
    let r = check(&straight(10.0), &rl, Some(&st), Method::Formula, 1e9).unwrap();
    let z = r.z_diff.unwrap();
    assert!(z > 60.0 && z < 130.0, "{z}");
    let within = (z - 100.0).abs() / 100.0 <= 0.10;
    assert_eq!(r.violations.iter().any(|v| v.code == "impedance"), !within);
    rl.z_diff = Some(z);
    let r = check(&straight(10.0), &rl, Some(&st), Method::Formula, 1e9).unwrap();
    assert!(r.ok, "{:?}", r.violations);
}
