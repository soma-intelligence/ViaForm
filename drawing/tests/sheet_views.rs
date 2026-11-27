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

// Task 2: sheets, title block and the paper scene.

use viaform_drawing::font::text_width;
use viaform_drawing::model::{Projection, SheetSize};
use viaform_drawing::scene::{Item, Layer, Scene, Seg};
use viaform_drawing::sheet::sheet_scene;

fn scene_of(size: &str, orientation: &str) -> Scene {
    let mut d = Draw::new();
    d.call(None, "drawing.new", &json!({"name": "Palm", "size": size, "orientation": orientation})).unwrap();
    sheet_scene(&d.doc, &d.doc.sheets[0]).unwrap()
}

fn seg_points(s: &Seg) -> Vec<[f64; 2]> {
    match s {
        Seg::Line(a, b) => vec![*a, *b],
        Seg::Arc { c, r, .. } => vec![[c[0] - r, c[1] - r], [c[0] + r, c[1] + r]],
        Seg::Cubic(a, b, c, d) => vec![*a, *b, *c, *d],
    }
}

fn bbox<'a>(segs: impl IntoIterator<Item = &'a Seg>) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for s in segs {
        for p in seg_points(s) {
            b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
        }
    }
    b
}

fn texts(s: &Scene) -> Vec<String> {
    s.items.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect()
}

#[test]
fn sheet_sizes_match_iso_216_and_ansi() {
    let close = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    assert!(close(scene_of("A4", "landscape").size_mm, [297.0, 210.0]));
    assert!(close(scene_of("A0", "landscape").size_mm, [1189.0, 841.0]));
    assert!(close(scene_of("ANSI-A", "landscape").size_mm, [279.4, 215.9]));
    assert!(close(scene_of("ANSI-E", "landscape").size_mm, [1117.6, 863.6]));
    assert!(close(scene_of("A4", "portrait").size_mm, [210.0, 297.0]));
    assert_eq!(SheetSize::ALL.len(), 10);
}

#[test]
fn border_sits_inside_iso_margins() {
    let s = scene_of("A4", "landscape");
    let border = s.items.iter().find_map(|i| match i {
        Item::Path { layer: Layer::Border, segs, closed: true, .. } => Some(bbox(segs)),
        _ => None,
    });
    let b = border.expect("a closed border path");
    for (x, y) in b.iter().zip([10.0, 10.0, 287.0, 200.0]) {
        assert!((x - y).abs() < 1e-9, "{b:?}");
    }
}

#[test]
fn title_block_shows_fields_scale_and_sheet_count() {
    let mut d = Draw::new();
    d.call(None, "drawing.new", &json!({"name": "Palm"})).unwrap();
    d.call(None, "sheet.add", &json!({})).unwrap();
    let s = sheet_scene(&d.doc, &d.doc.sheets[0]).unwrap();
    let t = texts(&s);
    for want in ["Palm", "1:1", "1/2"] {
        assert!(t.iter().any(|x| x == want), "{want} missing from {t:?}");
    }
}

#[test]
fn projection_symbol_follows_the_drawing() {
    let mut x = Vec::new();
    for projection in ["first", "third"] {
        let mut d = Draw::new();
        d.call(None, "drawing.new", &json!({"projection": projection})).unwrap();
        assert_eq!(d.doc.projection, if projection == "first" { Projection::First } else { Projection::Third });
        let s = sheet_scene(&d.doc, &d.doc.sheets[0]).unwrap();
        // The symbol: the cone outline (lines) and the circles (arcs) on the Title layer, owned by the sheet.
        let sym: Vec<&Seg> = s
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Path { layer: Layer::Title, segs, .. } if segs.iter().any(|g| matches!(g, Seg::Arc { .. })) => Some(segs.iter()),
                _ => None,
            })
            .flatten()
            .collect();
        let cone = s.items.iter().find_map(|i| match i {
            Item::Path { layer: Layer::Title, segs, closed: true, .. } if segs.len() == 4 && segs.iter().all(|g| matches!(g, Seg::Line(..))) && is_trapezoid(segs) => Some(bbox(segs)),
            _ => None,
        });
        let cone = cone.expect("the cone outline");
        let circle_x = sym.iter().find_map(|g| if let Seg::Arc { c, .. } = g { Some(c[0]) } else { None }).unwrap();
        x.push(circle_x - (cone[0] + cone[2]) / 2.0);
    }
    assert!(x[0] > 0.0, "first angle: circles right of the cone ({x:?})");
    assert!(x[1] < 0.0, "third angle: circles left of the cone ({x:?})");
}

fn is_trapezoid(segs: &[Seg]) -> bool {
    // Two vertical sides of different lengths.
    let v: Vec<f64> = segs.iter().filter_map(|g| if let Seg::Line(a, b) = g { ((a[0] - b[0]).abs() < 1e-9).then(|| (a[1] - b[1]).abs()) } else { None }).collect();
    v.len() == 2 && (v[0] - v[1]).abs() > 1e-6
}

#[test]
fn helvetica_width_is_known() {
    assert!((text_width("H", 10.0) - 7.22).abs() < 1e-12);
    assert!((text_width("Hi", 10.0) - (7.22 + 2.22)).abs() < 1e-12);
}

#[test]
fn sheet_edit_rejects_unknown_size() {
    let mut d = new_drawing();
    let sheet = d.doc.sheets[0].id.clone();
    let e = d.call(None, "sheet.edit", &json!({"sheet": sheet, "size": "B7"})).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    assert!(e.message.contains("A4") && e.message.contains("ANSI-E"), "{}", e.message);
}

#[test]
fn sheet_scene_command_answers_json_and_last_sheet_stays() {
    let mut d = new_drawing();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(None, "sheet.scene", &json!({"sheet": sheet})).unwrap();
    assert!(r["size_mm"].is_array() && !r["items"].as_array().unwrap().is_empty());
    assert_eq!(d.call(None, "sheet.delete", &json!({"sheet": sheet})).unwrap_err().code, "invalid_params");
}
