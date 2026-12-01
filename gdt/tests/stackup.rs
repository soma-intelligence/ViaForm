//! Stack-ups: worst case and RSS against hand calculations, Monte Carlo against RSS.

use viaform_gdt::stackup::*;

fn link(id: &str, nominal: f64, tol: f64, sens: f64) -> Contributor {
    Contributor {
        id: id.into(),
        name: String::new(),
        nominal,
        upper: tol,
        lower: -tol,
        iso_class: None,
        variable: Variable::Linear { sensitivity: sens },
        distribution: Distribution::Normal { sigmas: 3.0 },
    }
}

/// Classic housing stack: 50 +-0.1 minus 20 +-0.05, 20 +-0.05 and 9.8 +-0.04.
/// By hand: gap 0.2, worst case +-0.24, RSS sqrt(0.01 + 0.0025 + 0.0025 + 0.0016) = 0.128841.
fn housing() -> Stackup {
    Stackup {
        id: "gap".into(),
        name: "housing".into(),
        closure: Closure::Linear,
        lsl_mm: Some(0.0),
        usl_mm: Some(0.4),
        contributors: vec![
            link("housing", 50.0, 0.1, 1.0),
            link("a", 20.0, 0.05, -1.0),
            link("b", 20.0, 0.05, -1.0),
            link("spacer", 9.8, 0.04, -1.0),
        ],
    }
}

#[test]
fn worst_case_and_rss_by_hand() {
    let a = analyze(&housing(), &AnalysisOptions::default()).unwrap();
    assert!((a.nominal_mm - 0.2).abs() < 1e-12);
    let wc = a.worst_case.unwrap();
    assert!((wc.half_range_mm - 0.24).abs() < 1e-12);
    assert!((wc.min_mm + 0.04).abs() < 1e-12 && (wc.max_mm - 0.44).abs() < 1e-12);
    assert_eq!(wc.within_limits, Some(false));
    let rss = a.rss.unwrap();
    let three_sigma = 0.0166f64.sqrt();
    assert!((3.0 * rss.sigma_mm - three_sigma).abs() < 1e-12, "{}", 3.0 * rss.sigma_mm);
    assert!((rss.max_mm - (0.2 + three_sigma)).abs() < 1e-12);
    // Contributions: worst case 0.1/0.24, RSS 0.01/0.0166.
    let h = &a.contributions[0];
    assert!((h.worst_case_pct - 100.0 * 0.1 / 0.24).abs() < 1e-9);
    assert!((h.rss_pct - 100.0 * 0.01 / 0.0166).abs() < 1e-9);
    let total: f64 = a.contributions.iter().map(|c| c.rss_pct).sum();
    assert!((total - 100.0).abs() < 1e-9);
    // Nonconforming rate from the normal law: both limits at 0.2 / 0.04295 = 4.657 sigma.
    let z = 0.2 / rss.sigma_mm;
    let expect = 2.0 * normal_cdf(-z) * 1e6;
    assert!((rss.nonconforming_ppm.unwrap() - expect).abs() < 1e-9);
    assert!(expect > 2.0 && expect < 5.0, "{expect}");
}

#[test]
fn asymmetric_tolerances_shift_the_mean() {
    // 10 +0.2/0 minus 6 +0/-0.1: mean gap = 10.1 - 5.95 = 4.15, worst case +-0.15.
    let mut s = housing();
    s.lsl_mm = None;
    s.usl_mm = None;
    s.contributors = vec![
        Contributor {
            upper: 0.2,
            lower: 0.0,
            ..link("a", 10.0, 0.0, 1.0)
        },
        Contributor {
            upper: 0.0,
            lower: -0.1,
            ..link("b", 6.0, 0.0, -1.0)
        },
    ];
    let a = analyze(&s, &AnalysisOptions::default()).unwrap();
    let wc = a.worst_case.unwrap();
    assert!((wc.mean_mm - 4.15).abs() < 1e-12 && (wc.half_range_mm - 0.15).abs() < 1e-12);
    assert!((a.nominal_mm - 4.0).abs() < 1e-12);
    assert!(a.rss.unwrap().nonconforming_ppm.is_none());
}

