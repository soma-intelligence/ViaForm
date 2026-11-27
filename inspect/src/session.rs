//! The state the inspection commands work on: checks (a design part, its scan, scale, alignment,
//! map, fits and characteristics), profiles, and generated parts (witness, compensated meshes).
//! Every action is a command ([`crate::commands`]); this module holds the logic behind them.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;
use serde_json::{Value, json};
use viaform_measure::{CharacteristicKind, Component, DecisionRule, Evaluation, Measured, Uncertainty, Unit, Verdict};

use crate::align::{self, AlignMethod, AlignResult, AlignSpec};
use crate::artifact::Expected;
use crate::deviation::{self, DevResult, DevSpec};
use crate::fit::{self, CaptureU, Criterion, FeatureFit, FeatureKind};
use crate::geom::{Rigid, V3, scale};
use crate::grid::TriGrid;
use crate::io::{self, FileUnit, Format, UpAxis};
use crate::mesh::Mesh;
use crate::profile::{self, CompModel, DimKind, Observation, Profile};
use crate::spheres::{self, ScaleResult, ScaleSpec, Spacing};

/// A command failure: a stable code and a sentence for the user.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InspectError {
    pub code: &'static str,
    pub message: String,
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for InspectError {}

pub type Res<T> = Result<T, InspectError>;

pub fn bad(msg: impl Into<String>) -> InspectError {
    InspectError {
        code: "bad_params",
        message: msg.into(),
    }
}
pub fn not_found(msg: impl Into<String>) -> InspectError {
    InspectError {
        code: "not_found",
        message: msg.into(),
    }
}
pub fn unsupported(msg: impl Into<String>) -> InspectError {
    InspectError {
        code: "unsupported",
        message: msg.into(),
    }
}
pub fn failed(msg: impl Into<String>) -> InspectError {
    InspectError {
        code: "failed",
        message: msg.into(),
    }
}

/// How the scan was captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    PhotoFull,
    PhotoReduced,
    Lidar,
    Truedepth,
    External,
}

