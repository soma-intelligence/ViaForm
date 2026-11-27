//! The assembly guide: steps in the order the joints give from the grounded component, each new
//! component drawn as line art moved out along its joint (an exploded view on a scratch move of
//! the design, undone right after), and the pinned render of this design revision on the cover.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};
use viaform_core::asm::model::Assembly;
use viaform_drawing::Draw;
use viaform_drawing::pdf::{PdfImage, write_pdf_pages};

use crate::check::{Area, Check};
use crate::parts::body_bounds;
use crate::source::Source;

pub const NOTICE: &str = "Nothing is ordered automatically";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Step {
    pub number: usize,
    pub component: String,
    pub parent: Option<String>,
    pub joint: Option<String>,
    pub kind: Option<String>,
    pub explode: [f64; 3],
}

fn label(asm: &Assembly, id: &str) -> String {
    asm.components.iter().find(|c| c.id == id).map(|c| if c.name.is_empty() { c.id.clone() } else { c.name.clone() }).unwrap_or_else(|| id.to_string())
}

/// The steps without explode vectors: the ground first, then the joints in their order, then
/// whatever no joint reaches, by name, each with a warning.
pub fn order(asm: &Assembly) -> (Vec<Step>, Vec<Check>) {
    let mut checks = Vec::new();
    if asm.components.is_empty() {
        return (Vec::new(), checks);
    }
    let ground = asm.ground.clone().filter(|g| asm.components.iter().any(|c| &c.id == g));
    let ground = match ground {
        Some(g) => g,
        None => {
            let first = asm.components.iter().min_by(|a, b| label(asm, &a.id).cmp(&label(asm, &b.id))).map(|c| c.id.clone()).unwrap_or_default();
            checks.push(
                Check::warning(
                    "guide.no_ground",
                    Area::Guide,
                    "No grounded component",
                    &format!("The guide starts from {}, the first component by name", label(asm, &first)),
                    "Ground one component in Assemble",
                )
                .at("assemble", Some(&first)),
            );
            first
        }
    };
    let zero = [0.0; 3];
    let mut placed: BTreeSet<String> = BTreeSet::new();
    let mut steps = vec![Step { number: 1, component: label(asm, &ground), parent: None, joint: None, kind: None, explode: zero }];
    placed.insert(ground);
    // Joints in their order, again and again: each one whose parent is placed and whose child is
    // not adds the child. A joint closing a loop adds nothing.
    loop {
        let before = placed.len();
        for j in &asm.joints {
            if placed.contains(&j.parent) && !placed.contains(&j.child) && asm.components.iter().any(|c| c.id == j.child) {
                placed.insert(j.child.clone());
                steps.push(Step {
                    number: steps.len() + 1,
                    component: label(asm, &j.child),
                    parent: Some(label(asm, &j.parent)),
                    joint: Some(j.id.clone()),
                    kind: Some(j.kind.name().to_string()),
                    explode: zero,
                });
            }
        }
        if placed.len() == before {
            break;
        }
    }
    let mut rest: Vec<(String, String)> = asm.components.iter().filter(|c| !placed.contains(&c.id)).map(|c| (label(asm, &c.id), c.id.clone())).collect();
    rest.sort();
    for (name, id) in rest {
        checks.push(
            Check::warning(
                "guide.unjoined",
                Area::Guide,
                &format!("{name} is not joined"),
                &format!("No joint links {name} to the grounded component; the guide places it last"),
                &format!("Join {name} to the assembly in Assemble (J)"),
            )
            .at("assemble", Some(&id)),
        );
        steps.push(Step { number: steps.len() + 1, component: name, parent: None, joint: None, kind: None, explode: zero });
    }
    (steps, checks)
}

type Boxes = BTreeMap<String, ([f64; 3], [f64; 3])>;

/// Every body's bounding box in the world state.
fn body_boxes(src: &Source) -> Result<Boxes, String> {
    let state = src.ws.cad.world_state().map_err(|e| e.to_string())?;
    Ok(state.bodies.iter().filter_map(|b| body_bounds(&b.body).map(|bb| (b.name.clone(), bb))).collect())
}

fn union(names: &[String], boxes: &Boxes) -> Option<([f64; 3], [f64; 3])> {
    let mut out: Option<([f64; 3], [f64; 3])> = None;
    for n in names {
        if let Some((lo, hi)) = boxes.get(n) {
            out = Some(match out {
                None => (*lo, *hi),
                Some((a, b)) => ([a[0].min(lo[0]), a[1].min(lo[1]), a[2].min(lo[2])], [b[0].max(hi[0]), b[1].max(hi[1]), b[2].max(hi[2])]),
            });
        }
    }
    out
}

