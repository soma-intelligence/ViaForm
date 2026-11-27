//! Typed content, one variant per real-to-virtual loop.
//!
//! | `kind` | Loop | Content |
//! |---|---|---|
//! | `scan` | 2, scan to CAD | mesh, scale references, alignment |
//! | `modal_test` | 1, test recalibrates simulation | identified modes, raw signals |
//! | `deflection_test` | 1, static test | load, point, displacement |
//! | `inspection` | 3, inspect the made part | characteristics, tolerances, verdict |
//! | `sensor_stream` | 4, connected sensor kit | channels, events, predictions |

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::anchor::Anchor;
use crate::series::{BlobRef, TimeSeries};
use crate::uncertainty::Measured;
use crate::units::Quantity;
use crate::validate::Ctx;

/// The kind tag and its typed content, written as `"kind": ..., "content": {...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "content", rename_all = "snake_case")]
pub enum Measurement {
    Scan(ScanContent),
    ModalTest(ModalTestContent),
    DeflectionTest(DeflectionTestContent),
    Inspection(InspectionContent),
    SensorStream(SensorStreamContent),
}

impl Measurement {
    /// The `kind` string.
    pub fn kind(&self) -> &'static str {
        match self {
            Measurement::Scan(_) => "scan",
            Measurement::ModalTest(_) => "modal_test",
            Measurement::DeflectionTest(_) => "deflection_test",
            Measurement::Inspection(_) => "inspection",
            Measurement::SensorStream(_) => "sensor_stream",
        }
    }

    /// Kinds that only make sense against a design revision.
    pub fn needs_model(&self) -> bool {
        matches!(
            self,
            Measurement::ModalTest(_) | Measurement::DeflectionTest(_) | Measurement::Inspection(_)
        )
    }
}

// ---------------------------------------------------------------- scan

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanMethod {
    ObjectCapture,
    LidarTsdf,
    TruedepthTsdf,
    Photogrammetry,
    StructuredLight,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScaleSource {
    Caliper,
    Probe,
    KnownLength,
    Spheres,
}

/// A length known independently, used to fix the scan scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScaleReference {
    pub source: ScaleSource,
    /// The true length (caliper reading, sphere spacing).
    pub reference: Measured,
    /// The same length on the scan before correction.
    pub scan_value: Measured,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignMode {
    GravityFloor,
    Planes,
    Datums,
    BestFit,
    Markers,
    ToBody,
}

/// Pose of measured data in the design frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alignment {
    pub mode: AlignMode,
    /// Row-major 4x4 homogeneous transform, translation in mm.
    pub transform: [f64; 16],
    /// Residual after alignment.
    pub rms: Measured,
    /// Datum faces used (persistent names), in order A, B, C.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datums: Vec<String>,
    /// True if the fit was allowed to scale. Never for an inspection.
    #[serde(default)]
    pub allow_scale: bool,
}

