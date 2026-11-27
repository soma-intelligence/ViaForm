//! A scan loaded in the engine, and the operations of steps E1 to E3: insert, scale, align,
//! segment and fit. Every length is in mm.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use viaform_measure::{
    AlignMode, Alignment, BlobRef, Component, Consent, Evaluation, Instrument, InstrumentKind, MeasureRecord, Measured,
    Measurement, Producer, ScaleReference, ScaleSource, ScanContent, ScanMethod, Uncertainty, Unit,
};

use crate::geom::{V3, Xform, pca};
use crate::io::{self, MeshFormat};
use crate::mesh::{Bounds, Mesh, Sample};
use crate::package::{self, FrameMode, Guess, RegionRec, ScanDoc};
use crate::ransac::{self, FitResult, Kind, Primitive};

/// Notice version written in records created by this crate.
pub const NOTICE_VERSION: &str = "2026-11-27";
/// Surface samples used for segmentation, fitting and deviation.
pub const SAMPLES: usize = 60_000;

/// The reference mesh handed to the engine: millimetres, engine frame (+Z up).
#[derive(Debug, Clone, Serialize)]
pub struct ReferenceMesh {
    pub name: String,
    pub units: &'static str,
    pub vertices: usize,
    pub triangles: usize,
    #[serde(skip)]
    pub mesh: Mesh,
    pub bbox_mm: [f64; 3],
    pub bbox_min: V3,
    pub method: ScanMethod,
    pub scale_verified: bool,
    pub sigma_mm: f64,
    /// True when the mesh is a point cloud (no triangles).
    pub cloud: bool,
}

/// Region found by `scan.segment`: the inliers of one primitive, or what is left (`free`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Region {
    pub id: u32,
    pub guess: Guess,
    /// Surface samples in the region.
    pub points: usize,
    pub area_mm2: f64,
    /// Primitive id for a fitted region.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primitive: Option<u32>,
    #[serde(skip)]
    pub samples: Vec<usize>,
}

/// Segmentation of the current mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct Segmentation {
    pub fit: FitResult,
    pub regions: Vec<Region>,
    /// Region of each triangle (0 = free).
    pub triangle_region: Vec<u32>,
    pub options: ransac::Options,
}

/// A scan in the session.
#[derive(Debug, Clone)]
pub struct Scan {
    pub id: String,
    pub name: String,
    pub source: PathBuf,
    /// Package directory when the scan came from (or was saved to) a `.vfscan`.
    pub package: Option<PathBuf>,
    pub record: MeasureRecord,
    pub doc: ScanDoc,
    /// Mesh in mm in the current frame.
    pub mesh: Mesh,
    pub raw_bytes: Vec<u8>,
    pub raw_format: MeshFormat,
    pub sigma_mm: f64,
    pub samples: Vec<Sample>,
    pub segmentation: Option<Segmentation>,
    pub warnings: Vec<String>,
}

/// Options of [`insert`].
#[derive(Debug, Clone, Default)]
pub struct InsertOptions {
    /// Unit of a bare mesh file (default mm). Ignored for a `.vfscan` (the record says).
    pub units: Option<Unit>,
    /// Frame of the file. Default: the package's `cad.json`, else `file`.
    pub frame: Option<FrameMode>,
    pub name: Option<String>,
}

impl Scan {
    pub fn content(&self) -> &ScanContent {
        match &self.record.measurement {
            Measurement::Scan(c) => c,
            _ => unreachable!("scans always hold a scan record"),
        }
    }

    fn content_mut(&mut self) -> &mut ScanContent {
        match &mut self.record.measurement {
            Measurement::Scan(c) => c,
            _ => unreachable!("scans always hold a scan record"),
        }
    }

    pub fn bounds(&self) -> Bounds {
        self.mesh.bounds()
    }

    pub fn reference(&self) -> ReferenceMesh {
        let b = self.bounds();
        let s = b.size();
        ReferenceMesh {
            name: self.name.clone(),
            units: "mm",
            vertices: self.mesh.positions.len(),
            triangles: self.mesh.triangles.len(),
            mesh: self.mesh.clone(),
            bbox_mm: [s.x, s.y, s.z],
            bbox_min: b.min,
            method: self.content().method,
            scale_verified: !self.content().scale_references.is_empty(),
            sigma_mm: self.sigma_mm,
            cloud: self.mesh.triangles.is_empty(),
        }
    }

