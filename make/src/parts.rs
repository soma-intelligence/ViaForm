//! The parts of the bundle: one STEP per part, one 3MF per printed part laid on its print face
//! with the print hints inside, and `parts/print-hints.json`.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde_json::json;
use solidcore_record::Vec3;
use solidcraft_engine::io::{MeshObject, MeshQuality, export_mesh_at, weld, write_3mf_with};

use crate::check::{Area, Check};
use crate::names::Names;
use crate::settings::Settings;
use crate::source::Source;

/// The body the 3D board is in the design; never a part of its own.
pub const BOARD_BODY: &str = "PCB Board";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Part {
    /// The source name: the component, or the body without an assembly.
    pub key: String,
    /// The claimed file-safe name.
    pub file: String,
    pub bodies: Vec<String>,
    pub qty: u32,
    pub process: Process,
    pub material: String,
    pub nozzle_mm: f64,
    pub orientation: Orientation,
    /// 90 when the laid part fits the bed only turned a quarter turn about Z
    /// ([`crate::print::turn_on_bed`]); the print hints note it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_on_bed: Option<u32>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Process {
    Print,
    Machine,
    Buy,
    Unknown,
}

impl Process {
    /// Printed and not yet decided parts get a 3MF and the printability checks.
    pub fn printed(self) -> bool {
        matches!(self, Process::Print | Process::Unknown)
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Orientation {
    PrintFace { face: usize, down: [f64; 3] },
    AsModelled,
}

impl Orientation {
    pub fn name(&self) -> &'static str {
        match self {
            Orientation::PrintFace { .. } => "print_face",
            Orientation::AsModelled => "as_modelled",
        }
    }
}

fn bom_process(p: &str) -> Process {
    match p.to_ascii_lowercase().as_str() {
        "fdm" | "additive" | "sls" | "resin" | "sla" | "mjf" => Process::Print,
        "milling" | "cnc" => Process::Machine,
        _ => Process::Unknown,
    }
}

/// The parts of the design, sorted by key, with their file names claimed.
pub fn list(src: &Source) -> (Vec<Part>, Vec<Check>) {
    // (key, bodies, qty)
    let mut found: BTreeMap<String, (Vec<String>, u32)> = BTreeMap::new();
    match &src.assembly {
        Some(asm) => {
            for c in &asm.components {
                if c.bodies.is_empty() || c.pcb.is_some() || c.proxy.is_some() {
                    continue;
                }
                let key = if c.name.is_empty() { c.id.clone() } else { c.name.clone() };
                let slot = found.entry(key).or_insert_with(|| (c.bodies.clone(), 0));
                slot.1 += 1;
            }
        }
        None => {
            if let Ok(state) = src.ws.cad.world_state() {
                let hidden = &src.ws.cad.visibility.hidden_bodies;
                for b in &state.bodies {
                    if b.name == BOARD_BODY || b.body.is_mesh() || hidden.contains(&b.name) {
                        continue;
                    }
                    found.entry(b.name.clone()).or_insert_with(|| (vec![b.name.clone()], 0)).1 += 1;
                }
            }
        }
    }

    let s = &src.settings;
    let mut names = Names::new();
    let mut parts = Vec::new();
    let mut checks = Vec::new();
    for (key, (bodies, qty)) in found {
        let ps = s.parts.get(&key).cloned().unwrap_or_default();
        let line = src.bom.as_ref().and_then(|b| b.lines.iter().find(|l| !l.excluded && l.definitions.iter().any(|d| d == &key)));
        let process = match ps.process.as_deref() {
            Some("print") => Process::Print,
            Some("machine") => Process::Machine,
            Some("buy") => Process::Buy,
            _ => match line {
                Some(l) => match &l.made {
                    Some(m) => bom_process(&m.process),
                    None => Process::Buy,
                },
                None => Process::Unknown,
            },
        };
        if process == Process::Unknown {
            checks.push(
                Check::warning(
                    "print.process_unknown",
                    Area::Print,
                    &format!("{key} has no process"),
                    &format!("Nothing says whether {key} is printed, machined or bought; it is treated as printed"),
                    &format!("Choose Printed, Machined or Bought for {key} in Print Settings"),
                )
                .at("design", bodies.first().map(String::as_str)),
            );
        }
        let material = ps
            .material
            .clone()
            .or_else(|| line.and_then(|l| l.made.as_ref()).map(|m| m.material.clone()).filter(|m| !m.is_empty()))
            .unwrap_or_else(|| s.material.clone());
        let nozzle_mm = ps.nozzle_mm.unwrap_or(s.nozzle_mm);
        let orientation = if ps.orientation.as_deref() == Some("as_modelled") {
            Orientation::AsModelled
        } else {
            print_face(src, &bodies).map(|(_, o)| o).unwrap_or(Orientation::AsModelled)
        };
        let file = names.claim(&key);
        parts.push(Part { key, file, bodies, qty, process, material, nozzle_mm, orientation, turn_on_bed: None });
    }
    (parts, checks)
}

/// The first body of `bodies` with a print face that can be found: its name and orientation.
/// `Err` holds why a marked face could not be found.
fn print_face(src: &Source, bodies: &[String]) -> Result<(String, Orientation), String> {
    let state = src.ws.cad.world_state().map_err(|e| e.to_string())?;
    let mut why = None;
    for name in bodies {
        let Some(b) = state.bodies.iter().find(|b| &b.name == name) else { continue };
        match src.ws.cad.doc.print_face(&state, b) {
            None => {}
            Some(Ok(f)) => {
                let n = [f.normal.x, f.normal.y, f.normal.z];
                return Ok((name.clone(), Orientation::PrintFace { face: f.index, down: n }));
            }
            Some(Err(e)) => why = Some(format!("the print face of {name} can't be found: {e}")),
        }
    }
    Err(why.unwrap_or_else(|| "no print face".into()))
}

/// Where a part's Fix goes: its assembly component, else its body in Design.
fn part_target(src: &Source, part: &Part, check: Check) -> Check {
    if src.assembly.is_some() { check.at("assemble", Some(&part.key)) } else { check.at("design", part.bodies.first().map(String::as_str)) }
}

/// An error check when a body of `part` is not in the design, or (with `geometry`) when the
/// part has no geometry to write; None when its files can be written.
pub fn geometry_check(src: &Source, part: &Part, geometry: bool) -> Option<Check> {
    let state = match src.ws.cad.world_state() {
        Ok(s) => s,
        Err(e) => {
            let c = Check::error("part.no_geometry", Area::Print, &format!("{} can't be read from the design", part.key), &e.to_string(), "Open Design and fix the timeline error, then build");
            return Some(c.at("design", None));
        }
    };
    let mut solid = false;
    for name in &part.bodies {
        let Some(b) = state.bodies.iter().find(|b| &b.name == name) else {
            let c = Check::error(
                "part.missing_body",
                Area::Print,
                &format!("{} names a body the design does not have", part.key),
                &format!("{} lists the body \"{name}\", which is not in the design", part.key),
                &format!("Add {name} back in Design, or take it out of {} in Assemble", part.key),
            );
            return Some(part_target(src, part, c));
        };
        solid |= !geometry || body_bounds(&b.body).is_some();
    }
    (!solid).then(|| {
        let c = Check::error(
            "part.no_geometry",
            Area::Print,
            &format!("{} has no geometry", part.key),
            &format!("The bodies of {} give no solid to write", part.key),
            &format!("Model {} in Design, or remove it from the assembly", part.key),
        );
        part_target(src, part, c)
    })
}

/// [`laid_mesh`], with a failure turned into an error check on the part.
pub fn laid_mesh_or_check(src: &Source, part: &Part) -> Result<Laid, Check> {
    laid_mesh(src, part).map_err(|e| {
        let c = Check::error("part.no_geometry", Area::Print, &format!("{} can't be meshed for printing", part.key), &e, &format!("Check the bodies of {} in Design", part.key));
        part_target(src, part, c)
    })
}

type Laid = (Vec<[f64; 3]>, Vec<[u32; 3]>, Orientation, Option<Check>);

/// The part's bodies as one mesh, laid on the bed: with a print face, turned so the face looks
/// down (-Z), its lowest point at Z = 0 and its box centred over X = Y = 0. Without one, or when
/// the face is gone, as modelled with its lowest point at Z = 0 and a warning.
pub fn laid_mesh(src: &Source, part: &Part) -> Result<Laid, String> {
    let state = src.ws.cad.world_state().map_err(|e| e.to_string())?;
    let mut pos: Vec<[f64; 3]> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for name in &part.bodies {
        let b = state.bodies.iter().find(|b| &b.name == name).ok_or_else(|| format!("{}: the design has no body \"{name}\"", part.key))?;
        let m = export_mesh_at(&b.body, MeshQuality::Standard).map_err(|e| format!("{name}: {e}"))?;
        let (p, t) = weld(&m.positions, &m.triangles, (b.body.size() * 1e-6).max(1e-7));
        let base = u32::try_from(pos.len()).map_err(|_| "mesh too large".to_string())?;
        pos.extend(p.iter().map(|v| [v.x, v.y, v.z]));
        tris.extend(t.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
    }
    if pos.is_empty() {
        return Err(format!("{} has no geometry", part.key));
    }

    let wanted = src.settings.parts.get(&part.key).and_then(|p| p.orientation.as_deref()) != Some("as_modelled");
    let face = if wanted { Some(print_face(src, &part.bodies)) } else { None };
    let (orientation, warning) = match face {
        Some(Ok((_, o))) => (o, None),
        other => {
            let detail = match other {
                Some(Err(why)) if why != "no print face" => format!("{} is written as modelled: {why}", part.key),
                None => format!("{} is written as modelled, as Print Settings ask", part.key),
                _ => format!("{} has no print face; it is written as modelled", part.key),
            };
            let w = wanted.then(|| {
                Check::warning(
                    "print.no_print_face",
                    Area::Print,
                    &format!("{} has no print face", part.key),
                    &detail,
                    "Mark the face that sits on the bed with Print Face in Design",
                )
                .at("design", part.bodies.first().map(String::as_str))
            });
            (Orientation::AsModelled, w)
        }
    };

    if let Orientation::PrintFace { down, .. } = &orientation {
        let r = turn_down(*down);
        for p in &mut pos {
            *p = [dot(r[0], *p), dot(r[1], *p), dot(r[2], *p)];
        }
        let (lo, hi) = bounds(&pos);
        let shift = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, lo[2]];
        for p in &mut pos {
            *p = [p[0] - shift[0], p[1] - shift[1], p[2] - shift[2]];
        }
    } else {
        let (lo, _) = bounds(&pos);
        for p in &mut pos {
            p[2] -= lo[2];
        }
    }
    Ok((pos, tris, orientation, warning))
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The lowest and highest corner of a body, from its display mesh; None when it has none.
pub fn body_bounds(body: &solidcraft_engine::kernel::Body) -> Option<([f64; 3], [f64; 3])> {
    let m = export_mesh_at(body, MeshQuality::Standard).ok()?;
    let pos: Vec<[f64; 3]> = m.positions.iter().map(|v| [v.x, v.y, v.z]).collect();
    (!pos.is_empty()).then(|| bounds(&pos))
}

/// The lowest and highest corner of the points.
pub fn bounds(pos: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pos {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

/// The rotation (rows) turning unit vector `n` to -Z by the shortest way; a vector already
/// pointing down is left as it is, one pointing straight up turns half a turn about X.
fn turn_down(n: [f64; 3]) -> [[f64; 3]; 3] {
    let len = dot(n, n).sqrt();
    let n = if len > 0.0 { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0, 0.0, -1.0] };
    let c = -n[2];
    // v = n x (0, 0, -1)
    let v = [-n[1], n[0], 0.0];
    let s2 = dot(v, v);
    if s2 <= 1e-24 {
        return if c > 0.0 { [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] } else { [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]] };
    }
    // Rodrigues: R = I + [v]x + [v]x^2 (1 - c) / s^2
    let k = (1.0 - c) / s2;
    let vx = [[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]];
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let mut sq = 0.0;
            for m in 0..3 {
                sq += vx[i][m] * vx[m][j];
            }
            r[i][j] = if i == j { 1.0 } else { 0.0 } + vx[i][j] + sq * k;
        }
    }
    r
}

