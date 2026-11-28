//! Exact orthographic drawings through `viaform-drawing` (the drawing engine of the apps).
//!
//! When the project has an exact B-rep source (a SolidCraft design `.sc`, or a STEP, IGES,
//! FreeCAD or Rhino file), the orthographic sheet comes from `viaform-drawing`: exact hidden
//! lines, ISO 5457 sheet and ISO 7200 title block, ISO 5455 scale, written to PDF and DXF by
//! that crate. viaform-report only drives its public command API (`viaform_drawing::call`); it
//! adds no drawing code of its own here. Mesh-only projects (GLB, STL) keep the report's own
//! rasterised views, since the drawing engine draws exact bodies only.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Result of an exact drawing run: files written, the views made, warnings.
#[derive(Debug, Default)]
pub struct ExactOut {
    pub pdf: Option<PathBuf>,
    pub dxf: Option<PathBuf>,
    pub views: usize,
    pub bodies: usize,
    pub warnings: Vec<String>,
}

/// Extensions the drawing engine reads as exact B-rep (through SolidCraft `doc.open`).
pub fn is_exact_source(p: &Path) -> bool {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(e.as_str(), "sc" | "solidcraft" | "step" | "stp" | "igs" | "iges" | "fcstd" | "3dm")
}

/// Title block fields the report passes on.
pub struct Title<'a> {
    pub title: &'a str,
    pub number: &'a str,
    pub revision: &'a str,
    pub date: &'a str,
    pub company: &'a str,
    pub mass: Option<String>,
}

#[cfg(feature = "exact")]
pub fn exact_drawing(src: &Path, t: &Title, out_dir: &Path, stem: &str) -> Result<ExactOut, String> {
    use solidcraft_engine::Session;
    use viaform_drawing::Draw;

    let mut res = ExactOut::default();
    let mut cad = Session::default();
    cad.execute("doc.open", &json!({"path": src.to_string_lossy()})).map_err(|e| format!("{}: {e}", src.display()))?;
    let mut d = Draw::new();
    let ok = |v: Value| -> Result<Value, String> {
        match v.get("ok") {
            Some(x) => Ok(x.clone()),
            None => Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("drawing error").to_string()),
        }
    };
    ok(viaform_drawing::call(&mut d, None, "drawing.new", &json!({"name": t.title, "size": "A3", "orientation": "landscape", "standard": "iso", "projection": "first", "units": "mm"})))?;
    let sheet = d.doc.sheets.first().map(|s| s.id.clone()).ok_or("drawing has no sheet")?;
    let mut fields = json!({"title": t.title, "number": t.number, "revision": t.revision, "date": t.date, "company": t.company, "drawn_by": "viaform-report"});
    if let Some(m) = &t.mass {
        fields["mass"] = json!(m);
    }
    ok(viaform_drawing::call(&mut d, None, "sheet.title", &json!({"sheet": sheet, "fields": fields})))?;
    // Front view first at 1:1 to measure it, then one ISO 5455 scale so that four views fit a
    // 2 x 2 grid clear of the title block, then the projected views (first angle).
    let base = ok(viaform_drawing::call(&mut d, Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [110, 200]})))?;
    let base_id = base.get("view").and_then(|v| v.as_str()).map(|s| s.to_string()).or_else(|| d.doc.sheets[0].views.first().map(|v| v.id.clone())).ok_or("no base view id")?;
    res.views += 1;
    let bb = d.scene(&sheet).map_err(|e| e.message)?.views.iter().find(|v| v.id == base_id).map(|v| v.bbox).ok_or("base view has no box")?;
    let (w, h) = ((bb[2] - bb[0]).abs().max(1e-3), (bb[3] - bb[1]).abs().max(1e-3));
    let (cw, ch) = (165.0, 90.0);
    let fit = (cw / w).min(ch / h).min(ch / w.max(h));
    let scale = iso_scale(fit);
    ok(viaform_drawing::call(&mut d, Some(&mut cad), "view.edit", &json!({"view": base_id, "scale": scale})))?;
    for at in [[290.0, 200.0], [110.0, 95.0], [290.0, 95.0]] {
        match ok(viaform_drawing::call(&mut d, Some(&mut cad), "view.projected", &json!({"parent": base_id, "at": at}))) {
            Ok(_) => res.views += 1,
            Err(e) => res.warnings.push(format!("exact drawing: projected view at {at:?}: {e}")),
        }
    }
    if let Some(p) = &d.prep {
        res.bodies = p.set.bodies.len();
        if !p.set.skipped.is_empty() {
            res.warnings.push(format!("exact drawing: {} mesh bodies have no exact B-rep and are left out of it", p.set.skipped.len()));
        }
    }
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let pdf = out_dir.join(format!("{stem}-drawing.pdf"));
    ok(viaform_drawing::call(&mut d, Some(&mut cad), "export.pdf", &json!({"path": pdf.to_string_lossy()})))?;
    res.pdf = Some(pdf);
    let dxf = out_dir.join(format!("{stem}-drawing.dxf"));
    match ok(viaform_drawing::call(&mut d, Some(&mut cad), "export.dxf", &json!({"sheet": sheet, "path": dxf.to_string_lossy()}))) {
        Ok(_) => res.dxf = Some(dxf),
        Err(e) => res.warnings.push(format!("exact drawing DXF: {e}")),
    }
    Ok(res)
}

#[cfg(not(feature = "exact"))]
pub fn exact_drawing(_src: &Path, _t: &Title, _out_dir: &Path, _stem: &str) -> Result<ExactOut, String> {
    Err("built without the `exact` feature (viaform-drawing)".into())
}

/// The largest ISO 5455 scale not above `fit` (model to paper), as drawing text ("1:5", "2:1").
pub fn iso_scale(fit: f64) -> String {
    let up = [50.0, 20.0, 10.0, 5.0, 2.0];
    for k in up {
        if fit >= k {
            return format!("{k}:1");
        }
    }
    let down = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0];
    for k in down {
        if fit >= 1.0 / k {
            return format!("1:{k}");
        }
    }
    "1:1000".into()
}