impl Alignment {
    fn validate(&self, cx: &mut Ctx, path: &str) {
        let t = &self.transform;
        let pt = format!("{path}.transform");
        if t.iter().any(|x| !x.is_finite()) {
            cx.err(&pt, "must hold finite numbers");
        } else {
            if (t[12], t[13], t[14], t[15]) != (0.0, 0.0, 0.0, 1.0) {
                cx.err(&pt, "last row must be [0, 0, 0, 1]");
            }
            let col = |j: usize| [t[j], t[4 + j], t[8 + j]];
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let (c0, c1, c2) = (col(0), col(1), col(2));
            let det = c0[0] * (c1[1] * c2[2] - c1[2] * c2[1])
                - c1[0] * (c0[1] * c2[2] - c0[2] * c2[1])
                + c2[0] * (c0[1] * c1[2] - c0[2] * c1[1]);
            let ortho = [dot(c0, c1), dot(c0, c2), dot(c1, c2)]
                .iter()
                .all(|d| d.abs() < 1e-6);
            let unit = [c0, c1, c2]
                .iter()
                .all(|c| (dot(*c, *c) - 1.0).abs() < 1e-6);
            if det <= 0.0 {
                cx.err(
                    &pt,
                    "rotation part must keep handedness (positive determinant)",
                );
            } else if !ortho || (!self.allow_scale && !unit) {
                cx.err(
                    &pt,
                    "rotation part must be orthonormal (set allow_scale for a similarity)",
                );
            }
        }
        cx.measured(&format!("{path}.rms"), &self.rms, Quantity::Length, false);
        for (i, d) in self.datums.iter().enumerate() {
            cx.non_empty(&format!("{path}.datums[{i}]"), d);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanContent {
    pub method: ScanMethod,
    /// Id of the capturing instrument.
    pub instrument: String,
    pub mesh: BlobRef,
    /// Unit of the mesh coordinates (ScanKit writes metres).
    pub mesh_unit: crate::units::Unit,
    pub bbox_mm: [f64; 3],
    /// Share of the object surface seen, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<f64>,
    /// Estimated noise of the surface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_sigma: Option<Measured>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scale_references: Vec<ScaleReference>,
    /// Scale correction applied to the mesh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_factor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
}

// ---------------------------------------------------------------- tests (loop 1)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportKind {
    Free,
    Clamped,
    Spring,
    SimplySupported,
}

/// How the part was held.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Support {
    pub kind: SupportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Anchor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Excitation {
    Tap,
    ImpactHammer,
    Shaker,
    Ambient,
}

/// One identified mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    pub order: u32,
    pub frequency: Measured,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damping_ratio: Option<Measured>,
    /// Hits the mode was seen in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hits: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModalTestContent {
    pub excitation: Excitation,
    pub support: Support,
    /// Id of the sensing instrument.
    pub sensor: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tap_points_mm: Vec<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensor_spot_mm: Option<[f64; 3]>,
    /// Weighed mass of the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<Measured>,
    /// Hits kept and hits rejected (saturation, double impact).
    pub hits: u32,
    pub rejected: u32,
    pub modes: Vec<Mode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raw: Vec<TimeSeries>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeflectionMethod {
    Dic,
    DialGauge,
    Probe,
    Caliper,
    Laser,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeflectionPoint {
    pub id: String,
    pub load: Measured,
    /// Where the displacement is read, design frame.
    pub at_mm: [f64; 3],
    /// Direction the displacement is read along (unit vector).
    pub direction: [f64; 3],
    pub displacement: Measured,
    pub instrument: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeflectionTestContent {
    pub method: DeflectionMethod,
    pub support: Support,
    pub points: Vec<DeflectionPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raw: Vec<TimeSeries>,
}

// ---------------------------------------------------------------- inspection (loop 3)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionRule {
    /// Inside the limits passes.
    Simple,
    /// ISO 14253-1 guard band: the whole coverage interval must sit inside the limits.
    Iso14253Guard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Conforming,
    Indeterminate,
    Nonconforming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharacteristicKind {
    Length,
    Diameter,
    Radius,
    Thickness,
    Angle,
    Flatness,
    Straightness,
    Roundness,
    Cylindricity,
    Parallelism,
    Perpendicularity,
    Position,
    Profile,
}

impl CharacteristicKind {
    pub fn quantity(self) -> Quantity {
        if self == CharacteristicKind::Angle {
            Quantity::Angle
        } else {
            Quantity::Length
        }
    }
}

/// One toleranced characteristic. Limits are `nominal + lower` and `nominal + upper`, in the unit
/// of `measured`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Characteristic {
    pub id: String,
    pub kind: CharacteristicKind,
    pub target: Anchor,
    /// Zero for form tolerances.
    #[serde(default)]
    pub nominal: f64,
    pub lower: f64,
    pub upper: f64,
    pub measured: Measured,
    pub instrument: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
}

impl Characteristic {
    /// Verdict under a decision rule, using the expanded uncertainty `U = k u`.
    pub fn judge(&self, rule: DecisionRule) -> Verdict {
        let (lo, hi) = (self.nominal + self.lower, self.nominal + self.upper);
        let m = self.measured.value;
        match rule {
            DecisionRule::Simple => {
                if (lo..=hi).contains(&m) {
                    Verdict::Conforming
                } else {
                    Verdict::Nonconforming
                }
            }
            DecisionRule::Iso14253Guard => {
                let (a, b) = self.measured.interval();
                if a >= lo && b <= hi {
                    Verdict::Conforming
                } else if b < lo || a > hi {
                    Verdict::Nonconforming
                } else {
                    Verdict::Indeterminate
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviationSummary {
    pub signed_mean: Measured,
    pub std: Measured,
    pub p95_abs: Measured,
    /// Per-vertex deviations sampled on the design mesh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<BlobRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectionContent {
    /// Id or fingerprint of the scan record the comparison used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_record: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deviation: Option<DeviationSummary>,
    pub decision_rule: DecisionRule,
    pub characteristics: Vec<Characteristic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// The user kept the part despite the verdict.
    #[serde(default)]
    pub accepted_anyway: bool,
}

impl InspectionContent {
    /// Overall verdict: the worst characteristic. `None` without characteristics.
    pub fn judge(&self) -> Option<Verdict> {
        self.characteristics
            .iter()
            .map(|c| c.judge(self.decision_rule))
            .max()
    }
}

// ---------------------------------------------------------------- sensor stream (loop 4)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamEvent {
    /// Seconds from the stream reference start.
    pub t_s: f64,
    pub label: String,
}

/// Simulation value predicted for a channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prediction {
    pub channel: String,
    pub study: String,
    pub solver: String,
    pub value: Measured,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SensorStreamContent {
    /// Id of the kit hub instrument, when one was used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<String>,
    pub channels: Vec<TimeSeries>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<StreamEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_case: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub predictions: Vec<Prediction>,
}

// ---------------------------------------------------------------- validation

pub(crate) struct Refs<'a> {
    pub instruments: &'a HashSet<&'a str>,
    pub has_model: bool,
}

impl Refs<'_> {
    fn instrument(&self, cx: &mut Ctx, path: &str, id: &str) {
        cx.non_empty(path, id);
        if !id.trim().is_empty() && !self.instruments.contains(id) {
            cx.err(
                path,
                format!("instrument `{id}` is not listed in `instruments`"),
            );
        }
    }

    fn anchor(&self, cx: &mut Ctx, path: &str, a: &Anchor) {
        a.validate(cx, path);
        if !self.has_model {
            cx.err(
                path,
                "an anchor needs the record's `model` link (project and revision)",
            );
        }
    }

    fn series(&self, cx: &mut Ctx, path: &str, list: &[TimeSeries]) {
        cx.unique_ids(path, list.iter().map(|s| s.id.as_str()));
        for (i, s) in list.iter().enumerate() {
            let p = format!("{path}[{i}]");
            s.validate(cx, &p);
            self.instrument(cx, &format!("{p}.instrument"), &s.instrument);
            if s.anchor.is_some() && !self.has_model {
                cx.err(
                    &format!("{p}.anchor"),
                    "an anchor needs the record's `model` link (project and revision)",
                );
            }
        }
    }

    fn support(&self, cx: &mut Ctx, path: &str, s: &Support) {
        if let Some(t) = &s.target {
            self.anchor(cx, &format!("{path}.target"), t);
        }
    }
}

impl Measurement {
    pub(crate) fn validate(&self, cx: &mut Ctx, refs: &Refs<'_>) {
        let path = "content";
        match self {
            Measurement::Scan(c) => {
                refs.instrument(cx, &format!("{path}.instrument"), &c.instrument);
                c.mesh.validate(cx, &format!("{path}.mesh"));
                if c.mesh_unit.quantity() != Quantity::Length {
                    cx.err(
                        &format!("{path}.mesh_unit"),
                        format!("unit `{}` is not a length", c.mesh_unit),
                    );
                }
                for (i, v) in c.bbox_mm.iter().enumerate() {
                    cx.positive(&format!("{path}.bbox_mm[{i}]"), *v);
                }
                if let Some(cov) = c.coverage {
                    cx.fraction(&format!("{path}.coverage"), cov);
                }
                if let Some(s) = &c.surface_sigma {
                    cx.measured(&format!("{path}.surface_sigma"), s, Quantity::Length, false);
                }
                for (i, r) in c.scale_references.iter().enumerate() {
                    let p = format!("{path}.scale_references[{i}]");
                    cx.measured(
                        &format!("{p}.reference"),
                        &r.reference,
                        Quantity::Length,
                        true,
                    );
                    cx.measured(
                        &format!("{p}.scan_value"),
                        &r.scan_value,
                        Quantity::Length,
                        false,
                    );
                    if let Some(id) = &r.instrument {
                        refs.instrument(cx, &format!("{p}.instrument"), id);
                    }
                }
                if let Some(f) = c.scale_factor {
                    cx.positive(&format!("{path}.scale_factor"), f);
                }
                if let Some(a) = &c.alignment {
                    a.validate(cx, &format!("{path}.alignment"));
                }
            }
            Measurement::ModalTest(c) => {
                refs.support(cx, &format!("{path}.support"), &c.support);
                refs.instrument(cx, &format!("{path}.sensor"), &c.sensor);
                for (i, p) in c.tap_points_mm.iter().enumerate() {
                    cx.point(&format!("{path}.tap_points_mm[{i}]"), p);
                }
                if let Some(p) = &c.sensor_spot_mm {
                    cx.point(&format!("{path}.sensor_spot_mm"), p);
                }
                if let Some(m) = &c.mass {
                    cx.measured(&format!("{path}.mass"), m, Quantity::Mass, true);
                }
                if c.hits == 0 {
                    cx.err(
                        &format!("{path}.hits"),
                        "a modal test needs at least one kept hit",
                    );
                }
                if c.modes.is_empty() {
                    cx.err(
                        &format!("{path}.modes"),
                        "a modal test needs at least one identified mode",
                    );
                }
                let mut orders = HashSet::new();
                let mut last_hz = f64::NEG_INFINITY;
                for (i, m) in c.modes.iter().enumerate() {
                    let p = format!("{path}.modes[{i}]");
                    if !orders.insert(m.order) {
                        cx.err(
                            &format!("{p}.order"),
                            format!("duplicate mode order {}", m.order),
                        );
                    }
                    cx.measured(
                        &format!("{p}.frequency"),
                        &m.frequency,
                        Quantity::Frequency,
                        true,
                    );
                    if m.frequency.unit.quantity() == Quantity::Frequency {
                        let hz = m.frequency.si();
                        if hz <= 0.0 {
                            cx.err(&format!("{p}.frequency.value"), "must be positive");
                        } else if hz < last_hz {
                            cx.err(
                                &format!("{p}.frequency"),
                                "modes must be listed by increasing frequency",
                            );
                        }
                        last_hz = hz;
                    }
                    if let Some(z) = &m.damping_ratio {
                        cx.measured(&format!("{p}.damping_ratio"), z, Quantity::Ratio, false);
                        if z.unit.quantity() == Quantity::Ratio && !(0.0..1.0).contains(&z.si()) {
                            cx.err(
                                &format!("{p}.damping_ratio.value"),
                                "must lie in [0, 1) (underdamped mode)",
                            );
                        }
                    }
                    if let Some(h) = m.hits
                        && h > c.hits
                    {
                        cx.err(
                            &format!("{p}.hits"),
                            format!("seen in {h} hits but only {} were kept", c.hits),
                        );
                    }
                }
                refs.series(cx, &format!("{path}.raw"), &c.raw);
            }
            Measurement::DeflectionTest(c) => {
                refs.support(cx, &format!("{path}.support"), &c.support);
                if c.points.is_empty() {
                    cx.err(
                        &format!("{path}.points"),
                        "a deflection test needs at least one point",
                    );
                }
                cx.unique_ids(
                    &format!("{path}.points"),
                    c.points.iter().map(|p| p.id.as_str()),
                );
                for (i, pt) in c.points.iter().enumerate() {
                    let p = format!("{path}.points[{i}]");
                    cx.measured(&format!("{p}.load"), &pt.load, Quantity::Force, true);
                    cx.point(&format!("{p}.at_mm"), &pt.at_mm);
                    cx.unit_vector(&format!("{p}.direction"), &pt.direction);
                    cx.measured(
                        &format!("{p}.displacement"),
                        &pt.displacement,
                        Quantity::Length,
                        true,
                    );
                    refs.instrument(cx, &format!("{p}.instrument"), &pt.instrument);
                    if let Some(a) = &pt.anchor {
                        refs.anchor(cx, &format!("{p}.anchor"), a);
                    }
                }
                refs.series(cx, &format!("{path}.raw"), &c.raw);
            }
            Measurement::Inspection(c) => {
                if let Some(s) = &c.scan_record {
                    cx.non_empty(&format!("{path}.scan_record"), s);
                }
                if let Some(a) = &c.alignment {
                    a.validate(cx, &format!("{path}.alignment"));
                    if a.allow_scale {
                        cx.err(
                            &format!("{path}.alignment.allow_scale"),
                            "an inspection never fits scale: it would absorb the shrinkage being measured",
                        );
                    }
                }
                if let Some(d) = &c.deviation {
                    let p = format!("{path}.deviation");
                    cx.measured(
                        &format!("{p}.signed_mean"),
                        &d.signed_mean,
                        Quantity::Length,
                        false,
                    );
                    cx.measured(&format!("{p}.std"), &d.std, Quantity::Length, false);
                    cx.measured(&format!("{p}.p95_abs"), &d.p95_abs, Quantity::Length, false);
                    if let Some(m) = &d.map {
                        m.validate(cx, &format!("{p}.map"));
                    }
                }
                if c.characteristics.is_empty() {
                    cx.err(
                        &format!("{path}.characteristics"),
                        "an inspection needs at least one characteristic",
                    );
                }
                cx.unique_ids(
                    &format!("{path}.characteristics"),
                    c.characteristics.iter().map(|ch| ch.id.as_str()),
                );
                for (i, ch) in c.characteristics.iter().enumerate() {
                    let p = format!("{path}.characteristics[{i}]");
                    refs.anchor(cx, &format!("{p}.target"), &ch.target);
                    cx.measured(
                        &format!("{p}.measured"),
                        &ch.measured,
                        ch.kind.quantity(),
                        true,
                    );
                    cx.finite(&format!("{p}.nominal"), ch.nominal);
                    if cx.finite(&format!("{p}.lower"), ch.lower)
                        & cx.finite(&format!("{p}.upper"), ch.upper)
                        && ch.lower > ch.upper
                    {
                        cx.err(
                            &format!("{p}.lower"),
                            format!("lower limit {} is above upper limit {}", ch.lower, ch.upper),
                        );
                    }
                    refs.instrument(cx, &format!("{p}.instrument"), &ch.instrument);
                    if let Some(v) = ch.verdict {
                        let computed = ch.judge(c.decision_rule);
                        if v != computed {
                            cx.err(
                                &format!("{p}.verdict"),
                                format!("recorded {v:?} but the measurement and limits give {computed:?}").to_lowercase(),
                            );
                        }
                    }
                }
                if let (Some(v), Some(computed)) = (c.verdict, c.judge())
                    && v != computed
                {
                    cx.err(
                        &format!("{path}.verdict"),
                        format!("recorded {v:?} but the characteristics give {computed:?}")
                            .to_lowercase(),
                    );
                }
            }
            Measurement::SensorStream(c) => {
                if let Some(h) = &c.hub {
                    refs.instrument(cx, &format!("{path}.hub"), h);
                }
                if c.channels.is_empty() {
                    cx.err(
                        &format!("{path}.channels"),
                        "a sensor stream needs at least one channel",
                    );
                }
                refs.series(cx, &format!("{path}.channels"), &c.channels);
                for (i, e) in c.events.iter().enumerate() {
                    cx.finite(&format!("{path}.events[{i}].t_s"), e.t_s);
                    cx.non_empty(&format!("{path}.events[{i}].label"), &e.label);
                }
                for (i, pr) in c.predictions.iter().enumerate() {
                    let p = format!("{path}.predictions[{i}]");
                    cx.non_empty(&format!("{p}.study"), &pr.study);
                    cx.non_empty(&format!("{p}.solver"), &pr.solver);
                    match c.channels.iter().find(|ch| ch.id == pr.channel) {
                        None => cx.err(
                            &format!("{p}.channel"),
                            format!("no channel `{}` in this stream", pr.channel),
                        ),
                        Some(ch) => {
                            cx.measured(&format!("{p}.value"), &pr.value, ch.quantity, false)
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Unit;

    fn ch(measured: f64, u: f64) -> Characteristic {
        Characteristic {
            id: "D1".into(),
            kind: CharacteristicKind::Diameter,
            target: Anchor::Face {
                body: "Palm".into(),
                persistent_name: "F12:hole".into(),
            },
            nominal: 3.0,
            lower: 0.0,
            upper: 0.1,
            measured: Measured::with_u(measured, Unit::Millimetre, u, 2.0),
            instrument: "caliper".into(),
            verdict: None,
        }
    }

    #[test]
    fn iso14253_guard_band() {
        let r = DecisionRule::Iso14253Guard;
        assert_eq!(ch(3.05, 0.01).judge(r), Verdict::Conforming);
        assert_eq!(ch(2.86, 0.02).judge(r), Verdict::Nonconforming);
        assert_eq!(ch(3.09, 0.01).judge(r), Verdict::Indeterminate);
        assert_eq!(
            ch(3.09, 0.01).judge(DecisionRule::Simple),
            Verdict::Conforming
        );
        assert_eq!(
            ch(3.11, 0.0001).judge(DecisionRule::Simple),
            Verdict::Nonconforming
        );
    }

    #[test]
    fn overall_verdict_is_the_worst() {
        let c = InspectionContent {
            scan_record: None,
            alignment: None,
            deviation: None,
            decision_rule: DecisionRule::Iso14253Guard,
            characteristics: vec![ch(3.05, 0.01), ch(3.09, 0.01)],
            verdict: None,
            accepted_anyway: false,
        };
        assert_eq!(c.judge(), Some(Verdict::Indeterminate));
    }
}
