//! The MBD model: toleranced dimensions, datum features and feature control frames, each
//! attached to a model entity by its persistent name (the kernel supplies the names).
//!
//! Standards: ASME Y14.5-2018 and ISO 1101:2017 (with ISO 5459 datums, ISO 2692 material
//! requirements, ISO 8015 independency). The model stores what the designer wrote; the
//! [`crate::validate`] module says whether it makes sense.

use serde::{Deserialize, Serialize};

use crate::iso286;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standard {
    #[serde(rename = "asme_y14_5_2018")]
    AsmeY14_5_2018,
    #[serde(rename = "iso_1101_2017")]
    Iso1101_2017,
}

impl Standard {
    pub fn label(self) -> &'static str {
        match self {
            Standard::AsmeY14_5_2018 => "ASME Y14.5-2018",
            Standard::Iso1101_2017 => "ISO 1101",
        }
    }
}

/// The geometry type of the model entity an annotation sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Plane,
    Cylinder,
    Sphere,
    Cone,
    Torus,
    Freeform,
    /// Two opposed parallel planes: a slot or a tab (a feature of size).
    Width,
    /// A straight edge or axis line.
    Line,
    /// A circular edge.
    Circle,
    Point,
}

impl EntityKind {
    /// Features of size: material condition modifiers make sense on them.
    pub fn is_feature_of_size(self) -> bool {
        matches!(self, EntityKind::Cylinder | EntityKind::Sphere | EntityKind::Width | EntityKind::Circle)
    }
    /// Entities that establish an axis (for runout and coaxiality datums).
    pub fn has_axis(self) -> bool {
        matches!(self, EntityKind::Cylinder | EntityKind::Cone | EntityKind::Circle | EntityKind::Torus)
    }
    pub fn name(self) -> &'static str {
        match self {
            EntityKind::Plane => "plane",
            EntityKind::Cylinder => "cylinder",
            EntityKind::Sphere => "sphere",
            EntityKind::Cone => "cone",
            EntityKind::Torus => "torus",
            EntityKind::Freeform => "freeform surface",
            EntityKind::Width => "width (slot or tab)",
            EntityKind::Line => "line",
            EntityKind::Circle => "circle",
            EntityKind::Point => "point",
        }
    }
}

/// The entity an annotation is attached to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Persistent name given by the kernel (stable across rebuilds).
    pub persistent_name: String,
    pub entity: EntityKind,
    /// Internal feature (hole, slot) rather than external (pin, tab). Drives MMC and LMC.
    #[serde(default)]
    pub internal: bool,
}

// ------------------------------------------------------------------------- dimensions

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DimensionKind {
    Diameter,
    Radius,
    Length,
    Width,
    Depth,
    Angle,
}

/// How a dimension is toleranced. Deviations in mm (degrees for angles), signed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum DimTolerance {
    /// `nominal +upper / lower`, for example +0.1 / -0.05.
    Bilateral { upper: f64, lower: f64 },
    /// `nominal ± value`.
    Symmetric { value: f64 },
    /// Limit dimensioning: the two sizes.
    Limits { min: f64, max: f64 },
    /// ISO 286 tolerance class (`H7`, `g6`).
    Fit { class: String },
    /// Basic (theoretically exact) dimension: no tolerance of its own.
    Basic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub id: String,
    pub target: Target,
    pub kind: DimensionKind,
    pub nominal: f64,
    pub tolerance: DimTolerance,
    /// ISO envelope requirement (E). Under ASME the envelope (Rule #1) is the default.
    #[serde(default)]
    pub envelope: bool,
    /// Independency (I): form not controlled by size. ISO 8015 makes it the default.
    #[serde(default)]
    pub independency: bool,
}

impl Dimension {
    /// Lower and upper limits of size. `None` for a basic dimension.
    pub fn limits(&self) -> Result<Option<(f64, f64)>, String> {
        let n = self.nominal;
        let (lo, hi) = match &self.tolerance {
            DimTolerance::Bilateral { upper, lower } => (n + lower, n + upper),
            DimTolerance::Symmetric { value } => (n - value.abs(), n + value.abs()),
            DimTolerance::Limits { min, max } => (*min, *max),
            DimTolerance::Fit { class } => {
                let l = iso286::limits(n, class).map_err(|e| e.0)?;
                (l.min_mm, l.max_mm)
            }
            DimTolerance::Basic => return Ok(None),
        };
        Ok(Some((lo, hi)))
    }
}

// ------------------------------------------------------------------------- datums

/// A datum feature: a label (A, B, C) on a model entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatumFeature {
    pub label: String,
    pub target: Target,
}

/// Material condition: RFS / RMB (default under ASME 2018), MMC / MMB (M), LMC / LMB (L).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialCondition {
    #[default]
    Rfs,
    Mmc,
    Lmc,
}

/// One compartment of the datum reference frame: a datum or a common datum (A-B).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatumRef {
    /// One label, or several for a common (compound) datum such as A-B.
    pub labels: Vec<String>,
    #[serde(default)]
    pub material: MaterialCondition,
}

// ------------------------------------------------------------------------- frames

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symbol {
    Straightness,
    Flatness,
    Circularity,
    Cylindricity,
    LineProfile,
    SurfaceProfile,
    Angularity,
    Perpendicularity,
    Parallelism,
    Position,
    /// ISO coaxiality / concentricity. Removed from ASME Y14.5-2018.
    Concentricity,
    /// Removed from ASME Y14.5-2018.
    Symmetry,
    CircularRunout,
    TotalRunout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Form,
    Orientation,
    Location,
    Profile,
    Runout,
}