impl Source {
    pub fn parse(s: &str) -> Option<Source> {
        Some(match s {
            "photo_full" => Source::PhotoFull,
            "photo_reduced" => Source::PhotoReduced,
            "lidar" => Source::Lidar,
            "truedepth" => Source::Truedepth,
            "external" => Source::External,
            _ => return None,
        })
    }
    /// Default systematic standard uncertainty of a surface point (design section 3).
    pub fn default_u_mm(self) -> f64 {
        match self {
            Source::PhotoFull => 0.05,
            Source::PhotoReduced => 0.25,
            Source::Lidar => 10.0,
            Source::Truedepth => 2.0,
            Source::External => 0.02,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Scan {
    /// As imported, in mm, Z up (scale not yet applied).
    pub points: Vec<V3>,
    pub triangles: Vec<[u32; 3]>,
    pub source: Source,
    pub u_mm: f64,
    pub device: Option<String>,
    pub path: String,
}

/// One reading of a characteristic (caliper, probe, typed value).
#[derive(Debug, Clone, Serialize)]
pub struct Reading {
    pub value: f64,
    /// Standard uncertainty of the instrument for this reading.
    pub u: f64,
    pub instrument: String,
}

/// An instrument as given to `inspect.measure.add`.
#[derive(Debug, Clone, Serialize)]
pub struct InstrumentInfo {
    pub id: String,
    /// `viaform.measure/1` instrument kind (`ble_caliper`, `manual_entry`...).
    pub kind: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub resolution_mm: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CharState {
    pub id: String,
    pub kind: CharacteristicKind,
    /// Persistent name of the face (anchor).
    pub face: String,
    pub nominal: f64,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    /// For compensation fits: which printed dimension this is.
    #[serde(skip)]
    pub axis: Option<DimKind>,
    pub readings: Vec<Reading>,
    /// Value and standard uncertainty from a scan feature fit.
    pub derived: Option<(f64, f64)>,
    pub verdict: Option<Verdict>,
}

impl CharState {
    /// The measured value with its combined uncertainty (k = 2), from contact readings first.
    pub fn measured(&self) -> Option<Measured> {
        let unit = if self.kind == CharacteristicKind::Angle { Unit::Degree } else { Unit::Millimetre };
        if !self.readings.is_empty() {
            let n = self.readings.len();
            let values: Vec<f64> = self.readings.iter().map(|r| r.value).collect();
            let mean = values.iter().sum::<f64>() / n as f64;
            let inst = (self.readings.iter().map(|r| r.u * r.u).sum::<f64>() / n as f64).sqrt();
            let mut budget = vec![Component {
                source: "instrument".into(),
                evaluation: Evaluation::B,
                standard: inst,
            }];
            if let Some(a) = Uncertainty::type_a_of_mean(&values, 2.0)
                && a.standard > 0.0
            {
                budget.push(Component {
                    source: "repeatability".into(),
                    evaluation: Evaluation::A,
                    standard: a.standard,
                });
            }
            let u = if budget.len() == 1 {
                Uncertainty::type_b(inst, 2.0)
            } else {
                Uncertainty::combine(budget, 2.0)
            };
            return Some(Measured {
                value: mean,
                unit,
                uncertainty: Some(u),
            });
        }
        self.derived.map(|(v, u)| Measured::with_u(v, unit, u.max(1e-9), 2.0))
    }

    /// The instrument id the measured value comes from.
    pub fn instrument(&self) -> String {
        match self.readings.last() {
            Some(r) => r.instrument.clone(),
            None => "scan".into(),
        }
    }

    pub fn is_form(&self) -> bool {
        matches!(
            self.kind,
            CharacteristicKind::Flatness
                | CharacteristicKind::Straightness
                | CharacteristicKind::Roundness
                | CharacteristicKind::Cylindricity
                | CharacteristicKind::Profile
                | CharacteristicKind::Parallelism
                | CharacteristicKind::Perpendicularity
                | CharacteristicKind::Position
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Judged {
    pub id: String,
    pub kind: CharacteristicKind,
    pub face: String,
    pub nominal: f64,
    pub lower: f64,
    pub upper: f64,
    pub measured: f64,
    pub u: f64,
    /// Expanded uncertainty `U = k u`.
    pub expanded: f64,
    pub interval: [f64; 2],
    pub instrument: String,
    pub verdict: Verdict,
    /// Tolerance width over `4 u`: under 1, the measurement cannot say "conforming".
    pub capability: f64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Judgement {
    pub decision_rule: DecisionRule,
    pub verdict: Verdict,
    pub characteristics: Vec<Judged>,
}

pub struct Check {
    pub id: String,
    pub part: String,
    pub project: String,
    pub revision: String,
    pub make_item: Option<String>,
    pub profile_id: Option<String>,
    pub model: Mesh,
    pub scan: Option<Scan>,
    pub scale: Option<ScaleResult>,
    /// Scan points kept out of the alignment (reference spheres).
    pub exclude: Vec<bool>,
    pub align: Option<AlignResult>,
    pub deviation: Option<DevResult>,
    pub fits: BTreeMap<String, FeatureFit>,
    pub characteristics: Vec<CharState>,
    pub instruments: BTreeMap<String, InstrumentInfo>,
    pub judgement: Option<Judgement>,
}

impl Check {
    /// Scan points in mm after the scale (not aligned).
    pub fn scaled_points(&self) -> Res<Vec<V3>> {
        let scan = self.scan.as_ref().ok_or_else(|| bad(format!("check `{}` has no scan: run inspect.scan.import", self.id)))?;
        let f = self.scale.as_ref().map_or(1.0, |s| s.factor);
        Ok(scan.points.iter().map(|p| scale(*p, f)).collect())
    }

    /// Scan points in the design frame (scaled and aligned).
    pub fn aligned_points(&self) -> Res<Vec<V3>> {
        let t = self
            .align
            .as_ref()
            .ok_or_else(|| bad(format!("check `{}` is not aligned: run inspect.align", self.id)))?
            .transform;
        Ok(self.scaled_points()?.into_iter().map(|p| t.apply(p)).collect())
    }

    pub fn capture_u(&self) -> CaptureU {
        CaptureU {
            surface_mm: self.scan.as_ref().map_or(0.0, |s| s.u_mm),
            scale_rel: self.scale.as_ref().map_or(0.0, |s| s.u_rel),
        }
    }

    pub fn characteristic_mut(&mut self, id: &str) -> Option<&mut CharState> {
        self.characteristics.iter_mut().find(|c| c.id == id)
    }
}

/// A generated or loaded part kept by name (witness, compensated mesh).
pub struct Part {
    pub mesh: Mesh,
    pub expected: Vec<Expected>,
}

#[derive(Default)]
pub struct Session {
    pub checks: BTreeMap<String, Check>,
    pub profiles: BTreeMap<String, Profile>,
    pub parts: BTreeMap<String, Part>,
    counter: u64,
    /// Fixed clock (RFC 3339) for reproducible records; the system clock otherwise.
    pub clock: Option<String>,
}

// ---------------------------------------------------------------- parameter helpers

pub fn s<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}
pub fn f(p: &Value, k: &str) -> Option<f64> {
    p.get(k).and_then(Value::as_f64)
}
pub fn b(p: &Value, k: &str) -> Option<bool> {
    p.get(k).and_then(Value::as_bool)
}
pub fn req<'a>(p: &'a Value, k: &str) -> Res<&'a str> {
    s(p, k).ok_or_else(|| bad(format!("`{k}` is required")))
}
fn v3(v: &Value) -> Option<V3> {
    let a = v.as_array()?;
    (a.len() == 3).then(|| [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]).and_then(|x| Some([x[0]?, x[1]?, x[2]?]))
}

/// Scan points whose closest design point lies on the face (`inside` triangles), at least
/// `margin` from the face's border: points on a neighbouring wall that sits a little inside or
/// outside the design (shrinkage, a moved face) would otherwise widen the fit. The margin halves
/// until enough points remain.
fn select_on_face(
    model: &Mesh,
    grid: &TriGrid,
    pts: &[V3],
    exclude: &[bool],
    inside: &[bool],
    maxd: f64,
    margin: f64,
) -> Vec<V3> {
    use std::collections::HashMap;
    let mut count: HashMap<(u32, u32), u32> = HashMap::new();
    for (t, tri) in model.triangles.iter().enumerate() {
        if !inside[t] {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            *count.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let border: Vec<(V3, V3)> = count
        .iter()
        .filter(|(_, n)| **n == 1)
        .map(|((a, b), _)| (model.vertices[*a as usize], model.vertices[*b as usize]))
        .collect();
    let on_face: Vec<(V3, f64)> = pts
        .iter()
        .enumerate()
        .filter(|(i, _)| !exclude.get(*i).copied().unwrap_or(false))
        .filter_map(|(_, q)| {
            let h = grid.closest(*q, maxd)?;
            if !(inside[h.triangle as usize] && h.feature == crate::grid::Feature::Face) {
                return None;
            }
            let to_border = border
                .iter()
                .map(|(a, b)| {
                    let ab = crate::geom::sub(*b, *a);
                    let l2 = crate::geom::dot(ab, ab).max(1e-300);
                    let t = (crate::geom::dot(crate::geom::sub(h.point, *a), ab) / l2).clamp(0.0, 1.0);
                    crate::geom::dist(h.point, crate::geom::add(*a, scale(ab, t)))
                })
                .fold(f64::INFINITY, f64::min);
            Some((*q, to_border))
        })
        .collect();
    let mut m = margin.max(0.0);
    loop {
        let kept: Vec<V3> = on_face.iter().filter(|(_, d)| *d >= m).map(|(q, _)| *q).collect();
        if kept.len() >= 30 || m < 0.05 {
            return if kept.len() >= 30 { kept } else { on_face.iter().map(|(q, _)| *q).collect() };
        }
        m *= 0.5;
    }
}

/// Current UTC time as RFC 3339 (seconds).
pub fn now_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn char_kind(s: &str) -> Option<CharacteristicKind> {
    serde_json::from_value(Value::String(s.to_string())).ok()
}

fn mesh_from_json(v: &Value) -> Res<Mesh> {
    let verts = v
        .get("vertices")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("part_mesh.vertices must be a list of [x, y, z]"))?;
    let tris = v
        .get("triangles")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("part_mesh.triangles must be a list of [a, b, c]"))?;
    let mut m = Mesh::default();
    for p in verts {
        m.vertices.push(v3(p).ok_or_else(|| bad("a part_mesh vertex is not [x, y, z]"))?);
    }
    for t in tris {
        let a = t.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad("a part_mesh triangle is not [a, b, c]"))?;
        let idx: Vec<u32> = a.iter().filter_map(|x| x.as_u64().map(|i| i as u32)).collect();
        if idx.len() != 3 || idx.iter().any(|&i| i as usize >= m.vertices.len()) {
            return Err(bad("a part_mesh triangle points past the vertices"));
        }
        m.triangles.push([idx[0], idx[1], idx[2]]);
    }
    if let Some(r) = v.get("regions").and_then(Value::as_object) {
        for (name, list) in r {
            let ids: Vec<u32> = list
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_u64().map(|i| i as u32)).collect())
                .unwrap_or_default();
            m.regions.insert(name.clone(), ids);
        }
    }
    Ok(m)
}

fn load_mesh_file(path: &str, units: &str) -> Res<Mesh> {
    let format = Format::from_path(path).ok_or_else(|| bad(format!("cannot tell the format of `{path}` (ply, obj, stl)")))?;
    let bytes = std::fs::read(path).map_err(|e| not_found(format!("cannot read `{path}`: {e}")))?;
    let imp = io::parse(&bytes, format).map_err(|e| bad(e.0))?;
    let unit = FileUnit::parse(units).ok_or_else(|| bad(format!("unknown unit `{units}`")))?;
    let imp = io::to_design_frame(imp, unit, UpAxis::Z);
    if imp.mesh.triangles.is_empty() {
        return Err(bad(format!("`{path}` has no faces: a design part must be a mesh")));
    }
    Ok(imp.mesh)
}

impl Session {
    pub fn new() -> Self {
        Session::default()
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.counter += 1;
        format!("{prefix}-{}", self.counter)
    }

    pub fn time(&self) -> String {
        self.clock.clone().unwrap_or_else(now_utc)
    }

    pub fn check(&self, id: &str) -> Res<&Check> {
        self.checks.get(id).ok_or_else(|| not_found(format!("no check `{id}`")))
    }

    pub fn check_mut(&mut self, id: &str) -> Res<&mut Check> {
        self.checks.get_mut(id).ok_or_else(|| not_found(format!("no check `{id}`")))
    }

    pub fn profile(&self, id: &str) -> Res<&Profile> {
        self.profiles.get(id).ok_or_else(|| not_found(format!("no profile `{id}`: create it with compensate.profile.new")))
    }

    /// A mesh from `part_path`, `part_mesh` or a kept part named `part`.
    fn part_mesh(&self, p: &Value) -> Res<(Mesh, Vec<Expected>)> {
        if let Some(path) = s(p, "part_path") {
            return Ok((load_mesh_file(path, s(p, "part_units").unwrap_or("mm"))?, Vec::new()));
        }
        if let Some(m) = p.get("part_mesh") {
            return Ok((mesh_from_json(m)?, Vec::new()));
        }
        let name = req(p, "part")?;
        match self.parts.get(name) {
            Some(part) => Ok((part.mesh.clone(), part.expected.clone())),
            None => Err(not_found(format!(
                "no mesh for part `{name}`: pass part_path or part_mesh, or generate the witness first"
            ))),
        }
    }

    // ------------------------------------------------------------ inspect.check.new

    pub fn check_new(&mut self, p: &Value) -> Res<Value> {
        let part = req(p, "part")?.to_string();
        let revision = req(p, "revision")?.to_string();
        let (model, expected) = self.part_mesh(p)?;
        if model.triangles.is_empty() {
            return Err(bad("the part mesh has no triangles"));
        }
        if let Some(pid) = s(p, "profile_id") {
            self.profile(pid)?;
        }
        let id = match s(p, "check_id") {
            Some(id) if !id.trim().is_empty() => {
                if self.checks.contains_key(id) {
                    return Err(bad(format!("check `{id}` already exists")));
                }
                id.to_string()
            }
            _ => self.next_id("check"),
        };
        // A witness part brings its expected dimensions as characteristics.
        let characteristics = expected
            .iter()
            .map(|e| CharState {
                id: e.id.clone(),
                kind: if e.kind == "diameter" { CharacteristicKind::Diameter } else { CharacteristicKind::Length },
                face: e.faces.first().cloned().unwrap_or_default(),
                nominal: e.nominal_mm,
                lower: None,
                upper: None,
                axis: Some(e.dim_kind()),
                readings: Vec::new(),
                derived: None,
                verdict: None,
            })
            .collect();
        let out = json!({
            "check_id": id,
            "vertices": model.vertices.len(),
            "triangles": model.triangles.len(),
            "regions": model.regions.keys().collect::<Vec<_>>(),
            "characteristics": expected.iter().map(|e| &e.id).collect::<Vec<_>>(),
        });
        self.checks.insert(
            id.clone(),
            Check {
                id,
                part,
                project: s(p, "project").unwrap_or("local").to_string(),
                revision,
                make_item: s(p, "make_item").map(str::to_string),
                profile_id: s(p, "profile_id").map(str::to_string),
                model,
                scan: None,
                scale: None,
                exclude: Vec::new(),
                align: None,
                deviation: None,
                fits: BTreeMap::new(),
                characteristics,
                instruments: BTreeMap::new(),
                judgement: None,
            },
        );
        Ok(out)
    }

    // ------------------------------------------------------------ inspect.scan.import

    pub fn scan_import(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        let path = req(p, "path")?;
        let format = match s(p, "format") {
            Some("usdz") | Some("3mf") => {
                return Err(unsupported("usdz and 3mf scans are not read yet: export PLY, OBJ or STL"));
            }
            Some(f) => Format::parse(f).ok_or_else(|| bad(format!("unknown format `{f}`")))?,
            None => Format::from_path(path).ok_or_else(|| bad(format!("cannot tell the format of `{path}`")))?,
        };
        let source = Source::parse(req(p, "source")?).ok_or_else(|| bad("unknown source"))?;
        let unit = FileUnit::parse(s(p, "units").unwrap_or("mm")).ok_or_else(|| bad("unknown units"))?;
        let up = match s(p, "up_axis").unwrap_or("z") {
            "z" => UpAxis::Z,
            "y" => UpAxis::Y,
            u => return Err(bad(format!("unknown up_axis `{u}`"))),
        };
        let bytes = std::fs::read(path).map_err(|e| not_found(format!("cannot read `{path}`: {e}")))?;
        let imp = io::parse(&bytes, format).map_err(|e| bad(e.0))?;
        let imp = io::to_design_frame(imp, unit, up);
        let u_mm = f(p, "u_mm").unwrap_or(source.default_u_mm());
        let check = self.check_mut(id)?;
        let bbox = imp.mesh.bbox();
        let kind = if imp.mesh.triangles.is_empty() { "cloud" } else { "mesh" };
        let n = imp.mesh.vertices.len();
        check.exclude = vec![false; n];
        check.scan = Some(Scan {
            points: imp.mesh.vertices,
            triangles: imp.mesh.triangles,
            source,
            u_mm,
            device: s(p, "device").map(str::to_string),
            path: path.to_string(),
        });
        check.scale = None;
        check.align = None;
        check.deviation = None;
        let mut warnings = Vec::new();
        if matches!(source, Source::Lidar | Source::Truedepth) {
            warnings.push("LiDAR and TrueDepth scans cannot judge a mechanical tolerance: verdicts will read indeterminate".to_string());
        }
        Ok(json!({
            "check_id": id,
            "kind": kind,
            "vertices": n,
            "triangles": check.scan.as_ref().map_or(0, |s| s.triangles.len()),
            "bbox_mm": {"min": bbox.min, "max": bbox.max, "size": bbox.size()},
            "u_mm": u_mm,
            "warnings": warnings,
        }))
    }

    // ------------------------------------------------------------ inspect.scale.solve

    pub fn scale_solve(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        let method = s(p, "method").unwrap_or("spheres");
        let check = self.check_mut(id)?;
        let scan = check.scan.as_ref().ok_or_else(|| bad("import a scan first (inspect.scan.import)"))?;
        let result = match method {
            "spheres" => {
                let d = f(p, "sphere_diameter_mm").ok_or_else(|| bad("`sphere_diameter_mm` is required for method spheres"))?;
                let spacing = match p.get("sphere_spacing_mm") {
                    None | Some(Value::Null) => None,
                    Some(Value::Number(n)) => Some(Spacing::Equal(n.as_f64().unwrap_or(0.0))),
                    Some(Value::Array(a)) => Some(Spacing::List(a.iter().filter_map(Value::as_f64).collect())),
                    Some(_) => return Err(bad("`sphere_spacing_mm` is a number or a list of numbers")),
                };
                let count = p.get("count").and_then(Value::as_u64).unwrap_or(3) as usize;
                let found = spheres::detect(&scan.points, &[], d / 2.0, 0.15, count, 0x5CA1E);
                if found.len() < count {
                    return Err(failed(format!(
                        "found {} of {count} reference spheres of {d} mm: check the mat is in the scan and the units",
                        found.len()
                    )));
                }
                let spec = ScaleSpec {
                    diameter_mm: d,
                    spacing,
                    spacing_u_mm: f(p, "spacing_u_mm").unwrap_or(0.01),
                    diameter_u_mm: f(p, "diameter_u_mm").unwrap_or(0.0005),
                    diameter_tol_mm: f(p, "diameter_tol_mm").unwrap_or(0.05),
                    consistency: f(p, "consistency").unwrap_or(0.001),
                };
                let fits: Vec<_> = found.iter().map(|x| x.fit).collect();
                let r = spheres::solve_scale(&fits, &spec).map_err(failed)?;
                let mut exclude = vec![false; scan.points.len()];
                let tol = (0.02 * d / 2.0).clamp(0.05, 0.5);
                for s in &found {
                    for (i, q) in scan.points.iter().enumerate() {
                        if crate::geom::dist(*q, s.fit.center) <= s.fit.radius + 4.0 * tol {
                            exclude[i] = true;
                        }
                    }
                }
                check.exclude = exclude;
                r
            }
            "known_length" => {
                let truth = f(p, "known_length_mm").ok_or_else(|| bad("`known_length_mm` is required"))?;
                let pts = p
                    .get("scan_points")
                    .and_then(Value::as_array)
                    .filter(|a| a.len() == 2)
                    .and_then(|a| Some([v3(&a[0])?, v3(&a[1])?]))
                    .ok_or_else(|| bad("`scan_points` must hold two points [x, y, z]"))?;
                let d = crate::geom::dist(pts[0], pts[1]);
                if d.is_nan() || d <= 0.0 {
                    return Err(bad("the two scan points coincide"));
                }
                let u_len = f(p, "known_length_u_mm").unwrap_or(0.01);
                let u_pick = scan.u_mm * std::f64::consts::SQRT_2;
                let u_rel = ((u_len / truth).powi(2) + (u_pick / d).powi(2)).sqrt();
                ScaleResult {
                    method: "known_length".into(),
                    factor: truth / d,
                    u_rel,
                    u_mm_per_100mm: u_rel * 100.0,
                    accepted: true,
                    problems: Vec::new(),
                    spheres: Vec::new(),
                }
            }
            "markers" => return Err(unsupported("marker scale arrives with the measuring mat (step E3)")),
            m => return Err(bad(format!("unknown method `{m}`"))),
        };
        let out = serde_json::to_value(&result).map_err(|e| failed(e.to_string()))?;
        check.scale = Some(result);
        check.align = None;
        check.deviation = None;
        Ok(out)
    }

    // ------------------------------------------------------------ inspect.align

    pub fn align(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        if b(p, "allow_scale") == Some(true) {
            return Err(bad(
                "allow_scale must stay false: a scaled alignment would absorb the shrinkage being measured",
            ));
        }
        let method = match s(p, "method").unwrap_or("best_fit") {
            "best_fit" => AlignMethod::BestFit,
            "datums" => AlignMethod::Datums,
            "markers" => return Err(unsupported("marker alignment arrives with the measuring mat (step E3)")),
            m => return Err(bad(format!("unknown method `{m}`"))),
        };
        let datums: Vec<String> = p
            .get("datums")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let initial = match p.get("initial").and_then(Value::as_array) {
            Some(a) => {
                let m: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
                Some(Rigid::from_matrix(&m).ok_or_else(|| bad("`initial` must be a rigid row-major 4x4 matrix"))?)
            }
            None => None,
        };
        let check = self.check_mut(id)?;
        let pts = check.scaled_points()?;
        let spec = AlignSpec {
            method,
            datums,
            initial,
            crop_mm: Some(f(p, "crop_mm").unwrap_or(10.0)),
            max_distance_mm: f(p, "max_distance_mm").unwrap_or(1.0),
            ..AlignSpec::default()
        };
        let grid = TriGrid::new(&check.model);
        let r = align::align(&check.model, &grid, &pts, &check.exclude, &spec).map_err(failed)?;
        let mut out = serde_json::to_value(&r).map_err(|e| failed(e.to_string()))?;
        if let Some(sc) = &check.scale
            && !sc.accepted
            && let Some(o) = out.as_object_mut()
        {
            o.insert("warnings".into(), json!(["the scale check failed: deviations carry the capture's scale error"]));
        }
        check.align = Some(r);
        check.deviation = None;
        Ok(out)
    }

    // ------------------------------------------------------------ inspect.deviation

    pub fn deviation(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        let check = self.check_mut(id)?;
        let spec = DevSpec {
            max_distance_mm: f(p, "max_distance_mm").unwrap_or(1.0),
            signed: b(p, "signed").unwrap_or(true),
            patch_mm: f(p, "patch_mm").unwrap_or(1.0),
            bin_mm: f(p, "bin_mm").unwrap_or(0.05),
        };
        let pts = check.aligned_points()?;
        let scan = check.scan.as_ref().ok_or_else(|| bad("no scan"))?;
        let r = if scan.triangles.is_empty() {
            let kept: Vec<V3> = pts
                .iter()
                .enumerate()
                .filter(|(i, _)| !check.exclude.get(*i).copied().unwrap_or(false))
                .map(|(_, p)| *p)
                .collect();
            deviation::from_cloud(&check.model, &kept, &spec)
        } else {
            let mesh = Mesh::new(pts, scan.triangles.clone());
            deviation::from_mesh(&check.model, &mesh, &spec)
        };
        let mut out = serde_json::to_value(&r).map_err(|e| failed(e.to_string()))?;
        if let Some(path) = s(p, "map_path") {
            std::fs::write(path, deviation::map_bytes(&r.per_vertex)).map_err(|e| failed(format!("cannot write `{path}`: {e}")))?;
        }
        if b(p, "include_map") == Some(true)
            && let Some(o) = out.as_object_mut()
        {
            let map: Vec<Value> = r.per_vertex.iter().map(|d| if d.is_nan() { Value::Null } else { json!(d) }).collect();
            o.insert("per_vertex_mm".into(), Value::Array(map));
        }
        check.deviation = Some(r);
        Ok(out)
    }

    // ------------------------------------------------------------ inspect.feature.fit

    pub fn feature_fit(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        let face = req(p, "face")?.to_string();
        let kind = FeatureKind::parse(req(p, "kind")?).ok_or_else(|| bad("unknown feature kind"))?;
        let criterion = match s(p, "criterion").unwrap_or("least_squares") {
            "least_squares" => Criterion::LeastSquares,
            "minimum_zone" => Criterion::MinimumZone,
            c => return Err(bad(format!("unknown criterion `{c}`"))),
        };
        let maxd = f(p, "max_distance_mm").unwrap_or(0.5);
        let check = self.check_mut(id)?;
        let pts = check.aligned_points()?;
        // The face: explicit triangles, a box, or the named region of the design.
        let region: Option<Vec<u32>> = match p.get("region") {
            Some(r) if r.get("triangles").is_some() => Some(
                r["triangles"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_u64().map(|i| i as u32)).collect())
                    .unwrap_or_default(),
            ),
            Some(r) if r.get("box").is_some() => None,
            Some(_) => return Err(bad("`region` holds `triangles` or `box`")),
            None => Some(
                check
                    .model
                    .regions
                    .get(&face)
                    .cloned()
                    .ok_or_else(|| bad(format!("`{face}` is not a named face of the part: pass `region`")))?,
            ),
        };
        let selected: Vec<V3> = match &region {
            Some(tris) => {
                let mut inside = vec![false; check.model.triangles.len()];
                for &t in tris {
                    if let Some(x) = inside.get_mut(t as usize) {
                        *x = true;
                    }
                }
                let grid = TriGrid::new(&check.model);
                let margin = f(p, "edge_margin_mm").unwrap_or(1.0);
                select_on_face(&check.model, &grid, &pts, &check.exclude, &inside, maxd, margin)
            }
            None => {
                let bx = p["region"]["box"].as_array().filter(|a| a.len() == 2);
                let (lo, hi) = bx
                    .and_then(|a| Some((v3(&a[0])?, v3(&a[1])?)))
                    .ok_or_else(|| bad("`region.box` is [[x0, y0, z0], [x1, y1, z1]]"))?;
                let bb = crate::mesh::Aabb { min: lo, max: hi };
                pts.iter()
                    .enumerate()
                    .filter(|(i, q)| !check.exclude.get(*i).copied().unwrap_or(false) && bb.contains(**q))
                    .map(|(_, q)| *q)
                    .collect()
            }
        };
        // Cylinder axis seed from the design face normals (they are normal to the axis).
        let hint = match (&region, kind) {
            (Some(tris), FeatureKind::Cylinder) if !tris.is_empty() => {
                let ns: Vec<V3> = tris.iter().map(|&t| check.model.face_normal(t as usize)).collect();
                let mut m = [[0.0; 3]; 3];
                for n in &ns {
                    for i in 0..3 {
                        for j in 0..3 {
                            m[i][j] += n[i] * n[j];
                        }
                    }
                }
                Some(crate::geom::sym_eigen(&m).1[0])
            }
            _ => p.get("axis_hint").and_then(v3),
        };
        let fitted = fit::fit(kind, &selected, criterion, hint, check.capture_u()).map_err(failed)?;
        let mut out = serde_json::to_value(&fitted).map_err(|e| failed(e.to_string()))?;
        if let Some(c) = p.get("characteristic") {
            let cid = c.get("id").and_then(Value::as_str).ok_or_else(|| bad("characteristic.id is required"))?;
            let ck = c
                .get("kind")
                .and_then(Value::as_str)
                .and_then(char_kind)
                .ok_or_else(|| bad("characteristic.kind is required (diameter, flatness...)"))?;
            let (value, u) = match ck {
                CharacteristicKind::Diameter => (fitted.size_mm, fitted.u_size_mm),
                CharacteristicKind::Radius => (fitted.size_mm.map(|d| d / 2.0), fitted.u_size_mm.map(|u| u / 2.0)),
                CharacteristicKind::Flatness
                | CharacteristicKind::Roundness
                | CharacteristicKind::Cylindricity
                | CharacteristicKind::Straightness
                | CharacteristicKind::Profile => (Some(fitted.form_mm), Some(fitted.u_form_mm)),
                k => return Err(bad(format!("a {k:?} cannot come from one feature fit; enter it with inspect.measure.add").to_lowercase())),
            };
            let (Some(value), Some(u)) = (value, u) else {
                return Err(bad(format!("a {kind:?} fit has no size").to_lowercase()));
            };
            let is_form = !matches!(ck, CharacteristicKind::Diameter | CharacteristicKind::Radius);
            let nominal = if is_form { 0.0 } else { c.get("nominal").and_then(Value::as_f64).unwrap_or(value) };
            let lower = c.get("lower").and_then(Value::as_f64).or(if is_form { Some(0.0) } else { None });
            let upper = c.get("upper").and_then(Value::as_f64);
            let state = CharState {
                id: cid.to_string(),
                kind: ck,
                face: face.clone(),
                nominal,
                lower,
                upper,
                axis: None,
                readings: Vec::new(),
                derived: Some((value, u)),
                verdict: None,
            };
            match check.characteristic_mut(cid) {
                Some(existing) => {
                    existing.derived = Some((value, u));
                    existing.readings.clear();
                    existing.kind = ck;
                    existing.face = face.clone();
                    if c.get("nominal").is_some() || is_form {
                        existing.nominal = nominal;
                    }
                    if lower.is_some() {
                        existing.lower = lower;
                    }
                    if upper.is_some() {
                        existing.upper = upper;
                    }
                }
                None => check.characteristics.push(state),
            }
            if let Some(o) = out.as_object_mut() {
                o.insert("characteristic".into(), json!({"id": cid, "value_mm": value, "u_mm": u}));
            }
            check.judgement = None;
        }
        check.fits.insert(face, fitted);
        Ok(out)
    }

    // ------------------------------------------------------------ inspect.measure.add

    pub fn measure_add(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        let cid = req(p, "characteristic")?.to_string();
        let value = f(p, "value_mm").ok_or_else(|| bad("`value_mm` is required"))?;
        let u = f(p, "uncertainty_mm").ok_or_else(|| bad("`uncertainty_mm` is required"))?;
        if u.is_nan() || u <= 0.0 || !value.is_finite() {
            return Err(bad("uncertainty_mm must be positive and value_mm finite"));
        }
        let inst = p.get("instrument").ok_or_else(|| bad("`instrument` is required"))?;
        let info = InstrumentInfo {
            id: inst.get("id").and_then(Value::as_str).unwrap_or("caliper").to_string(),
            kind: inst.get("kind").and_then(Value::as_str).unwrap_or("manual_entry").to_string(),
            model: inst.get("model").and_then(Value::as_str).map(str::to_string),
            serial: inst.get("serial").and_then(Value::as_str).map(str::to_string),
            resolution_mm: inst.get("resolution_mm").and_then(Value::as_f64),
        };
        if serde_json::from_value::<viaform_measure::InstrumentKind>(Value::String(info.kind.clone())).is_err() {
            return Err(bad(format!("unknown instrument kind `{}`", info.kind)));
        }
        let check = self.check_mut(id)?;
        let reading = Reading {
            value,
            u,
            instrument: info.id.clone(),
        };
        check.instruments.insert(info.id.clone(), info);
        let axis = match s(p, "axis") {
            Some("x") => Some(DimKind::Length(0)),
            Some("y") => Some(DimKind::Length(1)),
            Some("z") => Some(DimKind::Length(2)),
            Some("hole") => Some(DimKind::Hole),
            Some(a) => return Err(bad(format!("unknown axis `{a}`"))),
            None => None,
        };
        match check.characteristic_mut(&cid) {
            Some(c) => {
                c.derived = None;
                c.readings.push(reading);
                if let Some(a) = axis {
                    c.axis = Some(a);
                }
                if let Some(x) = f(p, "lower") {
                    c.lower = Some(x);
                }
                if let Some(x) = f(p, "upper") {
                    c.upper = Some(x);
                }
            }
            None => {
                let kind = s(p, "kind")
                    .and_then(char_kind)
                    .ok_or_else(|| bad(format!("characteristic `{cid}` is new: give its `kind` (diameter, length...)")))?;
                let nominal = f(p, "nominal").unwrap_or(0.0);
                check.characteristics.push(CharState {
                    id: cid.clone(),
                    kind,
                    face: s(p, "face").unwrap_or(&cid).to_string(),
                    nominal,
                    lower: f(p, "lower"),
                    upper: f(p, "upper"),
                    axis,
                    readings: vec![reading],
                    derived: None,
                    verdict: None,
                });
            }
        }
        check.judgement = None;
        let c = check.characteristic_mut(&cid).ok_or_else(|| failed("characteristic vanished"))?;
        let m = c.measured().ok_or_else(|| failed("no value"))?;
        Ok(json!({
            "characteristic": cid,
            "readings": c.readings.len(),
            "measured_mm": m.value,
            "u_mm": m.uncertainty.as_ref().map_or(0.0, |u| u.standard),
            "expanded_mm": m.expanded(),
            "nominal_mm": c.nominal,
            "error_mm": m.value - c.nominal,
        }))
    }

    // ------------------------------------------------------------ inspect.judge

    pub fn judge(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        let rule = match s(p, "decision_rule").unwrap_or("iso14253_guard") {
            "iso14253_guard" => DecisionRule::Iso14253Guard,
            "simple" => DecisionRule::Simple,
            r => return Err(bad(format!("unknown decision_rule `{r}`"))),
        };
        let source = s(p, "tolerances").unwrap_or("explicit");
        let defaults = match source {
            "explicit" => None,
            "profile_default" => {
                let pid = self
                    .check(id)?
                    .profile_id
                    .clone()
                    .or_else(|| s(p, "profile_id").map(str::to_string))
                    .ok_or_else(|| bad("tolerances `profile_default` needs the check's profile_id"))?;
                let pr = self.profile(&pid)?;
                Some((pr.default_tolerance_mm, pr.default_form_tolerance_mm))
            }
            "drawing" => {
                return Err(unsupported(
                    "drawing tolerances arrive with the drawings (track A, lot A4): pass explicit limits or use profile_default",
                ));
            }
            t => return Err(bad(format!("unknown tolerances `{t}`"))),
        };
        let check = self.check_mut(id)?;
        if check.characteristics.is_empty() {
            return Err(bad("no characteristic to judge: add one with inspect.measure.add or inspect.feature.fit"));
        }
        let mut judged = Vec::new();
        for c in check.characteristics.iter_mut() {
            let Some(m) = c.measured() else {
                continue;
            };
            let (lower, upper) = match (c.lower, c.upper, defaults) {
                (Some(l), Some(u), _) => (l, u),
                (l, u, Some((size_tol, form_tol))) => {
                    if c.is_form() {
                        (l.unwrap_or(0.0), u.unwrap_or(form_tol))
                    } else {
                        (l.unwrap_or(-size_tol), u.unwrap_or(size_tol))
                    }
                }
                _ => {
                    return Err(bad(format!(
                        "characteristic `{}` has no limits: give lower and upper, or judge with tolerances profile_default",
                        c.id
                    )));
                }
            };
            c.lower = Some(lower);
            c.upper = Some(upper);
            let mc = viaform_measure::Characteristic {
                id: c.id.clone(),
                kind: c.kind,
                target: viaform_measure::Anchor::Face {
                    body: "part".into(),
                    persistent_name: c.face.clone(),
                },
                nominal: c.nominal,
                lower,
                upper,
                measured: m.clone(),
                instrument: c.instrument(),
                verdict: None,
            };
            let verdict = mc.judge(rule);
            c.verdict = Some(verdict);
            let u = m.uncertainty.as_ref().map_or(0.0, |u| u.standard);
            let width = upper - lower;
            let capability = if u > 0.0 { width / (4.0 * u) } else { f64::INFINITY };
            let note = match verdict {
                Verdict::Conforming => "the whole coverage interval lies inside the limits".to_string(),
                Verdict::Nonconforming => "the whole coverage interval lies outside the limits".to_string(),
                Verdict::Indeterminate if capability < 1.0 => format!(
                    "the tolerance ({width:.3} mm) is under 4 times the measurement uncertainty ({:.3} mm): this measurement cannot prove conformity, use a finer instrument",
                    4.0 * u
                ),
                Verdict::Indeterminate => "the coverage interval straddles a limit".to_string(),
            };
            let (a, bnd) = m.interval();
            judged.push(Judged {
                id: c.id.clone(),
                kind: c.kind,
                face: c.face.clone(),
                nominal: c.nominal,
                lower,
                upper,
                measured: m.value,
                u,
                expanded: m.expanded(),
                interval: [a, bnd],
                instrument: c.instrument(),
                verdict,
                capability,
                note,
            });
        }
        if judged.is_empty() {
            return Err(bad("no characteristic has a measured value yet"));
        }
        let verdict = judged.iter().map(|j| j.verdict).max().unwrap_or(Verdict::Indeterminate);
        let j = Judgement {
            decision_rule: rule,
            verdict,
            characteristics: judged,
        };
        let out = serde_json::to_value(&j).map_err(|e| failed(e.to_string()))?;
        check.judgement = Some(j);
        Ok(out)
    }

    // ------------------------------------------------------------ profiles and compensation

    pub fn profile_new(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "id")?.to_string();
        let machine: profile::Machine = serde_json::from_value(p.get("machine").cloned().unwrap_or(Value::Null))
            .map_err(|e| bad(format!("machine: {e}")))?;
        let material: profile::ProfileMaterial = serde_json::from_value(p.get("material").cloned().unwrap_or(Value::Null))
            .map_err(|e| bad(format!("material: {e}")))?;
        let settings = p
            .get("settings")
            .and_then(Value::as_object)
            .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let pr = Profile {
            id: id.clone(),
            version: 1,
            machine,
            material,
            settings,
            default_tolerance_mm: f(p, "default_tolerance_mm").unwrap_or(0.2),
            default_form_tolerance_mm: f(p, "default_form_tolerance_mm").unwrap_or(0.2),
            compensation: None,
        };
        let out = serde_json::to_value(&pr).map_err(|e| failed(e.to_string()))?;
        self.profiles.insert(id, pr);
        Ok(out)
    }