    /// Apply a similarity to everything derived from the mesh (samples, primitives).
    fn apply(&mut self, x: &Xform) {
        self.mesh.transform(x);
        for s in &mut self.samples {
            s.p = x.point(s.p);
            s.n = x.dir(s.n);
        }
        if let Some(seg) = &mut self.segmentation {
            for p in &mut seg.fit.primitives {
                p.transform(x);
            }
            for s in &mut seg.fit.points {
                s.p = x.point(s.p);
                s.n = x.dir(s.n);
            }
            let k = x.scale_factor();
            seg.fit.tolerance_mm *= k;
            for r in &mut seg.regions {
                r.area_mm2 *= k * k;
            }
        }
        let k = x.scale_factor();
        self.sigma_mm *= k;
        let b = self.bounds().size();
        self.content_mut().bbox_mm = [b.x.max(1e-9), b.y.max(1e-9), b.z.max(1e-9)];
    }

    pub fn primitive(&self, id: u32) -> Result<&Primitive, String> {
        self.segmentation
            .as_ref()
            .and_then(|s| s.fit.primitives.iter().find(|p| p.id == id))
            .ok_or_else(|| format!("no primitive {id} on scan `{}` (run scan.fit first)", self.id))
    }

    /// Write the CAD document's regions and fits from the segmentation.
    pub fn sync_doc(&mut self) {
        if let Some(seg) = &self.segmentation {
            self.doc.regions = seg
                .regions
                .iter()
                .map(|r| RegionRec { id: r.id, guess: r.guess, points: r.points, area_mm2: r.area_mm2 })
                .collect();
            let accepted: Vec<u32> = self.doc.fits.iter().filter(|f| f.accepted).map(|f| f.primitive.id).collect();
            self.doc.fits = seg
                .regions
                .iter()
                .filter_map(|r| {
                    let pid = r.primitive?;
                    let p = seg.fit.primitives.iter().find(|p| p.id == pid)?;
                    Some(package::FitRec {
                        region: r.id,
                        primitive: p.clone(),
                        accepted: accepted.contains(&pid),
                        user_edit: None,
                    })
                })
                .collect();
        }
    }
}

/// `scan.insert` as a function: read a `.vfscan`, `.ply`, `.glb` or `.obj` and return the scan,
/// whose [`Scan::reference`] is the mesh ready for the engine.
pub fn insert(path: &Path, id: &str, opt: &InsertOptions) -> Result<Scan, String> {
    let (record, doc, raw, bytes, format, warnings, package_dir) = if package::is_package(path) {
        let pkg = package::read_package(path)?;
        let frame = opt.frame.or(pkg.doc.as_ref().map(|d| d.frame)).unwrap_or_default();
        let fp = pkg.record.fingerprint();
        let mut doc = pkg.doc.clone().unwrap_or_else(|| ScanDoc::new(&fp, frame));
        doc.frame = frame;
        (pkg.record, doc, pkg.raw_mesh, pkg.mesh_bytes, pkg.mesh_format, pkg.warnings, Some(pkg.dir))
    } else {
        let format = MeshFormat::from_path(path)
            .ok_or_else(|| format!("`{}`: expected a .vfscan package or a .ply, .glb or .obj mesh", path.display()))?;
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
        let raw = io::parse_mesh(&bytes, format).map_err(|e| format!("`{}`: {e}", path.display()))?;
        raw.check().map_err(|e| format!("`{}`: {e}", path.display()))?;
        let unit = opt.units.unwrap_or(Unit::Millimetre);
        let record = import_record(path, &bytes, format, unit, &raw)?;
        let frame = opt.frame.unwrap_or_default();
        let doc = ScanDoc::new(&record.fingerprint(), frame);
        (record, doc, raw, bytes, format, Vec::new(), None)
    };
    let Measurement::Scan(content) = &record.measurement else {
        return Err("not a scan record".into());
    };
    // File unit to mm, frame, scale factor, alignment.
    let mut mesh = raw;
    let k = package::mm_per_unit(content.mesh_unit)?;
    let mut x = doc.frame.xform().after(&Xform::scale(k));
    if let Some(f) = content.scale_factor {
        x = Xform::scale(f).after(&x);
    }
    if let Some(a) = &content.alignment {
        x = Xform { m: a.transform }.after(&x);
    }
    mesh.transform(&x);
    if mesh.normals.is_none() && !mesh.triangles.is_empty() {
        mesh.compute_normals();
    }
    let sigma_mm = match &content.surface_sigma {
        Some(s) => s.to(Unit::Millimetre).map(|m| m.value).unwrap_or(0.0),
        None => estimate_sigma(&mesh),
    };
    let name = opt.name.clone().unwrap_or_else(|| {
        path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Scan".into())
    });
    let samples = mesh.sample_surface(SAMPLES, 7);
    let mut scan = Scan {
        id: id.to_string(),
        name,
        source: path.to_path_buf(),
        package: package_dir,
        record,
        doc,
        mesh,
        raw_bytes: bytes,
        raw_format: format,
        sigma_mm,
        samples,
        segmentation: None,
        warnings,
    };
    let b = scan.bounds().size();
    scan.content_mut().bbox_mm = [b.x.max(1e-9), b.y.max(1e-9), b.z.max(1e-9)];
    Ok(scan)
}

