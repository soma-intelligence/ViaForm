//! The `scan.*` commands: typed JSON in and out, each with an input and an output schema
//! (JSON Schema 2020-12), run against a [`Session`] that holds the loaded scans.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};
use viaform_measure::{Consent, ScaleSource, Unit};

use crate::deviation;
use crate::geom::V3;
use crate::package::{self, CommandLog, DeviationSummary, FrameMode};
use crate::ransac::{self, Kind};
use crate::scan::{self, AlignTarget, InsertOptions, NOTICE_VERSION, ScaleTarget, Scan};
use crate::schema;
use crate::section::{self, PlaneFrame};
use crate::solid::{self, SolidOptions};

/// One command: name, title, whether the engine should offer undo, and its schemas.
pub struct CommandSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub undoable: bool,
    pub input: fn() -> Value,
    pub output: fn() -> Value,
}

/// Every command of this crate.
pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec { name: "scan.insert", title: "Insert Scan", undoable: true, input: in_insert, output: out_insert },
    CommandSpec { name: "scan.scale", title: "Scale from Reference", undoable: true, input: in_scale, output: out_scale },
    CommandSpec { name: "scan.align", title: "Align Scan", undoable: true, input: in_align, output: out_align },
    CommandSpec { name: "scan.segment", title: "Generate Face Groups", undoable: false, input: in_segment, output: out_segment },
    CommandSpec { name: "scan.fit", title: "Fit Primitives", undoable: true, input: in_fit, output: out_fit },
    CommandSpec {
        name: "scan.section_sketch",
        title: "Mesh Section Sketch",
        undoable: true,
        input: in_section,
        output: out_section,
    },
    CommandSpec { name: "scan.deviation", title: "Scan Deviation", undoable: false, input: in_deviation, output: out_deviation },
    CommandSpec { name: "scan.to_solid", title: "Convert Scan", undoable: true, input: in_solid, output: out_solid },
    CommandSpec { name: "scan.record", title: "Save Scan Record", undoable: false, input: in_record, output: out_record },
];

pub fn spec(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|c| c.name == name)
}

/// A command failure: which command, and why (schema problems are listed one per line).
#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub command: String,
    pub message: String,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.command, self.message)
    }
}

impl std::error::Error for CommandError {}

/// Loaded scans.
pub struct Session {
    pub scans: BTreeMap<String, Scan>,
    next: u32,
    started: Instant,
}

impl Default for Session {
    fn default() -> Self {
        Session { scans: BTreeMap::new(), next: 1, started: Instant::now() }
    }
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scan(&self, id: &str) -> Result<&Scan, String> {
        self.scans.get(id).ok_or_else(|| format!("no scan `{id}` in this session"))
    }

    fn scan_mut(&mut self, id: &str) -> Result<&mut Scan, String> {
        self.scans.get_mut(id).ok_or_else(|| format!("no scan `{id}` in this session"))
    }

    /// Run a command. The input is checked against the command's schema first.
    pub fn execute(&mut self, name: &str, params: &Value) -> Result<Value, CommandError> {
        let err = |m: String| CommandError { command: name.to_string(), message: m };
        let spec = spec(name).ok_or_else(|| err(format!("unknown command (known: {})", names().join(", "))))?;
        schema::check(&(spec.input)(), params).map_err(|e| err(e.join("\n")))?;
        let result = match name {
            "scan.insert" => self.insert(params),
            "scan.scale" => self.scale(params),
            "scan.align" => self.align(params),
            "scan.segment" => self.segment(params),
            "scan.fit" => self.fit(params),
            "scan.section_sketch" => self.section(params),
            "scan.deviation" => self.deviation(params),
            "scan.to_solid" => self.convert(params),
            "scan.record" => self.record(params),
            _ => Err("not implemented".into()),
        };
        let id = params.get("scan").and_then(Value::as_str).map(str::to_string).or_else(|| {
            result.as_ref().ok().and_then(|v| v.get("scan")).and_then(Value::as_str).map(str::to_string)
        });
        let t_ms = self.started.elapsed().as_millis() as u64;
        if let Some(s) = id.and_then(|id| self.scans.get_mut(&id)) {
            s.doc.commands.push(CommandLog { t_ms, name: name.to_string(), ok: result.is_ok() });
        }
        result.map_err(err)
    }