fn centre(b: ([f64; 3], [f64; 3])) -> [f64; 3] {
    [(b.0[0] + b.1[0]) / 2.0, (b.0[1] + b.1[1]) / 2.0, (b.0[2] + b.1[2]) / 2.0]
}

fn norm(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-9).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

fn bodies_of<'a>(asm: &'a Assembly, name: &str) -> &'a [String] {
    asm.components.iter().find(|c| c.name == name || (c.name.is_empty() && c.id == name)).map(|c| c.bodies.as_slice()).unwrap_or(&[])
}

/// The steps of the source's assembly with their explode vectors: along the joint axis (away
/// from the parent), else from parent centre to child centre, else +Z; at least 10 mm, else
/// 0.6 of the child's box diagonal.
pub fn steps(src: &Source) -> Result<(Vec<Step>, Vec<Check>), String> {
    let Some(asm) = &src.assembly else { return Ok((Vec::new(), Vec::new())) };
    let (mut steps, checks) = order(asm);
    let boxes = body_boxes(src)?;
    for s in steps.iter_mut().skip(1) {
        let child_box = union(bodies_of(asm, &s.component), &boxes);
        let parent_box = s.parent.as_deref().and_then(|p| union(bodies_of(asm, p), &boxes));
        let away = match (child_box, parent_box) {
            (Some(c), Some(p)) => {
                let (cc, pc) = (centre(c), centre(p));
                [cc[0] - pc[0], cc[1] - pc[1], cc[2] - pc[2]]
            }
            _ => [0.0; 3],
        };
        let axis = s.joint.as_deref().and_then(|j| asm.joints.iter().find(|x| x.id == j)).and_then(|j| norm([j.axis[0], j.axis[1], j.axis[2]]));
        let dir = match axis {
            Some(a) => {
                let d = a[0] * away[0] + a[1] * away[1] + a[2] * away[2];
                if d >= 0.0 { a } else { [-a[0], -a[1], -a[2]] }
            }
            None => norm(away).unwrap_or([0.0, 0.0, 1.0]),
        };
        let diag = child_box.map(|(lo, hi)| ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt()).unwrap_or(0.0);
        let len = (0.6 * diag).max(10.0);
        s.explode = [dir[0] * len, dir[1] * len, dir[2] * len];
        for v in &mut s.explode {
            if *v == 0.0 {
                *v = 0.0; // no negative zero in the files
            }
        }
    }
    Ok((steps, checks))
}

/// The design's current revision name in the pipeline ("Frame v12"): the first artifact of the
/// `design` stage that has a revision, as the Render stage records it.
pub fn design_revision(src: &Source) -> Option<String> {
    let flow = src.flow.as_ref()?;
    flow.graph().artifacts.iter().filter(|a| a.stage == "design").find_map(|a| {
        let n = flow.revision(&a.id);
        (n > 0).then(|| flow.revision_name(&a.id, n))
    })
}

/// Orders `created` values: numbers by value, ISO dates as text, numbers before text.
fn created_key(v: &Value) -> (u8, f64, String) {
    match v {
        Value::Number(n) => (0, n.as_f64().unwrap_or(0.0), String::new()),
        Value::String(s) => (1, 0.0, s.clone()),
        _ => (0, f64::NEG_INFINITY, String::new()),
    }
}