/// A scan record for a bare mesh file.
pub fn import_record(path: &Path, bytes: &[u8], format: MeshFormat, unit: Unit, raw: &Mesh) -> Result<MeasureRecord, String> {
    let k = package::mm_per_unit(unit)?;
    let s = raw.bounds().size() * k;
    let content = ScanContent {
        method: ScanMethod::External,
        instrument: "import".into(),
        mesh: BlobRef {
            uri: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "mesh".into()),
            media_type: format.media_type().into(),
            sha256: Some(package::sha256_tagged(bytes)),
            bytes: Some(bytes.len() as u64),
        },
        mesh_unit: unit,
        bbox_mm: [s.x.max(1e-9), s.y.max(1e-9), s.z.max(1e-9)],
        coverage: None,
        surface_sigma: None,
        scale_references: Vec::new(),
        scale_factor: None,
        alignment: None,
    };
    let mut rec = MeasureRecord::new(
        &package::content_id(bytes),
        &package::now_utc(),
        producer(),
        Consent::local_only(NOTICE_VERSION),
        Measurement::Scan(content),
    );
    rec.instruments.push(Instrument {
        id: "import".into(),
        kind: InstrumentKind::ExternalImport,
        model: Some(format!("{} file", format.extension())),
        serial: None,
        firmware: None,
        host: None,
        resolution: None,
        calibration: None,
        settings: BTreeMap::new(),
    });
    Ok(rec)
}

pub fn producer() -> Producer {
    Producer {
        app: "viaform".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        engine: Some(format!("viaform-scancad@{}", env!("CARGO_PKG_VERSION"))),
    }
}

/// Surface noise estimate: median over the mesh of the residual of a local plane fit (smallest
/// principal deviation of the neighbours within three median edges whose normals agree within
/// 30 degrees, so edges and corners do not count as noise). Unbiased for the neighbour count.
pub fn estimate_sigma(mesh: &Mesh) -> f64 {
    let n = mesh.positions.len();
    if n < 20 {
        return 0.0;
    }
    let normals = match &mesh.normals {
        Some(ns) => ns.clone(),
        None => {
            let mut m = mesh.clone();
            m.compute_normals();
            m.normals.unwrap_or_default()
        }
    };
    let edge = mesh.median_edge();
    let r = if edge > 0.0 { edge * 3.0 } else { mesh.bounds().diagonal() / 50.0 };
    if r <= 0.0 || normals.len() != n {
        return 0.0;
    }
    let mut grid: std::collections::HashMap<(i64, i64, i64), Vec<u32>> = std::collections::HashMap::new();
    let key = |p: V3| ((p.x / r).floor() as i64, (p.y / r).floor() as i64, (p.z / r).floor() as i64);
    for (i, &p) in mesh.positions.iter().enumerate() {
        grid.entry(key(p)).or_default().push(i as u32);
    }
    let cos30 = 30f64.to_radians().cos();
    let step = (n / 2000).max(1);
    let mut res = Vec::new();
    for i in (0..n).step_by(step) {
        let (p, ni) = (mesh.positions[i], normals[i]);
        if ni.norm() < 0.5 {
            continue;
        }
        let (kx, ky, kz) = key(p);
        let mut nb = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(v) = grid.get(&(kx + dx, ky + dy, kz + dz)) {
                        nb.extend(
                            v.iter()
                                .map(|&j| j as usize)
                                .filter(|&j| mesh.positions[j].dist(p) <= r && normals[j].dot(ni) > cos30)
                                .map(|j| mesh.positions[j]),
                        );
                    }
                }
            }
        }
        if nb.len() >= 8 {
            let k = nb.len() as f64;
            // Variance along the normal, corrected for the three fitted parameters.
            res.push((pca(&nb).2[2].max(0.0) * k / (k - 3.0)).sqrt());
        }
    }
    if res.is_empty() {
        return 0.0;
    }
    let mid = res.len() / 2;
    res.select_nth_unstable_by(mid, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    res[mid]
}

