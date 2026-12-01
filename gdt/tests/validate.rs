//! Semantic checks: each rule fires on a wrong frame, and a correct model is clean.

use viaform_gdt::model::*;
use viaform_gdt::validate::{Severity, validate, validate_frame};

fn t(name: &str, entity: EntityKind) -> Target {
    Target {
        persistent_name: name.into(),
        entity,
        internal: false,
    }
}

fn hole(name: &str) -> Target {
    Target {
        persistent_name: name.into(),
        entity: EntityKind::Cylinder,
        internal: true,
    }
}

fn base(standard: Standard) -> MbdModel {
    let mut m = MbdModel::new("bracket", standard);
    m.datums.push(DatumFeature {
        label: "A".into(),
        target: t("face:base", EntityKind::Plane),
    });
    m.datums.push(DatumFeature {
        label: "B".into(),
        target: hole("face:pilot"),
    });
    m.datums.push(DatumFeature {
        label: "C".into(),
        target: t("face:side", EntityKind::Plane),
    });
    m.dimensions.push(Dimension {
        id: "bore".into(),
        target: hole("face:bore"),
        kind: DimensionKind::Diameter,
        nominal: 10.0,
        tolerance: DimTolerance::Fit { class: "H7".into() },
        envelope: false,
        independency: false,
    });
    m
}

fn frame(id: &str, target: Target, symbol: Symbol, tol: f64) -> FeatureControlFrame {
    FeatureControlFrame {
        id: id.into(),
        target,
        symbol,
        tolerance_mm: tol,
        zone: ZoneShape::Width,
        material: MaterialCondition::Rfs,
        datums: vec![],
        modifiers: vec![],
        pattern_count: 1,
        size_dimension: None,
    }
}

fn refs(labels: &[&str]) -> Vec<DatumRef> {
    labels
        .iter()
        .map(|l| DatumRef {
            labels: vec![l.to_string()],
            material: MaterialCondition::Rfs,
        })
        .collect()
}

fn codes(m: &MbdModel, f: &FeatureControlFrame) -> Vec<String> {
    validate_frame(m, f)
        .issues
        .into_iter()
        .filter(|i| i.severity == Severity::Error)
        .map(|i| i.code)
        .collect()
}

#[test]
fn a_correct_model_is_clean() {
    let mut m = base(Standard::AsmeY14_5_2018);
    m.frames.push(frame("flat", t("face:base", EntityKind::Plane), Symbol::Flatness, 0.05));
    let mut pos = frame("pos", hole("face:bore"), Symbol::Position, 0.1);
    pos.zone = ZoneShape::Diameter;
    pos.material = MaterialCondition::Mmc;
    pos.datums = refs(&["A", "B", "C"]);
    pos.datums[1].material = MaterialCondition::Mmc;
    pos.size_dimension = Some("bore".into());
    m.frames.push(pos);
    let mut prof = frame("prof", t("face:freeform", EntityKind::Freeform), Symbol::SurfaceProfile, 0.2);
    prof.datums = refs(&["A"]);
    prof.modifiers.push(Modifier::Unequal { outer_mm: 0.15 });
    m.frames.push(prof);
    let mut run = frame("run", t("face:journal", EntityKind::Cylinder), Symbol::CircularRunout, 0.02);
    run.datums = refs(&["B"]);
    m.frames.push(run);
    let r = validate(&m);
    assert!(r.valid, "{:#?}", r.issues);
    assert_eq!(r.issues.len(), 0, "{:#?}", r.issues);
}

#[test]
fn symbol_against_entity() {
    let m = base(Standard::AsmeY14_5_2018);
    let c = codes(&m, &frame("f", t("face:pin", EntityKind::Cylinder), Symbol::Flatness, 0.05));
    assert_eq!(c, ["symbol_entity"]);
    let r = validate_frame(&m, &frame("f", t("face:pin", EntityKind::Cylinder), Symbol::Flatness, 0.05));
    assert!(r.issues[0].message.contains("use cylindricity"), "{}", r.issues[0].message);
    assert_eq!(codes(&m, &frame("c", t("face:top", EntityKind::Plane), Symbol::Cylindricity, 0.05)), ["symbol_entity"]);
    // ASME locates planes with profile, ISO allows position.
    let mut p = frame("p", t("face:top", EntityKind::Plane), Symbol::Position, 0.1);
    p.datums = refs(&["A"]);
    assert_eq!(codes(&m, &p), ["symbol_entity"]);
    assert!(codes(&base(Standard::Iso1101_2017), &p).is_empty());
}