    pub fn artifact_generate(&mut self, p: &Value) -> Res<Value> {
        let size = crate::artifact::Size::parse(s(p, "size").unwrap_or("m")).ok_or_else(|| bad("size is s, m or l"))?;
        if let Some(pid) = s(p, "profile_id") {
            self.profile(pid)?;
        }
        let w = crate::artifact::generate(size);
        let name = format!(
            "witness-{}",
            match size {
                crate::artifact::Size::S => "s",
                crate::artifact::Size::M => "m",
                crate::artifact::Size::L => "l",
            }
        );
        let bbox = w.mesh.bbox();
        if let Some(path) = s(p, "path") {
            let bytes = if path.ends_with(".obj") {
                io::write_obj(&w.mesh).into_bytes()
            } else {
                io::write_stl(&w.mesh)
            };
            std::fs::write(path, bytes).map_err(|e| failed(format!("cannot write `{path}`: {e}")))?;
        }
        let out = json!({
            "part": name,
            "vertices": w.mesh.vertices.len(),
            "triangles": w.mesh.triangles.len(),
            "bbox_mm": {"min": bbox.min, "max": bbox.max, "size": bbox.size()},
            "regions": w.mesh.regions.keys().collect::<Vec<_>>(),
            "characteristics": w.expected,
        });
        self.parts.insert(
            name,
            Part {
                mesh: w.mesh,
                expected: w.expected,
            },
        );
        Ok(out)
    }

