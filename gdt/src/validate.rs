//! Semantic checks of an MBD model: which symbol fits which entity, where datums are required
//! or forbidden, which modifiers are valid, under ASME Y14.5-2018 or ISO 1101.
//!
//! Every problem is an [`Issue`] with a stable code, the path of the offending field and a
//! sentence that says what to change.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::model::{
    Category, DimTolerance, Dimension, DimensionKind, EntityKind, FeatureControlFrame, MaterialCondition, MbdModel,
    Modifier, Standard, Symbol, ZoneShape,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub code: String,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub valid: bool,
    pub errors: usize,
    pub warnings: usize,
    pub issues: Vec<Issue>,
}

struct Out<'a> {
    issues: &'a mut Vec<Issue>,
    path: String,
}

impl Out<'_> {
    fn error(&mut self, code: &str, field: &str, msg: impl Into<String>) {
        self.push(Severity::Error, code, field, msg.into());
    }
    fn warn(&mut self, code: &str, field: &str, msg: impl Into<String>) {
        self.push(Severity::Warning, code, field, msg.into());
    }
    fn push(&mut self, severity: Severity, code: &str, field: &str, message: String) {
        let path = if field.is_empty() { self.path.clone() } else { format!("{}.{field}", self.path) };
        self.issues.push(Issue {
            severity,
            code: code.to_string(),
            path,
            message,
        });
    }
}

/// Validate the whole model.
pub fn validate(model: &MbdModel) -> Report {
    let mut issues = Vec::new();
    let mut seen = BTreeSet::new();
    for d in &model.datums {
        let mut o = Out {
            issues: &mut issues,
            path: format!("datums[{}]", d.label),
        };
        if !seen.insert(d.label.clone()) {
            o.error("duplicate_datum", "label", format!("datum {} is defined twice", d.label));
        }
        check_label(model.standard, &d.label, &mut o);
        if matches!(d.target.entity, EntityKind::Point) && model.standard == Standard::AsmeY14_5_2018 {
            o.warn("datum_point", "target", "a point as a datum feature is unusual under ASME: use a datum target or a feature");
        }
        if d.target.persistent_name.trim().is_empty() {
            o.error("missing_target", "target.persistent_name", "the datum feature needs the persistent name of its entity");
        }
    }
    let mut ids = BTreeSet::new();
    for d in &model.dimensions {
        let mut o = Out {
            issues: &mut issues,
            path: format!("dimensions[{}]", d.id),
        };
        if !ids.insert(d.id.clone()) {
            o.error("duplicate_id", "id", format!("id `{}` is used twice", d.id));
        }
        check_dimension(model.standard, d, &mut o);
    }
    for f in &model.frames {
        let mut o = Out {
            issues: &mut issues,
            path: format!("frames[{}]", f.id),
        };
        if !ids.insert(f.id.clone()) {
            o.error("duplicate_id", "id", format!("id `{}` is used twice", f.id));
        }
        check_frame(model, f, &mut o);
    }
    report(issues)
}

/// Validate one frame against the model (its datums and dimensions).
pub fn validate_frame(model: &MbdModel, frame: &FeatureControlFrame) -> Report {
    let mut issues = Vec::new();
    let mut o = Out {
        issues: &mut issues,
        path: format!("frames[{}]", frame.id),
    };
    check_frame(model, frame, &mut o);
    report(issues)
}

/// Validate one dimension.
pub fn validate_dimension(standard: Standard, d: &Dimension) -> Report {
    let mut issues = Vec::new();
    let mut o = Out {
        issues: &mut issues,
        path: format!("dimensions[{}]", d.id),
    };
    check_dimension(standard, d, &mut o);
    report(issues)
}

fn report(issues: Vec<Issue>) -> Report {
    let errors = issues.iter().filter(|i| i.severity == Severity::Error).count();
    Report {
        valid: errors == 0,
        errors,
        warnings: issues.len() - errors,
        issues,
    }
}