#[test]
fn removed_symbols_under_asme_2018() {
    let mut f = frame("conc", t("face:pin", EntityKind::Cylinder), Symbol::Concentricity, 0.02);
    f.datums = refs(&["B"]);
    assert_eq!(codes(&base(Standard::AsmeY14_5_2018), &f), ["symbol_removed"]);
    assert!(codes(&base(Standard::Iso1101_2017), &f).is_empty());
}

#[test]
fn datums_required_or_forbidden() {
    let m = base(Standard::AsmeY14_5_2018);
    let mut f = frame("flat", t("face:top", EntityKind::Plane), Symbol::Flatness, 0.05);
    f.datums = refs(&["A"]);
    assert_eq!(codes(&m, &f), ["datums_forbidden"]);
    let f = frame("perp", t("face:top", EntityKind::Plane), Symbol::Perpendicularity, 0.05);
    assert_eq!(codes(&m, &f), ["datums_required"]);
    let f = frame("run", t("face:pin", EntityKind::Cylinder), Symbol::TotalRunout, 0.05);
    assert_eq!(codes(&m, &f), ["datums_required"]);
    // Runout on a plane datum alone has no axis.
    let mut f = frame("run", t("face:pin", EntityKind::Cylinder), Symbol::TotalRunout, 0.05);
    f.datums = refs(&["A"]);
    assert_eq!(codes(&m, &f), ["runout_axis"]);
    // Profile: datums optional.
    assert!(codes(&m, &frame("p", t("face:s", EntityKind::Freeform), Symbol::SurfaceProfile, 0.1)).is_empty());
    // Position of a pattern without datums: only a warning.
    let mut f = frame("pat", hole("face:holes"), Symbol::Position, 0.1);
    f.zone = ZoneShape::Diameter;
    f.pattern_count = 4;
    let r = validate_frame(&m, &f);
    assert!(r.valid && r.warnings == 1, "{:#?}", r.issues);
}

#[test]
fn datum_references() {
    let m = base(Standard::AsmeY14_5_2018);
    let mut f = frame("perp", t("face:top", EntityKind::Plane), Symbol::Perpendicularity, 0.05);
    f.datums = refs(&["D"]);
    assert_eq!(codes(&m, &f), ["datum_unknown"]);
    f.datums = refs(&["A", "A"]);
    assert_eq!(codes(&m, &f), ["datum_repeated"]);
    f.datums = refs(&["A", "B", "C", "A"]);
    let c = codes(&m, &f);
    assert!(c.contains(&"datums_count".to_string()), "{c:?}");
    // MMB on a plane datum.
    f.datums = refs(&["A"]);
    f.datums[0].material = MaterialCondition::Mmc;
    assert_eq!(codes(&m, &f), ["datum_modifier"]);
    // A feature toleranced to itself.
    let mut g = frame("par", t("face:base", EntityKind::Plane), Symbol::Parallelism, 0.05);
    g.datums = refs(&["A"]);
    assert_eq!(codes(&m, &g), ["datum_self"]);
    // Runout datums are RMB.
    let mut r = frame("run", t("face:pin", EntityKind::Cylinder), Symbol::CircularRunout, 0.05);
    r.datums = refs(&["B"]);
    r.datums[0].material = MaterialCondition::Mmc;
    assert_eq!(codes(&m, &r), ["datum_modifier"]);
}

#[test]
fn datum_labels() {
    let mut m = base(Standard::AsmeY14_5_2018);
    m.datums.push(DatumFeature {
        label: "I".into(),
        target: t("face:x", EntityKind::Plane),
    });
    m.datums.push(DatumFeature {
        label: "b".into(),
        target: t("face:y", EntityKind::Plane),
    });
    m.datums.push(DatumFeature {
        label: "A".into(),
        target: t("face:z", EntityKind::Plane),
    });
    let r = validate(&m);
    let c: Vec<&str> = r.issues.iter().map(|i| i.code.as_str()).collect();
    assert_eq!(c, ["datum_label", "datum_label", "duplicate_datum"]);
}

