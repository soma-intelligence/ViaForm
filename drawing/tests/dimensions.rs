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

// Task 20: associativity, orphans and the Review list.

/// The linear 30 mm dimension between the two front vertical edges of the box front view.
fn box_width_dim(d: &mut Draw, cad: &mut Session, sheet: &str, v: &str) -> String {
    let a = pick_ref(d, cad, sheet, [185.0, 150.0]);
    let b = pick_ref(d, cad, sheet, [215.0, 150.0]);
    add_dim(d, cad, json!({"kind": "linear", "view": v, "refs": [a, b], "at": [200, 170], "orient": "horizontal"})).0
}

fn value_of(d: &mut Draw, cad: &mut Session, id: &str) -> Value {
    d.call(Some(cad), "update", &json!({})).unwrap();
    let doc = d.call(Some(cad), "drawing.get", &json!({})).unwrap();
    let dims = doc["drawing"]["sheets"][0]["dims"].as_array().unwrap();
    let dim = dims.iter().find(|x| x["id"] == id).unwrap_or_else(|| panic!("dim {id} is gone from the document"));
    dim["last"][0].clone()
}

fn orphan_owners(d: &mut Draw, cad: &mut Session) -> Vec<(String, String)> {
    let o = d.call(Some(cad), "orphans", &json!({})).unwrap();
    o.as_array().unwrap().iter().map(|x| (x["owner"].as_str().unwrap().to_string(), x["why"].as_str().unwrap().to_string())).collect()
}

#[test]
fn dimension_follows_a_parameter_change() {
    let mut cad = Session::default();
    fixtures::run(&mut cad, "parameters.add", json!({"name": "w", "expression": "30 mm"}));
    fixtures::run(&mut cad, "solid.box", json!({"length": "w", "width": 20, "height": 10, "corner": [0, 0, 0], "body_name": "Block"}));
    let (mut d, sheet, v) = box_front(&mut cad);
    let id = box_width_dim(&mut d, &mut cad, &sheet, &v);
    assert_eq!(value_of(&mut d, &mut cad, &id).as_f64(), Some(30.0));
    fixtures::run(&mut cad, "parameters.change", json!({"name": "w", "expression": "40 mm"}));
    let got = value_of(&mut d, &mut cad, &id).as_f64().unwrap();
    assert!((got - 40.0).abs() < 1e-9, "{got}");
    assert!(orphan_owners(&mut d, &mut cad).is_empty());
    let sc = d.scene(&sheet).unwrap();
    assert!(texts(&sc, &id).contains(&"40".to_string()), "{:?}", texts(&sc, &id));
}

#[test]
fn unrelated_fillet_keeps_dimension() {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, v) = box_front(&mut cad);
    let id = box_width_dim(&mut d, &mut cad, &sheet, &v);
    // The back left vertical edge, not dimensioned.
    fixtures::run(&mut cad, "solid.fillet", json!({"edges": [[0, 20, 5]], "radius": 2}));
    assert_eq!(value_of(&mut d, &mut cad, &id).as_f64(), Some(30.0));
    assert!(orphan_owners(&mut d, &mut cad).is_empty());
}

/// The box dimensioned, then its front left vertical edge (a dimensioned one) filleted.
fn orphaned() -> (Session, Draw, String, String) {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, v) = box_front(&mut cad);
    let id = box_width_dim(&mut d, &mut cad, &sheet, &v);
    fixtures::run(&mut cad, "solid.fillet", json!({"edges": [[0, 0, 5]], "radius": 3}));
    d.call(Some(&mut cad), "update", &json!({})).unwrap();
    (cad, d, sheet, id)
}

#[test]
fn fillet_on_dimensioned_edge_orphans_it() {
    let (mut cad, mut d, sheet, id) = orphaned();
    let sc = d.scene(&sheet).unwrap();
    assert!(sc.orphans.contains(&id));
    let items = dim_items(&sc, &id);
    assert!(!items.is_empty(), "the orphan is still drawn");
    assert!(items.iter().all(|i| i.layer() == Layer::Orphan), "every piece red");
    assert!(texts(&sc, &id).contains(&"30".to_string()), "the last value stays: {:?}", texts(&sc, &id));
    let o = orphan_owners(&mut d, &mut cad);
    assert_eq!(o.len(), 1, "{o:?}");
    assert_eq!(o[0].0, format!("dim:{id}"));
    assert_eq!(value_of(&mut d, &mut cad, &id).as_f64(), Some(30.0), "still in the document");
}