impl Symbol {
    pub fn category(self) -> Category {
        use Symbol::*;
        match self {
            Straightness | Flatness | Circularity | Cylindricity => Category::Form,
            Angularity | Perpendicularity | Parallelism => Category::Orientation,
            Position | Concentricity | Symmetry => Category::Location,
            LineProfile | SurfaceProfile => Category::Profile,
            CircularRunout | TotalRunout => Category::Runout,
        }
    }
    pub fn name(self) -> &'static str {
        use Symbol::*;
        match self {
            Straightness => "straightness",
            Flatness => "flatness",
            Circularity => "circularity",
            Cylindricity => "cylindricity",
            LineProfile => "profile of a line",
            SurfaceProfile => "profile of a surface",
            Angularity => "angularity",
            Perpendicularity => "perpendicularity",
            Parallelism => "parallelism",
            Position => "position",
            Concentricity => "concentricity",
            Symmetry => "symmetry",
            CircularRunout => "circular runout",
            TotalRunout => "total runout",
        }
    }
}

/// Shape of the tolerance zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneShape {
    /// Between two parallel planes or lines (the default).
    #[default]
    Width,
    /// Cylindrical or circular zone (the diameter symbol).
    Diameter,
    /// Spherical zone (S diameter).
    SphericalDiameter,
}

/// Frame modifiers other than the material condition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Modifier {
    /// Projected tolerance zone (P) of the given length.
    Projected { length_mm: f64 },
    /// Free state (F), for non-rigid parts.
    FreeState,
    /// Tangent plane (T).
    TangentPlane,
    /// Unequally disposed profile (ASME U, ISO UZ): `outer_mm` of the zone lies outside the
    /// material (added material side), the rest inside.
    Unequal { outer_mm: f64 },
    /// Statistical tolerance (ST).
    Statistical,
    /// Common zone (ASME simultaneous requirement, ISO CZ) over a pattern.
    CommonZone,
}

impl Modifier {
    pub fn key(&self) -> &'static str {
        match self {
            Modifier::Projected { .. } => "projected",
            Modifier::FreeState => "free_state",
            Modifier::TangentPlane => "tangent_plane",
            Modifier::Unequal { .. } => "unequal",
            Modifier::Statistical => "statistical",
            Modifier::CommonZone => "common_zone",
        }
    }
}

fn one() -> u32 {
    1
}

/// A feature control frame on one entity (or a pattern of `pattern_count` like entities).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureControlFrame {
    pub id: String,
    pub target: Target,
    pub symbol: Symbol,
    /// Width or diameter of the zone (mm).
    pub tolerance_mm: f64,
    #[serde(default)]
    pub zone: ZoneShape,
    #[serde(default)]
    pub material: MaterialCondition,
    /// Primary, secondary, tertiary.
    #[serde(default)]
    pub datums: Vec<DatumRef>,
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    /// `4X`: how many like features share the frame.
    #[serde(default = "one")]
    pub pattern_count: u32,
    /// Id of the size dimension of the feature, needed for MMC and LMC (bonus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_dimension: Option<String>,
}

/// The annotations of one part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MbdModel {
    pub schema: String,
    pub name: String,
    pub standard: Standard,
    pub unit: String,
    #[serde(default)]
    pub dimensions: Vec<Dimension>,
    #[serde(default)]
    pub datums: Vec<DatumFeature>,
    #[serde(default)]
    pub frames: Vec<FeatureControlFrame>,
}

pub const MODEL_SCHEMA: &str = "viaform.gdt/1";

impl MbdModel {
    pub fn new(name: &str, standard: Standard) -> Self {
        MbdModel {
            schema: MODEL_SCHEMA.to_string(),
            name: name.to_string(),
            standard,
            unit: "mm".to_string(),
            dimensions: Vec::new(),
            datums: Vec::new(),
            frames: Vec::new(),
        }
    }
    pub fn datum(&self, label: &str) -> Option<&DatumFeature> {
        self.datums.iter().find(|d| d.label == label)
    }
    pub fn dimension(&self, id: &str) -> Option<&Dimension> {
        self.dimensions.iter().find(|d| d.id == id)
    }
    pub fn frame(&self, id: &str) -> Option<&FeatureControlFrame> {
        self.frames.iter().find(|f| f.id == id)
    }
}

/// Size limits and the bonus a material condition gives at an actual size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bonus {
    pub material: MaterialCondition,
    pub mmc_size_mm: f64,
    pub lmc_size_mm: f64,
    pub actual_size_mm: f64,
    /// Departure from the material condition size (0 under RFS).
    pub bonus_mm: f64,
    /// Whether the actual size respects the size limits.
    pub size_ok: bool,
}

/// Bonus tolerance of a feature of size. Internal features (holes) are at MMC at their smallest
/// size; external features (pins) at their largest.
pub fn bonus(material: MaterialCondition, internal: bool, limits: (f64, f64), actual: f64) -> Bonus {
    let (lo, hi) = limits;
    let (mmc, lmc) = if internal { (lo, hi) } else { (hi, lo) };
    let size_ok = actual >= lo - 1e-12 && actual <= hi + 1e-12;
    let b = match material {
        MaterialCondition::Rfs => 0.0,
        MaterialCondition::Mmc => (actual - mmc).abs(),
        MaterialCondition::Lmc => (actual - lmc).abs(),
    };
    // Outside the size limits the bonus is capped at the size tolerance: the size itself is
    // nonconforming and is reported as such.
    let b = b.min(hi - lo);
    Bonus {
        material,
        mmc_size_mm: mmc,
        lmc_size_mm: lmc,
        actual_size_mm: actual,
        bonus_mm: if material == MaterialCondition::Rfs { 0.0 } else { b },
        size_ok,
    }
}
