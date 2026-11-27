//! Milestone M4: references, dimensions, associativity, tolerances and annotations.

mod fixtures;

use serde_json::{Value, json};
use solidcraft_engine::Session;
use viaform_drawing::Draw;
use viaform_drawing::refs::{EdgeGeom, Ref, Resolved, edge_geom, resolve};

/// The box from the front at 1:1 on [200, 150]: model (x, z) sits at paper (185 + x, 145 + z).
fn box_front(cad: &mut Session) -> (Draw, String, String) {
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [200, 150]})).unwrap();
    (d, sheet.clone(), r["view"].as_str().unwrap().to_string())
}

fn pick_ref(d: &mut Draw, cad: &mut Session, sheet: &str, at: [f64; 2]) -> Value {
    let r = d.call(Some(cad), "sheet.pick", &json!({"sheet": sheet, "at": at, "tolerance_mm": 1.0})).unwrap();
    let hit = r["hits"].as_array().unwrap().iter().find(|h| h["kind"] == "edge").cloned().unwrap_or_else(|| panic!("no edge at {at:?}: {r}"));
    hit["ref"].clone()
}

#[test]
fn pick_finds_the_front_top_edge_of_the_box() {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, v) = box_front(&mut cad);
    let r = pick_ref(&mut d, &mut cad, &sheet, [200.0, 155.2]);
    assert_eq!(r["view"], v.as_str());
    let set = viaform_drawing::source::read(&cad, &[], cad.revision).unwrap();
    let body = &set.bodies[set.index(r["body"].as_str().unwrap()).unwrap()];
    let ei = body.edge_names.iter().position(|n| n == r["edge"].as_str().unwrap()).expect("the picked name is a kernel edge name");
    match edge_geom(&body.record, ei).unwrap() {
        EdgeGeom::Line { a, b } => {
            assert!((a[2] - 10.0).abs() < 1e-9 && (b[2] - 10.0).abs() < 1e-9, "a top edge: {a:?} {b:?}");
            assert!((a[0] - b[0]).abs() > 29.9, "along x: {a:?} {b:?}");
        }
        g => panic!("not a line: {g:?}"),
    }
}

#[test]
fn edge_geom_of_box_edge_is_a_30_mm_line() {
    let cad = fixtures::box_part();
    let set = viaform_drawing::source::read(&cad, &[], 0).unwrap();
    let rec = &set.bodies[0].record;
    let lens: Vec<f64> = (0..rec.edges.len())
        .filter_map(|i| match edge_geom(rec, i).unwrap() {
            EdgeGeom::Line { a, b } => Some(((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()),
            _ => None,
        })
        .collect();
    assert_eq!(lens.len(), 12);
    assert_eq!(lens.iter().filter(|l| (**l - 30.0).abs() < 1e-9).count(), 4);
}

#[test]
fn edge_geom_of_hole_edge_is_a_3_3_mm_circle() {
    let cad = fixtures::plate_with_holes();
    let set = viaform_drawing::source::read(&cad, &[], 0).unwrap();
    let rec = &set.bodies[0].record;
    let radii: Vec<f64> = (0..rec.edges.len()).filter_map(|i| if let EdgeGeom::Circle { radius, full: true, .. } = edge_geom(rec, i).unwrap() { Some(radius) } else { None }).collect();
    assert!(radii.iter().filter(|r| (**r - 3.3).abs() < 1e-9).count() >= 2, "{radii:?}");
}

#[test]
fn missing_name_resolves_to_orphan() {
    let cad = fixtures::box_part();
    let set = viaform_drawing::source::read(&cad, &[], 0).unwrap();
    let r = Ref { body: "Block".into(), edge: "E(F99:1|F99:2)".into(), point: None, view: "v1".into() };
    assert!(matches!(resolve(&r, &set), Resolved::Orphan { .. }));
    let good = Ref { edge: set.bodies[0].edge_names[0].clone(), ..r };
    assert!(matches!(resolve(&good, &set), Resolved::Found { edge: 0, .. }));
}

use viaform_drawing::scene::{Item, Layer, Scene};

fn dim_items<'a>(sc: &'a Scene, id: &str) -> Vec<&'a Item> {
    let want = format!("dim:{id}");
    sc.items.iter().filter(|i| String::from(i.owner().clone()) == want).collect()
}

fn texts(sc: &Scene, id: &str) -> Vec<String> {
    dim_items(sc, id).into_iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect()
}

fn add_dim(d: &mut Draw, cad: &mut Session, p: Value) -> (String, f64) {
    let r = d.call(Some(cad), "dim.add", &p).unwrap_or_else(|e| panic!("dim.add {p}: {e}"));
    (r["dim"].as_str().unwrap().to_string(), r["value"].as_f64().unwrap())
}