// ---------------------------------------------------------------- scale (E2)

/// Read a length: a number (mm), `"42.30 mm"`, `"1.665 in"`, `"4.23cm"`.
pub fn parse_length(s: &str) -> Result<f64, String> {
    let t = s.trim();
    let split = t
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let v: f64 = num.trim().replace(',', ".").parse().map_err(|_| format!("`{s}` is not a length"))?;
    let unit = unit.trim();
    if unit.is_empty() {
        return Ok(v);
    }
    let u: Unit = unit.parse().map_err(|_| format!("`{unit}` is not a unit"))?;
    u.convert(v, Unit::Millimetre).map_err(|e| format!("`{s}`: {e}"))
}

/// What is measured on the scan for a reference length.
#[derive(Debug, Clone, PartialEq)]
pub enum ScaleTarget {
    /// Two picked surface points.
    Points(V3, V3),
    /// Diameter of a cylinder or sphere primitive.
    Diameter(u32),
    /// Distance between two parallel plane primitives.
    PlanePair(u32, u32),
}

#[derive(Debug, Clone, Serialize)]
pub struct ScaleResult {
    pub factor: f64,
    /// Standard uncertainty of the factor.
    pub factor_u: f64,
    /// Relative standard uncertainty `u(f)/f`.
    pub relative_u: f64,
    pub before_mm: f64,
    pub before_u_mm: f64,
    pub after_mm: f64,
    pub after_u_mm: f64,
    /// Standard uncertainty of any 100 mm length on the scaled scan (scale term and surface
    /// noise of its two end points).
    pub u_per_100mm: f64,
    /// Product of every scale correction applied so far.
    pub total_factor: f64,
}