fn check_label(std: Standard, label: &str, o: &mut Out) {
    if label.is_empty() || !label.chars().all(|c| c.is_ascii_uppercase()) {
        o.error("datum_label", "label", format!("datum label `{label}` must be capital letters (A, B, C, AA)"));
    } else if std == Standard::AsmeY14_5_2018 && label.chars().any(|c| matches!(c, 'I' | 'O' | 'Q')) {
        o.error("datum_label", "label", format!("datum label `{label}`: ASME Y14.5 never uses I, O or Q as datum letters"));
    }
}

fn check_dimension(std: Standard, d: &Dimension, o: &mut Out) {
    if d.target.persistent_name.trim().is_empty() {
        o.error("missing_target", "target.persistent_name", "the dimension needs the persistent name of its entity");
    }
    if !d.nominal.is_finite() || (d.kind != DimensionKind::Angle && d.nominal <= 0.0) {
        o.error("nominal", "nominal", format!("nominal {} must be a positive size", d.nominal));
    }
    let e = d.target.entity;
    match d.kind {
        DimensionKind::Diameter | DimensionKind::Radius => {
            if !matches!(e, EntityKind::Cylinder | EntityKind::Sphere | EntityKind::Circle | EntityKind::Cone | EntityKind::Torus) {
                o.error("dimension_entity", "kind", format!("a {:?} dimension needs a round entity, not a {}", d.kind, e.name()).to_lowercase());
            }
        }
        DimensionKind::Width if e != EntityKind::Width => {
            o.error("dimension_entity", "kind", format!("a width dimension needs a width entity (slot or tab), not a {}", e.name()));
        }
        _ => {}
    }
    match &d.tolerance {
        DimTolerance::Bilateral { upper, lower } => {
            if upper <= lower {
                o.error("tolerance_order", "tolerance", format!("upper deviation {upper} must be above the lower deviation {lower}"));
            }
        }
        DimTolerance::Symmetric { value } => {
            if *value <= 0.0 {
                o.error("tolerance_value", "tolerance.value", "a ± tolerance must be positive");
            }
        }
        DimTolerance::Limits { min, max } => {
            if min >= max {
                o.error("tolerance_order", "tolerance", format!("min {min} must be below max {max}"));
            } else if d.nominal < *min || d.nominal > *max {
                o.warn("nominal_outside", "nominal", "the nominal lies outside the limits");
            }
        }
        DimTolerance::Fit { class } => {
            if matches!(d.kind, DimensionKind::Angle) {
                o.error("fit_kind", "tolerance", "ISO 286 classes apply to linear sizes, not angles");
            } else if let Err(e) = crate::iso286::limits(d.nominal, class) {
                o.error("fit_class", "tolerance.class", e.0);
            } else if let Ok(tc) = crate::iso286::ToleranceClass::parse(class) {
                let expect_hole = d.target.internal;
                let is_hole = tc.side == crate::iso286::FeatureSide::Hole;
                if is_hole != expect_hole {
                    o.warn(
                        "fit_side",
                        "tolerance.class",
                        if is_hole {
                            format!("{class} is a hole class but the entity is external: set target.internal or use a shaft class")
                        } else {
                            format!("{class} is a shaft class but the entity is internal: use a hole class (upper case)")
                        },
                    );
                }
            }
        }
        DimTolerance::Basic => {}
    }
    if d.envelope && d.independency {
        o.error("envelope_independency", "envelope", "envelope (E) and independency (I) contradict each other");
    }
    if d.envelope && std == Standard::AsmeY14_5_2018 {
        o.warn("envelope_redundant", "envelope", "ASME Rule #1 already applies the envelope to every feature of size");
    }
    if d.independency && std == Standard::Iso1101_2017 {
        o.warn("independency_redundant", "independency", "ISO 8015 makes independency the default");
    }
    if (d.envelope || d.independency) && !d.target.entity.is_feature_of_size() {
        o.error("envelope_entity", "envelope", "envelope and independency only apply to features of size");
    }
}