    pub fn profile_fit(&mut self, p: &Value) -> Res<Value> {
        let pid = req(p, "profile_id")?.to_string();
        let model = match s(p, "model").unwrap_or("scale_holes") {
            "scale" => CompModel::Scale,
            "scale_holes" => CompModel::ScaleHoles,
            "field" => return Err(unsupported("the `field` model arrives with step E5 (several scanned prints)")),
            m => return Err(bad(format!("unknown model `{m}`"))),
        };
        self.profile(&pid)?;
        let ids: Vec<String> = p
            .get("checks")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        if ids.is_empty() {
            return Err(bad("`checks` lists at least one check measured on the profile"));
        }
        let mut obs = Vec::new();
        for cid in &ids {
            let c = self.check(cid)?;
            for ch in &c.characteristics {
                let (Some(axis), Some(m)) = (ch.axis, ch.measured()) else {
                    continue;
                };
                obs.push(Observation {
                    kind: axis,
                    nominal: ch.nominal,
                    measured: m.value,
                    u: m.uncertainty.as_ref().map_or(0.01, |u| u.standard).max(1e-4),
                });
            }
        }
        if obs.is_empty() {
            return Err(bad("the checks hold no measured witness dimension (enter caliper readings with inspect.measure.add)"));
        }
        let mut comp = profile::fit(model, &obs).map_err(failed)?;
        comp.checks = ids;
        let before: Vec<f64> = obs.iter().map(|o| (o.measured - o.nominal).abs()).collect();
        let pr = self.profiles.get_mut(&pid).ok_or_else(|| not_found("profile"))?;
        if pr.compensation.is_some() {
            pr.version += 1;
        }
        pr.compensation = Some(comp.clone());
        Ok(json!({
            "profile_id": pid,
            "profile_version": pr.version,
            "compensation": comp,
            "slicer": comp.slicer_settings(),
            "error_before_mm": {
                "max": before.iter().copied().fold(0.0, f64::max),
                "mean": before.iter().sum::<f64>() / before.len() as f64,
            },
            "expected_error_after_mm": comp.cross_residual_mm,
        }))
    }