/// `scan.scale`: impose a reference length. `reference_u_mm` is the standard uncertainty of the
/// reference (caliper, probe). Scales the scan about the origin and records a
/// [`ScaleReference`] in the measure record.
pub fn scale(
    scan: &mut Scan,
    target: &ScaleTarget,
    reference_mm: f64,
    reference_u_mm: f64,
    source: ScaleSource,
    instrument: Option<String>,
) -> Result<ScaleResult, String> {
    if !(reference_mm > 0.0 && reference_mm.is_finite()) {
        return Err("measured length must be positive".into());
    }
    let (before, before_u) = match target {
        ScaleTarget::Points(a, b) => {
            let l = a.dist(*b);
            // Each picked point carries the surface noise.
            (l, (2.0f64).sqrt() * scan.sigma_mm.max(1e-6))
        }
        ScaleTarget::Diameter(id) => {
            let p = scan.primitive(*id)?;
            if p.kind == Kind::Plane {
                return Err(format!("primitive {id} is a plane; a diameter needs a cylinder or a sphere"));
            }
            (2.0 * p.radius, 2.0 * p.rms_mm / (p.support.max(1) as f64).sqrt())
        }
        ScaleTarget::PlanePair(a, b) => {
            let (pa, pb) = (scan.primitive(*a)?, scan.primitive(*b)?);
            if pa.kind != Kind::Plane || pb.kind != Kind::Plane {
                return Err("a plane pair needs two plane primitives".into());
            }
            let ang = pa.axis.line_angle_deg(pb.axis);
            if ang > 2.0 {
                return Err(format!("planes {a} and {b} are {ang:.1} degrees apart, not parallel"));
            }
            let d = ((pb.origin - pa.origin).dot(pa.axis).abs() + (pa.origin - pb.origin).dot(pb.axis).abs()) / 2.0;
            let u = (pa.rms_mm.powi(2) / pa.support.max(1) as f64 + pb.rms_mm.powi(2) / pb.support.max(1) as f64).sqrt();
            (d, u)
        }
    };
    if before <= 1e-9 {
        return Err("the length measured on the scan is zero".into());
    }
    let f = reference_mm / before;
    let rel = ((reference_u_mm / reference_mm).powi(2) + (before_u / before).powi(2)).sqrt();
    let reference = Measured {
        value: reference_mm,
        unit: Unit::Millimetre,
        uncertainty: Some(Uncertainty::type_b(reference_u_mm.max(1e-9), 2.0)),
    };
    let scan_value = Measured {
        value: before,
        unit: Unit::Millimetre,
        uncertainty: Some(Uncertainty::combine(
            vec![Component {
                source: match target {
                    ScaleTarget::Points(..) => "placement".into(),
                    _ => "fit".into(),
                },
                evaluation: match target {
                    ScaleTarget::Points(..) => Evaluation::B,
                    _ => Evaluation::A,
                },
                standard: before_u.max(1e-9),
            }],
            2.0,
        )),
    };
    scan.apply(&Xform::scale(f));
    let c = scan.content_mut();
    c.scale_references.push(ScaleReference { source, reference, scan_value, instrument });
    let total = c.scale_factor.unwrap_or(1.0) * f;
    c.scale_factor = Some(total);
    if let Some(s) = &mut c.surface_sigma {
        s.value *= f;
    }
    if let Some(a) = &mut c.alignment {
        // Keep alignment after scale: translation scales with the part.
        for i in [3, 7, 11] {
            a.transform[i] *= f;
        }
    }
    let sigma = scan.sigma_mm;
    Ok(ScaleResult {
        factor: f,
        factor_u: f * rel,
        relative_u: rel,
        before_mm: before,
        before_u_mm: before_u,
        after_mm: before * f,
        after_u_mm: before * f * rel,
        u_per_100mm: ((100.0 * rel).powi(2) + 2.0 * sigma * sigma).sqrt(),
        total_factor: total,
    })
}

// ---------------------------------------------------------------- align (E2)

/// Alignment target.
#[derive(Debug, Clone, PartialEq)]
pub enum AlignTarget {
    /// The plane the part rests on goes to Z = 0, part above, X along its long side. With
    /// `up`, only planes facing down (against `up`, within 30 degrees) are candidates.
    Floor { up: Option<V3> },
    /// Principal axes of the surface: largest spread along X, centroid at the origin.
    Principal,
    /// A chosen plane primitive: its outward normal to -Z (`down`) or +Z.
    Face { id: u32, down: bool },
    /// Two or three plane primitives as datums A, B, C: A's outward normal to -Z, B's to -X,
    /// C's to -Y; the origin is their common point.
    Planes(Vec<u32>),
}

#[derive(Debug, Clone, Serialize)]
pub struct AlignResult {
    /// Row-major 4x4 of this alignment step.
    pub matrix: [f64; 16],
    /// Row-major 4x4 from the file frame (mm) to the current frame.
    pub total: [f64; 16],
    pub rms_mm: f64,
    /// Plane primitives used.
    pub used: Vec<u32>,
}

fn plane_frame_for(p: &Primitive, down: bool) -> (V3, V3, V3, V3) {
    let z = if down { -p.axis } else { p.axis };
    // X along the long side of the outline rectangle.
    let mut x = p.u_axis;
    if let Some(r) = p.rectangle
        && r[1] > r[0]
    {
        x = p.v_axis();
    }
    let x = (x - z * x.dot(z)).normalized();
    let y = z.cross(x);
    (x, y, z, p.origin)
}