#[test]
fn monte_carlo_converges_to_rss() {
    let a = analyze(
        &housing(),
        &AnalysisOptions {
            samples: 400_000,
            seed: 11,
            ..AnalysisOptions::default()
        },
    )
    .unwrap();
    let rss = a.rss.unwrap();
    let mc = a.monte_carlo.unwrap();
    assert!((mc.mean_mm - rss.mean_mm).abs() < 3e-4, "{} vs {}", mc.mean_mm, rss.mean_mm);
    assert!((mc.sigma_mm / rss.sigma_mm - 1.0).abs() < 0.01, "{} vs {}", mc.sigma_mm, rss.sigma_mm);
    // The 0.135 % and 99.865 % quantiles sit near mean -+ 3 sigma.
    assert!((mc.p99865_mm - rss.max_mm).abs() < 0.01 * rss.max_mm, "{} vs {}", mc.p99865_mm, rss.max_mm);
    for c in &a.contributions {
        assert!((c.monte_carlo_pct.unwrap() - c.rss_pct).abs() < 1.0, "{}: {:?} vs {}", c.id, c.monte_carlo_pct, c.rss_pct);
    }
    // Same seed, same answer.
    let again = analyze(
        &housing(),
        &AnalysisOptions {
            samples: 400_000,
            seed: 11,
            ..AnalysisOptions::default()
        },
    )
    .unwrap();
    assert_eq!(again.monte_carlo.unwrap().mean_mm, mc.mean_mm);
}

#[test]
fn uniform_and_shifted_distributions() {
    let mut s = housing();
    for c in s.contributors.iter_mut() {
        c.distribution = Distribution::Uniform;
    }
    let a = analyze(&s, &AnalysisOptions { samples: 300_000, ..AnalysisOptions::default() }).unwrap();
    let rss = a.rss.unwrap();
    // sigma = h / sqrt 3 per link.
    assert!((rss.sigma_mm - (0.0166f64 / 3.0).sqrt()).abs() < 1e-12);
    let mc = a.monte_carlo.unwrap();
    assert!((mc.sigma_mm / rss.sigma_mm - 1.0).abs() < 0.01);
    // Uniform links never exceed the worst case.
    assert!(mc.min_mm >= -0.04 - 1e-12 && mc.max_mm <= 0.44 + 1e-12);

    // Housing drifts +0.25 of its half tolerance: mean gap +0.025.
    let mut s = housing();
    s.contributors[0].distribution = Distribution::ShiftedNormal { sigmas: 3.0, shift: 0.25 };
    let a = analyze(&s, &AnalysisOptions { samples: 300_000, ..AnalysisOptions::default() }).unwrap();
    assert!((a.rss.as_ref().unwrap().mean_mm - 0.225).abs() < 1e-12);
    assert!((a.monte_carlo.as_ref().unwrap().mean_mm - 0.225).abs() < 5e-4);
    assert!(a.rss.unwrap().nonconforming_ppm.unwrap() > 10.0);
}

#[test]
fn monte_carlo_nonconforming_rate_matches_normal_law() {
    // Tight limits so the rate is large enough to estimate: gap 0.2 +- 0.08 (1.86 sigma).
    let mut s = housing();
    s.lsl_mm = Some(0.12);
    s.usl_mm = Some(0.28);
    let a = analyze(&s, &AnalysisOptions { samples: 400_000, ..AnalysisOptions::default() }).unwrap();
    let expect = a.rss.unwrap().nonconforming_ppm.unwrap();
    let mc = a.monte_carlo.unwrap();
    let got = mc.nonconforming_ppm.unwrap();
    let ci = mc.nonconforming_ci95_ppm.unwrap();
    assert!((got / expect - 1.0).abs() < 0.03, "{got} vs {expect}");
    assert!(ci[0] < expect && expect < ci[1], "{ci:?} vs {expect}");
}