/// The cover image: the latest pinned render of the current design revision, else the latest
/// pinned one with a warning; none pinned is a warning too. Returns the PNG file name, its bytes
/// and the render's record (written as the bundle's `source/renders/index.json`).
pub fn cover(src: &Source) -> (Option<(String, Vec<u8>, Value)>, Vec<Check>) {
    let missing = || {
        Check::warning(
            "guide.cover_missing",
            Area::Guide,
            "No cover image",
            "No render is pinned for the assembly guide cover",
            "Render the assembly in Render and pin the image for the guide cover",
        )
        .at("render", None)
    };
    let Some(dir) = &src.renders else { return (None, vec![missing()]) };
    let index: Value = match std::fs::read(dir.join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(v) => v,
        None => return (None, vec![missing()]),
    };
    let rev = design_revision(src);
    let mut pinned: Vec<&Value> = index["renders"]
        .as_array()
        .map(|a| a.iter().filter(|r| r["pinned"].as_bool() == Some(true) && r["png"].as_str().is_some_and(|p| !p.is_empty() && !p.contains('/') && !p.contains(".."))).collect())
        .unwrap_or_default();
    pinned.sort_by(|a, b| {
        let (ka, kb) = (created_key(&a["created"]), created_key(&b["created"]));
        ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1)).then(ka.2.cmp(&kb.2))
    });
    let current = pinned.iter().rev().find(|r| rev.is_some() && r["designRevision"].as_str() == rev.as_deref());
    let (chosen, stale) = match current {
        Some(r) => (*r, false),
        None => match pinned.last() {
            Some(r) => (*r, true),
            None => return (None, vec![missing()]),
        },
    };
    let file = chosen["png"].as_str().unwrap_or_default().to_string();
    let Ok(bytes) = std::fs::read(dir.join(&file)) else { return (None, vec![missing()]) };
    let mut checks = Vec::new();
    if stale {
        let shows = chosen["designRevision"].as_str().unwrap_or("an earlier revision").to_string();
        checks.push(
            Check::warning(
                "guide.cover_stale",
                Area::Guide,
                "The cover image is out of date",
                &format!("The pinned render shows {shows}, not {}", rev.as_deref().unwrap_or("the current design")),
                &format!("Render again in Render: the cover shows {shows}"),
            )
            .at("render", None),
        );
    }
    let record = json!({
        "name": chosen["name"].as_str().unwrap_or("Cover"),
        "png": file,
        "designRevision": chosen["designRevision"],
        "pinned": true,
        "created": chosen["created"],
    });
    (Some((file, bytes, record)), checks)
}

/// RGB rows of a PNG, alpha flattened on white.
fn decode_png(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().map_err(|e| format!("cover image: {e}"))?;
    let size = r.output_buffer_size().ok_or("cover image: too large")?;
    let mut buf = vec![0; size];
    let info = r.next_frame(&mut buf).map_err(|e| format!("cover image: {e}"))?;
    let px = info.width as usize * info.height as usize;
    let mut rgb = Vec::with_capacity(px * 3);
    let over = |c: u8, a: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8;
    let line = info.line_size;
    let ch = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err("cover image: palette not expanded".into()),
    };
    for y in 0..info.height as usize {
        let row = &buf[y * line..y * line + info.width as usize * ch];
        for p in row.chunks(ch) {
            match ch {
                1 => rgb.extend([p[0]; 3]),
                2 => rgb.extend([over(p[0], p[1]); 3]),
                3 => rgb.extend_from_slice(p),
                _ => rgb.extend([over(p[0], p[3]), over(p[1], p[3]), over(p[2], p[3])]),
            }
        }
    }
    Ok((rgb, info.width, info.height))
}

fn call(d: &mut Draw, cad: Option<&mut solidcraft_engine::Session>, op: &str, p: Value) -> Result<Value, String> {
    d.call(cad, op, &p).map_err(|e| format!("assembly guide, {op}: {}", e.message))
}

/// Text the PDF's WinAnsi font can hold: other characters become `?`.
fn ansi(s: &str) -> String {
    s.chars().map(|c| if viaform_drawing::font::winansi(c).is_some() { c } else { '?' }).collect()
}

