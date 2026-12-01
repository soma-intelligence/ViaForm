//! Every drawing of the project as one PDF with all its sheets and one DXF per sheet, refreshed
//! against the saved design first; annotations that lost their edge are listed as warnings.

use std::path::Path;

use serde_json::json;
use viaform_drawing::Draw;

use crate::check::{Area, Check};
use crate::names::Names;
use crate::source::Source;

fn none() -> Check {
    Check::info(
        "drawing.none",
        Area::Drawing,
        "No drawing",
        "The project has no drawing, so the bundle has no drawings folder",
        "Create a drawing from the design to include it",
    )
    .at("drawing", None)
}

/// The drawing opened on a fresh engine and refreshed against the design.
fn opened(src: &mut Source, d: &viaform_drawing::Drawing) -> Result<Draw, String> {
    let mut draw = Draw::new();
    draw.doc = d.clone();
    draw.call(Some(&mut src.ws.cad), "update", &json!({})).map_err(|e| format!("{}: {}", d.name, e.message))?;
    Ok(draw)
}

fn orphan_checks(draw: &Draw, d: &viaform_drawing::Drawing) -> Vec<Check> {
    let name = if d.name.is_empty() { d.id.as_str() } else { d.name.as_str() };
    draw.orphans()
        .iter()
        .map(|o| {
            let owner = o["owner"].as_str().unwrap_or("");
            let why = o["why"].as_str().unwrap_or("its edge is gone");
            Check::warning(
                "drawing.orphan",
                Area::Drawing,
                &format!("{name}: {owner} lost its reference"),
                why,
                "Reattach or delete it in the drawing's Review list",
            )
            .at("drawing", Some(&d.id))
        })
        .collect()
}

/// Orphan warnings without writing anything (the `drawing.none` info when there is no drawing).
pub fn check_drawings(src: &mut Source) -> Result<Vec<Check>, String> {
    if src.drawings.is_empty() {
        return Ok(vec![none()]);
    }
    let mut all = src.drawings.clone();
    all.sort_by(|a, b| a.id.cmp(&b.id));
    let mut out = Vec::new();
    for d in &all {
        let draw = opened(src, d)?;
        out.extend(orphan_checks(&draw, d));
    }
    Ok(out)
}

/// `drawings/<name>.pdf` and `drawings/<name>-<sheet>.dxf` per drawing, sorted by id. Returns
/// the paths written (relative to `out`, sorted) and the checks.
pub fn write_drawings(src: &mut Source, names: &mut Names, out: &Path) -> Result<(Vec<String>, Vec<Check>), String> {
    if src.drawings.is_empty() {
        return Ok((Vec::new(), vec![none()]));
    }
    let dir = out.join("drawings");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut all = src.drawings.clone();
    all.sort_by(|a, b| a.id.cmp(&b.id));
    let mut files = Vec::new();
    let mut checks = Vec::new();
    for d in &all {
        let mut draw = opened(src, d)?;
        checks.extend(orphan_checks(&draw, d));
        let base = names.claim(if d.name.is_empty() { &d.id } else { &d.name });
        let pdf = dir.join(format!("{base}.pdf"));
        draw.call(None, "export.pdf", &json!({"path": pdf})).map_err(|e| format!("{}: {}", d.name, e.message))?;
        files.push(format!("drawings/{base}.pdf"));
        let sheets: Vec<(String, String)> = draw.doc.sheets.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        for (id, sheet_name) in sheets {
            let file = names.claim(&format!("{base}-{}", if sheet_name.is_empty() { &id } else { &sheet_name }));
            let path = dir.join(format!("{file}.dxf"));
            draw.call(None, "export.dxf", &json!({"sheet": id, "path": path})).map_err(|e| format!("{}: {}", d.name, e.message))?;
            files.push(format!("drawings/{file}.dxf"));
        }
    }
    files.sort();
    Ok((files, checks))
}