#[test]
fn undo_in_the_design_heals_the_orphan() {
    let (mut cad, mut d, sheet, id) = orphaned();
    fixtures::run(&mut cad, "edit.undo", json!({}));
    d.call(Some(&mut cad), "update", &json!({})).unwrap();
    assert!(orphan_owners(&mut d, &mut cad).is_empty());
    let sc = d.scene(&sheet).unwrap();
    assert!(!sc.orphans.contains(&id));
    assert!(dim_items(&sc, &id).iter().all(|i| i.layer() != Layer::Orphan));
}

#[test]
fn reattach_clears_the_orphan() {
    let (mut cad, mut d, sheet, id) = orphaned();
    let set = viaform_drawing::source::read(&cad, &[], cad.revision).unwrap();
    let body = &set.bodies[0];
    // The back left vertical edge (x = 0, y = 20) and the front right one (x = 30, y = 0).
    let find = |x: f64, y: f64| {
        (0..body.record.edges.len())
            .find(|&i| matches!(edge_geom(&body.record, i).unwrap(), EdgeGeom::Line { a, b } if (a[0] - x).abs() < 1e-9 && (b[0] - x).abs() < 1e-9 && (a[1] - y).abs() < 1e-9 && (b[1] - y).abs() < 1e-9))
            .map(|i| body.edge_names[i].clone())
            .unwrap_or_else(|| panic!("no vertical edge at ({x}, {y})"))
    };
    let refs = json!([{"body": body.name, "edge": find(0.0, 20.0)}, {"body": body.name, "edge": find(30.0, 0.0)}]);
    let r = d.call(Some(&mut cad), "dim.reattach", &json!({"dim": id, "refs": refs})).unwrap();
    assert!((r["value"].as_f64().unwrap() - 30.0).abs() < 1e-9, "{r}");
    assert!(orphan_owners(&mut d, &mut cad).is_empty());
    let sc = d.scene(&sheet).unwrap();
    assert!(!sc.orphans.contains(&id));
}

#[test]
fn unverified_name_is_flagged() {
    // Align reports no history: the body's names are worked out from geometry (SolidCraft's own
    // naming test uses the same operation).
    let mut cad = fixtures::box_part();
    fixtures::run(&mut cad, "solid.align", json!({"bodies": ["Block"], "from": [0, 0, 0], "to": [0, 0, 2], "name": "Lift"}));
    let set = viaform_drawing::source::read(&cad, &[], cad.revision).unwrap();
    assert!(!set.bodies[0].exact_names);
    let (mut d, sheet, v) = box_front(&mut cad);
    // Lifted 2 mm: the vertical edges sit 2 mm higher on the paper.
    let a = pick_ref(&mut d, &mut cad, &sheet, [185.0, 152.0]);
    let b = pick_ref(&mut d, &mut cad, &sheet, [215.0, 152.0]);
    let (id, value) = add_dim(&mut d, &mut cad, json!({"kind": "linear", "view": v, "refs": [a, b], "at": [200, 172], "orient": "horizontal"}));
    assert!((value - 30.0).abs() < 1e-9);
    let o = orphan_owners(&mut d, &mut cad);
    assert_eq!(o, vec![(format!("dim:{id}"), "unverified name".to_string())]);
    let sc = d.scene(&sheet).unwrap();
    assert!(!dim_items(&sc, &id).is_empty() && dim_items(&sc, &id).iter().all(|i| i.layer() != Layer::Orphan), "drawn normally");
}

// Task 21: ISO 286 tolerances and fits, computed from the public formulas.

use viaform_drawing::tolerance::{deviations, table, tol_parts};

fn dev(d: f64, c: &str) -> (f64, f64) {
    deviations(d, c).unwrap_or_else(|e| panic!("{c} at {d}: {e}"))
}

