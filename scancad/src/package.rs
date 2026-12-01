//! The `.vfscan` package and the `viaform.scan/1` CAD document.
//!
//! A `.vfscan` is a directory (a bundle on Apple platforms):
//!
//! ```text
//! part.vfscan/
//!   scan.json     viaform.measure/1 record, kind "scan" (the measurement itself)
//!   mesh.ply      the mesh as captured, in content.mesh_unit (or mesh.glb, mesh.obj)
//!   cad.json      viaform.scan/1, optional: capture and processing details, regions, fits,
//!                 conversion, deviation and the command log (what the shared model learns from)
//!   poses.json    viaform.scan.poses/1, optional: one camera pose and intrinsics per photo
//!   photos/       optional, the photos the poses refer to
//! ```
//!
//! The mesh file is never rewritten by a correction: `content.scale_factor` and
//! `content.alignment` say how to bring it into the design frame, so its SHA-256 stays valid.
//! Order on load: file unit to mm, `cad.frame` (Y up to Z up), scale factor, alignment.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use viaform_measure::{BlobRef, MeasureRecord, Measurement, ScanContent, Unit};

use crate::geom::{V3, Xform};
use crate::io::{self, MeshFormat};
use crate::mesh::Mesh;
use crate::ransac::{Kind, Primitive};

/// Schema of the CAD document.
pub const SCAN_SCHEMA: &str = "viaform.scan/1";
/// Schema of the poses file.
pub const POSES_SCHEMA: &str = "viaform.scan.poses/1";

/// How the file's axes map to the engine frame (+Z up, mm).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FrameMode {
    /// Keep the file axes.
    #[default]
    File,
    /// The file is Y up (ARKit, ScanKit, glTF): rotate so gravity points to -Z.
    Gravity,
}