    fn insert(&mut self, p: &Value) -> Result<Value, String> {
        let path = PathBuf::from(p["path"].as_str().unwrap_or_default());
        let units = match p.get("units").and_then(Value::as_str) {
            Some(u) => {
                let u: Unit = u.parse().map_err(|_| format!("`{u}` is not a unit"))?;
                if u.convert(1.0, Unit::Millimetre).is_err() {
                    return Err(format!("`{u}` is not a length unit"));
                }
                Some(u)
            }
            None => None,
        };
        let frame = p.get("frame").and_then(Value::as_str).map(|f| if f == "gravity" { FrameMode::Gravity } else { FrameMode::File });
        let id = format!("scan{}", self.next);
        let s = scan::insert(
            &path,
            &id,
            &InsertOptions { units, frame, name: p.get("name").and_then(Value::as_str).map(str::to_string) },
        )?;
        self.next += 1;
        let r = s.reference();
        let out = json!({
            "scan": id,
            "name": r.name,
            "units": r.units,
            "vertices": r.vertices,
            "triangles": r.triangles,
            "cloud": r.cloud,
            "bbox_mm": r.bbox_mm,
            "bbox_min": r.bbox_min,
            "method": r.method,
            "scale_verified": r.scale_verified,
            "sigma_mm": r.sigma_mm,
            "frame": s.doc.frame,
            "package": s.package.as_ref().map(|d| d.display().to_string()),
            "warnings": s.warnings,
        });
        self.scans.insert(id, s);
        Ok(out)
    }

    fn scale(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan_mut(str_of(p, "scan"))?;
        let target = match (p.get("a"), p.get("b"), p.get("feature")) {
            (Some(a), Some(b), None) => ScaleTarget::Points(vec3(a)?, vec3(b)?),
            (None, None, Some(Value::Number(n))) => ScaleTarget::Diameter(n.as_u64().unwrap_or(0) as u32),
            (None, None, Some(Value::Array(ab))) if ab.len() == 2 => {
                ScaleTarget::PlanePair(ab[0].as_u64().unwrap_or(0) as u32, ab[1].as_u64().unwrap_or(0) as u32)
            }
            _ => return Err("give either `a` and `b` (two surface points) or `feature` (a primitive id, or two plane ids)".into()),
        };
        let measured = match &p["measured"] {
            Value::Number(n) => n.as_f64().unwrap_or(0.0),
            Value::String(t) => scan::parse_length(t)?,
            _ => return Err("`measured` must be a number (mm) or a length such as \"42.30 mm\"".into()),
        };
        let source = match p.get("source").and_then(Value::as_str).unwrap_or("caliper") {
            "probe" => ScaleSource::Probe,
            "known" => ScaleSource::KnownLength,
            "spheres" => ScaleSource::Spheres,
            _ => ScaleSource::Caliper,
        };
        let u = p.get("u_mm").and_then(Value::as_f64).unwrap_or(match source {
            ScaleSource::Caliper => 0.01,
            ScaleSource::Probe => 0.005,
            _ => 0.001,
        });
        let inst = p.get("instrument").and_then(Value::as_str).map(str::to_string);
        if let Some(i) = &inst
            && !s.record.instruments.iter().any(|x| &x.id == i)
        {
            return Err(format!("instrument `{i}` is not declared in the scan record"));
        }
        let r = scan::scale(s, &target, measured, u, source, inst)?;
        let mut v = serde_json::to_value(r).map_err(|e| e.to_string())?;
        v["scan"] = json!(s.id);
        v["scale_verified"] = json!(true);
        Ok(v)
    }

