mod fixture;

use fixture::{Fixture, tmp};
use serde_json::json;
use viaform_make::{Names, Severity, Source, drawings};

#[test]
fn drawings_export_as_pdf_and_dxf() {
    let p = fixture::project(&tmp("drw-files"), Fixture { drawing: true, ..Fixture::default() });
    let mut src = Source::open(&p, None).unwrap();
    let out = tmp("drw-files-out");
    let (files, checks) = drawings::write_drawings(&mut src, &mut Names::new(), &out).unwrap();
    assert!(checks.is_empty(), "{checks:#?}");
    let pdf: Vec<_> = files.iter().filter(|f| f.ends_with(".pdf")).collect();
    let dxf: Vec<_> = files.iter().filter(|f| f.ends_with(".dxf")).collect();
    assert_eq!(pdf.len(), 1, "{files:?}");
    assert_eq!(dxf.len(), 1, "{files:?}");
    assert!(pdf[0].starts_with("drawings/Base-drawing"), "{files:?}");
    let doc = lopdf::Document::load(out.join(pdf[0])).unwrap();
    assert_eq!(doc.get_pages().len(), 1);
    let text = std::fs::read_to_string(out.join(dxf[0])).unwrap();
    assert!(text.starts_with("  0\nSECTION"), "{}", &text[..40.min(text.len())]);

    let again = tmp("drw-files-again");
    let mut src2 = Source::open(&p, None).unwrap();
    let (files2, _) = drawings::write_drawings(&mut src2, &mut Names::new(), &again).unwrap();
    assert_eq!(files, files2);
    for f in &files {
        assert_eq!(std::fs::read(out.join(f)).unwrap(), std::fs::read(again.join(f)).unwrap(), "{f}");
    }
}

#[test]
fn no_drawing_is_an_info() {
    let p = fixture::project(&tmp("drw-none"), Fixture::default());
    let mut src = Source::open(&p, None).unwrap();
    let (files, checks) = drawings::write_drawings(&mut src, &mut Names::new(), &tmp("drw-none-out")).unwrap();
    assert!(files.is_empty());
    assert_eq!(checks.len(), 1);
    assert_eq!((checks[0].id.as_str(), checks[0].severity), ("drawing.none", Severity::Info));
    assert!(!checks[0].hint.is_empty());
}

#[test]
fn an_orphaned_dimension_warns() {
    let dir = tmp("drw-orphan");
    let path = dir.join("Block.viaform");
    let mut ws = viaform_core::Workspace::default();
    ws.cad_execute("solid.box", &json!({"length": 30, "width": 20, "height": 10, "body_name": "Block"})).unwrap();
    let mut d = viaform_drawing::Draw::new();
    d.call(None, "drawing.new", &json!({"name": "Block drawing", "size": "A3", "orientation": "landscape"})).unwrap();
    let sheet = d.doc.sheets[0].id.clone();
    let v = d.call(Some(&mut ws.cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [200, 150]})).unwrap();
    let v = v["view"].as_str().unwrap().to_string();
    let pick = |d: &mut viaform_drawing::Draw, ws: &mut viaform_core::Workspace, at: [f64; 2]| {
        let r = d.call(Some(&mut ws.cad), "sheet.pick", &json!({"sheet": sheet, "at": at, "tolerance_mm": 1.0})).unwrap();
        r["hits"].as_array().unwrap().iter().find(|h| h["kind"] == "edge").cloned().unwrap()["ref"].clone()
    };
    let a = pick(&mut d, &mut ws, [185.0, 150.0]);
    let b = pick(&mut d, &mut ws, [215.0, 150.0]);
    d.call(Some(&mut ws.cad), "dim.add", &json!({"kind": "linear", "view": v, "refs": [a, b], "at": [200, 170], "orient": "horizontal"})).unwrap();
    // Fillet the dimensioned front left edge, so the dimension loses it.
    ws.cad_execute("solid.fillet", &json!({"edges": [[0, 0, 5]], "radius": 3})).unwrap();
    fixture::save(&mut ws, &path, Fixture::default());
    d.call(None, "save", &json!({"path": path.to_str().unwrap()})).unwrap();

    let mut src = Source::open(&path, None).unwrap();
    let (_, checks) = drawings::write_drawings(&mut src, &mut Names::new(), &tmp("drw-orphan-out")).unwrap();
    let o = checks.iter().find(|c| c.id == "drawing.orphan").unwrap_or_else(|| panic!("no orphan in {checks:#?}"));
    assert_eq!(o.severity, Severity::Warning);
    assert_eq!(o.hint, "Reattach or delete it in the drawing's Review list");
    assert_eq!(o.target.as_ref().unwrap().stage, "drawing");
}