#[test]
fn h7_at_25_mm() {
    assert_eq!(dev(25.0, "H7"), (0.021, 0.0));
}

#[test]
fn g6_at_25_mm() {
    assert_eq!(dev(25.0, "g6"), (-0.007, -0.020));
}

#[test]
fn h6_at_25_mm() {
    assert_eq!(dev(25.0, "h6"), (0.0, -0.013));
}

#[test]
fn h7_at_50_mm() {
    assert_eq!(dev(50.0, "H7"), (0.025, 0.0));
}

#[test]
fn f7_at_10_mm_is_refused() {
    // IT7 over 6 up to 10 mm cannot be derived from the published formula and rounding.
    assert!(deviations(10.0, "f7").is_err());
    assert_eq!(dev(25.0, "f7"), (-0.020, -0.041));
}

#[test]
fn more_well_known_values() {
    // Values every fits chart quotes, checked against the computation.
    assert!(deviations(10.0, "H7").is_err(), "IT7 over 6 up to 10 mm is refused");
    assert_eq!(dev(20.0, "k6"), (0.015, 0.002));
    assert_eq!(dev(40.0, "n6"), (0.033, 0.017));
    assert_eq!(dev(60.0, "h9"), (0.0, -0.074));
    assert_eq!(dev(25.0, "js6"), (0.0065, -0.0065));
}

#[test]
fn band_edges_belong_to_the_lower_band() {
    assert_eq!(dev(30.0, "H7"), (0.021, 0.0), "30 mm is in 18-30");
    assert_eq!(dev(30.001, "H7"), (0.025, 0.0), "30.001 mm is in 30-50");
}

/// The parts as one line: words joined, the plus-minus glyph written as text.
fn flat(parts: &[viaform_drawing::dims::Part]) -> String {
    use viaform_drawing::dims::Part;
    use viaform_drawing::symbols::Symbol;
    parts.iter().map(|p| match p {
        Part::Text(t) => t.clone(),
        Part::Sym(Symbol::PlusMinus) => "±".into(),
        Part::Sym(s) => format!("{s:?}"),
    }).collect()
}

#[test]
fn fit_text_shows_class_and_deviations() {
    use viaform_drawing::dims::Part;
    use viaform_drawing::model::{FitShow, Tol};
    let (inline, stack) = tol_parts(&Tol::Fit { class: "H7".into(), show: FitShow::Both }, 25.0);
    let mut first = vec![Part::Text("25".into())];
    first.extend(inline);
    assert_eq!(flat(&first), "25 H7");
    assert_eq!(stack.iter().map(|p| flat(std::slice::from_ref(p))).collect::<Vec<_>>(), vec!["+0.021", "0"]);
    let (inline, stack) = tol_parts(&Tol::Fit { class: "H7".into(), show: FitShow::Class }, 25.0);
    assert!(stack.is_empty());
    assert_eq!(flat(&inline), " H7");
    let (inline, stack) = tol_parts(&Tol::Symmetric { value: 0.1 }, 25.0);
    assert!(stack.is_empty());
    assert_eq!(flat(&inline), "±0.1");
}

#[test]
fn fit_dimension_draws_stacked_deviations() {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, v) = box_front(&mut cad);
    let a = pick_ref(&mut d, &mut cad, &sheet, [185.0, 150.0]);
    let b = pick_ref(&mut d, &mut cad, &sheet, [215.0, 150.0]);
    let (id, _) = add_dim(&mut d, &mut cad, json!({"kind": "linear", "view": v, "refs": [a, b], "at": [200, 170], "orient": "horizontal", "tol": {"kind": "fit", "class": "h7", "show": "both"}}));
    let sc = d.scene(&sheet).unwrap();
    let t = texts(&sc, &id);
    assert!(t.contains(&"30 h7".to_string()), "{t:?}");
    assert!(t.contains(&"0".to_string()) && t.contains(&"-0.021".to_string()), "{t:?}");
}

#[test]
fn unknown_class_is_named() {
    let e = deviations(25.0, "Z9").unwrap_err();
    assert!(e.message.contains("Z9"), "{}", e.message);
    let e = deviations(600.0, "H7").unwrap_err();
    assert!(e.message.contains("600"), "{}", e.message);
    let e = deviations(25.0, "H14").unwrap_err();
    assert!(e.message.contains("H14"), "{}", e.message);
}