/// `scan.align`.
pub fn align(scan: &mut Scan, target: &AlignTarget) -> Result<AlignResult, String> {
    let (x, y, z, origin, rms, used, mode) = match target {
        AlignTarget::Principal => {
            let pts: Vec<V3> = scan.samples.iter().map(|s| s.p).collect();
            if pts.len() < 3 {
                return Err("not enough surface for principal axes".into());
            }
            let (c, axes, _) = pca(&pts);
            let skew = |a: V3| pts.iter().map(|p| (*p - c).dot(a).powi(3)).sum::<f64>();
            let mut ax = axes[0];
            if skew(ax) < 0.0 {
                ax = -ax;
            }
            let mut ay = axes[1];
            if skew(ay) < 0.0 {
                ay = -ay;
            }
            let az = ax.cross(ay);
            (ax, ay, az, c, 0.0, Vec::new(), AlignMode::BestFit)
        }
        AlignTarget::Floor { up } => {
            let seg = scan.segmentation.as_ref().ok_or("scan.align floor needs fitted primitives (run scan.fit first)")?;
            let tol = seg.fit.tolerance_mm;
            let pts = &scan.samples;
            let mut best: Option<&Primitive> = None;
            for p in seg.fit.primitives.iter().filter(|p| p.kind == Kind::Plane) {
                if let Some(u) = up
                    && p.axis.dot(-u.normalized()) < 30f64.to_radians().cos()
                {
                    continue;
                }
                // A resting plane has the part on its inner side.
                let outside = pts.iter().filter(|s| (s.p - p.origin).dot(p.axis) > 3.0 * tol).count();
                if (outside as f64) > 0.01 * pts.len() as f64 {
                    continue;
                }
                if best.is_none_or(|b| p.area_mm2() > b.area_mm2()) {
                    best = Some(p);
                }
            }
            let p = best.ok_or("no plane the part can rest on")?;
            let (x, y, z, o) = plane_frame_for(p, true);
            let mode = if up.is_some() { AlignMode::GravityFloor } else { AlignMode::Planes };
            (x, y, z, o, p.rms_mm, vec![p.id], mode)
        }
        AlignTarget::Face { id, down } => {
            let p = scan.primitive(*id)?;
            if p.kind != Kind::Plane {
                return Err(format!("primitive {id} is not a plane"));
            }
            let (x, y, z, o) = plane_frame_for(p, *down);
            (x, y, z, o, p.rms_mm, vec![*id], AlignMode::Planes)
        }
        AlignTarget::Planes(ids) => {
            if ids.len() < 2 || ids.len() > 3 {
                return Err("planes mode needs two or three plane primitives".into());
            }
            let ps: Vec<&Primitive> = ids.iter().map(|&i| scan.primitive(i)).collect::<Result<_, _>>()?;
            if ps.iter().any(|p| p.kind != Kind::Plane) {
                return Err("planes mode needs plane primitives".into());
            }
            let z = -ps[0].axis;
            let xb = -ps[1].axis;
            let x = (xb - z * xb.dot(z)).normalized();
            if x.norm() < 0.5 || ps[0].axis.line_angle_deg(ps[1].axis) < 20.0 {
                return Err("datums A and B are nearly parallel".into());
            }
            let y = z.cross(x);
            // Common point: solve n_i . o = n_i . origin_i for the planes given; the third
            // condition (two datums) puts the origin at the centroid's Y.
            let mut rows = vec![(ps[0].axis, ps[0].axis.dot(ps[0].origin)), (ps[1].axis, ps[1].axis.dot(ps[1].origin))];
            if let Some(p) = ps.get(2) {
                rows.push((p.axis, p.axis.dot(p.origin)));
            } else {
                let c = scan.samples.iter().fold(V3::ZERO, |a, s| a + s.p) / scan.samples.len().max(1) as f64;
                rows.push((y, y.dot(c)));
            }
            let a: Vec<f64> = rows.iter().flat_map(|(n, _)| [n.x, n.y, n.z]).collect();
            let b: Vec<f64> = rows.iter().map(|(_, d)| *d).collect();
            let o = crate::geom::solve(&a, &b, 3).ok_or("datum planes do not meet in one point")?;
            let rms = (ps.iter().map(|p| p.rms_mm * p.rms_mm).sum::<f64>() / ps.len() as f64).sqrt();
            (x, y, z, V3::new(o[0], o[1], o[2]), rms, ids.clone(), AlignMode::Planes)
        }
    };
    let step = Xform::from_frame(x, y, z, origin);
    scan.apply(&step);
    let c = scan.content_mut();
    let previous = c.alignment.as_ref().map(|a| Xform { m: a.transform }).unwrap_or_default();
    let total = step.after(&previous);
    c.alignment = Some(Alignment {
        mode,
        transform: total.m,
        rms: Measured::exact(rms, Unit::Millimetre),
        datums: used.iter().map(|i| format!("scan:primitive:{i}")).collect(),
        allow_scale: false,
    });
    Ok(AlignResult { matrix: step.m, total: total.m, rms_mm: rms, used })
}