#[test]
fn material_condition() {
    let m = base(Standard::AsmeY14_5_2018);
    // MMC on a plane.
    let mut f = frame("perp", t("face:top", EntityKind::Plane), Symbol::Perpendicularity, 0.05);
    f.datums = refs(&["A"]);
    f.material = MaterialCondition::Mmc;
    f.size_dimension = Some("bore".into());
    let c = codes(&m, &f);
    assert!(c.contains(&"material_entity".to_string()), "{c:?}");
    // MMC on cylindricity.
    let mut f = frame("cyl", hole("face:bore"), Symbol::Cylindricity, 0.01);
    f.material = MaterialCondition::Mmc;
    f.size_dimension = Some("bore".into());
    assert_eq!(codes(&m, &f), ["material_symbol"]);
    // MMC without the size.
    let mut f = frame("pos", hole("face:bore"), Symbol::Position, 0.1);
    f.zone = ZoneShape::Diameter;
    f.datums = refs(&["A"]);
    f.material = MaterialCondition::Mmc;
    assert_eq!(codes(&m, &f), ["size_dimension"]);
    // Zero tolerance only at MMC.
    f.size_dimension = Some("bore".into());
    f.tolerance_mm = 0.0;
    assert!(codes(&m, &f).is_empty());
    f.material = MaterialCondition::Rfs;
    f.size_dimension = None;
    assert_eq!(codes(&m, &f), ["tolerance_value"]);
}

#[test]
fn zones_and_modifiers() {
    let m = base(Standard::AsmeY14_5_2018);
    let mut f = frame("flat", t("face:top", EntityKind::Plane), Symbol::Flatness, 0.05);
    f.zone = ZoneShape::Diameter;
    assert_eq!(codes(&m, &f), ["zone_diameter"]);
    let mut f = frame("pos", t("face:slot", EntityKind::Width), Symbol::Position, 0.1);
    f.datums = refs(&["A"]);
    f.zone = ZoneShape::Diameter;
    assert_eq!(codes(&m, &f), ["zone_diameter"]);
    let mut f = frame("prof", t("face:s", EntityKind::Freeform), Symbol::SurfaceProfile, 0.1);
    f.modifiers.push(Modifier::Unequal { outer_mm: 0.2 });
    assert_eq!(codes(&m, &f), ["unequal_range"]);
    let mut f = frame("flat", t("face:top", EntityKind::Plane), Symbol::Flatness, 0.05);
    f.modifiers.push(Modifier::Projected { length_mm: 10.0 });
    let c = codes(&m, &f);
    assert!(c.contains(&"modifier_symbol".to_string()) && c.contains(&"modifier_entity".to_string()), "{c:?}");
    let mut f = frame("pos", hole("face:thread"), Symbol::Position, 0.1);
    f.zone = ZoneShape::Diameter;
    f.datums = refs(&["A"]);
    f.modifiers.push(Modifier::Projected { length_mm: 12.0 });
    assert!(codes(&m, &f).is_empty());
    f.modifiers.push(Modifier::Projected { length_mm: 12.0 });
    assert_eq!(codes(&m, &f), ["modifier_repeated"]);
}

#[test]
fn dimensions() {
    let mut m = base(Standard::Iso1101_2017);
    m.dimensions.push(Dimension {
        id: "w".into(),
        target: t("face:pin", EntityKind::Cylinder),
        kind: DimensionKind::Width,
        nominal: 10.0,
        tolerance: DimTolerance::Bilateral { upper: -0.1, lower: 0.1 },
        envelope: true,
        independency: true,
    });
    let r = validate(&m);
    let c: Vec<&str> = r.issues.iter().filter(|i| i.severity == Severity::Error).map(|i| i.code.as_str()).collect();
    assert_eq!(c, ["dimension_entity", "tolerance_order", "envelope_independency"]);
    // A shaft class on a hole is flagged.
    let mut m = base(Standard::AsmeY14_5_2018);
    m.dimensions[0].tolerance = DimTolerance::Fit { class: "g6".into() };
    let r = validate(&m);
    assert!(r.valid && r.issues[0].code == "fit_side", "{:#?}", r.issues);
    assert_eq!(m.dimensions[0].limits().unwrap(), Some((9.986, 9.995)));
}