#[test]
fn spatial_chain_linearised() {
    // A lever: target 100 mm from the pivot along x, gap measured along y.
    let st = Stackup {
        id: "lever".into(),
        name: String::new(),
        closure: Closure::Spatial {
            target: [100.0, 0.0, 0.0],
            direction: [0.0, 1.0, 0.0],
        },
        lsl_mm: None,
        usl_mm: None,
        contributors: vec![
            Contributor {
                variable: Variable::Rotation {
                    axis: [0.0, 0.0, 1.0],
                    pivot: [0.0, 0.0, 0.0],
                },
                ..link("hinge", 0.0, 0.1, 1.0)
            },
            Contributor {
                variable: Variable::Translation { direction: [0.0, 1.0, 0.0] },
                ..link("shim", 2.0, 0.02, 1.0)
            },
            Contributor {
                variable: Variable::Translation { direction: [1.0, 1.0, 0.0] },
                ..link("slide", 0.0, 0.05, 1.0)
            },
        ],
    };
    let a = analyze(&st, &AnalysisOptions { methods: vec![AnalysisMethod::WorstCase, AnalysisMethod::Rss], ..AnalysisOptions::default() }).unwrap();
    let s_hinge = 100.0 * std::f64::consts::PI / 180.0;
    let s_slide = std::f64::consts::FRAC_1_SQRT_2;
    assert!((a.contributions[0].sensitivity - s_hinge).abs() < 1e-12);
    assert!((a.contributions[1].sensitivity - 1.0).abs() < 1e-12);
    assert!((a.contributions[2].sensitivity - s_slide).abs() < 1e-12);
    let wc = a.worst_case.unwrap();
    let expect = 0.1 * s_hinge + 0.02 + 0.05 * s_slide;
    assert!((wc.half_range_mm - expect).abs() < 1e-12);
    assert!((a.nominal_mm - 2.0).abs() < 1e-12);
    assert!(a.monte_carlo.is_none());
    // Translation contributors are refused on a 1D chain.
    let mut bad = housing();
    bad.contributors[0].variable = Variable::Translation { direction: [1.0, 0.0, 0.0] };
    assert!(analyze(&bad, &AnalysisOptions::default()).unwrap_err().contains("spatial closure"));
}

#[test]
fn iso_class_contributor() {
    // Shaft 25 g6 in a bore 25 H7: clearance = bore - shaft, worst case 0.007 to 0.041.
    let mk = |id: &str, class: &str, sens: f64| Contributor {
        iso_class: Some(class.into()),
        ..link(id, 25.0, 0.0, sens)
    };
    let st = Stackup {
        id: "fit".into(),
        name: String::new(),
        closure: Closure::Linear,
        lsl_mm: Some(0.0),
        usl_mm: None,
        contributors: vec![mk("bore", "H7", 1.0), mk("shaft", "g6", -1.0)],
    };
    let a = analyze(&st, &AnalysisOptions { methods: vec![AnalysisMethod::WorstCase], ..AnalysisOptions::default() }).unwrap();
    let wc = a.worst_case.unwrap();
    assert!((wc.min_mm - 0.007).abs() < 1e-12 && (wc.max_mm - 0.041).abs() < 1e-12, "{wc:?}");
    assert_eq!(wc.within_limits, Some(true));
}

#[test]
fn erfc_accuracy() {
    assert!((normal_cdf(0.0) - 0.5).abs() < 1e-7);
    assert!((normal_cdf(1.0) - 0.841_344_746).abs() < 1e-7);
    assert!((normal_cdf(-3.0) - 0.001_349_898).abs() < 1e-9);
    assert!((normal_cdf(-6.0) / 9.865_876e-10 - 1.0).abs() < 1e-5);
}
