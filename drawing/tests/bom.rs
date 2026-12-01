//! Milestone M5: the parts list from the project BOM and balloons that follow their bodies.

mod fixtures;

use serde_json::{Value, json};
use solidcraft_engine::Session;
use viaform_drawing::Draw;
use viaform_drawing::scene::{Item, Layer, Scene};

/// A box (Block, 30 x 20 x 10 at the origin) and a shaft (Shaft, radius 10, height 60, standing
/// at x = 60, y = 10), drawn from the front at 1:1.
fn two_bodies() -> (Session, Draw, String, String) {
    let mut cad = fixtures::box_part();
    fixtures::run(&mut cad, "solid.cylinder", json!({"radius": 10, "height": 60, "base": [60, 10, 0], "body_name": "Shaft", "operation": "new_body"}));
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [200, 150]})).unwrap();
    let v = r["view"].as_str().unwrap().to_string();
    (cad, d, sheet, v)
}

fn rows() -> Value {
    json!([
        {"item": 1, "part": "VF-001", "description": "Block", "material": "6061", "qty": 1, "bodies": ["Block"]},
        {"item": 2, "part": "VF-002", "description": "Shaft", "material": "Steel", "qty": 1, "bodies": ["Shaft"]},
    ])
}

/// The ref of the edge under model point `p` in view `v`.
fn ref_at(d: &mut Draw, cad: &mut Session, sheet: &str, v: &str, p: [f64; 3]) -> Value {
    let at = d.frame(v).unwrap().paper(p);
    let r = d.call(Some(cad), "sheet.pick", &json!({"sheet": sheet, "at": at, "tolerance_mm": 1.0})).unwrap();
    r["hits"].as_array().unwrap().iter().find(|h| h["kind"] == "edge").map(|h| h["ref"].clone()).unwrap_or_else(|| panic!("no edge at {at:?}: {r}"))
}

fn owned<'a>(sc: &'a Scene, owner: &str) -> Vec<&'a Item> {
    sc.items.iter().filter(|i| String::from(i.owner().clone()) == owner).collect()
}

fn texts_of(items: &[&Item]) -> Vec<String> {
    items.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect()
}

#[test]
fn bom_table_lists_rows_with_iso_columns() {
    let (mut cad, mut d, sheet, _v) = two_bodies();
    let r = d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [30, 280], "rows": rows()})).unwrap();
    let t = r["table"].as_str().unwrap();
    let sc = d.scene(&sheet).unwrap();
    let items = owned(&sc, &format!("table:{t}"));
    let texts = texts_of(&items);
    for want in ["ITEM", "PART", "DESCRIPTION", "MATERIAL", "QTY", "1", "VF-001", "Block", "6061", "2", "VF-002", "Shaft", "Steel"] {
        assert!(texts.contains(&want.to_string()), "{want} missing from {texts:?}");
    }
    // Header at the top (placed away from the title block), then rows 7 mm high, text 3.5 mm.
    let y_of = |s: &str| items.iter().find_map(|i| if let Item::Text { text, at, height, .. } = i { (text == s).then_some((at[1], *height)) } else { None }).unwrap();
    let (yh, h) = y_of("ITEM");
    let (y1, _) = y_of("VF-001");
    let (y2, _) = y_of("VF-002");
    assert!((h - 3.5).abs() < 1e-9);
    assert!(yh > y1 && y1 > y2, "header, then item 1, then item 2 going down");
    assert!(((y1 - y2) - 7.0).abs() < 1e-9 && ((yh - y1) - 7.0).abs() < 1e-9);
    let e = d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [30, 200], "rows": [{"item": 1, "part": "X", "qty": 0}]})).unwrap_err();
    assert!(e.message.contains("qty"), "{}", e.message);
}

#[test]
fn table_on_the_title_block_puts_its_header_at_the_bottom() {
    let (mut cad, mut d, sheet, _v) = two_bodies();
    // A3 landscape: the title block is the bottom-right 180 x 32 inside the border.
    let r = d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [300, 30], "rows": rows()})).unwrap();
    let t = r["table"].as_str().unwrap();
    let sc = d.scene(&sheet).unwrap();
    let items = owned(&sc, &format!("table:{t}"));
    let y_of = |s: &str| items.iter().find_map(|i| if let Item::Text { text, at, .. } = i { (text == s).then_some(at[1]) } else { None }).unwrap();
    assert!(y_of("ITEM") < y_of("VF-001") && y_of("VF-001") < y_of("VF-002"), "header at the bottom, items going up");
}

#[test]
fn balloon_takes_item_from_the_row_holding_its_body() {
    let (mut cad, mut d, sheet, v) = two_bodies();
    let r = d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [30, 280], "rows": rows()})).unwrap();
    let _t = r["table"].as_str().unwrap();
    let shaft = ref_at(&mut d, &mut cad, &sheet, &v, [64.0, 10.0, 60.0]);
    let b = d.call(Some(&mut cad), "balloon.add", &json!({"view": v, "ref": shaft, "at": [300, 220]})).unwrap();
    assert_eq!(b["item"], 2);
    let id = b["balloon"].as_str().unwrap();
    let sc = d.scene(&sheet).unwrap();
    let items = owned(&sc, &format!("balloon:{id}"));
    assert!(texts_of(&items).contains(&"2".to_string()));
    assert!(items.iter().any(|i| matches!(i, Item::Path { segs, .. } if segs.iter().any(|s| matches!(s, viaform_drawing::scene::Seg::Arc { r, .. } if (*r - 5.0).abs() < 1e-9)))), "a 10 mm circle");
    assert!(items.iter().all(|i| i.layer() != Layer::Orphan));
}