// ---------------------------------------------------------------- segment and fit (E3)

/// `scan.segment`: RANSAC regions over the surface samples. Region ids follow detection order
/// (largest shapes first) and are stable for the same scan and options; region 0 is `free`.
pub fn segment(scan: &mut Scan, opt: ransac::Options) -> Result<&Segmentation, String> {
    let fit = ransac::fit(&scan.samples, &opt)?;
    let mut regions: Vec<Region> = fit
        .primitives
        .iter()
        .zip(&fit.inliers)
        .map(|(p, inl)| Region {
            id: p.id,
            guess: p.kind.into(),
            points: inl.len(),
            area_mm2: 0.0,
            primitive: Some(p.id),
            samples: inl.clone(),
        })
        .collect();
    let explained: std::collections::HashSet<usize> = fit.inliers.iter().flatten().copied().collect();
    let free: Vec<usize> = (0..fit.points.len()).filter(|i| !explained.contains(i)).collect();
    // Triangle regions: the primitive that best explains its centroid and normal.
    let eps = fit.tolerance_mm;
    let cos_max = opt.max_normal_angle_deg.to_radians().cos();
    let mut triangle_region = vec![0u32; scan.mesh.triangles.len()];
    let mut area = vec![0.0; fit.primitives.len() + 1];
    for (t, slot) in triangle_region.iter_mut().enumerate() {
        let (a, b, c) = scan.mesh.tri(t);
        let cr = (b - a).cross(c - a);
        let ar = cr.norm() / 2.0;
        let n = cr.normalized();
        let q = (a + b + c) / 3.0;
        let mut best = (0u32, f64::INFINITY);
        for (k, p) in fit.primitives.iter().enumerate() {
            let d = p.bounded_distance(q);
            if d < 1.5 * eps && d < best.1 && normal_agrees(p, q, n, cos_max) {
                best = (k as u32 + 1, d);
            }
        }
        *slot = best.0;
        area[best.0 as usize] += ar;
    }
    for (k, r) in regions.iter_mut().enumerate() {
        r.area_mm2 = area[k + 1];
    }
    regions.push(Region { id: 0, guess: Guess::Free, points: free.len(), area_mm2: area[0], primitive: None, samples: free });
    scan.segmentation = Some(Segmentation { fit, regions, triangle_region, options: opt });
    scan.sync_doc();
    Ok(scan.segmentation.as_ref().expect("just set"))
}

fn normal_agrees(p: &Primitive, q: V3, n: V3, cos_max: f64) -> bool {
    let dir = match p.kind {
        Kind::Plane => p.axis,
        Kind::Sphere => (q - p.origin).normalized(),
        Kind::Cylinder => {
            let w = q - p.origin;
            (w - p.axis * w.dot(p.axis)).normalized()
        }
    };
    n.dot(dir).abs() > cos_max
}

/// Region holding the sample nearest to `seed`.
pub fn region_at(seg: &Segmentation, seed: V3) -> Option<&Region> {
    let (mut best, mut bd) = (None, f64::INFINITY);
    for (i, s) in seg.fit.points.iter().enumerate() {
        let d = s.p.dist(seed);
        if d < bd {
            bd = d;
            best = Some(i);
        }
    }
    let i = best?;
    seg.regions.iter().find(|r| r.samples.binary_search(&i).is_ok() || (r.id == 0 && r.samples.contains(&i)))
}

/// Direction uncertainty of a fitted plane normal in degrees (one sigma): `rms / (sqrt(N) s)`
/// with `s` the in-plane spread of the inliers.
pub fn plane_normal_sigma_deg(p: &Primitive) -> f64 {
    let spread = if let Some(r) = p.rectangle {
        r[0].min(r[1]) / 12f64.sqrt()
    } else {
        (p.area_mm2().sqrt() / 12f64.sqrt()).max(1e-9)
    };
    (p.rms_mm / ((p.support.max(1) as f64).sqrt() * spread.max(1e-9))).to_degrees()
}
