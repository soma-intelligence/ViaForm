//! Photoreal stills and films through Blender (Cycles), for any project.
//!
//! # Design
//!
//! The Blender side is a GENERIC render backend, `report/backends/blender_render.py`: it knows
//! nothing about any project. This module turns a [`Project`] (parts, links, poses) and
//! optionally an [`Episode`] into a scene JSON ([`Scene`]), then runs
//!
//! ```text
//! blender -b -noaudio --python-exit-code 1 -P blender_render.py -- scene.json
//! ```
//!
//! The script is embedded in the binary (`include_str!`) and written next to the scene JSON at
//! run time, so an installed `viaform-report` needs no repository checkout. One Blender run
//! imports the meshes once (a GLB can be 370 MB / 22 M triangles) and renders every still or
//! every film frame with persistent data. Progress lines (`WROTE <path>`, `TIME ...`) are
//! echoed on stderr. Only one Blender process runs at a time on a machine: before starting,
//! [`run_blender`] waits while another one is running.
//!
//! The look is fixed and project independent: a dark low-key studio (soft warm key high on the
//! camera's left, two cool rims, top strip, weak fill) and a seamless emissive gradient card
//! that fills the frame behind the subject. Lights and card are placed from each frame's camera
//! and scale with the camera distance, so every shot and every film frame has the same light;
//! there is no floor, no horizon, and nothing exists in the scene except the listed objects
//! and props. Materials come from a class per part ([`material_class`]) with procedural micro
//! detail only (noise bump, render-time bevel, local AO cavities). AgX, OIDN denoising.
//!
//! Films: [`resample`] maps video frames to episode time (any slow-motion factor, any source
//! rate), [`film_frames`] interpolates the pose (joint angles linearly, root placement and props
//! by slerp), [`film_cameras`] builds a calm filmed-for-real camera (fixed three-quarter
//! direction with a slow drift, eased push-in, heavy moving average on the subject, the root
//! link's far end left off frame or in the dark), [`render_episode_film`] renders the frames,
//! hands each PNG to the caller's overlay callback, then encodes H.264 with ffmpeg.

use crate::camera::{Camera, Projection};
use crate::config::PhotoSpec;
use crate::image::Image;
use crate::math::{v3, Aabb, M4, V3};
use crate::model::{Episode, Part, PartClass, Project};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The Blender backend script, embedded so the installed tool needs no repository.
pub const BLENDER_SCRIPT: &str = include_str!("../backends/blender_render.py");

// ---------------------------------------------------------------- scene JSON