    fn fitted(&self, pid: &str) -> Res<(Profile, profile::Compensation)> {
        let pr = self.profile(pid)?.clone();
        let comp = pr
            .compensation
            .clone()
            .ok_or_else(|| bad(format!("profile `{pid}` has no fitted compensation: run compensate.profile.fit")))?;
        Ok((pr, comp))
    }

    pub fn preview(&mut self, p: &Value) -> Res<Value> {
        let (_, comp) = self.fitted(req(p, "profile_id")?)?;
        let (mesh, _) = self.part_mesh(p)?;
        let predicted = profile::predicted_deviation(&mesh, &comp);
        let compensated = profile::compensate_mesh(&mesh, &comp);
        let max = predicted.iter().map(|d| d.abs()).fold(0.0, f64::max);
        let mean = predicted.iter().sum::<f64>() / predicted.len().max(1) as f64;
        let bbox = compensated.bbox();
        let mut out = json!({
            "predicted_without_compensation_mm": {"mean": mean, "max_abs": max},
            "expected_residual_mm": comp.cross_residual_mm,
            "compensated_bbox_mm": {"min": bbox.min, "max": bbox.max, "size": bbox.size()},
            "slicer": comp.slicer_settings(),
        });
        if b(p, "include_mesh") == Some(true)
            && let Some(o) = out.as_object_mut()
        {
            o.insert("per_vertex_predicted_mm".into(), json!(predicted));
            o.insert("vertices".into(), json!(compensated.vertices));
            o.insert("triangles".into(), json!(compensated.triangles));
        }
        if let Some(name) = s(p, "keep_as") {
            self.parts.insert(
                name.to_string(),
                Part {
                    mesh: compensated,
                    expected: Vec::new(),
                },
            );
        }
        Ok(out)
    }

    pub fn apply(&mut self, p: &Value) -> Res<Value> {
        let (pr, comp) = self.fitted(req(p, "profile_id")?)?;
        let out_path = req(p, "make_item")?;
        let target = match s(p, "target").unwrap_or("slicer_params") {
            "slicer_params" => crate::threemf::Target::SlicerParams,
            "mesh" => crate::threemf::Target::Mesh,
            t => return Err(bad(format!("unknown target `{t}`"))),
        };
        let (mesh, _) = self.part_mesh(p)?;
        let name = s(p, "name").or(s(p, "part")).unwrap_or("part");
        let bytes = crate::threemf::write(&mesh, name, &pr, &comp, target).ok_or_else(|| failed("the 3MF is too large for a classic zip"))?;
        std::fs::write(out_path, &bytes).map_err(|e| failed(format!("cannot write `{out_path}`: {e}")))?;
        Ok(json!({
            "path": out_path,
            "bytes": bytes.len(),
            "target": s(p, "target").unwrap_or("slicer_params"),
            "profile_id": pr.id,
            "profile_version": pr.version,
            "slicer": comp.slicer_settings(),
        }))
    }
}