/// `parts/step/<file>.step` through the design's own STEP export.
pub fn write_step(src: &mut Source, part: &Part, out: &Path) -> Result<(), String> {
    let dir = out.join("parts").join("step");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{}.step", part.file));
    src.ws.cad_execute("file.export_step", &json!({"path": path, "bodies": part.bodies})).map(|_| ())
}

/// `parts/3mf/<file>.3mf`: the laid mesh as one object named after the part, with the print
/// hints as 3MF metadata. Returns the print face warning, if any.
pub fn write_3mf(src: &Source, part: &Part, out: &Path) -> Result<Option<Check>, String> {
    let (pos, tris, orientation, warning) = laid_mesh(src, part)?;
    let object = MeshObject {
        name: part.key.clone(),
        positions: pos.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect(),
        triangles: tris,
        color: None,
        transparency: 0.0,
        looks: Vec::new(),
        tri_looks: Vec::new(),
        tri_faces: Vec::new(),
        faces: 0,
    };
    let nozzle = format!("{}", part.nozzle_mm);
    let layer = format!("{}", src.settings.layer_mm);
    let qty = format!("{}", part.qty);
    let meta: [(&str, &str); 7] = [
        ("Title", &part.key),
        ("Application", "ViaForm"),
        ("viaform:material", &part.material),
        ("viaform:nozzle_mm", &nozzle),
        ("viaform:layer_mm", &layer),
        ("viaform:orientation", orientation.name()),
        ("viaform:quantity", &qty),
    ];
    let bytes = write_3mf_with(&[object], &meta).map_err(|e| format!("{}: {e}", part.key))?;
    let dir = out.join("parts").join("3mf");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(dir.join(format!("{}.3mf", part.file)), bytes).map_err(|e| format!("{}: {e}", part.file))?;
    Ok(warning)
}

/// `parts/print-hints.json` for the printed parts, sorted by file.
pub fn write_hints(parts: &[Part], s: &Settings, out: &Path) -> Result<(), String> {
    let mut printed: Vec<&Part> = parts.iter().filter(|p| p.process.printed()).collect();
    printed.sort_by(|a, b| a.file.cmp(&b.file));
    let rows: Vec<serde_json::Value> = printed
        .iter()
        .map(|p| {
            let mut row = json!({
                "file": p.file,
                "key": p.key,
                "qty": p.qty,
                "material": p.material,
                "nozzle_mm": p.nozzle_mm,
                "orientation": p.orientation,
                "process": p.process,
            });
            if let Some(t) = p.turn_on_bed {
                row["turn_on_bed"] = json!(t);
            }
            row
        })
        .collect();
    let doc = json!({"printer": s.printer, "bed_mm": s.bed_mm, "layer_mm": s.layer_mm, "parts": rows});
    let dir = out.join("parts");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(dir.join("print-hints.json"), text).map_err(|e| e.to_string())
}