    fn align(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan_mut(str_of(p, "scan"))?;
        let target = match str_of(p, "mode") {
            "principal" => AlignTarget::Principal,
            "floor" => AlignTarget::Floor { up: None },
            "gravity_floor" => AlignTarget::Floor { up: Some(V3::Z) },
            "face" => AlignTarget::Face {
                id: p.get("face").and_then(Value::as_u64).ok_or("face mode needs `face` (a plane primitive id)")? as u32,
                down: p.get("down").and_then(Value::as_bool).unwrap_or(true),
            },
            "planes" => AlignTarget::Planes(
                p.get("planes")
                    .and_then(Value::as_array)
                    .ok_or("planes mode needs `planes`")?
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|x| x as u32)
                    .collect(),
            ),
            m => return Err(format!("unknown mode `{m}`")),
        };
        if matches!(target, AlignTarget::Floor { .. }) && s.segmentation.is_none() {
            scan::segment(s, ransac::Options::default())?;
        }
        let r = scan::align(s, &target)?;
        let mut v = serde_json::to_value(r).map_err(|e| e.to_string())?;
        v["scan"] = json!(s.id);
        Ok(v)
    }

    fn segment(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan_mut(str_of(p, "scan"))?;
        let opt = options(p)?;
        let seg = scan::segment(s, opt)?;
        Ok(json!({
            "scan": p["scan"],
            "regions": seg.regions,
            "tolerance_mm": seg.fit.tolerance_mm,
            "coverage": seg.fit.coverage,
        }))
    }

    fn fit(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan_mut(str_of(p, "scan"))?;
        let opt = options(p)?;
        let stale = s.segmentation.as_ref().is_none_or(|seg| {
            seg.options.kinds != opt.kinds || seg.options.tolerance_mm != opt.tolerance_mm
        });
        if stale {
            scan::segment(s, opt)?;
        }
        let seg = s.segmentation.as_ref().expect("segmented above");
        let wanted: Vec<u32> = if let Some(seed) = p.get("seed") {
            let r = scan::region_at(seg, vec3(seed)?).ok_or("no surface near the seed point")?;
            match r.primitive {
                Some(id) => vec![id],
                None => return Err(format!("the seed point lies in a free region (no plane, cylinder or sphere within {:.3} mm)", seg.fit.tolerance_mm)),
            }
        } else if let Some(list) = p.get("regions").and_then(Value::as_array) {
            let mut ids = Vec::new();
            for r in list.iter().filter_map(Value::as_u64) {
                let reg = seg.regions.iter().find(|x| x.id as u64 == r).ok_or(format!("no region {r}"))?;
                ids.push(reg.primitive.ok_or(format!("region {r} is free: no primitive fits it"))?);
            }
            ids
        } else {
            seg.fit.primitives.iter().map(|p| p.id).collect()
        };
        let prims: Vec<Value> = seg
            .fit
            .primitives
            .iter()
            .filter(|x| wanted.contains(&x.id))
            .map(|x| {
                let mut v = serde_json::to_value(x).unwrap_or(Value::Null);
                v["region"] = json!(x.id);
                if x.kind == Kind::Plane {
                    v["normal_sigma_deg"] = json!(scan::plane_normal_sigma_deg(x));
                }
                v
            })
            .collect();
        let create = p.get("create").and_then(Value::as_str).unwrap_or("none");
        if create == "construction" {
            for f in &mut s.doc.fits {
                if wanted.contains(&f.primitive.id) {
                    f.accepted = true;
                }
            }
        }
        let seg = s.segmentation.as_ref().expect("segmented above");
        Ok(json!({
            "scan": p["scan"],
            "primitives": prims,
            "coverage": seg.fit.coverage,
            "tolerance_mm": seg.fit.tolerance_mm,
            "create": create,
        }))
    }

    fn section(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan(str_of(p, "scan"))?;
        let offset = p.get("offset").and_then(Value::as_f64).unwrap_or(0.0);
        let plane = match &p["plane"] {
            Value::String(n) => PlaneFrame::named(n, offset).ok_or(format!("unknown plane `{n}` (XY, XZ, YZ)"))?,
            Value::Object(o) if o.contains_key("primitive") => {
                let id = o["primitive"].as_u64().unwrap_or(0) as u32;
                let pr = s.primitive(id)?;
                if pr.kind != Kind::Plane {
                    return Err(format!("primitive {id} is not a plane"));
                }
                PlaneFrame { origin: pr.origin, normal: pr.axis, u: pr.u_axis, v: pr.v_axis() }.offset(offset)
            }
            Value::Object(o) => {
                let origin = vec3(o.get("origin").ok_or("plane needs `origin`")?)?;
                let normal = vec3(o.get("normal").ok_or("plane needs `normal`")?)?;
                if normal.norm() < 1e-12 {
                    return Err("plane normal is zero".into());
                }
                PlaneFrame::from_normal(origin, normal).offset(offset)
            }
            _ => return Err("bad plane".into()),
        };
        let tol = p.get("tolerance").and_then(Value::as_f64).unwrap_or_else(|| solid::default_section_tolerance(s));
        let sec = section::section(&s.mesh, &plane, tol);
        if sec.profiles.is_empty() {
            return Err("the plane does not cut the scan".into());
        }
        let mut v = serde_json::to_value(&sec).map_err(|e| e.to_string())?;
        v["scan"] = p["scan"].clone();
        v["auto_constrain"] = p.get("auto_constrain").cloned().unwrap_or(json!(true));
        Ok(v)
    }

    fn deviation(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan_mut(str_of(p, "scan"))?;
        let seg = s.segmentation.as_ref().ok_or("scan.deviation needs fitted primitives (run scan.fit first)")?;
        let prims: Vec<_> = match p.get("primitives").and_then(Value::as_array) {
            Some(ids) => {
                let ids: Vec<u64> = ids.iter().filter_map(Value::as_u64).collect();
                seg.fit.primitives.iter().filter(|x| ids.contains(&(x.id as u64))).cloned().collect()
            }
            None => seg.fit.primitives.clone(),
        };
        let tol = p.get("tolerance").and_then(Value::as_f64).unwrap_or(seg.fit.tolerance_mm);
        let d = deviation::to_primitives(&s.samples, &prims, tol)?;
        s.doc.deviation = Some(DeviationSummary { max_mm: d.max_mm, mean_mm: d.mean_mm, p95_mm: d.p95_mm });
        let mut v = serde_json::to_value(&d).map_err(|e| e.to_string())?;
        v["scan"] = p["scan"].clone();
        Ok(v)
    }

    fn convert(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan_mut(str_of(p, "scan"))?;
        let strategy = str_of(p, "strategy");
        if strategy == "prismatic" {
            return Ok(json!({
                "scan": p["scan"],
                "strategy": "prismatic",
                "delegate": "mesh.convert",
                "refused": "the prismatic strategy is the engine command mesh.convert (closed part, constant section); call it with the reference mesh",
            }));
        }
        if s.segmentation.is_none() {
            scan::segment(s, ransac::Options::default())?;
        }
        let opt = SolidOptions {
            tolerance_mm: p.get("tolerance").and_then(Value::as_f64),
            min_coverage: p.get("min_coverage").and_then(Value::as_f64).unwrap_or(0.8),
            ..SolidOptions::default()
        };
        let d = solid::to_solid(s, &opt)?;
        let mut v = serde_json::to_value(&d).map_err(|e| e.to_string())?;
        s.doc.conversion = Some(v.clone());
        v["scan"] = p["scan"].clone();
        Ok(v)
    }

    fn record(&mut self, p: &Value) -> Result<Value, String> {
        let s = self.scan_mut(str_of(p, "scan"))?;
        let share = p.get("share").and_then(Value::as_bool).unwrap_or(false);
        let dir = match (p.get("path").and_then(Value::as_str), &s.package) {
            (Some(d), _) => PathBuf::from(d),
            (None, Some(d)) => d.clone(),
            (None, None) => return Err("this scan came from a bare mesh file: give `path` for the new .vfscan".into()),
        };
        s.record.consent = if share {
            Consent::shared(NOTICE_VERSION, &package::now_utc())
        } else {
            Consent::local_only(NOTICE_VERSION)
        };
        s.sync_doc();
        let bytes = s.raw_bytes.clone();
        let fmt = s.raw_format;
        package::write_package(&dir, &mut s.record, &bytes, fmt, Some(&mut s.doc), None, &[])?;
        s.package = Some(dir.clone());
        Ok(json!({
            "scan": s.id,
            "record_id": s.record.id,
            "path": dir.display().to_string(),
            "fingerprint": s.record.fingerprint(),
            "shared": share,
            "shareable": s.record.shareable(),
        }))
    }
}