#[test]
fn linear_dim_reads_30() {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, v) = box_front(&mut cad);
    let a = pick_ref(&mut d, &mut cad, &sheet, [185.0, 150.0]);
    let b = pick_ref(&mut d, &mut cad, &sheet, [215.0, 150.0]);
    let (id, value) = add_dim(&mut d, &mut cad, json!({"kind": "linear", "view": v, "refs": [a, b], "at": [200, 170], "orient": "horizontal"}));
    assert!((value - 30.0).abs() < 1e-9, "{value}");
    let sc = d.scene(&sheet).unwrap();
    assert!(texts(&sc, &id).contains(&"30".to_string()), "{:?}", texts(&sc, &id));
    assert_eq!(dim_items(&sc, &id).iter().filter(|i| matches!(i, Item::Fill { .. })).count(), 2, "two arrows");
}

#[test]
fn aligned_dim_on_iso_view_reads_true_projected_length() {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, _v) = box_front(&mut cad);
    let top = pick_ref(&mut d, &mut cad, &sheet, [200.0, 155.0]);
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "iso_front_right", "scale": "1:1", "at": [300, 200]})).unwrap();
    let iso = r["view"].as_str().unwrap();
    let (_, value) = add_dim(&mut d, &mut cad, json!({"kind": "aligned", "view": iso, "refs": [{"body": top["body"], "edge": top["edge"]}], "at": [300, 230]}));
    let expected = 30.0 * (2.0f64 / 3.0).sqrt();
    assert!((value - expected).abs() < 1e-6, "{value} vs {expected}");
}

#[test]
fn angular_dim_reads_90_on_box_corner() {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, v) = box_front(&mut cad);
    let top = pick_ref(&mut d, &mut cad, &sheet, [200.0, 155.0]);
    let right = pick_ref(&mut d, &mut cad, &sheet, [215.0, 150.0]);
    let (id, value) = add_dim(&mut d, &mut cad, json!({"kind": "angular", "view": v, "refs": [top, right], "at": [211, 151]}));
    assert!((value - 90.0).abs() < 1e-9, "{value}");
    let sc = d.scene(&sheet).unwrap();
    assert!(texts(&sc, &id).contains(&"90°".to_string()), "{:?}", texts(&sc, &id));
}

fn plate_top(cad: &mut Session) -> (Draw, String, String) {
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(cad), "view.base", &json!({"sheet": sheet, "orientation": "top", "scale": "1:1", "at": [200, 150]})).unwrap();
    (d, sheet.clone(), r["view"].as_str().unwrap().to_string())
}

#[test]
fn diameter_dim_on_hole_reads_6_6() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [178.3, 150.0]);
    let (id, value) = add_dim(&mut d, &mut cad, json!({"kind": "diameter", "view": v, "refs": [hole], "at": [190, 165]}));
    assert!((value - 6.6).abs() < 1e-9, "{value}");
    let sc = d.scene(&sheet).unwrap();
    let items = dim_items(&sc, &id);
    let glyph = items.iter().position(|i| matches!(i, Item::Path { segs, .. } if segs.iter().any(|s| matches!(s, viaform_drawing::scene::Seg::Arc { .. }))));
    let text = items.iter().position(|i| matches!(i, Item::Text { text, .. } if text == "6.6"));
    assert!(glyph.is_some() && text.is_some() && glyph < text, "the diameter glyph then 6.6: {items:?}");
}

#[test]
fn radius_on_edge_on_circle_is_refused() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, _v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [178.3, 150.0]);
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [200, 60]})).unwrap();
    let front = r["view"].as_str().unwrap();
    let e = d.call(Some(&mut cad), "dim.add", &json!({"kind": "radius", "view": front, "refs": [{"body": hole["body"], "edge": hole["edge"]}], "at": [200, 80]})).unwrap_err();
    assert!(e.message.contains("shows round"), "{}", e.message);
    assert!(d.doc.sheets[0].dims.is_empty(), "the refused dimension left nothing");
}

#[test]
fn text_moves_outside_when_arrows_crowd() {
    let mut cad = Session::default();
    fixtures::run(&mut cad, "solid.box", json!({"length": 4, "width": 4, "height": 4, "body_name": "Cube"}));
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [200, 150]})).unwrap();
    let v = r["view"].as_str().unwrap().to_string();
    let a = pick_ref(&mut d, &mut cad, &sheet, [198.0, 150.0]);
    let b = pick_ref(&mut d, &mut cad, &sheet, [202.0, 150.0]);
    let (id, value) = add_dim(&mut d, &mut cad, json!({"kind": "linear", "view": v, "refs": [a, b], "at": [200, 160], "orient": "horizontal"}));
    assert!((value - 4.0).abs() < 1e-9);
    let sc = d.scene(&sheet).unwrap();
    let text = dim_items(&sc, &id).into_iter().find(|i| matches!(i, Item::Text { .. })).unwrap();
    let b = text.bbox();
    assert!(b[0] > 202.0 || b[2] < 198.0, "the text sits outside the extension lines: {b:?}");
    assert!(dim_items(&sc, &id).iter().all(|i| i.layer() == Layer::Dim));
}