/// The scene handed to `blender_render.py`. Units: millimetres, project frame (Z up).
///
/// ```text
/// {
///   "version": 1, "units": "mm",
///   "sources": [ {"path": "/abs/model.glb", "format": "glb" | "stl", "up": "gltf_y_up" | "z_up"} ],
///   "objects": [ {"name": "palm_shell",            // unique name, used in frames
///                 "source": 0,                     // index into sources
///                 "node": "palm_shell",            // object name in the source (default: name)
///                 "home": [12 numbers],            // project placement (mm, row-major 3 x 4) of
///                                                  // the object exactly as imported
///                 "material_class": "printed_dark",// printed_dark printed_core soft_pad steel
///                                                  // actuator electronics prop_tennis prop_foam generic
///                 "color": [r, g, b, a],           // linear base colour (all classes but steel)
///                 "metallic": 0.0} ],
///   "frames": [ {"output": "/abs/out.png",
///                "size": [w, h],                   // optional, else render.width/height
///                "objects": {"palm_shell": [12 numbers], ...},  // mm, project frame; an object
///                                                  // missing here is hidden in this frame
///                "props": [ {"name": "ball", "kind": "sphere", "radius_mm": 33.5,
///                            "material_class": "prop_tennis", "matrix": [12 numbers]} ],
///                "camera": {"eye": [x,y,z], "target": [x,y,z], "up": [x,y,z],
///                           "lens_mm": 50, "fstop": 2.8, "focus_mm": 812} } ],
///   "render": {"width": 1920, "height": 1080, "samples": 128, "motion_blur": false,
///              "background": "dark" | "light", "look": "AgX - Medium High Contrast",
///              "exposure": 0.0, "fps": 30},
///   "outputs": {"kind": "stills" | "film", "dir": "/abs/dir"}
/// }
/// ```
///
/// Placement in Blender: the importer already converts glTF Y-up to Z-up ((x, y, z)_gltf ->
/// (x, -z, y), see `model::gltf_to_project`) and STL lands at identity, so the script never
/// re-derives the conversion: Blender world = S^-1 . M . home^-1 . S . B_imported (S = 1000,
/// metres in Blender). For a GLB, `home` is `Part::home`; for an STL it is identity (the file
/// coordinates are the imported state) and the frame matrix is the part's full placement.
/// Everything in a source that is not listed in `objects` is deleted after import.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scene {
    pub version: u32,
    pub units: String,
    pub sources: Vec<SceneSource>,
    pub objects: Vec<SceneObject>,
    pub frames: Vec<SceneFrame>,
    pub render: RenderSettings,
    pub outputs: Outputs,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SceneSource {
    pub path: PathBuf,
    pub format: String,
    /// "gltf_y_up" (Blender's importer applies the conversion) or "z_up".
    pub up: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SceneObject {
    pub name: String,
    pub source: usize,
    pub node: String,
    pub home: Vec<f64>,
    pub material_class: String,
    pub color: [f64; 4],
    pub metallic: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SceneFrame {
    pub output: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub size: Option<[u32; 2]>,
    pub objects: BTreeMap<String, Vec<f64>>,
    pub props: Vec<SceneProp>,
    pub camera: SceneCamera,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SceneProp {
    pub name: String,
    pub kind: String,
    pub radius_mm: f64,
    pub material_class: String,
    pub matrix: Vec<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SceneCamera {
    pub eye: [f64; 3],
    pub target: [f64; 3],
    pub up: [f64; 3],
    pub lens_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub fstop: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub focus_mm: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub motion_blur: bool,
    pub background: String,
    pub look: String,
    pub exposure: f64,
    pub fps: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Outputs {
    pub kind: String,
    pub dir: PathBuf,
}

impl SceneCamera {
    pub fn from_camera(c: &Camera, fstop: Option<f64>) -> SceneCamera {
        let lens_mm = match c.projection {
            Projection::Persp { lens_mm } => lens_mm,
            // An orthographic camera is approximated by a long lens far away.
            Projection::Ortho { .. } => 200.0,
        };
        let focus = (c.target() - c.eye()).len();
        SceneCamera { eye: c.eye, target: c.target, up: c.up, lens_mm, fstop, focus_mm: fstop.map(|_| focus) }
    }
}

/// Material class of a part for the photoreal backend (generic engineering vocabulary).
pub fn material_class(p: &Part) -> &'static str {
    let n = format!("{} {}", p.name, p.material).to_lowercase();
    match p.class {
        PartClass::Fastener | PartClass::Hardware => "steel",
        PartClass::Actuator => "actuator",
        PartClass::Electronic => "electronics",
        PartClass::Soft => "soft_pad",
        PartClass::Printed => {
            if n.contains("core") || n.contains("graphite") || n.contains("mech") {
                "printed_core"
            } else {
                "printed_dark"
            }
        }
        PartClass::Other => {
            if ["shell", "petg", "pla", "abs", "asa", "print"].iter().any(|k| n.contains(k)) {
                "printed_dark"
            } else {
                "generic"
            }
        }
    }
}

/// Prop material class from an episode's prop kind.
pub fn prop_class(kind: &str) -> &'static str {
    let k = kind.to_lowercase();
    if k.contains("tennis") { "prop_tennis" } else { "prop_foam" }
}

fn is_glb(p: &Path) -> bool {
    p.extension().map(|e| e.eq_ignore_ascii_case("glb") || e.eq_ignore_ascii_case("gltf")).unwrap_or(false)
}

/// A lighter sibling of a GLB (`<stem>_light.glb`), used in preview runs when present.
fn light_sibling(p: &Path) -> Option<PathBuf> {
    let stem = p.file_stem()?.to_string_lossy();
    let c = p.with_file_name(format!("{stem}_light.glb"));
    c.exists().then_some(c)
}

/// Sources and objects for every renderable part (a part needs its mesh file). Returns the
/// scene skeleton and, per part, its object index (None when the part has no file).
pub fn scene_objects(project: &Project, preview: bool) -> (Vec<SceneSource>, Vec<SceneObject>, Vec<Option<usize>>) {
    let mut sources: Vec<SceneSource> = Vec::new();
    let mut glb_index: BTreeMap<PathBuf, usize> = BTreeMap::new();
    let mut objects = Vec::new();
    let mut index = Vec::new();
    let mut used_names: BTreeMap<String, usize> = BTreeMap::new();
    for p in &project.parts {
        let Some(file) = p.file.as_ref() else {
            index.push(None);
            continue;
        };
        let (si, home, node) = if is_glb(file) {
            let path = if preview { light_sibling(file).unwrap_or_else(|| file.clone()) } else { file.clone() };
            let si = *glb_index.entry(path.clone()).or_insert_with(|| {
                sources.push(SceneSource { path: path.clone(), format: "glb".into(), up: "gltf_y_up".into() });
                sources.len() - 1
            });
            (si, p.home, p.name.clone())
        } else {
            // One source per STL part: the same file may be placed several times.
            sources.push(SceneSource { path: file.clone(), format: "stl".into(), up: "z_up".into() });
            let node = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            (sources.len() - 1, M4::IDENTITY, node)
        };
        // Unique object names.
        let n = used_names.entry(p.name.clone()).or_insert(0);
        let name = if *n == 0 { p.name.clone() } else { format!("{}#{}", p.name, n) };
        *n += 1;
        index.push(Some(objects.len()));
        objects.push(SceneObject {
            name,
            source: si,
            node,
            home: home.to_3x4(),
            material_class: material_class(p).into(),
            color: p.color,
            metallic: if p.class == PartClass::Hardware || p.class == PartClass::Fastener { 1.0 } else { 0.0 },
        });
    }
    (sources, objects, index)
}

/// The world matrix to send for part i: for a GLB object the part placement itself; for an STL
/// object (imported at identity in file coordinates) the same (home is identity in the scene).
fn object_matrices(objects: &[SceneObject], index: &[Option<usize>], mats: &[M4], visible: Option<&[bool]>) -> BTreeMap<String, Vec<f64>> {
    let mut out = BTreeMap::new();
    for (i, oi) in index.iter().enumerate() {
        let Some(oi) = oi else { continue };
        if let Some(v) = visible {
            if !v.get(i).copied().unwrap_or(true) {
                continue;
            }
        }
        out.insert(objects[*oi].name.clone(), round12(&mats[i]));
    }
    out
}

fn round12(m: &M4) -> Vec<f64> {
    m.to_3x4().into_iter().map(|x| (x * 1e7).round() / 1e7).collect()
}

// ---------------------------------------------------------------- tools

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

/// Blender: $BLENDER, spec.blender, `blender` on PATH, Homebrew, the macOS app bundle.
pub fn find_blender(spec: &PhotoSpec) -> Option<PathBuf> {
    std::env::var_os("BLENDER")
        .map(PathBuf::from)
        .into_iter()
        .chain(spec.blender.clone())
        .chain(which("blender"))
        .chain([PathBuf::from("/opt/homebrew/bin/blender"), PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender")])
        .find(|p| p.is_file())
}

/// ffmpeg: $FFMPEG, spec.ffmpeg, `ffmpeg` on PATH, Homebrew.
pub fn find_ffmpeg(spec: &PhotoSpec) -> Option<PathBuf> {
    std::env::var_os("FFMPEG")
        .map(PathBuf::from)
        .into_iter()
        .chain(spec.ffmpeg.clone())
        .chain(which("ffmpeg"))
        .chain([PathBuf::from("/opt/homebrew/bin/ffmpeg"), PathBuf::from("/usr/local/bin/ffmpeg")])
        .find(|p| p.is_file())
}

// ---------------------------------------------------------------- cameras

fn view_basis(dir: V3, up: V3) -> (V3, V3, V3) {
    // dir: from the subject toward the camera.
    let fwd = (-dir).norm();
    let mut r = fwd.cross(up);
    if r.len() < 1e-9 {
        r = fwd.any_perp();
    }
    let r = r.norm();
    let u = r.cross(fwd).norm();
    (r, u, dir.norm())
}

/// Perspective camera looking along -dir that fits every point (36 mm sensor, horizontal fit,
/// like Blender). margin 1.15 leaves 15 % around the points. The target is re-centred so the
/// projected points sit in the middle of the frame.
pub fn fit_points(points: &[V3], dir: V3, up: V3, lens_mm: f64, aspect: f64, margin: f64) -> Camera {
    let (r, u, d) = view_basis(dir, up);
    let mut b = Aabb::EMPTY;
    for p in points {
        b.add(*p);
    }
    if b.is_empty() {
        return Camera::persp(d * 1000.0, V3::ZERO, up, lens_mm);
    }
    let tan_h = 18.0 / lens_mm / margin.max(1e-3);
    let tan_v = tan_h / aspect.max(1e-3);
    let mut c = b.centre();
    let mut dist: f64;
    for _ in 0..4 {
        dist = 1e-6;
        for p in points {
            let q = *p - c;
            let need = ((q.dot(r)).abs() / tan_h).max((q.dot(u)).abs() / tan_v) + q.dot(d);
            dist = dist.max(need);
        }
        // Re-centre on the projected extents.
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in points {
            let q = *p - c;
            let depth = (dist - q.dot(d)).max(1e-6);
            let (x, y) = (q.dot(r) / depth, q.dot(u) / depth);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        c = c + r * ((x0 + x1) * 0.5 * dist) + u * ((y0 + y1) * 0.5 * dist);
    }
    // Final distance for the re-centred target.
    dist = 1e-6;
    for p in points {
        let q = *p - c;
        dist = dist.max(((q.dot(r)).abs() / tan_h).max((q.dot(u)).abs() / tan_v) + q.dot(d));
    }
    Camera::persp(c + d * dist, c, up, lens_mm)
}

/// Whether a part is framed: each `frame` entry is either a link name (exact: the part rides on
/// that link) or, when it names no link, a part-name substring; empty frames every part.
fn framed_in(p: &Part, frame: &[String], links: &[String]) -> bool {
    frame.is_empty()
        || frame.iter().any(|f| !f.is_empty() && if links.contains(f) { p.link == *f } else { p.name.contains(f.as_str()) })
}

/// Perspective camera along `dir` (subject toward camera) that fits the framed visible parts,
/// using their projected vertices (subsampled to about 4000 per part).
#[allow(clippy::too_many_arguments)]
pub fn auto_camera(project: &Project, mats: &[M4], visible: &[bool], frame: &[String], dir: V3, up: V3, lens_mm: f64, aspect: f64, margin: f64) -> Camera {
    let mut pts = Vec::new();
    let mut any = false;
    for pass in 0..2 {
        for (i, p) in project.parts.iter().enumerate() {
            if !visible.get(i).copied().unwrap_or(true) || (pass == 0 && !framed_in(p, frame, &project.links)) {
                continue;
            }
            any = true;
            let m = &project.meshes[p.mesh];
            let stride = (m.positions.len() / 4000).max(1);
            for q in m.positions.iter().step_by(stride) {
                pts.push(mats[i].pt(V3::from_f32(*q)));
            }
        }
        if any {
            break;
        }
    }
    fit_points(&pts, dir, up, lens_mm, aspect, margin)
}

// ---------------------------------------------------------------- time and pose

/// Video frame k shows episode time t0 + k / (fps * slow), up to t_end (inclusive). Returns per
/// video frame (episode time, frame a, frame b, u): the state is a + (b - a) * u.
pub fn resample(episode: &Episode, fps: f64, slow: f64, t_end: f64) -> Vec<(f64, usize, usize, f64)> {
    let t0 = episode.frames.first().map(|f| f.t).unwrap_or(0.0);
    resample_range(episode, fps, slow, t0, t_end)
}

/// Same as [`resample`] from episode time `t_start`.
pub fn resample_range(episode: &Episode, fps: f64, slow: f64, t_start: f64, t_end: f64) -> Vec<(f64, usize, usize, f64)> {
    let fr = &episode.frames;
    if fr.is_empty() {
        return vec![];
    }
    let first = fr[0].t;
    let last = fr[fr.len() - 1].t;
    let t_start = t_start.clamp(first, last);
    let t_end = t_end.clamp(t_start, last);
    let step = 1.0 / (fps.max(1e-6) * slow.max(1e-6));
    let n = ((t_end - t_start) / step + 1e-9).floor() as usize + 1;
    (0..n)
        .map(|k| {
            let t = t_start + k as f64 * step;
            // First frame with time > t.
            let j = fr.partition_point(|f| f.t <= t);
            if j == 0 {
                (t, 0, 0, 0.0)
            } else if j >= fr.len() {
                (t, fr.len() - 1, fr.len() - 1, 0.0)
            } else {
                let (a, b) = (j - 1, j);
                let dt = fr[b].t - fr[a].t;
                let u = if dt > 0.0 { ((t - fr[a].t) / dt).clamp(0.0, 1.0) } else { 0.0 };
                (t, a, b, u)
            }
        })
        .collect()
}

/// Unit quaternion (w, x, y, z) of the rotation part of m.
pub fn quat_of(m: &M4) -> [f64; 4] {
    let a = &m.0;
    let tr = a[0][0] + a[1][1] + a[2][2];
    let q = if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [0.25 * s, (a[2][1] - a[1][2]) / s, (a[0][2] - a[2][0]) / s, (a[1][0] - a[0][1]) / s]
    } else if a[0][0] > a[1][1] && a[0][0] > a[2][2] {
        let s = (1.0 + a[0][0] - a[1][1] - a[2][2]).sqrt() * 2.0;
        [(a[2][1] - a[1][2]) / s, 0.25 * s, (a[0][1] + a[1][0]) / s, (a[0][2] + a[2][0]) / s]
    } else if a[1][1] > a[2][2] {
        let s = (1.0 + a[1][1] - a[0][0] - a[2][2]).sqrt() * 2.0;
        [(a[0][2] - a[2][0]) / s, (a[0][1] + a[1][0]) / s, 0.25 * s, (a[1][2] + a[2][1]) / s]
    } else {
        let s = (1.0 + a[2][2] - a[0][0] - a[1][1]).sqrt() * 2.0;
        [(a[1][0] - a[0][1]) / s, (a[0][2] + a[2][0]) / s, (a[1][2] + a[2][1]) / s, 0.25 * s]
    };
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-300);
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

/// Rigid interpolation: translation linear, rotation slerp (shortest path).
pub fn interp_rigid(a: &M4, b: &M4, u: f64) -> M4 {
    let qa = quat_of(a);
    let mut qb = quat_of(b);
    let mut dot: f64 = (0..4).map(|i| qa[i] * qb[i]).sum();
    if dot < 0.0 {
        qb = qb.map(|x| -x);
        dot = -dot;
    }
    let q = if dot > 0.9995 {
        let q: Vec<f64> = (0..4).map(|i| qa[i] + (qb[i] - qa[i]) * u).collect();
        [q[0], q[1], q[2], q[3]]
    } else {
        let th = dot.clamp(-1.0, 1.0).acos();
        let s = th.sin();
        let (wa, wb) = (((1.0 - u) * th).sin() / s, (u * th).sin() / s);
        [qa[0] * wa + qb[0] * wb, qa[1] * wa + qb[1] * wb, qa[2] * wa + qb[2] * wb, qa[3] * wa + qb[3] * wb]
    };
    M4::from_quat(q[0], q[1], q[2], q[3], a.trans().lerp(b.trans(), u))
}

/// Episode state between frames a and b: joint angles linear, root placement and prop slerp.
pub fn interp_pose(episode: &Episode, a: usize, b: usize, u: f64) -> (M4, BTreeMap<String, f64>, Option<M4>) {
    let (fa, fb) = (&episode.frames[a], &episode.frames[b]);
    let mut q = fa.q.clone();
    for (k, va) in q.iter_mut() {
        if let Some(vb) = fb.q.get(k) {
            *va += (vb - *va) * u;
        }
    }
    let world = interp_rigid(&fa.world, &fb.world, u);
    let prop = match (fa.prop, fb.prop) {
        (Some(pa), Some(pb)) => Some(interp_rigid(&pa, &pb, u)),
        (p, None) | (None, p) => p,
    };
    (world, q, prop)
}

/// Recorded link poses between frames a and b (slerp), for episodes that record body poses.
pub fn interp_links(episode: &Episode, a: usize, b: usize, u: f64) -> BTreeMap<String, M4> {
    let (fa, fb) = (&episode.frames[a], &episode.frames[b]);
    fa.links.iter().map(|(k, ma)| (k.clone(), fb.links.get(k).map(|mb| interp_rigid(ma, mb, u)).unwrap_or(*ma))).collect()
}

/// One film frame: episode time, world matrix of every part, prop placement.
#[derive(Clone, Debug)]
pub struct FilmFrame {
    pub t: f64,
    pub mats: Vec<M4>,
    pub prop: Option<M4>,
    pub contact: bool,
}

/// Film frames from resampled episode times (see [`resample`]).
pub fn film_frames(project: &Project, episode: &Episode, samples: &[(f64, usize, usize, f64)]) -> Vec<FilmFrame> {
    samples
        .iter()
        .map(|&(t, a, b, u)| {
            let (world, q, prop) = interp_pose(episode, a, b, u);
            let contact = episode.frames[if u < 0.5 { a } else { b }].contact;
            let links = interp_links(episode, a, b, u);
            FilmFrame { t, mats: project.frame_matrices(&q, &world, &links), prop, contact }
        })
        .collect()
}

fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Centred moving average with clamped ends.
fn moving_average<T: Copy + std::ops::Add<Output = T> + std::ops::Mul<f64, Output = T>>(xs: &[T], half: usize) -> Vec<T> {
    let n = xs.len();
    (0..n)
        .map(|i| {
            let mut acc = xs[i] * 0.0;
            let mut w = 0.0;
            for k in 0..=2 * half {
                let j = (i + k).saturating_sub(half).min(n - 1);
                // Triangular weights: the centre counts most, so the path stays smooth.
                let wk = (half + 1) as f64 - (k as f64 - half as f64).abs();
                acc = acc + xs[j] * wk;
                w += wk;
            }
            acc * (1.0 / w)
        })
        .collect()
}

/// Parts the film frames: name substrings or link names in `frame`; empty: every part not on
/// the root link (the moving end), or all parts when the project has a single link.
fn film_framed(project: &Project, frame: &[String]) -> Vec<bool> {
    if !frame.is_empty() {
        return project.parts.iter().map(|p| framed_in(p, frame, &project.links)).collect();
    }
    let root = project.root_link();
    let v: Vec<bool> = project.parts.iter().map(|p| p.link != root).collect();
    if v.iter().any(|x| *x) { v } else { vec![true; project.parts.len()] }
}

fn part_corners(project: &Project, mats: &[M4], sel: &[bool], boxes: &[Aabb]) -> Vec<V3> {
    let mut pts = Vec::new();
    for (i, _) in project.parts.iter().enumerate() {
        if sel[i] {
            pts.extend(boxes[i].corners().iter().map(|c| mats[i].pt(*c)));
        }
    }
    pts
}

/// A calm, filmed-for-real camera for an episode film: one three-quarter direction on the side
/// the prop comes from, a slow azimuth drift and an eased push-in, the target and distance
/// smoothed by a wide moving average (no jumps), framing the moving end and the prop once it is
/// near (blended in continuously). The root link's far end is never framed, so it leaves the
/// frame or falls into the dark backdrop. `up` is the world up (Z for sim worlds).
pub fn film_cameras(project: &Project, episode: &Episode, frames: &[FilmFrame], fps: f64, lens_mm: f64, aspect: f64, frame: &[String]) -> Vec<Camera> {
    let n = frames.len();
    if n == 0 {
        return vec![];
    }
    let up = V3::Z;
    let sel = film_framed(project, frame);
    let root = project.root_link();
    let root_sel: Vec<bool> = project.parts.iter().map(|p| p.link == root).collect();
    let boxes: Vec<Aabb> = project.parts.iter().map(|p| project.meshes[p.mesh].aabb()).collect();
    let centre_of = |pts: &[V3]| {
        let mut b = Aabb::EMPTY;
        for p in pts {
            b.add(*p);
        }
        b
    };
    let subj: Vec<Aabb> = frames.iter().map(|f| centre_of(&part_corners(project, &f.mats, &sel, &boxes))).collect();
    let radius = subj.iter().map(|b| b.size().len() * 0.5).fold(0.0, f64::max).max(1.0);
    // Reference frame: first contact, else the middle.
    let kc = episode
        .t_contact
        .and_then(|tc| frames.iter().position(|f| f.t >= tc))
        .or_else(|| frames.iter().position(|f| f.contact))
        .unwrap_or(n / 2);
    let c_ref = subj[kc].centre();
    // Distal direction: from the root link's far end toward the framed subject.
    let root_pts = part_corners(project, &frames[kc].mats, &root_sel, &boxes);
    let far = root_pts.iter().copied().max_by(|a, b| (*a - c_ref).len().total_cmp(&(*b - c_ref).len()));
    let distal = far.map(|f| (c_ref - f).norm()).unwrap_or(v3(0.0, -1.0, 0.0));
    let horiz = |v: V3| v3(v.x, v.y, 0.0);
    // Approach: where the prop comes from, else the distal direction, else a default.
    let approach = frames.iter().find_map(|f| f.prop).map(|p| horiz(p.trans() - c_ref)).filter(|a| a.len() > 1e-6).unwrap_or_else(|| horiz(distal));
    let a_h = if approach.len() > 1e-6 { approach.norm() } else { v3(0.6, -0.8, 0.0) };
    let mut side = up.cross(a_h).norm();
    // Show the side the prop sits on at contact; else the side the distal direction leans to.
    let hint = frames[kc].prop.map(|p| (p.trans() - c_ref).dot(side)).filter(|x| x.abs() > 1e-3 * radius).unwrap_or_else(|| distal.dot(side));
    if hint < 0.0 {
        side = -side;
    }
    let dir_at = |k: usize| {
        let s = if n > 1 { k as f64 / (n - 1) as f64 } else { 0.0 };
        // Mostly side-on to the prop's path, so the prop crosses the frame instead of passing
        // by the lens, drifting slowly toward its side.
        let az = (80.0 - 15.0 * smoothstep(s)).to_radians();
        let el = (12.0 - 4.0 * smoothstep(s)).to_radians();
        (a_h * az.cos() + side * az.sin()).norm() * el.cos() + up * el.sin()
    };
    // Per-frame framing points: the subject, plus the prop blended in as it comes near.
    let mut targets = Vec::with_capacity(n);
    let mut dists = Vec::with_capacity(n);
    let prop_r = episode.prop_radius_mm.max(1.0);
    for (k, f) in frames.iter().enumerate() {
        let mut pts = part_corners(project, &f.mats, &sel, &boxes);
        let c = subj[k].centre();
        if let Some(p) = f.prop {
            let d = (p.trans() - c).len();
            let w = 1.0 - smoothstep((d - 2.0 * radius) / (3.0 * radius));
            let lead = 0.6 * radius;
            let q = if w > 0.0 { c + (p.trans() - c) * w } else { c + (p.trans() - c).norm() * lead };
            for s in [V3::X, -V3::X, V3::Y, -V3::Y, V3::Z, -V3::Z] {
                pts.push(q + s * prop_r);
            }
        }
        let cam = fit_points(&pts, dir_at(k), up, lens_mm, aspect, 1.2);
        targets.push(cam.target());
        dists.push((cam.eye() - cam.target()).len());
    }
    let half = ((0.45 * fps).round() as usize).max(1);
    let targets = moving_average(&targets, half);
    let dists = moving_average(&dists, half * 2);
    (0..n)
        .map(|k| {
            let s = if n > 1 { k as f64 / (n - 1) as f64 } else { 0.0 };
            let push = 1.15 - 0.17 * smoothstep(s);
            let eye = targets[k] + dir_at(k) * (dists[k] * push);
            Camera::persp(eye, targets[k], up, lens_mm)
        })
        .collect()
}

// ---------------------------------------------------------------- running Blender

/// A render job: what to render (project), how (spec), where (out_dir), and at which quality.
pub struct PhotoJob<'a> {
    pub project: &'a Project,
    pub spec: &'a PhotoSpec,
    pub out_dir: PathBuf,
    pub preview: bool,
}

impl PhotoJob<'_> {
    fn still_samples(&self) -> u32 {
        self.spec.samples.unwrap_or(if self.preview { 32 } else { 192 })
    }
    fn film_samples(&self) -> u32 {
        self.spec.film_samples.unwrap_or(if self.preview { 16 } else { 64 })
    }
    fn size(&self) -> (u32, u32) {
        let (w, h) = if self.preview { (960, 540) } else { (1920, 1080) };
        (self.spec.width.unwrap_or(w), self.spec.height.unwrap_or(h))
    }
    fn film_size(&self) -> (u32, u32) {
        let (w, h) = if self.preview { (640, 360) } else { self.size() };
        // H.264 yuv420p needs even sizes.
        (w & !1, h & !1)
    }
    fn render_settings(&self, w: u32, h: u32, samples: u32, motion_blur: bool, fps: u32) -> RenderSettings {
        RenderSettings {
            width: w,
            height: h,
            samples,
            motion_blur,
            background: self.spec.background.clone().unwrap_or_else(|| "dark".into()),
            look: "AgX - Medium High Contrast".into(),
            exposure: 0.0,
            fps,
        }
    }
}

fn blender_busy() -> bool {
    let run = |args: &[&str]| Command::new("pgrep").args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
    run(&["-x", "Blender"]) || run(&["-x", "blender"]) || run(&["-f", "blender -b"])
}

/// Waits while another Blender process runs (one Blender at a time on a shared machine).
fn wait_for_blender_slot() {
    let t = std::time::Instant::now();
    let mut said = 0u64;
    while blender_busy() {
        let s = t.elapsed().as_secs();
        if s / 60 >= said {
            eprintln!("photo: waiting for another Blender process to finish ({s} s)");
            said = s / 60 + 1;
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

/// Writes the scene and the embedded script under `out_dir/.photo/`, runs Blender once and
/// returns the written images (from its `WROTE` lines), in frame order.
pub fn run_blender(job: &PhotoJob, scene: &Scene, tag: &str) -> Result<Vec<PathBuf>, String> {
    let blender = find_blender(job.spec).ok_or("Blender not found (set $BLENDER or photo.blender)")?;
    let work = job.out_dir.join(".photo");
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let script = work.join("blender_render.py");
    std::fs::write(&script, BLENDER_SCRIPT).map_err(|e| format!("{}: {e}", script.display()))?;
    let scene_path = work.join(format!("{tag}.json"));
    let text = serde_json::to_string(scene).map_err(|e| e.to_string())?;
    std::fs::write(&scene_path, text).map_err(|e| format!("{}: {e}", scene_path.display()))?;
    wait_for_blender_slot();
    let t = std::time::Instant::now();
    let mut child = Command::new(&blender)
        .args(["-b", "-noaudio", "--python-exit-code", "1", "-P"])
        .arg(&script)
        .arg("--")
        .arg(&scene_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", blender.display()))?;
    let stderr = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut tail: Vec<String> = Vec::new();
        for l in BufReader::new(stderr).lines().map_while(Result::ok) {
            tail.push(l);
            if tail.len() > 60 {
                tail.remove(0);
            }
        }
        tail
    });
    let mut wrote = Vec::new();
    let mut tail: Vec<String> = Vec::new();
    for l in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        if let Some(p) = l.strip_prefix("WROTE ") {
            wrote.push(PathBuf::from(p.trim()));
        }
        if ["WROTE", "TIME", "CHECK", "WARN", "DEVICE", "DONE", "Traceback", "Error"].iter().any(|k| l.starts_with(k)) {
            eprintln!("photo[{tag}]: {l}");
        }
        tail.push(l);
        if tail.len() > 60 {
            tail.remove(0);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let etail = err_thread.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("Blender failed ({status}) after {:.0} s:\n{}\n{}", t.elapsed().as_secs_f64(), tail.join("\n"), etail.join("\n")));
    }
    let missing: Vec<&SceneFrame> = scene.frames.iter().filter(|f| !f.output.exists()).collect();
    if !missing.is_empty() {
        return Err(format!("Blender wrote {} of {} images (first missing {})", scene.frames.len() - missing.len(), scene.frames.len(), missing[0].output.display()));
    }
    eprintln!("photo[{tag}]: {} images in {:.1} s", wrote.len(), t.elapsed().as_secs_f64());
    Ok(scene.frames.iter().map(|f| f.output.clone()).collect())
}

/// Builds the scene for a set of frames (shared by stills, films and turntables).
fn build_scene(job: &PhotoJob, render: RenderSettings, kind: &str, dir: &Path, frames: Vec<(PathBuf, Option<[u32; 2]>, Vec<M4>, Option<&[bool]>, Vec<SceneProp>, SceneCamera)>) -> Scene {
    let (sources, objects, index) = scene_objects(job.project, job.preview);
    let hide = posed_hidden(job.project, &job.spec.hide_posed);
    let home = if hide.iter().any(|h| *h) { job.project.part_matrices(&BTreeMap::new(), &M4::IDENTITY) } else { vec![] };
    let frames = frames
        .into_iter()
        .map(|(output, size, mats, vis, props, camera)| {
            let v: Option<Vec<bool>> = if !home.is_empty() && is_posed(&home, &mats) {
                Some((0..mats.len()).map(|i| !hide[i] && vis.map(|v| v.get(i).copied().unwrap_or(true)).unwrap_or(true)).collect())
            } else {
                vis.map(|v| v.to_vec())
            };
            SceneFrame { output, size, objects: object_matrices(&objects, &index, &mats, v.as_deref()), props, camera }
        })
        .collect();
    Scene { version: 1, units: "mm".into(), sources, objects, frames, render, outputs: Outputs { kind: kind.into(), dir: dir.to_path_buf() } }
}

/// Parts whose name or material contains one of `matches` (case-insensitive).
fn posed_hidden(project: &Project, matches: &[String]) -> Vec<bool> {
    let m: Vec<String> = matches.iter().filter(|x| !x.is_empty()).map(|x| x.to_lowercase()).collect();
    project.parts.iter().map(|p| m.iter().any(|x| p.name.to_lowercase().contains(x) || p.material.to_lowercase().contains(x))).collect()
}

/// True when the parts do not sit where they sit at home relative to the first part (some
/// joint moved), whatever the overall placement.
fn is_posed(home: &[M4], mats: &[M4]) -> bool {
    if home.is_empty() || mats.len() != home.len() {
        return false;
    }
    let (h0, m0) = (home[0].inverse(), mats[0].inverse());
    home.iter().zip(mats).any(|(h, m)| {
        let (a, b) = (h0.mul(h), m0.mul(m));
        (a.trans() - b.trans()).len() > 0.01 || (a.pt(V3::X * 100.0) - b.pt(V3::X * 100.0)).len() > 0.01 || (a.pt(V3::Y * 100.0) - b.pt(V3::Y * 100.0)).len() > 0.01
    })
}

/// A still request: file name (without .png), joint angles, camera, image size, f-stop.
pub type StillRequest = (String, BTreeMap<String, f64>, Camera, (u32, u32), Option<f64>);

/// Renders every still in ONE Blender run; writes `out_dir/<name>.png`.
pub fn render_stills(job: &PhotoJob, stills: &[StillRequest]) -> Result<Vec<PathBuf>, String> {
    if stills.is_empty() {
        return Ok(vec![]);
    }
    let (w, h) = job.size();
    let frames = stills
        .iter()
        .map(|(name, pose, cam, (sw, sh), fstop)| {
            let mats = job.project.part_matrices(pose, &M4::IDENTITY);
            (job.out_dir.join(format!("{name}.png")), Some([*sw, *sh]), mats, None, vec![], SceneCamera::from_camera(cam, *fstop))
        })
        .collect();
    let scene = build_scene(job, job.render_settings(w, h, job.still_samples(), false, 30), "stills", &job.out_dir, frames);
    run_blender(job, &scene, "stills")
}

fn encode_mp4(job: &PhotoJob, frames_dir: &Path, fps: f64, out_mp4: &Path) -> Result<PathBuf, String> {
    let ffmpeg = find_ffmpeg(job.spec).ok_or("ffmpeg not found (set $FFMPEG or photo.ffmpeg)")?;
    if let Some(d) = out_mp4.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let out = Command::new(&ffmpeg)
        .args(["-y", "-loglevel", "error", "-framerate"])
        .arg(format!("{fps}"))
        .arg("-i")
        .arg(frames_dir.join("f_%05d.png"))
        .args(["-c:v", "libx264", "-preset", "slow", "-crf", "17", "-pix_fmt", "yuv420p", "-movflags", "+faststart"])
        .arg(out_mp4)
        .output()
        .map_err(|e| format!("{}: {e}", ffmpeg.display()))?;
    if !out.status.success() {
        return Err(format!("ffmpeg failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    Ok(out_mp4.to_path_buf())
}

fn frames_dir_for(job: &PhotoJob, out_mp4: &Path) -> PathBuf {
    let stem = out_mp4.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "film".into());
    job.out_dir.join(format!("{stem}_frames"))
}

/// Renders an episode film: frames with Blender (one run, motion blur), then `overlay(i, img)`
/// on every frame PNG (in parallel; the caller draws forces, bars, timing text), then H.264
/// (yuv420p, CRF 17, faststart) with ffmpeg. Frames stay in `out_dir/<stem>_frames/`.
pub fn render_episode_film(
    job: &PhotoJob,
    episode: &Episode,
    frames: &[FilmFrame],
    cams: &[Camera],
    fps: f64,
    overlay: &(dyn Fn(usize, &mut Image) + Sync),
    title_card: Option<(&Image, usize)>,
    out_mp4: &Path,
) -> Result<PathBuf, String> {
    if frames.len() != cams.len() || frames.is_empty() {
        return Err(format!("film: {} frames for {} cameras", frames.len(), cams.len()));
    }
    let (w, h) = job.film_size();
    let dir = frames_dir_for(job, out_mp4);
    let _ = std::fs::remove_dir_all(&dir);
    let class = prop_class(&episode.prop_kind);
    let scene_frames = frames
        .iter()
        .zip(cams)
        .enumerate()
        .map(|(i, (f, c))| {
            let props = f
                .prop
                .filter(|_| episode.prop_radius_mm > 0.0)
                .map(|m| vec![SceneProp { name: "prop".into(), kind: "sphere".into(), radius_mm: episode.prop_radius_mm, material_class: class.into(), matrix: round12(&m) }])
                .unwrap_or_default();
            (dir.join(format!("f_{:05}.png", i + 1)), None, f.mats.clone(), None, props, SceneCamera::from_camera(c, None))
        })
        .collect();
    let scene = build_scene(job, job.render_settings(w, h, job.film_samples(), true, fps.round() as u32), "film", &dir, scene_frames);
    let tag = out_mp4.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "film".into());
    let pngs = run_blender(job, &scene, &tag)?;
    apply_overlay(&pngs, overlay)?;
    if let Some((card, n)) = title_card {
        prepend_card(&dir, pngs.len(), card, n)?;
    }
    encode_mp4(job, &dir, fps, out_mp4)
}

/// Shifts the rendered frames f_00001.. up by n and writes the title card as the first n.
fn prepend_card(dir: &Path, count: usize, card: &Image, n: usize) -> Result<(), String> {
    for i in (1..=count).rev() {
        let from = dir.join(format!("f_{i:05}.png"));
        let to = dir.join(format!("f_{:05}.png", i + n));
        std::fs::rename(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    for i in 1..=n {
        card.write_png(&dir.join(format!("f_{i:05}.png")))?;
    }
    Ok(())
}

fn apply_overlay(pngs: &[PathBuf], overlay: &(dyn Fn(usize, &mut Image) + Sync)) -> Result<(), String> {
    use rayon::prelude::*;
    pngs.par_iter().enumerate().try_for_each(|(i, p)| {
        let mut img = Image::read_png(p)?;
        overlay(i, &mut img);
        img.write_png(p)
    })
}

/// A turntable of one pose: `frames` frames over a full turn about Z at 15 degrees elevation,
/// one fixed distance that fits every angle, 30 fps, H.264.
pub fn render_turntable(job: &PhotoJob, pose: &BTreeMap<String, f64>, frames: usize, out_mp4: &Path) -> Result<PathBuf, String> {
    let frames = frames.max(2);
    let (w, h) = job.film_size();
    let aspect = w as f64 / h as f64;
    let mats = job.project.part_matrices(pose, &M4::IDENTITY);
    let boxes: Vec<Aabb> = job.project.parts.iter().map(|p| job.project.meshes[p.mesh].aabb()).collect();
    let all = vec![true; job.project.parts.len()];
    let pts = part_corners(job.project, &mats, &all, &boxes);
    let mut bb = Aabb::EMPTY;
    for p in &pts {
        bb.add(*p);
    }
    let centre = bb.centre();
    let el = 15f64.to_radians();
    let dir_at = |k: usize| {
        let a = std::f64::consts::TAU * k as f64 / frames as f64 - 60f64.to_radians();
        v3(a.cos() * el.cos(), a.sin() * el.cos(), el.sin())
    };
    let lens = 50.0;
    let dist = (0..12).map(|k| (fit_points(&pts, dir_at(k * frames / 12), V3::Z, lens, aspect, 1.15).eye() - centre).len()).fold(0.0, f64::max);
    let dir = frames_dir_for(job, out_mp4);
    let _ = std::fs::remove_dir_all(&dir);
    let scene_frames = (0..frames)
        .map(|k| {
            let cam = Camera::persp(centre + dir_at(k) * dist, centre, V3::Z, lens);
            (dir.join(format!("f_{:05}.png", k + 1)), None, mats.clone(), None, vec![], SceneCamera::from_camera(&cam, None))
        })
        .collect();
    let scene = build_scene(job, job.render_settings(w, h, job.film_samples(), false, 30), "film", &dir, scene_frames);
    run_blender(job, &scene, "turntable")?;
    encode_mp4(job, &dir, 30.0, out_mp4)
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::model::EpFrame;

    fn episode(n: usize, dt: f64) -> Episode {
        let frames = (0..n)
            .map(|i| {
                let t = i as f64 * dt;
                let mut q = BTreeMap::new();
                q.insert("j".to_string(), t * 100.0);
                EpFrame {
                    t,
                    world: M4::translation(v3(t * 1000.0, 0.0, 0.0)).mul(&M4::rotation(V3::Z, t)),
                    q,
                    prop: Some(M4::translation(v3(0.0, 0.0, 500.0 - t * 100.0))),
                    contact: false,
                    contacts: vec![],
                    series: BTreeMap::new(),
                    links: BTreeMap::new(),
                }
            })
            .collect();
        Episode { dt, frames, prop_radius_mm: 33.5, prop_kind: "tennis".into(), ..Default::default() }
    }

    #[test]
    fn resample_100hz_to_30fps() {
        let ep = episode(101, 0.01);
        let s = resample(&ep, 30.0, 1.0, 1.0);
        assert_eq!(s.len(), 31);
        let (t, a, b, u) = s[1];
        assert!((t - 1.0 / 30.0).abs() < 1e-12);
        assert_eq!((a, b), (3, 4));
        assert!((u - (1.0 / 30.0 - 0.03) / 0.01).abs() < 1e-9);
        // Last sample on the last frame, slow motion stretches.
        assert_eq!(s.last().unwrap().1, 100);
        assert_eq!(resample(&ep, 30.0, 10.0, 1.0).len(), 301);
        let r = resample_range(&ep, 30.0, 2.0, 0.5, 0.6);
        assert!((r[0].0 - 0.5).abs() < 1e-12 && r.len() == 7);
    }

    #[test]
    fn interpolation_is_linear_and_slerped() {
        let ep = episode(3, 0.5);
        let (w, q, p) = interp_pose(&ep, 0, 1, 0.5);
        assert!((q["j"] - 25.0).abs() < 1e-9);
        assert!((w.trans().x - 250.0).abs() < 1e-9);
        let expect = M4::rotation(V3::Z, 0.25);
        assert!((w.dir(V3::X) - expect.dir(V3::X)).len() < 1e-9);
        assert!((p.unwrap().trans().z - 475.0).abs() < 1e-9);
        // Shortest path through a sign flip of the quaternion.
        let a = M4::rotation(V3::Z, 3.0);
        let b = M4::rotation(V3::Z, -3.0);
        let m = interp_rigid(&a, &b, 0.5);
        assert!((m.dir(V3::X) - v3(-1.0, 0.0, 0.0)).len() < 1e-6);
    }

    fn tiny_project() -> Project {
        let mut p = Project { name: "t".into(), links: vec!["base".into(), "arm".into()], ..Default::default() };
        p.meshes.push(Mesh::cuboid(v3(-10.0, -10.0, 0.0), v3(10.0, 10.0, 40.0)));
        let part = |name: &str, link: &str, class: PartClass, file: &str| Part {
            name: name.into(),
            mesh: 0,
            home: M4::translation(v3(0.0, 0.0, if link == "arm" { 40.0 } else { 0.0 })),
            link: link.into(),
            material: "PETG".into(),
            class,
            color: [0.03, 0.03, 0.035, 1.0],
            part_no: None,
            mass_g: None,
            print_pose: None,
            file: Some(PathBuf::from(file)),
        };
        p.parts.push(part("base_shell", "base", PartClass::Printed, "/x/a.glb"));
        p.parts.push(part("arm_core", "arm", PartClass::Printed, "/x/a.glb"));
        p.parts.push(part("pin_a", "arm", PartClass::Fastener, "/x/pin.stl"));
        p
    }

    #[test]
    fn scene_json_round_trip() {
        let p = tiny_project();
        let spec = PhotoSpec::default();
        let job = PhotoJob { project: &p, spec: &spec, out_dir: PathBuf::from("/tmp/vf"), preview: false };
        let cam = Camera::persp(v3(0.0, -300.0, 50.0), v3(0.0, 0.0, 40.0), V3::Z, 50.0);
        let mats = p.part_matrices(&BTreeMap::new(), &M4::IDENTITY);
        let scene = build_scene(
            &job,
            job.render_settings(320, 200, 8, false, 30),
            "stills",
            &job.out_dir,
            vec![(PathBuf::from("/tmp/vf/a.png"), None, mats.clone(), Some(&[true, true, false]), vec![], SceneCamera::from_camera(&cam, Some(2.8)))],
        );
        let text = serde_json::to_string(&scene).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["units"], "mm");
        // One GLB source shared, one STL source.
        assert_eq!(v["sources"].as_array().unwrap().len(), 2);
        assert_eq!(v["sources"][0]["format"], "glb");
        assert_eq!(v["sources"][1]["format"], "stl");
        let objs = v["objects"].as_array().unwrap();
        assert_eq!(objs.len(), 3);
        assert_eq!(objs[0]["material_class"], "printed_dark");
        assert_eq!(objs[1]["material_class"], "printed_core");
        assert_eq!(objs[2]["material_class"], "steel");
        assert_eq!(objs[2]["node"], "pin");
        // STL home is identity; GLB home is the part home.
        assert_eq!(objs[2]["home"].as_array().unwrap()[11], 0.0);
        assert_eq!(objs[1]["home"].as_array().unwrap()[11], 40.0);
        let f = &v["frames"][0];
        assert_eq!(f["objects"].as_object().unwrap().len(), 2, "hidden part left out");
        assert_eq!(f["objects"]["arm_core"].as_array().unwrap().len(), 12);
        assert!((f["camera"]["focus_mm"].as_f64().unwrap() - (300f64 * 300.0 + 10.0 * 10.0).sqrt()).abs() < 1.0);
        let back: Scene = serde_json::from_str(&text).unwrap();
        assert_eq!(back.frames[0].camera.lens_mm, 50.0);
    }

    #[test]
    fn hide_posed_only_when_a_joint_moved() {
        let p = tiny_project();
        let spec = PhotoSpec { hide_posed: vec!["pin".into()], ..Default::default() };
        let job = PhotoJob { project: &p, spec: &spec, out_dir: PathBuf::from("/tmp/vf"), preview: false };
        let cam = Camera::persp(v3(0.0, -300.0, 50.0), v3(0.0, 0.0, 40.0), V3::Z, 50.0);
        let home = p.part_matrices(&BTreeMap::new(), &M4::IDENTITY);
        // Moved as a whole: still the home pose.
        let moved: Vec<M4> = home.iter().map(|m| M4::translation(v3(5.0, 0.0, 0.0)).mul(m)).collect();
        // One link turned.
        let mut bent = home.clone();
        for m in bent.iter_mut().skip(1) {
            *m = M4::rotation(V3::X, 0.5).mul(m);
        }
        let f = |m: &Vec<M4>| (PathBuf::from("/tmp/vf/a.png"), None, m.clone(), None, vec![], SceneCamera::from_camera(&cam, None));
        let scene = build_scene(&job, job.render_settings(320, 200, 8, false, 30), "film", &job.out_dir, vec![f(&home), f(&moved), f(&bent)]);
        let n: Vec<usize> = scene.frames.iter().map(|fr| fr.objects.len()).collect();
        assert_eq!(n, vec![3, 3, 2]);
        assert!(!scene.frames[2].objects.contains_key("pin_a"));
    }

    #[test]
    fn auto_camera_fits_everything() {
        let p = tiny_project();
        let mats = p.part_matrices(&BTreeMap::new(), &M4::IDENTITY);
        let cam = auto_camera(&p, &mats, &[], &[], v3(1.0, -1.0, 0.5), V3::Z, 50.0, 16.0 / 9.0, 1.1);
        let (w, h) = (1600u32, 900u32);
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for (i, pp) in p.parts.iter().enumerate() {
            for q in &p.meshes[pp.mesh].positions {
                let (x, y, d) = cam.project(mats[i].pt(V3::from_f32(*q)), w, h);
                assert!(d > 0.0);
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
        assert!(x0 >= 0.0 && y0 >= 0.0 && x1 <= w as f64 && y1 <= h as f64, "{x0} {x1} {y0} {y1}");
        // Tight: one axis fills about 1/1.1 of the frame, and it is centred.
        assert!((y1 - y0) / h as f64 > 0.85 || (x1 - x0) / w as f64 > 0.85);
        assert!(((x0 + x1) * 0.5 - 800.0).abs() < 2.0 && ((y0 + y1) * 0.5 - 450.0).abs() < 2.0);
    }

    #[test]
    fn film_camera_is_smooth() {
        let p = tiny_project();
        let mut ep = episode(101, 0.01);
        for f in ep.frames.iter_mut() {
            f.world = M4::IDENTITY;
        }
        ep.t_contact = Some(0.5);
        let s = resample(&ep, 30.0, 1.0, 1.0);
        let ff = film_frames(&p, &ep, &s);
        let cams = film_cameras(&p, &ep, &ff, 30.0, 50.0, 16.0 / 9.0, &[]);
        assert_eq!(cams.len(), ff.len());
        for w in cams.windows(3) {
            // Second difference of the eye path small compared to the distance: no jumps.
            let acc = w[0].eye() + w[2].eye() - w[1].eye() * 2.0;
            assert!(acc.len() < 0.02 * (w[1].eye() - w[1].target()).len(), "{}", acc.len());
        }
    }

    /// Real data: needs Blender, ffmpeg and the HandKit CAD. Run with
    /// `cargo test --release -p viaform-report photo::tests::handkit_photo -- --ignored --nocapture`.
    /// Output dir: $VIAFORM_PHOTO_TEST_OUT (default: the temp dir).
    #[test]
    #[ignore]
    fn handkit_photo() {
        use crate::model::{load, load_episode, LoadOptions};
        let root = Path::new("/Users/quentin/Desktop/Soma/Soma_Tools/ViaForm/docs/handkit");
        let out = std::env::var_os("VIAFORM_PHOTO_TEST_OUT").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("viaform_photo_test"));
        let t = std::time::Instant::now();
        let opt = LoadOptions { exclude: vec!["fit_coupon".into()], ..Default::default() };
        let p = load(&root.join("cad/assembly.json"), &opt).unwrap();
        eprintln!("loaded {} parts in {:.1} s", p.parts.len(), t.elapsed().as_secs_f64());
        let spec = PhotoSpec::default();
        let only = std::env::var("VIAFORM_PHOTO_TEST_ONLY").unwrap_or_default();
        let root_link = p.root_link();
        let hand: Vec<String> = p.links.iter().filter(|l| **l != root_link).cloned().collect();
        if only.is_empty() || only == "still" {
            let job = PhotoJob { project: &p, spec: &spec, out_dir: out.clone(), preview: false };
            let pose = p.pose("home");
            let mats = p.part_matrices(&pose, &M4::IDENTITY);
            if std::env::var_os("VIAFORM_PHOTO_DEBUG").is_some() {
                for (i, pp) in p.parts.iter().enumerate() {
                    if framed_in(pp, &hand, &p.links) {
                        let b = p.meshes[pp.mesh].aabb().transformed(&mats[i]);
                        eprintln!("framed {} {} {:?} {:?}", pp.name, pp.link, b.lo, b.hi);
                    }
                }
            }
            let cam = auto_camera(&p, &mats, &[], &hand, v3(0.55, -0.75, 0.3), V3::Z, 70.0, 16.0 / 9.0, 1.2);
            let still = render_stills(&job, &[("hero_home".into(), pose, cam, (960, 540), Some(4.0))]).unwrap();
            eprintln!("still {:?} in {:.1} s", still, t.elapsed().as_secs_f64());
        }
        if only.is_empty() || only == "film" {
            let job = PhotoJob { project: &p, spec: &spec, out_dir: out.clone(), preview: true };
            let ep = load_episode(&root.join("sim/episodes/tennis_catch.json"), &p).unwrap();
            let tc = ep.t_contact.unwrap_or(0.5);
            let s = resample_range(&ep, 30.0, 3.0, tc - 0.30, tc + 0.36);
            let ff = film_frames(&p, &ep, &s);
            let cams = film_cameras(&p, &ep, &ff, 30.0, 50.0, 16.0 / 9.0, &[]);
            let n = ff.len();
            let bar = move |i: usize, img: &mut Image| {
                // Hook check: a thin progress line at the bottom.
                let x1 = ((i + 1) as f64 / n as f64 * img.w as f64) as u32;
                for x in 0..x1.min(img.w) {
                    img.blend(x, img.h - 2, [230, 230, 235, 160]);
                }
            };
            let mp4 = render_episode_film(&job, &ep, &ff, &cams, 30.0, &bar, None, &out.join("catch_preview.mp4")).unwrap();
            eprintln!("film {} ({} frames) in {:.1} s", mp4.display(), n, t.elapsed().as_secs_f64());
        }
    }
}

/// Episode freeze-frames as stills: each request is (file name, film frame, camera, f-stop);
/// the prop is drawn at its recorded pose. One Blender run, `out_dir/<name>.png`.
pub fn render_episode_stills(job: &PhotoJob, episode: &Episode, stills: &[(String, FilmFrame, Camera, Option<f64>)]) -> Result<Vec<PathBuf>, String> {
    if stills.is_empty() {
        return Ok(vec![]);
    }
    let (w, h) = job.size();
    let class = prop_class(&episode.prop_kind);
    let frames = stills
        .iter()
        .map(|(name, f, cam, fstop)| {
            let props = f
                .prop
                .filter(|_| episode.prop_radius_mm > 0.0)
                .map(|m| vec![SceneProp { name: "prop".into(), kind: "sphere".into(), radius_mm: episode.prop_radius_mm, material_class: class.into(), matrix: round12(&m) }])
                .unwrap_or_default();
            (job.out_dir.join(format!("{name}.png")), None, f.mats.clone(), None, props, SceneCamera::from_camera(cam, *fstop))
        })
        .collect();
    let scene = build_scene(job, job.render_settings(w, h, job.still_samples(), false, 30), "stills", &job.out_dir, frames);
    run_blender(job, &scene, "episode_stills")
}