fn str_of<'a>(p: &'a Value, k: &str) -> &'a str {
    p.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn vec3(v: &Value) -> Result<V3, String> {
    let a = v.as_array().filter(|a| a.len() == 3).ok_or("a point is [x, y, z] in mm")?;
    let c: Vec<f64> = a.iter().map(|x| x.as_f64().ok_or("coordinates must be numbers")).collect::<Result<_, _>>()?;
    Ok(V3::new(c[0], c[1], c[2]))
}

fn options(p: &Value) -> Result<ransac::Options, String> {
    let mut o = ransac::Options::default();
    if let Some(t) = p.get("tolerance").and_then(Value::as_f64) {
        o.tolerance_mm = Some(t);
    }
    if let Some(a) = p.get("max_angle_deg").and_then(Value::as_f64) {
        o.max_normal_angle_deg = a;
    }
    if let Some(m) = p.get("min_support").and_then(Value::as_u64) {
        o.min_support = m as usize;
        o.min_support_fraction = 0.0;
    }
    if let Some(k) = p.get("kinds").and_then(Value::as_array) {
        o.kinds = k.iter().filter_map(Value::as_str).filter_map(Kind::parse).collect();
    }
    if let Some(s) = p.get("seed_rng").and_then(Value::as_u64) {
        o.seed = s;
    }
    Ok(o)
}