impl FrameMode {
    /// `(x, y, z)` Y up to `(x, -z, y)` Z up.
    pub fn xform(self) -> Xform {
        match self {
            FrameMode::File => Xform::IDENTITY,
            FrameMode::Gravity => Xform::from_frame(V3::X, V3::new(0.0, 0.0, -1.0), V3::Y, V3::ZERO),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coach_tips: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames_dropped_blur: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Processing {
    /// `iphone`, `ipad`, `mac`, `cloud`.
    #[serde(rename = "where", default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voxel_mm: Option<f64>,
    /// `reduced` or `full`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photogrammetry_detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refine_rms_mm: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ObjectInfo {
    /// `<3cm`, `3-15cm`, `15-60cm`, `0.6-5m`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_class: Option<String>,
    /// `pcb`, `bracket`, `robot_link`, `hand`, `room`, `other`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surface: Vec<String>,
}

/// What a region looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guess {
    Plane,
    Cylinder,
    Sphere,
    Cone,
    Free,
}

impl From<Kind> for Guess {
    fn from(k: Kind) -> Self {
        match k {
            Kind::Plane => Guess::Plane,
            Kind::Cylinder => Guess::Cylinder,
            Kind::Sphere => Guess::Sphere,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionRec {
    pub id: u32,
    pub guess: Guess,
    pub points: usize,
    pub area_mm2: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserEdit {
    pub param: String,
    pub from: f64,
    pub to: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitRec {
    pub region: u32,
    pub primitive: Primitive,
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_edit: Option<UserEdit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviationSummary {
    pub max_mm: f64,
    pub mean_mm: f64,
    pub p95_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandLog {
    pub t_ms: u64,
    pub name: String,
    pub ok: bool,
}

/// `viaform.scan/1`: the CAD side of a scan, linked to its measure record by fingerprint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanDoc {
    pub schema: String,
    /// `sha256:` fingerprint of `scan.json` when this document was written.
    pub measure: String,
    #[serde(default)]
    pub frame: FrameMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<Capture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processing: Option<Processing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectInfo>,
    /// Photo paths inside the package.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<String>,
    /// Poses file inside the package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poses: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<RegionRec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fits: Vec<FitRec>,
    /// Last `scan.to_solid` description (`viaform.scan.solid/1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversion: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deviation: Option<DeviationSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CommandLog>,
}

impl ScanDoc {
    pub fn new(measure_fingerprint: &str, frame: FrameMode) -> Self {
        ScanDoc {
            schema: SCAN_SCHEMA.into(),
            measure: measure_fingerprint.into(),
            frame,
            capture: None,
            processing: None,
            object: None,
            photos: Vec::new(),
            poses: None,
            regions: Vec::new(),
            fits: Vec::new(),
            conversion: None,
            deviation: None,
            commands: Vec::new(),
        }
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("cad.json: {e}"))?;
        match v.get("schema").and_then(Value::as_str) {
            Some(SCAN_SCHEMA) => {}
            Some(s) if s.starts_with("viaform.scan/") => {
                return Err(format!("cad.json uses `{s}`, newer than this build ({SCAN_SCHEMA}); update ViaForm"));
            }
            other => return Err(format!("cad.json: schema is {other:?}, expected \"{SCAN_SCHEMA}\"")),
        }
        serde_json::from_value(v).map_err(|e| format!("cad.json: {e}"))
    }

    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).unwrap_or_default();
        s.push('\n');
        s
    }
}

/// Pinhole intrinsics in pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intrinsics {
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub width: u32,
    pub height: u32,
}

/// One photo pose: camera to world, row-major 4x4, translation in the mesh unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub image: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t_s: Option<f64>,
    pub camera_to_world: [f64; 16],
    pub intrinsics: Intrinsics,
}

/// `viaform.scan.poses/1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Poses {
    pub schema: String,
    pub frames: Vec<Pose>,
}

/// A package read from disk.
#[derive(Debug, Clone)]
pub struct ScanPackage {
    pub dir: PathBuf,
    pub record: MeasureRecord,
    pub doc: Option<ScanDoc>,
    pub poses: Option<Poses>,
    /// Mesh as in the file, in `content.mesh_unit`.
    pub raw_mesh: Mesh,
    pub mesh_bytes: Vec<u8>,
    pub mesh_format: MeshFormat,
    /// Non fatal remarks (the CAD document was written for another version of the record).
    pub warnings: Vec<String>,
}

impl ScanPackage {
    pub fn content(&self) -> &ScanContent {
        match &self.record.measurement {
            Measurement::Scan(c) => c,
            _ => unreachable!("read_package only accepts scan records"),
        }
    }
}

pub fn sha256_tagged(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    let mut s = String::from("sha256:");
    for b in d {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// True for a `.vfscan` directory or any directory holding a `scan.json`.
pub fn is_package(path: &Path) -> bool {
    path.is_dir() && (path.extension().is_some_and(|e| e == "vfscan") || path.join("scan.json").is_file())
}

/// Read and check a package: the record must validate, be of kind `scan`, and its mesh must
/// match the declared hash and size.
pub fn read_package(dir: &Path) -> Result<ScanPackage, String> {
    let rec_path = dir.join("scan.json");
    let text = fs::read_to_string(&rec_path).map_err(|e| format!("cannot read `{}`: {e}", rec_path.display()))?;
    let record = MeasureRecord::from_json(&text).map_err(|e| format!("scan.json: {e}"))?;
    record.validate().map_err(|e| format!("scan.json: {e}"))?;
    let Measurement::Scan(content) = &record.measurement else {
        return Err(format!("scan.json is a `{}` record, expected `scan`", record.kind()));
    };
    let rel = content.mesh.uri.rsplit('/').next().unwrap_or(&content.mesh.uri);
    let mesh_path = dir.join(rel);
    let format = MeshFormat::from_path(&mesh_path)
        .ok_or_else(|| format!("mesh `{}` is not .ply, .glb or .obj", content.mesh.uri))?;
    let mesh_bytes = fs::read(&mesh_path).map_err(|e| format!("cannot read mesh `{}`: {e}", mesh_path.display()))?;
    if let Some(h) = &content.mesh.sha256 {
        let got = sha256_tagged(&mesh_bytes);
        if &got != h {
            return Err(format!("mesh `{rel}` does not match scan.json (sha256 {got}, expected {h})"));
        }
    }
    if let Some(n) = content.mesh.bytes
        && n != mesh_bytes.len() as u64
    {
        return Err(format!("mesh `{rel}` has {} bytes, scan.json says {n}", mesh_bytes.len()));
    }
    let raw_mesh = io::parse_mesh(&mesh_bytes, format).map_err(|e| format!("mesh `{rel}`: {e}"))?;
    raw_mesh.check().map_err(|e| format!("mesh `{rel}`: {e}"))?;
    let mut warnings = Vec::new();
    let doc = match fs::read_to_string(dir.join("cad.json")) {
        Ok(t) => {
            let d = ScanDoc::from_json(&t)?;
            if d.measure != record.fingerprint() {
                warnings.push("cad.json was written for another version of scan.json (fingerprint differs)".into());
            }
            Some(d)
        }
        Err(_) => None,
    };
    let poses_name = doc.as_ref().and_then(|d| d.poses.clone()).unwrap_or_else(|| "poses.json".into());
    let poses = match fs::read_to_string(dir.join(&poses_name)) {
        Ok(t) => {
            let p: Poses = serde_json::from_str(&t).map_err(|e| format!("{poses_name}: {e}"))?;
            if p.schema != POSES_SCHEMA {
                return Err(format!("{poses_name}: schema is `{}`, expected `{POSES_SCHEMA}`", p.schema));
            }
            for (i, f) in p.frames.iter().enumerate() {
                if !dir.join(&f.image).is_file() {
                    warnings.push(format!("{poses_name}: frames[{i}] image `{}` is missing", f.image));
                }
            }
            Some(p)
        }
        Err(_) => None,
    };
    Ok(ScanPackage { dir: dir.to_path_buf(), record, doc, poses, raw_mesh, mesh_bytes, mesh_format: format, warnings })
}

/// Write a package. Sets `content.mesh` (uri, media type, SHA-256, size) from the bytes, writes
/// the record, then the CAD document with the record's fingerprint. Photos are copied into
/// `photos/` when given.
pub fn write_package(
    dir: &Path,
    record: &mut MeasureRecord,
    mesh_bytes: &[u8],
    format: MeshFormat,
    doc: Option<&mut ScanDoc>,
    poses: Option<&Poses>,
    photos: &[PathBuf],
) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("cannot create `{}`: {e}", dir.display()))?;
    let name = format!("mesh.{}", format.extension());
    let Measurement::Scan(content) = &mut record.measurement else {
        return Err("only scan records go in a .vfscan".into());
    };
    content.mesh = BlobRef {
        uri: name.clone(),
        media_type: format.media_type().into(),
        sha256: Some(sha256_tagged(mesh_bytes)),
        bytes: Some(mesh_bytes.len() as u64),
    };
    record.validate().map_err(|e| format!("scan record does not validate: {e}"))?;
    // Keep exactly what a reader will see, so the fingerprint in cad.json matches on reload.
    *record = MeasureRecord::from_json(&record.to_json()).map_err(|e| format!("scan record: {e}"))?;
    let write = |p: PathBuf, b: &[u8]| fs::write(&p, b).map_err(|e| format!("cannot write `{}`: {e}", p.display()));
    write(dir.join(&name), mesh_bytes)?;
    write(dir.join("scan.json"), record.to_json().as_bytes())?;
    if let Some(p) = poses {
        write(dir.join("poses.json"), serde_json::to_string_pretty(p).unwrap_or_default().as_bytes())?;
    }
    let mut copied = Vec::new();
    if !photos.is_empty() {
        fs::create_dir_all(dir.join("photos")).map_err(|e| e.to_string())?;
        for ph in photos {
            let fname = ph.file_name().ok_or("photo path has no file name")?;
            let to = dir.join("photos").join(fname);
            fs::copy(ph, &to).map_err(|e| format!("cannot copy `{}`: {e}", ph.display()))?;
            copied.push(format!("photos/{}", fname.to_string_lossy()));
        }
    }
    if let Some(d) = doc {
        d.measure = record.fingerprint();
        if poses.is_some() {
            d.poses = Some("poses.json".into());
        }
        if !copied.is_empty() {
            d.photos = copied;
        }
        write(dir.join("cad.json"), d.to_json().as_bytes())?;
    }
    Ok(())
}

/// Millimetres per file unit.
pub fn mm_per_unit(unit: Unit) -> Result<f64, String> {
    unit.convert(1.0, Unit::Millimetre).map_err(|e| format!("mesh unit: {e}"))
}

/// Current UTC time as RFC 3339 (no external clock crate).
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
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem / 60) % 60, rem % 60)
}