/// Writes `data/iso286.json` from the computation. Run once with `--ignored` after a change to
/// the formulas; `iso286_table_matches_formulas` then checks the file in the tree.
#[test]
#[ignore]
fn write_iso286_table() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/iso286.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_string_pretty(&table()).unwrap() + "\n").unwrap();
}

#[test]
fn iso286_table_matches_formulas() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/iso286.json");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("data/iso286.json is checked in")).unwrap();
    assert_eq!(file, table(), "data/iso286.json is out of date: run write_iso286_table");
}

// Task 22: hole callouts, centre marks, centrelines and notes.

fn annot_items<'a>(sc: &'a Scene, id: &str) -> Vec<&'a Item> {
    let want = format!("annot:{id}");
    sc.items.iter().filter(|i| String::from(i.owner().clone()) == want).collect()
}

/// The callout lines as text, glyphs written as words: [diameter], [depth], [cbore], [csink].
fn callout(d: &mut Draw, cad: &mut Session, p: Value) -> (String, Vec<String>) {
    let r = d.call(Some(cad), "annot.hole_callout", &p).unwrap_or_else(|e| panic!("annot.hole_callout {p}: {e}"));
    let id = r["annot"].as_str().unwrap().to_string();
    let lines = r["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
    (id, lines)
}

#[test]
fn through_hole_callout_reads_diameter_thru() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [178.3, 150.0]);
    let (id, lines) = callout(&mut d, &mut cad, json!({"view": v, "ref": hole, "at": [150, 180]}));
    assert_eq!(lines, vec!["[diameter]6.6 THRU"]);
    let sc = d.scene(&sheet).unwrap();
    let items = annot_items(&sc, &id);
    assert!(items.iter().any(|i| matches!(i, Item::Text { text, .. } if text == "6.6 THRU")), "{items:?}");
    // The arrow tip sits on the circle, on the side facing the text.
    let tip = items.iter().find_map(|i| if let Item::Fill { rings, .. } = i { rings.first().and_then(|r| r.first().copied()) } else { None }).expect("an arrow");
    let r = (tip[0] - 175.0).hypot(tip[1] - 150.0);
    assert!((r - 3.3).abs() < 1e-6, "tip {tip:?} at {r} from the centre");
    assert!(tip[0] < 175.0 && tip[1] > 150.0, "towards the text: {tip:?}");
}

#[test]
fn threaded_hole_callout_reads_m6x1_depth() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [202.5, 160.0]);
    let (_, lines) = callout(&mut d, &mut cad, json!({"view": v, "ref": hole, "at": [230, 185]}));
    // The fixture threads 5 mm deep in a 6 mm plate drilled through.
    assert_eq!(lines, vec!["M6x1 [depth]5", "[diameter]5 THRU"]);
}

#[test]
fn blind_and_counterbored_holes_read_their_depths() {
    let mut cad = Session::default();
    fixtures::run(&mut cad, "solid.box", json!({"length": 80, "width": 50, "height": 20, "body_name": "Block"}));
    fixtures::run(&mut cad, "solid.hole", json!({"position": [20, 25, 20], "diameter": 6.6, "depth": 12}));
    fixtures::run(&mut cad, "solid.hole", json!({"position": [60, 25, 20], "diameter": 6.6, "type": "counterbore", "cb_diameter": 11, "cb_depth": 6.4}));
    let (mut d, sheet, v) = plate_top(&mut cad);
    // Top view of 80 x 50: model (x, y) at paper (160 + x, 125 + y).
    let blind = pick_ref(&mut d, &mut cad, &sheet, [183.3, 150.0]);
    let (_, lines) = callout(&mut d, &mut cad, json!({"view": v, "ref": blind, "at": [170, 185]}));
    assert_eq!(lines, vec!["[diameter]6.6 [depth]12"]);
    let cb = pick_ref(&mut d, &mut cad, &sheet, [225.5, 150.0]);
    let (_, lines) = callout(&mut d, &mut cad, json!({"view": v, "ref": cb, "at": [250, 185]}));
    assert_eq!(lines, vec!["[diameter]6.6 THRU", "[cbore][diameter]11 [depth]6.4"]);
}