pub fn names() -> Vec<&'static str> {
    COMMANDS.iter().map(|c| c.name).collect()
}

/// Run a script: a JSON array of `{"name": ..., "params": {...}}`. Stops at the first error.
pub fn run_script(session: &mut Session, script: &Value) -> Result<Vec<Value>, CommandError> {
    let steps = script.as_array().ok_or(CommandError { command: "script".into(), message: "expected an array of steps".into() })?;
    let mut out = Vec::new();
    for st in steps {
        let name = st.get("name").and_then(Value::as_str).unwrap_or_default();
        let params = st.get("params").cloned().unwrap_or(json!({}));
        out.push(json!({"name": name, "result": session.execute(name, &params)?}));
    }
    Ok(out)
}

/// Read a reference mesh straight from a path (the engine-facing `scan.insert` function).
pub fn reference_mesh(path: &Path, opt: &InsertOptions) -> Result<scan::ReferenceMesh, String> {
    scan::insert(path, "scan", opt).map(|s| s.reference())
}

// ---------------------------------------------------------------- schemas

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

fn obj(id: &str, required: &[&str], props: Value) -> Value {
    json!({
        "$schema": DRAFT,
        "$id": format!("https://viaform.dev/schemas/{id}.json"),
        "type": "object",
        "required": required,
        "additionalProperties": false,
        "properties": props,
    })
}

fn out(id: &str, required: &[&str], props: Value) -> Value {
    let mut v = obj(id, required, props);
    v["additionalProperties"] = json!(true);
    v
}

fn v3() -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3})
}

fn scan_id() -> Value {
    json!({"type": "string", "description": "Scan id returned by scan.insert"})
}

fn in_insert() -> Value {
    obj("scan.insert.in", &["path"], json!({
        "path": {"type": "string", "description": ".vfscan package directory, or a .ply, .glb or .obj mesh"},
        "units": {"type": "string", "description": "Unit of a bare mesh file (mm, cm, m, in); default mm"},
        "frame": {"enum": ["gravity", "file"], "description": "gravity: the file is Y up (ARKit, glTF), turn it Z up"},
        "name": {"type": "string"}
    }))
}

