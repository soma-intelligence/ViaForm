//! Milestone M1: the document, sheets, the design read in process and the views.

use serde_json::json;
use viaform_drawing::{Draw, Drawing, commands};

fn new_drawing() -> Draw {
    let mut d = Draw::new();
    d.call(None, "drawing.new", &json!({"name": "Palm", "size": "A3", "orientation": "landscape", "standard": "iso", "projection": "first"}))
        .unwrap();
    d
}

#[test]
fn new_drawing_has_one_a3_sheet_and_round_trips() {
    let mut d = Draw::new();
    let r = d
        .call(None, "drawing.new", &json!({"name": "Palm", "size": "A3", "orientation": "landscape", "standard": "iso", "projection": "first"}))
        .unwrap();
    assert_eq!(r["drawing"]["sheets"].as_array().unwrap().len(), 1);
    let text = d.doc.to_json().to_string();
    assert_eq!(Drawing::from_json(&serde_json::from_str(&text).unwrap()).unwrap().to_json().to_string(), text);
}

#[test]
fn newer_format_is_refused_by_name() {
    let d = new_drawing();
    let mut v = d.doc.to_json();
    v["format"] = json!("viaform-drawing/2");
    let e = Drawing::from_json(&v).unwrap_err();
    assert_eq!(e.code, "format");
    assert!(e.message.contains("newer"), "{}", e.message);
}

#[test]
fn failing_command_leaves_document_unchanged() {
    let mut d = new_drawing();
    let before = d.doc.to_json().to_string();
    let sheet = d.doc.sheets[0].id.clone();
    assert!(d.call(None, "sheet.edit", &json!({"sheet": sheet, "size": "B7"})).is_err());
    assert_eq!(d.doc.to_json().to_string(), before);
}

#[test]
fn undo_redo_restore_documents() {
    let mut d = new_drawing();
    d.call(None, "sheet.add", &json!({})).unwrap();
    assert_eq!(d.doc.sheets.len(), 2);
    d.call(None, "undo", &json!({})).unwrap();
    assert_eq!(d.doc.sheets.len(), 1);
    d.call(None, "redo", &json!({})).unwrap();
    assert_eq!(d.doc.sheets.len(), 2);
}

#[test]
fn every_command_is_listed_with_params() {
    let want = [
        "drawing.new", "drawing.get", "drawing.settings", "undo", "redo", "commands", "update", "orphans",
        "sheet.add", "sheet.edit", "sheet.delete", "sheet.title", "sheet.scene", "sheet.pick",
        "view.base", "view.projected", "view.section", "view.detail", "view.partial", "view.move", "view.edit", "view.delete",
        "dim.add", "dim.edit", "dim.move", "dim.delete", "dim.reattach",
        "annot.center_mark", "annot.centerline", "annot.hole_callout", "annot.text", "annot.delete",
        "table.bom", "table.edit", "balloon.add", "balloon.renumber",
        "export.pdf", "export.dxf", "save", "open", "list",
    ];
    let c = commands();
    let ids: Vec<&str> = c.as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert_eq!(ids, want);
    for x in c.as_array().unwrap() {
        assert!(!x["params"].as_str().unwrap().is_empty(), "{x}");
        assert!(!x["title"].as_str().unwrap().is_empty(), "{x}");
    }
}