#[test]
fn two_holes_one_feature_read_2x() {
    let mut cad = Session::default();
    fixtures::run(&mut cad, "solid.box", json!({"length": 80, "width": 50, "height": 6, "body_name": "Plate"}));
    fixtures::run(&mut cad, "sketch.create", json!({"plane": {"origin": [0, 0, 6], "x_dir": [1, 0, 0], "y_dir": [0, 1, 0]}, "name": "Pts"}));
    fixtures::run(&mut cad, "sketch.point", json!({"point": [15, 25], "id": "a"}));
    fixtures::run(&mut cad, "sketch.point", json!({"point": [65, 25], "id": "b"}));
    fixtures::run(&mut cad, "sketch.finish", json!({}));
    fixtures::run(&mut cad, "solid.hole", json!({"sketch": "Pts", "points": ["a", "b"], "diameter": 6.6}));
    let (mut d, sheet, v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [178.3, 150.0]);
    let (_, lines) = callout(&mut d, &mut cad, json!({"view": v, "ref": hole, "at": [150, 180]}));
    assert_eq!(lines, vec!["2x [diameter]6.6 THRU"]);
}

#[test]
fn circle_not_from_a_hole_reads_its_diameter() {
    let mut cad = fixtures::shaft();
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "top", "scale": "1:1", "at": [200, 150]})).unwrap();
    let v = r["view"].as_str().unwrap().to_string();
    let rim = pick_ref(&mut d, &mut cad, &sheet, [210.0, 150.0]);
    let (_, lines) = callout(&mut d, &mut cad, json!({"view": v, "ref": rim, "at": [230, 170]}));
    assert_eq!(lines, vec!["[diameter]20"]);
}

#[test]
fn center_mark_on_hole_is_centered() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [178.3, 150.0]);
    let r = d.call(Some(&mut cad), "annot.center_mark", &json!({"view": v, "refs": [hole]})).unwrap();
    let id = r["annot"].as_str().unwrap();
    let sc = d.scene(&sheet).unwrap();
    let segs: Vec<viaform_drawing::scene::Seg> = annot_items(&sc, id).into_iter().filter(|i| i.layer() == Layer::Center).flat_map(|i| if let Item::Path { segs, .. } = i { segs.clone() } else { vec![] }).collect();
    assert_eq!(segs.len(), 2, "{segs:?}");
    for s in &segs {
        let (a, b) = (s.start(), s.end());
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        assert!((mid[0] - 175.0).abs() < 1e-6 && (mid[1] - 150.0).abs() < 1e-6, "{mid:?}");
        assert!(((a[0] - b[0]).hypot(a[1] - b[1]) - 2.0 * (3.3 + 2.0)).abs() < 1e-6, "arms run 2 mm past the circle");
    }
}

#[test]
fn centerline_of_shaft_side_view_runs_its_length_plus_2mm() {
    let mut cad = fixtures::shaft();
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [200, 150]})).unwrap();
    let v = r["view"].as_str().unwrap().to_string();
    let top = pick_ref(&mut d, &mut cad, &sheet, [205.0, 180.0]);
    let bottom = pick_ref(&mut d, &mut cad, &sheet, [205.0, 120.0]);
    let r = d.call(Some(&mut cad), "annot.centerline", &json!({"view": v, "refs": [top, bottom]})).unwrap();
    let id = r["annot"].as_str().unwrap();
    let sc = d.scene(&sheet).unwrap();
    let segs: Vec<viaform_drawing::scene::Seg> = annot_items(&sc, id).into_iter().filter(|i| i.layer() == Layer::Center).flat_map(|i| if let Item::Path { segs, .. } = i { segs.clone() } else { vec![] }).collect();
    assert_eq!(segs.len(), 1);
    let (a, b) = (segs[0].start(), segs[0].end());
    assert!((a[0] - 200.0).abs() < 1e-6 && (b[0] - 200.0).abs() < 1e-6, "on the axis: {a:?} {b:?}");
    assert!(((a[1] - b[1]).abs() - 64.0).abs() < 1e-6, "60 mm plus 2 mm past each end: {a:?} {b:?}");
}