fn allowed_entities(std: Standard, s: Symbol) -> &'static [EntityKind] {
    use EntityKind::*;
    match s {
        Symbol::Straightness => &[Line, Cylinder, Cone, Plane, Width],
        Symbol::Flatness => &[Plane, Width],
        Symbol::Circularity => &[Cylinder, Cone, Sphere, Circle, Torus],
        Symbol::Cylindricity => &[Cylinder],
        Symbol::LineProfile => &[Plane, Cylinder, Cone, Sphere, Torus, Freeform, Width, Line, Circle],
        Symbol::SurfaceProfile => &[Plane, Cylinder, Cone, Sphere, Torus, Freeform, Width],
        Symbol::Angularity | Symbol::Perpendicularity | Symbol::Parallelism => &[Plane, Cylinder, Width, Line],
        Symbol::Position => match std {
            Standard::AsmeY14_5_2018 => &[Cylinder, Sphere, Width, Circle, Point],
            Standard::Iso1101_2017 => &[Cylinder, Sphere, Width, Circle, Point, Plane, Line],
        },
        Symbol::Concentricity => &[Cylinder, Sphere, Circle, Point],
        Symbol::Symmetry => &[Width, Plane, Line],
        Symbol::CircularRunout => &[Cylinder, Cone, Sphere, Plane, Torus, Freeform],
        Symbol::TotalRunout => &[Cylinder, Plane],
    }
}

fn hint(std: Standard, s: Symbol, e: EntityKind) -> &'static str {
    match (s, e) {
        (Symbol::Flatness, EntityKind::Cylinder) => " (use cylindricity)",
        (Symbol::Cylindricity, EntityKind::Plane) => " (use flatness)",
        (Symbol::Position, EntityKind::Plane) if std == Standard::AsmeY14_5_2018 => {
            " (ASME locates a planar surface with a profile of a surface)"
        }
        (Symbol::Circularity, EntityKind::Plane) => " (use flatness or straightness)",
        _ => "",
    }
}