fn out_insert() -> Value {
    out("scan.insert.out", &["scan", "units", "bbox_mm", "method", "scale_verified", "sigma_mm"], json!({
        "scan": {"type": "string"},
        "name": {"type": "string"},
        "units": {"const": "mm"},
        "vertices": {"type": "integer"},
        "triangles": {"type": "integer"},
        "cloud": {"type": "boolean"},
        "bbox_mm": v3(),
        "bbox_min": v3(),
        "method": {"type": "string"},
        "scale_verified": {"type": "boolean"},
        "sigma_mm": {"type": "number", "description": "Surface noise: from the record, else estimated from the mesh"},
        "frame": {"enum": ["gravity", "file"]},
        "package": {"type": ["string", "null"]},
        "warnings": {"type": "array", "items": {"type": "string"}}
    }))
}

fn in_scale() -> Value {
    obj("scan.scale.in", &["scan", "measured"], json!({
        "scan": scan_id(),
        "a": v3(),
        "b": v3(),
        "feature": {"oneOf": [
            {"type": "integer", "minimum": 1, "description": "Cylinder or sphere primitive: its diameter"},
            {"type": "array", "items": {"type": "integer", "minimum": 1}, "minItems": 2, "maxItems": 2, "description": "Two parallel planes: their distance"}
        ]},
        "measured": {"type": ["string", "number"], "description": "True length: number in mm or \"42.30 mm\""},
        "u_mm": {"type": "number", "exclusiveMinimum": 0, "description": "Standard uncertainty of the reference; default caliper 0.01, probe 0.005, known 0.001"},
        "source": {"enum": ["caliper", "probe", "known", "spheres"]},
        "instrument": {"type": "string", "description": "Instrument id declared in the record"}
    }))
}

fn out_scale() -> Value {
    out("scan.scale.out", &["factor", "before_mm", "after_mm"], json!({
        "scan": {"type": "string"},
        "factor": {"type": "number"},
        "factor_u": {"type": "number"},
        "relative_u": {"type": "number"},
        "before_mm": {"type": "number"},
        "before_u_mm": {"type": "number"},
        "after_mm": {"type": "number"},
        "after_u_mm": {"type": "number"},
        "u_per_100mm": {"type": "number"},
        "total_factor": {"type": "number"},
        "scale_verified": {"type": "boolean"}
    }))
}

fn in_align() -> Value {
    obj("scan.align.in", &["scan", "mode"], json!({
        "scan": scan_id(),
        "mode": {"enum": ["floor", "gravity_floor", "principal", "face", "planes"],
            "description": "floor: the plane it rests on to Z = 0; gravity_floor: same, only planes facing -Z; principal: principal axes; face: a chosen plane; planes: datums A, B, C"},
        "face": {"type": "integer", "minimum": 1},
        "down": {"type": "boolean", "description": "face mode: outward normal to -Z (default) or +Z"},
        "planes": {"type": "array", "items": {"type": "integer", "minimum": 1}, "minItems": 2, "maxItems": 3}
    }))
}

fn out_align() -> Value {
    out("scan.align.out", &["matrix", "rms_mm"], json!({
        "scan": {"type": "string"},
        "matrix": {"type": "array", "items": {"type": "number"}, "minItems": 16, "maxItems": 16, "description": "Row-major 4x4 of this step, mm"},
        "total": {"type": "array", "items": {"type": "number"}, "minItems": 16, "maxItems": 16},
        "rms_mm": {"type": "number"},
        "used": {"type": "array", "items": {"type": "integer"}}
    }))
}

fn fit_props(extra: Value) -> Value {
    let mut p = json!({
        "scan": scan_id(),
        "tolerance": {"type": "number", "exclusiveMinimum": 0, "description": "Inlier distance in mm (default 0.6 % of the diagonal)"},
        "max_angle_deg": {"type": "number", "exclusiveMinimum": 0, "maximum": 90},
        "min_support": {"type": "integer", "minimum": 6},
        "kinds": {"type": "array", "items": {"enum": ["plane", "cylinder", "sphere"]}},
        "seed_rng": {"type": "integer", "minimum": 0}
    });
    if let (Some(a), Some(b)) = (p.as_object_mut(), extra.as_object()) {
        a.extend(b.clone());
    }
    p
}

