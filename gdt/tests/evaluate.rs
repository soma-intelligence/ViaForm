//! Evaluation on synthetic point clouds: flatness, cylindricity, position with MMC bonus,
//! surface profile, and the three-state verdict.

use viaform_gdt::evaluate::{EvalInput, Method, NominalPoint, TruePosition, cylinder, evaluate, flatness, position_value, profile};
use viaform_gdt::model::*;
use viaform_gdt::stackup::Rng;
use viaform_gdt::verdict::{DecisionRule, Verdict, judge_upper};

/// Points on the plane z = 0.02 x - 0.01 y + 3, offset along the normal by `h(i, j)`.
fn tilted_plane(mut h: impl FnMut(usize, usize) -> f64) -> Vec<[f64; 3]> {
    let n = {
        let v = [-0.02f64, 0.01, 1.0];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let mut pts = Vec::new();
    for i in 0..15 {
        for j in 0..11 {
            let x = i as f64 * 5.0;
            let y = j as f64 * 4.0;
            let z = 0.02 * x - 0.01 * y + 3.0;
            let d = h(i, j);
            pts.push([x + d * n[0], y + d * n[1], z + d * n[2]]);
        }
    }
    pts
}

#[test]
fn flatness_checkerboard_is_exact() {
    let f = 0.04;
    let pts = tilted_plane(|i, j| if (i + j) % 2 == 0 { f / 2.0 } else { -f / 2.0 });
    let mz = flatness(&pts, Method::MinimumZone).unwrap();
    let ls = flatness(&pts, Method::LeastSquares).unwrap();
    assert!((mz.value_mm - f).abs() < 1e-7, "minimum zone {}", mz.value_mm);
    assert!((ls.value_mm - f).abs() < 1e-6, "least squares {}", ls.value_mm);
}

#[test]
fn flatness_minimum_zone_beats_least_squares() {
    // A bowed plate: least squares centres the zone on the mean, minimum zone tilts to the
    // extremes. The bow is 0.05 mm, plus one high corner.
    let mut rng = Rng::new(7);
    let pts = tilted_plane(|i, j| {
        let u = i as f64 / 14.0 - 0.5;
        let v = j as f64 / 10.0 - 0.5;
        let bow = 0.05 * (u * u + v * v) / 0.5;
        let corner = if i == 14 && j == 10 { 0.03 } else { 0.0 };
        bow + corner + 0.002 * (rng.uniform() - 0.5)
    });
    let mz = flatness(&pts, Method::MinimumZone).unwrap();
    let ls = flatness(&pts, Method::LeastSquares).unwrap();
    assert!(mz.value_mm < ls.value_mm, "mz {} ls {}", mz.value_mm, ls.value_mm);
    assert!(mz.value_mm > 0.04 && mz.value_mm < 0.09, "mz {}", mz.value_mm);
    // Every point lies inside the minimum zone found.
    let ds: Vec<f64> = pts.iter().map(|p| (0..3).map(|k| (p[k] - mz.point[k]) * mz.normal[k]).sum()).collect();
    let w = ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - ds.iter().cloned().fold(f64::INFINITY, f64::min);
    assert!((w - mz.value_mm).abs() < 1e-9);
}

fn cylinder_points(centre: [f64; 2], r: f64, len: f64, wobble: impl Fn(f64, f64) -> f64) -> Vec<[f64; 3]> {
    let mut pts = Vec::new();
    for k in 0..9 {
        let z = len * k as f64 / 8.0;
        for i in 0..36 {
            let a = i as f64 * std::f64::consts::TAU / 36.0;
            let rr = r + wobble(a, z);
            pts.push([centre[0] + rr * a.cos(), centre[1] + rr * a.sin(), z]);
        }
    }
    pts
}

#[test]
fn cylindricity_and_axis() {
    // Lobed section (3 lobes, +-0.01) gives a cylindricity of 0.02.
    let pts = cylinder_points([5.0, -2.0], 8.0, 40.0, |a, _| 0.01 * (3.0 * a).cos());
    let mz = cylinder(&pts, Method::MinimumZone, None).unwrap();
    assert!((mz.value_mm - 0.02).abs() < 2e-4, "cylindricity {}", mz.value_mm);
    assert!((mz.diameter_mm - 16.0).abs() < 1e-3);
    assert!(mz.axis[2].abs() > 0.999_999);
    assert!((mz.point[0] - 5.0).abs() < 1e-4 && (mz.point[1] + 2.0).abs() < 1e-4);
    // A tapered cylinder: radius grows by 0.03 along the length.
    let taper = cylinder_points([0.0, 0.0], 6.0, 30.0, |_, z| 0.03 * z / 30.0);
    let t = cylinder(&taper, Method::MinimumZone, None).unwrap();
    assert!((t.value_mm - 0.03).abs() < 1e-3, "taper {}", t.value_mm);
    let ls = cylinder(&taper, Method::LeastSquares, None).unwrap();
    assert!(ls.value_mm >= t.value_mm - 1e-9);
}

fn position_model(material: MaterialCondition) -> MbdModel {
    let mut m = MbdModel::new("plate", Standard::AsmeY14_5_2018);
    for (l, n) in [("A", "face:base"), ("B", "face:back"), ("C", "face:side")] {
        m.datums.push(DatumFeature {
            label: l.into(),
            target: Target {
                persistent_name: n.into(),
                entity: EntityKind::Plane,
                internal: false,
            },
        });
    }
    let hole = Target {
        persistent_name: "face:bore".into(),
        entity: EntityKind::Cylinder,
        internal: true,
    };
    m.dimensions.push(Dimension {
        id: "bore".into(),
        target: hole.clone(),
        kind: DimensionKind::Diameter,
        nominal: 10.0,
        tolerance: DimTolerance::Bilateral { upper: 0.1, lower: 0.0 },
        envelope: false,
        independency: false,
    });
    m.frames.push(FeatureControlFrame {
        id: "pos".into(),
        target: hole,
        symbol: Symbol::Position,
        tolerance_mm: 0.05,
        zone: ZoneShape::Diameter,
        material,
        datums: ["A", "B", "C"]
            .iter()
            .map(|l| DatumRef {
                labels: vec![l.to_string()],
                material: MaterialCondition::Rfs,
            })
            .collect(),
        modifiers: vec![],
        pattern_count: 1,
        size_dimension: (material != MaterialCondition::Rfs).then(|| "bore".to_string()),
    });
    m
}

fn bore_input(actual: Option<f64>, u: f64) -> EvalInput {
    // Axis off the true position (20, 15) by (0.03, 0.04): position 0.10.
    EvalInput {
        frame_id: "pos".into(),
        method: Method::LeastSquares,
        points: cylinder_points([20.03, 15.04], 5.03, 12.0, |_, _| 0.0),
        axis_points: vec![],
        nominal: vec![],
        true_position: Some(TruePosition {
            point: [20.0, 15.0, 0.0],
            direction: Some([0.0, 0.0, 1.0]),
        }),
        actual_size_mm: actual,
        u_mm: Some(u),
        k: None,
        decision_rule: None,
        instrument: None,
        body: None,
        axis_hint: None,
    }
}

#[test]
fn position_with_mmc_bonus() {
    let rfs = evaluate(&position_model(MaterialCondition::Rfs), &bore_input(Some(10.06), 0.002)).unwrap();
    assert!((rfs.value_mm - 0.10).abs() < 1e-6, "{}", rfs.value_mm);
    assert_eq!(rfs.allowed_mm, 0.05);
    assert_eq!(rfs.verdict, Verdict::Nonconforming);

    let mmc = evaluate(&position_model(MaterialCondition::Mmc), &bore_input(Some(10.06), 0.002)).unwrap();
    let b = mmc.bonus.as_ref().unwrap();
    assert!((b.bonus_mm - 0.06).abs() < 1e-12 && b.mmc_size_mm == 10.0 && b.size_ok);
    assert!((mmc.allowed_mm - 0.11).abs() < 1e-12);
    assert_eq!(mmc.verdict, Verdict::Conforming);

    // At MMC size (10.00) there is no bonus.
    let at_mmc = evaluate(&position_model(MaterialCondition::Mmc), &bore_input(Some(10.0), 0.002)).unwrap();
    assert!(at_mmc.bonus.as_ref().unwrap().bonus_mm.abs() < 1e-12);
    assert_eq!(at_mmc.verdict, Verdict::Nonconforming);

    // Without actual size, the least-squares diameter (10.06) gives the bonus, with a warning.
    let fitted = evaluate(&position_model(MaterialCondition::Mmc), &bore_input(None, 0.002)).unwrap();
    assert!((fitted.bonus.as_ref().unwrap().bonus_mm - 0.06).abs() < 1e-6);
    assert!(fitted.warnings.iter().any(|w| w.contains("least-squares diameter")));

    // A pin (external) at LMC: bonus = actual - LMC size... checked through the helper.
    let pin = bonus(MaterialCondition::Mmc, false, (9.9, 10.0), 9.95);
    assert!((pin.bonus_mm - 0.05).abs() < 1e-12 && pin.mmc_size_mm == 10.0);
    let lmc = bonus(MaterialCondition::Lmc, true, (10.0, 10.1), 10.02);
    assert!((lmc.bonus_mm - 0.08).abs() < 1e-12);
    let out = bonus(MaterialCondition::Mmc, true, (10.0, 10.1), 10.3);
    assert!(!out.size_ok && (out.bonus_mm - 0.1).abs() < 1e-12);
}

#[test]
fn position_indeterminate_and_capability() {
    // 0.10 measured against 0.11 allowed with U = 0.02: the interval straddles the limit.
    let e = evaluate(&position_model(MaterialCondition::Mmc), &bore_input(Some(10.06), 0.01)).unwrap();
    assert_eq!(e.verdict, Verdict::Indeterminate);
    // The characteristic carries the same verdict, one-sided limits and a type B uncertainty.
    let c = &e.characteristic;
    assert_eq!(c.kind, "position");
    assert_eq!(c.target.persistent_name, "face:bore");
    assert_eq!(c.upper, e.allowed_mm);
    assert_eq!(c.lower, -e.allowed_mm);
    assert_eq!(c.verdict, Verdict::Indeterminate);
    assert_eq!(c.measured.uncertainty.as_ref().unwrap().standard, 0.01);
    let json = serde_json::to_value(c).unwrap();
    for key in ["id", "kind", "target", "nominal", "lower", "upper", "measured", "instrument", "verdict"] {
        assert!(json.get(key).is_some(), "missing {key}");
    }
    assert_eq!(json["measured"]["unit"], "mm");
    assert_eq!(json["target"]["type"], "face");

    // Tiny tolerance against a coarse instrument: capability under 1.
    assert_eq!(judge_upper(0.001, 0.01, 0.005, 2.0, DecisionRule::Iso14253Guard), Verdict::Indeterminate);
    assert_eq!(judge_upper(0.001, 0.01, 0.004, 2.0, DecisionRule::Simple), Verdict::Conforming);
    assert_eq!(judge_upper(0.03, 0.01, 0.004, 2.0, DecisionRule::Iso14253Guard), Verdict::Nonconforming);
}

#[test]
fn position_from_derived_points() {
    // Width zone: median plane points of a slot 0.02 off the true centre plane x = 10.
    let v = position_value(&[[10.02, 0.0, 0.0], [9.99, 5.0, 0.0]], [10.0, 0.0, 0.0], Some([1.0, 0.0, 0.0]), ZoneShape::Width).unwrap();
    assert!((v - 0.04).abs() < 1e-12);
    // Spherical zone.
    let v = position_value(&[[1.0, 2.0, 2.0]], [0.0, 0.0, 0.0], None, ZoneShape::SphericalDiameter).unwrap();
    assert!((v - 6.0).abs() < 1e-12);
    assert!(position_value(&[[0.0; 3]], [0.0; 3], None, ZoneShape::Diameter).is_err());
}

#[test]
fn surface_profile() {
    // Nominal: a cylindrical patch of radius 50, normals outward. Measured: offsets in
    // [-0.02, +0.03] along the normals.
    let mut nominal = Vec::new();
    let mut pts = Vec::new();
    for i in 0..20 {
        for j in 0..10 {
            let a = 0.05 * i as f64;
            let z = 3.0 * j as f64;
            let n = [a.cos(), a.sin(), 0.0];
            let q = [50.0 * n[0], 50.0 * n[1], z];
            let d = -0.02 + 0.05 * ((i * 7 + j * 3) % 11) as f64 / 10.0;
            nominal.push(NominalPoint { point: q, normal: n });
            pts.push([q[0] + d * n[0], q[1] + d * n[1], q[2]]);
        }
    }
    let p = profile(&pts, &nominal, Method::MinimumZone, false, 0.0).unwrap();
    assert!((p.value_mm - 0.06).abs() < 1e-9, "{}", p.value_mm);
    assert!((p.min_deviation_mm + 0.02).abs() < 1e-9 && (p.max_deviation_mm - 0.03).abs() < 1e-9);
    // Unequal zone 0.05 with 0.03 outside: centre at +0.005, the points just fit.
    let u = profile(&pts, &nominal, Method::MinimumZone, false, 0.005).unwrap();
    assert!((u.value_mm - 0.05).abs() < 1e-9, "{}", u.value_mm);
    // Without datums a rigid shift of the whole patch is fitted away.
    let shifted: Vec<[f64; 3]> = pts.iter().map(|p| [p[0] + 0.3, p[1] - 0.2, p[2] + 0.1]).collect();
    let fixed = profile(&shifted, &nominal, Method::MinimumZone, false, 0.0).unwrap();
    let fitted = profile(&shifted, &nominal, Method::MinimumZone, true, 0.0).unwrap();
    assert!(fixed.value_mm > 0.4, "{}", fixed.value_mm);
    assert!(fitted.value_mm < 0.07, "{}", fitted.value_mm);
    let ls = profile(&shifted, &nominal, Method::LeastSquares, true, 0.0).unwrap();
    assert!(ls.value_mm >= fitted.value_mm - 1e-9 && ls.value_mm < 0.1, "{}", ls.value_mm);
}

#[test]
fn evaluate_refuses_invalid_frames_and_unsupported_symbols() {
    let mut m = position_model(MaterialCondition::Rfs);
    m.frames[0].datums.clear();
    let e = evaluate(&m, &bore_input(Some(10.05), 0.001)).unwrap_err();
    assert!(e.contains("not valid") && e.contains("needs at least one datum"), "{e}");
    let mut m = position_model(MaterialCondition::Rfs);
    m.frames[0].symbol = Symbol::Perpendicularity;
    let e = evaluate(&m, &bore_input(Some(10.05), 0.001)).unwrap_err();
    assert!(e.contains("not built in yet"), "{e}");
}