/// A UUID-shaped id derived from content (stable for the same input).
pub fn content_id(seed: &[u8]) -> String {
    let h = sha256_tagged(seed);
    let x = &h[7..39];
    format!("{}-{}-4{}-a{}-{}", &x[0..8], &x[8..12], &x[13..16], &x[17..20], &x[20..32])
}

/// JSON Schema (2020-12) of `cad.json` (`viaform.scan/1`).
pub fn scan_doc_schema() -> Value {
    let num = serde_json::json!({"type": "number"});
    let v3 = serde_json::json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3});
    serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://viaform.dev/schemas/viaform.scan-1.json",
        "title": "viaform.scan/1: CAD side of a .vfscan package",
        "type": "object",
        "required": ["schema", "measure"],
        "additionalProperties": false,
        "properties": {
            "schema": {"const": SCAN_SCHEMA},
            "measure": {"type": "string", "description": "sha256: fingerprint of scan.json (viaform.measure/1)"},
            "frame": {"enum": ["file", "gravity"]},
            "capture": {"type": "object", "additionalProperties": false, "properties": {
                "duration_s": num, "keyframes": {"type": "integer"}, "images": {"type": "integer"},
                "coach_tips": {"type": "array", "items": {"type": "string"}},
                "frames_dropped_blur": {"type": "integer"}, "thermal_state": {"type": "string"}}},
            "processing": {"type": "object", "additionalProperties": false, "properties": {
                "where": {"enum": ["iphone", "ipad", "mac", "cloud"]}, "preset": {"type": "string"}, "voxel_mm": num,
                "photogrammetry_detail": {"enum": ["reduced", "full"]}, "refine_rms_mm": num}},
            "object": {"type": "object", "additionalProperties": false, "properties": {
                "size_class": {"type": "string"}, "category": {"type": "string"},
                "surface": {"type": "array", "items": {"type": "string"}}}},
            "photos": {"type": "array", "items": {"type": "string"}},
            "poses": {"type": "string"},
            "regions": {"type": "array", "items": {"type": "object", "required": ["id", "guess", "points", "area_mm2"],
                "additionalProperties": false, "properties": {"id": {"type": "integer"},
                "guess": {"enum": ["plane", "cylinder", "sphere", "cone", "free"]},
                "points": {"type": "integer"}, "area_mm2": num}}},
            "fits": {"type": "array", "items": {"type": "object", "required": ["region", "primitive", "accepted"],
                "additionalProperties": false, "properties": {"region": {"type": "integer"},
                "primitive": {"type": "object", "required": ["id", "kind", "origin", "axis", "support", "rms_mm"], "properties": {
                    "id": {"type": "integer"}, "kind": {"enum": ["plane", "cylinder", "sphere"]},
                    "origin": v3, "axis": v3, "u_axis": v3, "radius": num, "height": num, "support": {"type": "integer"}, "rms_mm": num}},
                "accepted": {"type": "boolean"},
                "user_edit": {"type": "object", "required": ["param", "from", "to"], "properties": {
                    "param": {"type": "string"}, "from": num, "to": num, "reason": {"type": "string"}}}}}},
            "conversion": {"type": "object", "description": "viaform.scan.solid/1 from scan.to_solid"},
            "deviation": {"type": "object", "required": ["max_mm", "mean_mm", "p95_mm"], "additionalProperties": false,
                "properties": {"max_mm": num, "mean_mm": num, "p95_mm": num}},
            "commands": {"type": "array", "items": {"type": "object", "required": ["t_ms", "name", "ok"], "additionalProperties": false,
                "properties": {"t_ms": {"type": "integer"}, "name": {"type": "string"}, "ok": {"type": "boolean"}}}}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_and_ids_have_the_right_shape() {
        let t = now_utc();
        assert_eq!(t.len(), 20);
        assert!(t.ends_with('Z') && &t[4..5] == "-");
        let id = content_id(b"x");
        assert_eq!(id.len(), 36);
        assert_eq!(id, content_id(b"x"));
    }

    #[test]
    fn gravity_frame_maps_y_up_to_z_up() {
        let p = FrameMode::Gravity.xform().point(V3::new(1.0, 2.0, 3.0));
        assert!((p.x - 1.0).abs() < 1e-12 && (p.y + 3.0).abs() < 1e-12 && (p.z - 2.0).abs() < 1e-12);
    }
}
