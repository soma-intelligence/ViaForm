//! Report configuration: everything optional. A project with no config gets the default
//! dossier (principal views, automatic sections, exploded view, steps, BOM, checks).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Project input (assembly JSON, GLB, STL or folder), relative to the config file.
    pub input: Option<PathBuf>,
    /// Mesh file to use with an assembly JSON (else found next to it).
    pub meshes: Option<PathBuf>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    /// Drawing number prefix; parts without a part number get prefix + index.
    pub part_prefix: Option<String>,
    pub drawing_no: Option<String>,
    pub revision: Option<String>,
    pub organisation: Option<String>,
    /// Date printed in title blocks (kept fixed for deterministic output; default: today).
    pub date: Option<String>,
    /// Object name substrings left out of every view and check (fixtures, coupons).
    pub exclude: Vec<String>,
    /// Accent colour (hex), used for highlights in the technical sheets.
    pub accent: Option<String>,
    /// Named pose to draw the views in (default: home).
    pub view_pose: Option<String>,
    pub views: Vec<ViewSpec>,
    pub sections: SectionSpec,
    /// Reference dimensions to compare with the measured ones (for example human targets).
    pub targets: Vec<Target>,
    /// Named groups of parts (by name substring), coloured and labelled in a mapping sheet.
    pub groups: Vec<Group>,
    pub rom: Vec<RomSpec>,
    pub episodes: Vec<EpisodeSpec>,
    /// FEA results file (see docs/report/README.md for the schema).
    pub fea: Option<PathBuf>,
    /// Extra charts read from JSON files.
    pub charts: Vec<ChartSpec>,
    /// Actuator file with a torque-speed curve.
    pub actuator: Option<PathBuf>,
    /// Allowed prop penetration for contact truth: name substring of a part or material ("*"
    /// matches every part, for a tolerance between simulator collision shapes and the CAD
    /// meshes), allowed compression (mm). `ignore: true` leaves matching parts out of contact
    /// truth (parts the simulator has no collision body for, such as flexible tendons drawn at
    /// their home shape).
    pub soft: Vec<SoftSpec>,
    pub checks: CheckSpec,
    pub photo: PhotoSpec,
    /// Which outputs to make (default all): views, sections, exploded, steps, bom, rom, xray,
    /// groups, fea, charts, episodes, photo.
    pub only: Vec<String>,
    /// Extra free notes printed on the cover sheet.
    pub notes: Vec<String>,
    /// Exact B-rep source (SolidCraft .sc, STEP, IGES, FreeCAD, Rhino) for the orthographic
    /// sheet, drawn by viaform-drawing; the project input stays the mesh source. Defaults to
    /// the input when the input itself is exact.
    pub exact_source: Option<PathBuf>,
    /// Largest exact source read, in MB (default 300): a huge tessellated STEP is skipped.
    pub exact_max_mb: Option<f64>,
    /// Text in the corner of every film frame and on every episode sheet (for example a
    /// status line saying the data are interim).
    pub film_banner: Option<String>,
    /// Lines of a title card shown before each episode film (empty: no card).
    pub title_card: Vec<String>,
    /// Seconds the title card stays on screen (default 2.5).
    pub title_card_s: Option<f64>,
    /// Refuse episodes whose declared CAD (`cad_assembly`) is not the project's file (default
    /// true; episodes that declare nothing are accepted with a warning).
    pub check_episode_cad: Option<bool>,
    /// Pose for the exploded view and the assembly steps (default home).
    pub exploded_view: Option<[f64; 3]>,
    /// Quality: "final" or "preview" (smaller images, fewer samples).
    pub quality: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewSpec {
    pub name: String,
    /// Direction from the subject toward the viewer.
    pub dir: [f64; 3],
    pub up: [f64; 3],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SectionSpec {
    /// Section plane normal (default: the longest axis of the assembly).
    pub axis: Option<[f64; 3]>,
    /// Stations along the axis (mm, project frame). Empty: automatic.
    pub stations: Vec<f64>,
    /// Number of automatic stations (default 3).
    pub count: Option<usize>,
    /// Limit sections to parts whose link is one of these (empty: all).
    pub links: Vec<String>,
    /// Labels for the stations.
    pub labels: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    pub name: String,
    /// Reference value (mm).
    pub value: f64,
    /// Measured as the extent of `parts` (substrings; empty: all) along `axis`.
    pub axis: [f64; 3],
    pub parts: Vec<String>,
    pub links: Vec<String>,
    pub tolerance: Option<f64>,
    pub source: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub name: String,
    pub label: String,
    /// What the group stands for (for example the human muscle it replaces).
    pub reference: String,
    pub match_names: Vec<String>,
    pub color: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RomSpec {
    pub name: String,
    /// Joints swept together from their lower to their upper limit (or `range`).
    pub joints: Vec<String>,
    pub range: Option<[f64; 2]>,
    pub steps: Option<usize>,
    pub view: Option<[f64; 3]>,
    pub up: Option<[f64; 3]>,
    /// Base pose name for the joints not swept.
    pub pose: Option<String>,
    /// Links shown (empty: all).
    pub links: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EpisodeSpec {
    pub file: PathBuf,
    pub label: Option<String>,
    /// Contact truth tolerance for the prop gap when in contact (mm, default 0.5).
    pub gap_tol_mm: Option<f64>,
    /// Make a film of this episode with the photoreal backend.
    pub film: bool,
    /// Slow motion factor for the film.
    pub slow: Option<f64>,
    /// Two link names whose frame distance is plotted as the grip aperture (optional).
    pub aperture_links: Vec<String>,
    /// Seconds of episode time after first contact to play (default: to the end).
    pub after_contact_s: Option<f64>,
    /// Series for the episode sheet and the film bars (frame keys such as "tendon_N.FDP2";
    /// empty: the first numeric series).
    pub series: Vec<String>,
    /// Episode time (s) of the freeze-frame still (default: first contact + 0.15 s).
    pub still_t: Option<f64>,
    /// Recorded body name to project link name, for bodies named differently from the links.
    pub link_map: std::collections::BTreeMap<String, String>,
}

impl EpisodeSpec {
    /// A spec whose `file` is a folder stands for every episode in it: the order and labels of
    /// its `index.json` (`episodes: [{file, label}]`) when present, else every other `*.json`
    /// by name. The folder spec's settings apply to each.
    pub fn expand(&self) -> Vec<EpisodeSpec> {
        if !self.file.is_dir() {
            return vec![self.clone()];
        }
        let mut files: Vec<(std::path::PathBuf, Option<String>)> = Vec::new();
        let idx = self.file.join("index.json");
        if let Ok(v) = std::fs::read_to_string(&idx).map_err(|_| ()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|_| ())) {
            for e in v.get("episodes").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                if let Some(f) = e.get("file").and_then(|x| x.as_str()) {
                    files.push((self.file.join(f), e.get("label").and_then(|x| x.as_str()).map(|x| x.to_string())));
                }
            }
        }
        if files.is_empty() {
            let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(&self.file).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e == "json").unwrap_or(false) && p.file_name().map(|n| n != "index.json").unwrap_or(true)).collect()).unwrap_or_default();
            v.sort();
            files = v.into_iter().map(|p| (p, None)).collect();
        }
        files.into_iter().map(|(f, l)| EpisodeSpec { file: f, label: l.or_else(|| self.label.clone()), ..self.clone() }).collect()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartSpec {
    pub title: String,
    pub file: PathBuf,
    /// JSON pointer to an array of points [[x, y], ...] or to an array of objects.
    pub pointer: String,
    pub x: Option<String>,
    pub y: Vec<String>,
    pub x_label: Option<String>,
    pub y_label: Option<String>,
    /// "line" (default), "bar" or "histogram".
    pub kind: Option<String>,
    /// Several series, each from its own pointer (overrides pointer, x, y).
    pub series: Vec<SeriesSpec>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SeriesSpec {
    pub name: String,
    pub pointer: String,
    pub x: Option<String>,
    pub y: String,
    pub dashed: bool,
    /// Multiply x and y (unit changes).
    pub x_scale: Option<f64>,
    pub y_scale: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SoftSpec {
    pub matches: String,
    pub compression_mm: f64,
    pub ignore: bool,
    /// Why (printed in the check metrics and the README).
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckSpec {
    /// Interference: overlap deeper than this is an error (mm, default 0.2).
    pub interference_tol_mm: Option<f64>,
    /// Name substring pairs allowed to overlap (press fits, flexible skins).
    pub allow_overlap: Vec<[String; 2]>,
    pub min_wall_mm: Option<f64>,
    pub max_overhang_deg: Option<f64>,
    pub min_hole_mm: Option<f64>,
    pub rom_steps: Option<usize>,
    /// Checks to skip by id.
    pub skip: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoSpec {
    pub enabled: Option<bool>,
    /// Blender executable (default: $BLENDER, then blender on PATH, then /opt/homebrew/bin/blender).
    pub blender: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub stills: Vec<StillSpec>,
    /// Turntable film of the home pose when there is no episode film.
    pub turntable: Option<bool>,
    /// Background: "dark" or "light".
    pub background: Option<String>,
    /// Parts (name substrings or link names) that films and freeze-frames keep in frame; the
    /// rest may leave it. Stills use their own `frame` (empty: everything).
    pub frame_parts: Vec<String>,
    /// Parts (name or material substrings) left out of every image whose pose is not the home
    /// pose: parts modelled in their home shape that bend in reality (tendons, cables), which a
    /// rigid placement would show cutting through the moved links.
    pub hide_posed: Vec<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub samples: Option<u32>,
    pub film_samples: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StillSpec {
    pub name: String,
    pub pose: Option<String>,
    /// Camera direction from the subject toward the camera.
    pub dir: [f64; 3],
    pub up: Option<[f64; 3]>,
    pub lens_mm: Option<f64>,
    pub fstop: Option<f64>,
    /// Parts to frame (name substrings; empty: all visible).
    pub frame: Vec<String>,
    pub margin: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Config {
    pub fn load(path: &std::path::Path) -> Result<Config, String> {
        let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut c: Config = serde_json::from_str(&t).map_err(|e| format!("{}: {e}", path.display()))?;
        let base = path.parent().unwrap_or(std::path::Path::new("."));
        let fix = |p: &mut PathBuf| {
            if p.is_relative() {
                *p = base.join(&*p);
            }
        };
        if let Some(p) = c.input.as_mut() {
            fix(p);
        }
        if let Some(p) = c.meshes.as_mut() {
            fix(p);
        }
        if let Some(p) = c.fea.as_mut() {
            fix(p);
        }
        if let Some(p) = c.exact_source.as_mut() {
            fix(p);
        }
        if let Some(p) = c.actuator.as_mut() {
            fix(p);
        }
        for e in &mut c.episodes {
            fix(&mut e.file);
        }
        for ch in &mut c.charts {
            fix(&mut ch.file);
        }
        Ok(c)
    }
    pub fn wants(&self, what: &str) -> bool {
        self.only.is_empty() || self.only.iter().any(|x| x == what)
    }
    pub fn preview(&self) -> bool {
        self.quality.as_deref() == Some("preview")
    }
}