/// `guide/assembly-guide.pdf`, A4 landscape: the cover, then one page per step. When a cover
/// render is used, its PNG is copied to `source/renders/<file>` beside an `index.json` naming
/// it. Without an assembly, nothing is written and the `guide.no_assembly` info comes back.
pub fn write_guide(src: &mut Source, out: &Path) -> Result<Vec<Check>, String> {
    let Some(asm) = src.assembly.clone() else { return Ok(vec![no_assembly()]) };
    let (steps, mut checks) = steps(src)?;
    let (cover, cover_checks) = cover(src);
    checks.extend(cover_checks);

    let mut d = Draw::new();
    call(&mut d, None, "drawing.new", json!({"name": ansi(&src.stem), "size": "A4", "orientation": "landscape"}))?;
    let first = d.doc.sheets[0].id.clone();
    call(&mut d, None, "sheet.edit", json!({"sheet": first, "name": "Cover"}))?;
    call(&mut d, None, "sheet.title", json!({"sheet": first, "fields": {"title": ansi(&format!("{} assembly guide", src.stem))}}))?;
    call(&mut d, None, "annot.text", json!({"sheet": first, "at": [20, 185], "text": ansi(&format!("{} assembly guide", src.stem)), "height": 8}))?;
    call(&mut d, None, "annot.text", json!({"sheet": first, "at": [20, 175], "text": format!("{} steps", steps.len()), "height": 4}))?;
    call(&mut d, None, "annot.text", json!({"sheet": first, "at": [20, 22], "text": NOTICE, "height": 4}))?;

    let total = steps.len();
    let mut sheets = vec![first.clone()];
    let mut placed: Vec<String> = Vec::new();
    for s in &steps {
        let r = call(&mut d, None, "sheet.add", json!({"size": "A4", "orientation": "landscape", "name": format!("Step {}", s.number)}))?;
        let sheet = r["sheet"].as_str().ok_or("assembly guide: sheet.add gave no sheet")?.to_string();
        sheets.push(sheet.clone());
        let title = match (&s.parent, &s.kind, &s.joint) {
            (Some(p), Some(k), Some(j)) => format!("Step {} of {total}: join {} to {p} ({k}, {j})", s.number, s.component),
            _ if s.number == 1 => format!("Step 1: place {}", s.component),
            _ => format!("Step {} of {total}: place {}", s.number, s.component),
        };
        call(&mut d, None, "annot.text", json!({"sheet": sheet, "at": [15, 195], "text": ansi(&title), "height": 5}))?;
        let own: Vec<String> = bodies_of(&asm, &s.component).to_vec();
        placed.extend(own.iter().cloned());
        if placed.is_empty() {
            continue;
        }
        let moved = !own.is_empty() && s.explode != [0.0; 3];
        if moved {
            src.ws.cad_execute("solid.move", &json!({"bodies": own, "translate": s.explode}))?;
        }
        let view = call(&mut d, Some(&mut src.ws.cad), "view.base", json!({"sheet": sheet, "bodies": placed, "orientation": "iso_front_right", "at": [130, 110]}));
        if moved {
            src.ws.cad_execute("edit.undo", &json!({}))?;
        }
        view?;
        let parts = asm.components.iter().find(|c| c.name == s.component || (c.name.is_empty() && c.id == s.component)).map(|c| c.parts.clone()).unwrap_or_default();
        if !parts.is_empty() {
            let rows: Vec<Value> = parts.iter().enumerate().map(|(i, p)| json!({"item": i + 1, "part": ansi(&p.part), "qty": p.qty.max(1)})).collect();
            call(&mut d, None, "table.bom", json!({"sheet": sheet, "at": [215, 60], "rows": rows}))?;
        }
    }

    let mut pages = Vec::new();
    for (i, id) in sheets.iter().enumerate() {
        let name = d.doc.sheet(id).map_err(|e| e.message)?.name.clone();
        let scene = d.scene(id).map_err(|e| format!("assembly guide: {}", e.message))?;
        let mut images = Vec::new();
        if i == 0
            && let Some((_, bytes, _)) = &cover
        {
            let (rgb, w, h) = decode_png(bytes)?;
            let k = (250.0 / w as f64).min(140.0 / h as f64);
            let (iw, ih) = (w as f64 * k, h as f64 * k);
            images.push(PdfImage { rgb, width: w, height: h, rect_mm: [(297.0 - iw) / 2.0, 30.0 + (140.0 - ih) / 2.0, iw, ih] });
        }
        pages.push((name, scene, images));
    }
    let pdf = write_pdf_pages(&pages).map_err(|e| format!("assembly guide: {}", e.message))?;
    let dir = out.join("guide");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(dir.join("assembly-guide.pdf"), pdf).map_err(|e| format!("assembly-guide.pdf: {e}"))?;
    if let Some((file, bytes, record)) = &cover {
        // The render and an index naming only it, so a rebuild from the bundle finds the same cover.
        let rd = out.join("source").join("renders");
        std::fs::create_dir_all(&rd).map_err(|e| format!("{}: {e}", rd.display()))?;
        std::fs::write(rd.join(file), bytes).map_err(|e| format!("source/renders/{file}: {e}"))?;
        let mut index = serde_json::to_string_pretty(&json!({"version": 1, "renders": [record]})).map_err(|e| e.to_string())?;
        index.push('\n');
        std::fs::write(rd.join("index.json"), index).map_err(|e| format!("source/renders/index.json: {e}"))?;
    }
    Ok(checks)
}

fn no_assembly() -> Check {
    Check::info(
        "guide.no_assembly",
        Area::Guide,
        "No assembly guide",
        "The project has no assembly, so the bundle has no assembly guide",
        "Join the parts in Assemble to get an assembly guide",
    )
    .at("assemble", None)
}

/// The guide's order and cover checks, without drawing anything.
pub fn check_guide(src: &Source) -> Result<Vec<Check>, String> {
    if src.assembly.is_none() {
        return Ok(vec![no_assembly()]);
    }
    let (_, mut checks) = steps(src)?;
    checks.extend(cover(src).1);
    Ok(checks)
}