fn in_segment() -> Value {
    obj("scan.segment.in", &["scan"], fit_props(json!({})))
}

fn region_schema() -> Value {
    json!({"type": "object", "required": ["id", "guess", "points", "area_mm2"], "properties": {
        "id": {"type": "integer"},
        "guess": {"enum": ["plane", "cylinder", "sphere", "cone", "free"]},
        "points": {"type": "integer"},
        "area_mm2": {"type": "number"},
        "primitive": {"type": "integer"}
    }})
}

fn out_segment() -> Value {
    out("scan.segment.out", &["regions"], json!({
        "scan": {"type": "string"},
        "regions": {"type": "array", "items": region_schema()},
        "tolerance_mm": {"type": "number"},
        "coverage": {"type": "number"}
    }))
}

fn in_fit() -> Value {
    obj("scan.fit.in", &["scan"], fit_props(json!({
        "regions": {"type": "array", "items": {"type": "integer", "minimum": 1}},
        "seed": v3(),
        "create": {"enum": ["construction", "none"]}
    })))
}

fn primitive_schema() -> Value {
    json!({"type": "object", "required": ["id", "kind", "origin", "axis", "rms_mm", "support"], "properties": {
        "id": {"type": "integer"},
        "region": {"type": "integer"},
        "kind": {"enum": ["plane", "cylinder", "sphere"]},
        "origin": v3(),
        "axis": v3(),
        "u_axis": v3(),
        "radius": {"type": "number"},
        "height": {"type": "number"},
        "outline": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}},
        "rectangle": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
        "support": {"type": "integer"},
        "rms_mm": {"type": "number"},
        "normal_sigma_deg": {"type": "number"}
    }})
}

fn out_fit() -> Value {
    out("scan.fit.out", &["primitives", "coverage"], json!({
        "scan": {"type": "string"},
        "primitives": {"type": "array", "items": primitive_schema()},
        "coverage": {"type": "number"},
        "tolerance_mm": {"type": "number"},
        "create": {"enum": ["construction", "none"]}
    }))
}

fn in_section() -> Value {
    obj("scan.section_sketch.in", &["scan", "plane"], json!({
        "scan": scan_id(),
        "plane": {"oneOf": [
            {"enum": ["XY", "XZ", "YZ"]},
            {"type": "object", "required": ["origin", "normal"], "additionalProperties": false,
             "properties": {"origin": v3(), "normal": v3()}},
            {"type": "object", "required": ["primitive"], "additionalProperties": false,
             "properties": {"primitive": {"type": "integer", "minimum": 1}}}
        ]},
        "offset": {"type": "number", "description": "Along the plane normal, mm"},
        "tolerance": {"type": "number", "exclusiveMinimum": 0, "description": "Largest distance from a cut point to its curve (default 6 sigma, at least 0.05 mm)"},
        "auto_constrain": {"type": "boolean"}
    }))
}

fn curve_schema() -> Value {
    let p2 = json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2});
    json!({"oneOf": [
        {"type": "object", "required": ["type", "start", "end"], "properties": {"type": {"const": "line"}, "start": p2, "end": p2}},
        {"type": "object", "required": ["type", "center", "radius", "start", "end", "ccw"], "properties": {"type": {"const": "arc"}, "center": p2, "radius": {"type": "number"}, "start": p2, "end": p2, "ccw": {"type": "boolean"}}},
        {"type": "object", "required": ["type", "center", "radius"], "properties": {"type": {"const": "circle"}, "center": p2, "radius": {"type": "number"}}}
    ]})
}

fn plane_schema() -> Value {
    json!({"type": "object", "required": ["origin", "normal", "u", "v"], "properties": {"origin": v3(), "normal": v3(), "u": v3(), "v": v3()}})
}

