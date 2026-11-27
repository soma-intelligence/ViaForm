//! PDF and DXF written and read back.

mod fixtures;

use serde_json::json;
use viaform_drawing::Draw;
use viaform_drawing::dxf::write_dxf;
use viaform_drawing::pdf::write_pdf;
use viaform_drawing::scene::{Item, Layer, Scene, Seg};

/// A box drawing on A4 landscape with a front view, and a second sheet.
fn box_drawing() -> (Draw, Vec<(String, Scene)>) {
    let mut s = fixtures::box_part();
    let mut d = Draw::new();
    d.call(None, "drawing.new", &json!({"name": "Block", "size": "A4"})).unwrap();
    let sheet = d.doc.sheets[0].id.clone();
    d.call(Some(&mut s), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "2:1", "at": [100, 120]})).unwrap();
    d.call(None, "sheet.add", &json!({})).unwrap();
    let scenes = d.doc.sheets.iter().map(|sh| (sh.name.clone(), d.scene(&sh.id).unwrap())).collect();
    (d, scenes)
}

fn page_content(doc: &lopdf::Document, page: lopdf::ObjectId) -> String {
    String::from_utf8_lossy(&doc.get_page_content(page)).into_owned()
}

#[test]
fn pdf_has_one_page_per_sheet_with_iso_size() {
    let (_, scenes) = box_drawing();
    let bytes = write_pdf(&scenes).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.7"));
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    let pages = doc.get_pages();
    assert_eq!(pages.len(), 2);
    let first = *pages.get(&1).unwrap();
    let mb = doc.get_object(first).unwrap().as_dict().unwrap().get(b"MediaBox").unwrap().as_array().unwrap().clone();
    let v: Vec<f64> = mb.iter().map(|o| o.as_float().map(|f| f as f64).or_else(|_| o.as_i64().map(|i| i as f64)).unwrap()).collect();
    for (a, b) in v.iter().zip([0.0, 0.0, 841.89, 595.28]) {
        assert!((a - b).abs() < 0.01, "{v:?}");
    }
}

#[test]
fn pdf_is_byte_identical_twice() {
    let (_, scenes) = box_drawing();
    assert_eq!(write_pdf(&scenes).unwrap(), write_pdf(&scenes).unwrap());
}

#[test]
fn pdf_hidden_lines_use_the_dash_pattern() {
    let (_, scenes) = box_drawing();
    let bytes = write_pdf(&scenes).unwrap();
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    let first = *doc.get_pages().get(&1).unwrap();
    let c = page_content(&doc, first);
    assert!(c.contains("1.417 w"), "visible line width missing");
    // The plate's holes seen from the front: hidden lines with the ISO 128 dash (3 mm dash,
    // 0.75 mm gap, written in points).
    let mut s = fixtures::plate_with_holes();
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    d.call(Some(&mut s), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "2:1", "at": [200, 150], "style": {"hidden": true}})).unwrap();
    let bytes = write_pdf(&[("Sheet 1".into(), d.scene(&sheet).unwrap())]).unwrap();
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    let c = page_content(&doc, *doc.get_pages().get(&1).unwrap());
    assert!(c.contains("[8.504 2.126] 0 d"), "hidden dash operator missing");
    let dashed = c.split("[8.504 2.126] 0 d").nth(1).unwrap_or("");
    assert!(dashed.contains(" l\n"), "no stroke after the dash pattern");
}

#[test]
fn pdf_refuses_text_outside_winansi_by_name() {
    let mut d = Draw::new();
    d.call(None, "drawing.new", &json!({"name": "Part"})).unwrap();
    let sheet = d.doc.sheets[0].id.clone();
    d.call(None, "sheet.title", &json!({"sheet": sheet, "fields": {"title": "零件"}})).unwrap();
    let e = write_pdf(&[("Sheet 1".into(), d.scene(&sheet).unwrap())]).unwrap_err();
    assert_eq!(e.code, "format");
    assert!(e.message.contains('零'), "{}", e.message);
}