fn check_frame(model: &MbdModel, f: &FeatureControlFrame, o: &mut Out) {
    let std = model.standard;
    let s = f.symbol;
    let cat = s.category();
    let e = f.target.entity;
    if f.target.persistent_name.trim().is_empty() {
        o.error("missing_target", "target.persistent_name", "the frame needs the persistent name of its entity");
    }

    // Symbols the standard knows.
    if std == Standard::AsmeY14_5_2018 && matches!(s, Symbol::Concentricity | Symbol::Symmetry) {
        o.error(
            "symbol_removed",
            "symbol",
            format!("{} was removed from ASME Y14.5-2018: use position (coaxial or symmetric location) or profile", s.name()),
        );
    }

    // Symbol against entity.
    if !allowed_entities(std, s).contains(&e) {
        o.error(
            "symbol_entity",
            "symbol",
            format!("{} does not apply to a {} under {}{}", s.name(), e.name(), std.label(), hint(std, s, e)),
        );
    }

    // Tolerance value.
    if !f.tolerance_mm.is_finite() || f.tolerance_mm < 0.0 {
        o.error("tolerance_value", "tolerance_mm", "the tolerance must be a positive number of mm");
    } else if f.tolerance_mm == 0.0 && f.material == MaterialCondition::Rfs {
        o.error("tolerance_value", "tolerance_mm", "a zero tolerance only makes sense at MMC or LMC (zero tolerance at MMC)");
    }
    if f.pattern_count == 0 {
        o.error("pattern_count", "pattern_count", "pattern_count is at least 1");
    }

    // Datums required, forbidden or optional.
    let n = f.datums.len();
    match cat {
        Category::Form => {
            if n > 0 {
                o.error("datums_forbidden", "datums", format!("{} is a form tolerance: it never references datums", s.name()));
            }
        }
        Category::Orientation | Category::Runout => {
            if n == 0 {
                o.error("datums_required", "datums", format!("{} needs at least one datum", s.name()));
            }
        }
        Category::Location => {
            if n == 0 {
                if s == Symbol::Position && f.pattern_count > 1 {
                    o.warn(
                        "datums_pattern_only",
                        "datums",
                        "position without datums only controls the pattern's features relative to each other",
                    );
                } else {
                    o.error("datums_required", "datums", format!("{} needs at least one datum", s.name()));
                }
            }
        }
        Category::Profile => {}
    }
    if n > 3 {
        o.error("datums_count", "datums", "a frame holds at most three datum references (primary, secondary, tertiary)");
    }
    let mut used = BTreeSet::new();
    for (i, r) in f.datums.iter().enumerate() {
        let field = format!("datums[{i}]");
        if r.labels.is_empty() {
            o.error("datum_empty", &field, "a datum reference needs at least one label");
        }
        for l in &r.labels {
            if !used.insert(l.clone()) {
                o.error("datum_repeated", &field, format!("datum {l} appears twice in the frame"));
            }
            match model.datum(l) {
                None => o.error("datum_unknown", &field, format!("datum {l} is not defined on the model: add it with gdt.datum.add")),
                Some(d) => {
                    if d.target.persistent_name == f.target.persistent_name {
                        o.error("datum_self", &field, format!("the feature is datum {l} itself: a feature cannot be toleranced to itself"));
                    }
                    if r.material != MaterialCondition::Rfs && !d.target.entity.is_feature_of_size() {
                        o.error(
                            "datum_modifier",
                            &field,
                            format!(
                                "datum {l} is a {}: MMB and LMB only apply to datum features of size",
                                d.target.entity.name()
                            ),
                        );
                    }
                }
            }
        }
        if cat == Category::Runout && r.material != MaterialCondition::Rfs {
            o.error("datum_modifier", &field, "runout datums are always referenced regardless of material boundary (RMB)");
        }
    }
    if cat == Category::Runout && n > 0 {
        let axis = f
            .datums
            .iter()
            .flat_map(|r| r.labels.iter())
            .filter_map(|l| model.datum(l))
            .any(|d| d.target.entity.has_axis());
        if !axis {
            o.error("runout_axis", "datums", "runout needs a datum axis: reference a cylindrical or conical datum feature");
        }
    }
    if s == Symbol::Concentricity && n > 0 {
        let axis = f
            .datums
            .iter()
            .flat_map(|r| r.labels.iter())
            .filter_map(|l| model.datum(l))
            .any(|d| d.target.entity.has_axis() || d.target.entity == EntityKind::Sphere);
        if !axis {
            o.error("coaxiality_axis", "datums", "concentricity needs a datum axis or centre");
        }
    }

    // Zone shape.
    match f.zone {
        ZoneShape::Width => {}
        ZoneShape::Diameter => {
            let axis_feature = matches!(e, EntityKind::Cylinder | EntityKind::Circle | EntityKind::Line | EntityKind::Point);
            let ok_symbol = matches!(
                s,
                Symbol::Position
                    | Symbol::Straightness
                    | Symbol::Perpendicularity
                    | Symbol::Parallelism
                    | Symbol::Angularity
                    | Symbol::Concentricity
            );
            if !ok_symbol {
                o.error("zone_diameter", "zone", format!("{} has no cylindrical zone: remove the diameter symbol", s.name()));
            } else if !axis_feature {
                o.error(
                    "zone_diameter",
                    "zone",
                    format!("a diameter zone needs an axis or a point, a {} has none", e.name()),
                );
            }
        }
        ZoneShape::SphericalDiameter => {
            if !(matches!(s, Symbol::Position | Symbol::Concentricity) && matches!(e, EntityKind::Sphere | EntityKind::Point)) {
                o.error("zone_spherical", "zone", "a spherical zone (S diameter) only locates a sphere centre or a point");
            }
        }
    }
    if s == Symbol::Position && e == EntityKind::Sphere && f.zone == ZoneShape::Diameter {
        o.warn("zone_spherical", "zone", "a sphere centre is usually located in a spherical zone (S diameter)");
    }

    // Material condition on the tolerance.
    if f.material != MaterialCondition::Rfs {
        let mc = if f.material == MaterialCondition::Mmc { "MMC" } else { "LMC" };
        if !e.is_feature_of_size() {
            o.error("material_entity", "material", format!("{mc} only applies to a feature of size, not to a {}", e.name()));
        }
        let symbol_ok = match s {
            Symbol::Straightness => matches!(e, EntityKind::Cylinder | EntityKind::Width),
            Symbol::Flatness => e == EntityKind::Width,
            Symbol::Angularity | Symbol::Perpendicularity | Symbol::Parallelism | Symbol::Position => true,
            Symbol::Concentricity | Symbol::Symmetry => std == Standard::Iso1101_2017,
            _ => false,
        };
        if !symbol_ok {
            o.error(
                "material_symbol",
                "material",
                format!("{mc} cannot modify {}: it is always judged regardless of feature size", s.name()),
            );
        }
        match &f.size_dimension {
            None => o.error(
                "size_dimension",
                "size_dimension",
                format!("{mc} needs the size limits of the feature: set size_dimension to its size dimension"),
            ),
            Some(id) => match model.dimension(id) {
                None => o.error("size_dimension", "size_dimension", format!("dimension `{id}` is not on the model")),
                Some(d) => {
                    if d.target.persistent_name != f.target.persistent_name {
                        o.error("size_dimension", "size_dimension", format!("dimension `{id}` sits on another entity"));
                    }
                    if matches!(d.tolerance, DimTolerance::Basic) {
                        o.error("size_dimension", "size_dimension", format!("dimension `{id}` is basic: it has no size limits"));
                    }
                    if matches!(d.kind, DimensionKind::Radius | DimensionKind::Angle) {
                        o.error("size_dimension", "size_dimension", "the size dimension is a diameter or a width");
                    }
                }
            },
        }
    }

    // Modifiers.
    let mut keys = BTreeSet::new();
    for (i, m) in f.modifiers.iter().enumerate() {
        let field = format!("modifiers[{i}]");
        if !keys.insert(m.key()) {
            o.error("modifier_repeated", &field, format!("modifier {} appears twice", m.key()));
        }
        match m {
            Modifier::Projected { length_mm } => {
                if length_mm.is_nan() || *length_mm <= 0.0 {
                    o.error("projected_length", &field, "the projected zone needs a positive length");
                }
                if !matches!(cat, Category::Orientation) && s != Symbol::Position {
                    o.error("modifier_symbol", &field, "a projected zone only applies to position and orientation");
                }
                if !matches!(e, EntityKind::Cylinder | EntityKind::Width) {
                    o.error("modifier_entity", &field, "a projected zone extends a hole or pin axis (or a slot median plane)");
                }
            }
            Modifier::Unequal { outer_mm } => {
                if cat != Category::Profile {
                    o.error("modifier_symbol", &field, "an unequally disposed zone only applies to profile tolerances");
                }
                if *outer_mm < 0.0 || *outer_mm > f.tolerance_mm {
                    o.error("unequal_range", &field, format!("the outer part {outer_mm} must lie between 0 and the tolerance {}", f.tolerance_mm));
                }
            }
            Modifier::TangentPlane => {
                if !(cat == Category::Orientation || s == Symbol::Flatness) || !matches!(e, EntityKind::Plane) {
                    o.error("modifier_symbol", &field, "the tangent plane modifier applies to orientation (or flatness) of a planar surface");
                }
            }
            Modifier::CommonZone => {
                if f.pattern_count < 2 {
                    o.error("common_zone", &field, "a common zone needs a pattern (pattern_count of 2 or more)");
                }
            }
            Modifier::FreeState | Modifier::Statistical => {}
        }
    }
}