fn out_section() -> Value {
    out("scan.section_sketch.out", &["plane", "profiles", "closed"], json!({
        "scan": {"type": "string"},
        "plane": plane_schema(),
        "tolerance_mm": {"type": "number"},
        "profiles": {"type": "array", "items": {"type": "object", "required": ["closed", "curves"], "properties": {
            "closed": {"type": "boolean"},
            "area_mm2": {"type": "number"},
            "points": {"type": "integer"},
            "curves": {"type": "array", "items": curve_schema()},
            "rms_mm": {"type": "number"},
            "max_mm": {"type": "number"}
        }}},
        "closed": {"type": "boolean"},
        "rms_mm": {"type": "number"},
        "max_mm": {"type": "number"},
        "auto_constrain": {"type": "boolean"}
    }))
}

fn in_deviation() -> Value {
    obj("scan.deviation.in", &["scan"], json!({
        "scan": scan_id(),
        "primitives": {"type": "array", "items": {"type": "integer", "minimum": 1}},
        "tolerance": {"type": "number", "exclusiveMinimum": 0}
    }))
}

fn deviation_schema() -> Value {
    json!({"type": "object", "required": ["max_mm", "mean_mm", "p95_mm"], "properties": {
        "count": {"type": "integer"},
        "max_mm": {"type": "number"},
        "mean_mm": {"type": "number"},
        "p95_mm": {"type": "number"},
        "rms_mm": {"type": "number"},
        "tolerance_mm": {"type": "number"},
        "within_tolerance": {"type": "number"},
        "regions": {"type": "array"}
    }})
}

fn out_deviation() -> Value {
    let mut v = deviation_schema();
    v["$schema"] = json!(DRAFT);
    v["$id"] = json!("https://viaform.dev/schemas/scan.deviation.out.json");
    v
}

fn in_solid() -> Value {
    obj("scan.to_solid.in", &["scan", "strategy"], json!({
        "scan": scan_id(),
        "strategy": {"enum": ["primitives", "prismatic"]},
        "tolerance": {"type": "number", "exclusiveMinimum": 0},
        "min_coverage": {"type": "number", "minimum": 0, "maximum": 1}
    }))
}

fn out_solid() -> Value {
    out("scan.to_solid.out", &["strategy", "refused"], json!({
        "scan": {"type": "string"},
        "schema": {"const": solid::SOLID_SCHEMA},
        "units": {"const": "mm"},
        "strategy": {"enum": ["primitives", "prismatic"]},
        "direction": v3(),
        "primitives": {"type": "array", "items": primitive_schema()},
        "features": {"type": "array", "items": {"type": "object", "required": ["id", "type", "operation", "sketch", "distance_mm"], "properties": {
            "id": {"type": "string"},
            "type": {"const": "extrude"},
            "operation": {"enum": ["new_body", "join"]},
            "sketch": {"type": "object", "required": ["plane", "loops"], "properties": {
                "plane": plane_schema(),
                "loops": {"type": "array", "items": {"type": "object", "required": ["role", "curves"], "properties": {
                    "role": {"enum": ["outer", "hole"]},
                    "curves": {"type": "array", "items": curve_schema()}
                }}}
            }},
            "distance_mm": {"type": "number"},
            "from_mm": {"type": "number"}
        }}},
        "deviation": deviation_schema(),
        "prismatic_coverage": {"type": "number"},
        "refused": {"type": ["string", "null"]},
        "delegate": {"type": "string"},
        "warnings": {"type": "array", "items": {"type": "string"}}
    }))
}

fn in_record() -> Value {
    obj("scan.record.in", &["scan", "share"], json!({
        "scan": scan_id(),
        "share": {"type": "boolean", "description": "Consent to feed the shared model (shown to the user first)"},
        "path": {"type": "string", "description": "Target .vfscan directory (default: the package the scan came from)"}
    }))
}

fn out_record() -> Value {
    out("scan.record.out", &["record_id", "path", "fingerprint"], json!({
        "scan": {"type": "string"},
        "record_id": {"type": "string"},
        "path": {"type": "string"},
        "fingerprint": {"type": "string"},
        "shared": {"type": "boolean"},
        "shareable": {"type": ["object", "null"], "description": "Exact JSON sent to the shared model, null without consent"}
    }))
}