#[test]
fn dxf_reads_back_with_layers() {
    let (_, scenes) = box_drawing();
    let scene = &scenes[0].1;
    let text = write_dxf(scene).unwrap();
    for layer in ["VISIBLE", "BORDER", "TITLE", "HIDDEN", "ORPHAN"] {
        assert!(text.contains(layer), "{layer} layer missing");
    }
    let back = solidcraft_engine::io::read_dxf(&text).unwrap();
    use solidcraft_engine::io::Geom2;
    let read = back.iter().filter(|g| matches!(g, Geom2::Line(..) | Geom2::Arc { .. } | Geom2::Circle(..))).count();
    let written: usize = scene
        .items
        .iter()
        .map(|i| match i {
            Item::Path { segs, .. } => segs.iter().filter(|s| matches!(s, Seg::Line(..) | Seg::Arc { .. })).count(),
            _ => 0,
        })
        .sum();
    let visible: usize = scene.items.iter().map(|i| if let Item::Path { layer: Layer::Visible, segs, .. } = i { segs.len() } else { 0 }).sum();
    assert!(visible > 0);
    assert_eq!(read, written);
}

#[test]
fn export_with_path_is_atomic() {
    let (mut d, _) = box_drawing();
    let dir = std::env::temp_dir().join(format!("vf-drawing-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("block.pdf");
    let r = d.call(None, "export.pdf", &json!({"path": path.to_str().unwrap()})).unwrap();
    assert!(r["bytes"].as_u64().unwrap() > 0);
    assert!(path.exists());
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().ends_with(".part")).collect();
    assert!(leftovers.is_empty());
    let sheet = d.doc.sheets[0].id.clone();
    let dxf = dir.join("block.dxf");
    d.call(None, "export.dxf", &json!({"sheet": sheet, "path": dxf.to_str().unwrap()})).unwrap();
    assert!(std::fs::read_to_string(&dxf).unwrap().contains("ENTITIES"));
    let missing = dir.join("nope").join("x.pdf");
    let e = d.call(None, "export.pdf", &json!({"path": missing.to_str().unwrap()})).unwrap_err();
    assert_eq!(e.code, "io");
    assert!(!missing.exists());
    let inline = d.call(None, "export.pdf", &json!({})).unwrap();
    assert!(inline["pdf_base64"].as_str().unwrap().starts_with("JVBERi0xLjc"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn qpdf_accepts_the_file_when_installed() {
    let Ok(out) = std::process::Command::new("qpdf").arg("--version").output() else { return };
    if !out.status.success() {
        return;
    }
    let (_, scenes) = box_drawing();
    let path = std::env::temp_dir().join(format!("vf-drawing-qpdf-{}.pdf", std::process::id()));
    std::fs::write(&path, write_pdf(&scenes).unwrap()).unwrap();
    let st = std::process::Command::new("qpdf").arg("--check").arg(&path).status().unwrap();
    std::fs::remove_file(&path).ok();
    assert!(st.success());
}

#[test]
fn write_pdf_is_unchanged_by_the_image_path() {
    let (_, scenes) = box_drawing();
    let pages: Vec<_> = scenes.iter().map(|(n, s)| (n.clone(), s.clone(), Vec::new())).collect();
    let plain = write_pdf(&scenes).unwrap();
    assert_eq!(plain, viaform_drawing::pdf::write_pdf_pages(&pages).unwrap());
    assert!(!plain.windows(6).any(|w| w == b"/Image"));
}

#[test]
fn an_image_is_placed_under_the_sheet() {
    let (_, scenes) = box_drawing();
    let img = viaform_drawing::pdf::PdfImage { rgb: vec![200; 2 * 3 * 3], width: 2, height: 3, rect_mm: [20.0, 30.0, 100.0, 150.0] };
    let pages = vec![(scenes[0].0.clone(), scenes[0].1.clone(), vec![img.clone()]), (scenes[1].0.clone(), scenes[1].1.clone(), Vec::new())];
    let bytes = viaform_drawing::pdf::write_pdf_pages(&pages).unwrap();
    assert_eq!(bytes, viaform_drawing::pdf::write_pdf_pages(&pages).unwrap());
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(doc.get_pages().len(), 2);
    let first = *doc.get_pages().get(&1).unwrap();
    let content = page_content(&doc, first);
    assert!(content.starts_with("q 283.465 0 0 425.197 56.693 85.039 cm /Im1 Do Q\n"), "{}", &content[..80.min(content.len())]);
    assert!(bytes.windows(15).any(|w| w == b"/Subtype /Image"));
    let bad = viaform_drawing::pdf::PdfImage { rgb: vec![0; 5], ..img };
    assert!(viaform_drawing::pdf::write_pdf_pages(&[(scenes[0].0.clone(), scenes[0].1.clone(), vec![bad])]).is_err());
}