/// Plate top view refs: the left edge, then the hole centres at x = 15, 40 and 65.
fn plate_refs(d: &mut Draw, cad: &mut Session, sheet: &str) -> Vec<Value> {
    [[160.0, 140.0], [178.3, 150.0], [202.5, 160.0], [228.3, 150.0]].iter().map(|p| pick_ref(d, cad, sheet, *p)).collect()
}

#[test]
fn ordinate_from_left_edge_reads_0_15_40_65() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let refs = plate_refs(&mut d, &mut cad, &sheet);
    let r = d.call(Some(&mut cad), "dim.add", &json!({"kind": "ordinate", "view": v, "refs": refs, "at": [200, 185], "orient": "horizontal"})).unwrap();
    let values: Vec<f64> = r["values"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert_eq!(values.iter().map(|x| (x * 1000.0).round() / 1000.0).collect::<Vec<_>>(), vec![15.0, 40.0, 65.0]);
    let sc = d.scene(&sheet).unwrap();
    let t = texts(&sc, r["dim"].as_str().unwrap());
    for want in ["0", "15", "40", "65"] {
        assert!(t.contains(&want.to_string()), "{t:?}");
    }
}

#[test]
fn chain_reads_consecutive_gaps() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let refs = plate_refs(&mut d, &mut cad, &sheet);
    let r = d.call(Some(&mut cad), "dim.add", &json!({"kind": "chain", "view": v, "refs": refs, "at": [200, 185], "orient": "horizontal"})).unwrap();
    let values: Vec<f64> = r["values"].as_array().unwrap().iter().map(|x| (x.as_f64().unwrap() * 1000.0).round() / 1000.0).collect();
    assert_eq!(values, vec![15.0, 25.0, 25.0]);
}

#[test]
fn ordinate_texts_never_overlap() {
    let mut cad = Session::default();
    fixtures::run(&mut cad, "solid.box", json!({"length": 80, "width": 50, "height": 6, "body_name": "Plate"}));
    for x in [10.0, 11.5, 13.0] {
        fixtures::run(&mut cad, "solid.hole", json!({"position": [x, 25.0, 6.0], "diameter": 1.0}));
    }
    let (mut d, sheet, v) = plate_top(&mut cad);
    let mut refs = vec![pick_ref(&mut d, &mut cad, &sheet, [160.0, 140.0])];
    for x in [10.0, 11.5, 13.0] {
        refs.push(pick_ref(&mut d, &mut cad, &sheet, [160.0 + x, 150.5]));
    }
    let r = d.call(Some(&mut cad), "dim.add", &json!({"kind": "ordinate", "view": v, "refs": refs, "at": [200, 185], "orient": "horizontal"})).unwrap();
    let sc = d.scene(&sheet).unwrap();
    let mut boxes: Vec<[f64; 4]> = dim_items(&sc, r["dim"].as_str().unwrap()).into_iter().filter(|i| matches!(i, Item::Text { .. })).map(|i| i.bbox()).collect();
    boxes.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(boxes.len(), 4);
    for w in boxes.windows(2) {
        assert!(w[1][0] - w[0][2] >= 1.0 - 1e-6, "text boxes closer than 1 mm: {w:?}");
    }
}

#[test]
fn one_orphan_segment_turns_red_alone() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let refs = plate_refs(&mut d, &mut cad, &sheet);
    let r = d.call(Some(&mut cad), "dim.add", &json!({"kind": "ordinate", "view": v, "refs": refs, "at": [200, 185], "orient": "horizontal"})).unwrap();
    let id = r["dim"].as_str().unwrap().to_string();
    // Undo the tapped hole at x = 40: its ordinate goes orphan, the others stay.
    fixtures::run(&mut cad, "edit.undo", json!({}));
    d.call(Some(&mut cad), "update", &json!({})).unwrap();
    let sc = d.scene(&sheet).unwrap();
    let layer_of = |t: &str| dim_items(&sc, &id).into_iter().find_map(|i| if let Item::Text { text, layer, .. } = i { (text == t).then_some(*layer) } else { None });
    assert_eq!(layer_of("40"), Some(Layer::Orphan), "the gone hole keeps its last value, red");
    for t in ["0", "15", "65"] {
        assert_eq!(layer_of(t), Some(Layer::Dim), "{t} stays black");
    }
    assert!(sc.orphans.contains(&id));
}