#[test]
fn note_and_delete() {
    let mut cad = fixtures::box_part();
    let (mut d, sheet, _v) = box_front(&mut cad);
    let r = d.call(Some(&mut cad), "annot.text", &json!({"sheet": sheet, "at": [30, 40], "text": "BREAK SHARP EDGES"})).unwrap();
    let id = r["annot"].as_str().unwrap().to_string();
    let sc = d.scene(&sheet).unwrap();
    assert!(annot_items(&sc, &id).iter().any(|i| matches!(i, Item::Text { text, height, .. } if text == "BREAK SHARP EDGES" && (*height - 3.5).abs() < 1e-9)));
    d.call(Some(&mut cad), "annot.delete", &json!({"annot": id})).unwrap();
    assert!(annot_items(&d.scene(&sheet).unwrap(), &id).is_empty());
}

#[test]
fn callout_of_a_gone_hole_turns_red_and_is_listed() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [202.5, 160.0]);
    let (id, _) = callout(&mut d, &mut cad, json!({"view": v, "ref": hole, "at": [230, 185]}));
    fixtures::run(&mut cad, "edit.undo", json!({}));
    d.call(Some(&mut cad), "update", &json!({})).unwrap();
    let sc = d.scene(&sheet).unwrap();
    let items = annot_items(&sc, &id);
    assert!(!items.is_empty() && items.iter().all(|i| i.layer() == Layer::Orphan), "kept, red");
    assert!(items.iter().any(|i| matches!(i, Item::Text { text, .. } if text.starts_with("M6x1"))), "the last text stays");
    assert!(sc.orphans.contains(&id));
    let o = d.call(Some(&mut cad), "orphans", &json!({})).unwrap();
    assert!(o.as_array().unwrap().iter().any(|x| x["owner"] == format!("annot:{id}")), "{o}");
}

// Task 23: what a pick tells the apps, so their one Dimension tool can infer its kind.

#[test]
fn pick_tells_the_edge_shape() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, _v) = plate_top(&mut cad);
    let hit = |d: &mut Draw, cad: &mut Session, at: [f64; 2]| {
        let r = d.call(Some(cad), "sheet.pick", &json!({"sheet": sheet, "at": at, "tolerance_mm": 1.0})).unwrap();
        r["hits"].as_array().unwrap().iter().find(|h| h["kind"] == "edge").cloned().unwrap()
    };
    let hole = hit(&mut d, &mut cad, [178.3, 150.0]);
    assert_eq!(hole["shape"], "circle", "{hole}");
    let left = hit(&mut d, &mut cad, [160.0, 140.0]);
    assert_eq!(left["shape"], "line", "{left}");
    let dir = left["dir"].as_array().unwrap();
    assert!(dir[0].as_f64().unwrap().abs() < 1e-9 && (dir[1].as_f64().unwrap().abs() - 1.0).abs() < 1e-9, "vertical: {left}");
}

#[test]
fn diameter_with_fit_draws_its_deviations() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = plate_top(&mut cad);
    let hole = pick_ref(&mut d, &mut cad, &sheet, [178.3, 150.0]);
    let (id, _) = add_dim(&mut d, &mut cad, json!({"kind": "diameter", "view": v, "refs": [hole], "at": [150, 165], "tol": {"kind": "fit", "class": "H8", "show": "both"}}));
    let sc = d.scene(&sheet).unwrap();
    let t = texts(&sc, &id);
    // H8: H7 over 6 up to 10 mm is refused (its IT7 cannot be derived from the formula).
    assert!(t.contains(&"6.6 H8".to_string()) && t.contains(&"+0.022".to_string()) && t.contains(&"0".to_string()), "{t:?}");
    // On the left of the hole: the whole text ends at the leader's shoulder, left of the click.
    let right = dim_items(&sc, &id).into_iter().filter(|i| matches!(i, Item::Text { .. })).map(|i| i.bbox()[2]).fold(f64::MIN, f64::max);
    assert!(right <= 150.0, "{right}");
}