#[test]
fn renumber_goes_clockwise_from_top() {
    let (mut cad, mut d, sheet, v) = two_bodies();
    let r = d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [30, 280], "rows": rows()})).unwrap();
    let t = r["table"].as_str().unwrap().to_string();
    let block = ref_at(&mut d, &mut cad, &sheet, &v, [15.0, 0.0, 10.0]);
    let shaft = ref_at(&mut d, &mut cad, &sheet, &v, [64.0, 10.0, 60.0]);
    // Block's balloon low on the left, the shaft's above the view: the shaft comes first.
    let bb = d.call(Some(&mut cad), "balloon.add", &json!({"view": v, "ref": block, "at": [150, 120]})).unwrap();
    let bs = d.call(Some(&mut cad), "balloon.add", &json!({"view": v, "ref": shaft, "at": [215, 230]})).unwrap();
    assert_eq!((bb["item"].as_u64(), bs["item"].as_u64()), (Some(1), Some(2)));
    d.call(Some(&mut cad), "balloon.renumber", &json!({"table": t})).unwrap();
    let doc = d.call(Some(&mut cad), "drawing.get", &json!({})).unwrap();
    let s0 = &doc["drawing"]["sheets"][0];
    let item_of = |id: &Value| s0["balloons"].as_array().unwrap().iter().find(|b| b["id"] == *id).unwrap()["item"].as_u64().unwrap();
    assert_eq!(item_of(&bs["balloon"]), 1);
    assert_eq!(item_of(&bb["balloon"]), 2);
    let rows = s0["tables"][0]["rows"].as_array().unwrap();
    assert_eq!(rows[0]["part"], "VF-002", "the table follows: item 1 is the shaft now");
    assert_eq!(rows[0]["item"], 1);
    assert_eq!(rows[1]["part"], "VF-001");
}

#[test]
fn balloon_on_deleted_body_turns_red_and_stays() {
    let (mut cad, mut d, sheet, v) = two_bodies();
    let r = d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [30, 280], "rows": rows()})).unwrap();
    let t = r["table"].as_str().unwrap().to_string();
    let shaft = ref_at(&mut d, &mut cad, &sheet, &v, [64.0, 10.0, 60.0]);
    let b = d.call(Some(&mut cad), "balloon.add", &json!({"view": v, "ref": shaft, "at": [300, 220]})).unwrap();
    let id = b["balloon"].as_str().unwrap().to_string();
    fixtures::run(&mut cad, "edit.undo", json!({}));
    d.call(Some(&mut cad), "update", &json!({})).unwrap();
    let sc = d.scene(&sheet).unwrap();
    let items = owned(&sc, &format!("balloon:{id}"));
    assert!(!items.is_empty() && items.iter().all(|i| i.layer() == Layer::Orphan), "kept, red");
    assert!(sc.orphans.contains(&id));
    // The shaft's row stays in the table, red; the block's stays black.
    let table = owned(&sc, &format!("table:{t}"));
    let layer_of = |s: &str| table.iter().find_map(|i| if let Item::Text { text, layer, .. } = i { (text == s).then_some(*layer) } else { None });
    assert_eq!(layer_of("VF-002"), Some(Layer::Orphan));
    assert_eq!(layer_of("VF-001"), Some(Layer::Text));
    let o = d.call(Some(&mut cad), "orphans", &json!({})).unwrap();
    assert!(o.as_array().unwrap().iter().any(|x| x["owner"] == format!("balloon:{id}")), "{o}");
}

#[test]
fn body_in_no_row_is_named() {
    let (mut cad, mut d, sheet, v) = two_bodies();
    d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [30, 280], "rows": [{"item": 1, "part": "VF-001", "qty": 1, "bodies": ["Block"]}]})).unwrap();
    let shaft = ref_at(&mut d, &mut cad, &sheet, &v, [64.0, 10.0, 60.0]);
    let e = d.call(Some(&mut cad), "balloon.add", &json!({"view": v, "ref": shaft, "at": [300, 220]})).unwrap_err();
    assert!(e.message.contains("Shaft"), "{}", e.message);
}

#[test]
fn table_edit_changes_rows_and_columns() {
    let (mut cad, mut d, sheet, _v) = two_bodies();
    let r = d.call(Some(&mut cad), "table.bom", &json!({"sheet": sheet, "at": [30, 280], "rows": rows()})).unwrap();
    let t = r["table"].as_str().unwrap().to_string();
    d.call(Some(&mut cad), "table.edit", &json!({"table": t, "columns": ["item", "part", "qty"]})).unwrap();
    let sc = d.scene(&sheet).unwrap();
    let texts = texts_of(&owned(&sc, &format!("table:{t}")));
    assert!(!texts.contains(&"MATERIAL".to_string()) && texts.contains(&"QTY".to_string()), "{texts:?}");
}
