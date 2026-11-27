//! Milestone M3: section views (planar and stepped), detail and partial views.

mod fixtures;

use serde_json::{Value, json};
use solidcraft_engine::Session;
use viaform_drawing::Draw;
use viaform_drawing::scene::{Item, Layer, Scene, Seg};

/// The plate seen from the top at 1:1, centred on [200, 150]: model (x, y) sits at paper
/// (160 + x, 125 + y).
fn top(cad: &mut Session) -> (Draw, String, String) {
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(cad), "view.base", &json!({"sheet": sheet, "orientation": "top", "scale": "1:1", "at": [200, 150]})).unwrap();
    let v = r["view"].as_str().unwrap().to_string();
    (d, sheet, v)
}

fn section(d: &mut Draw, cad: &mut Session, parent: &str, line: Value, at: [f64; 2]) -> String {
    let r = d.call(Some(cad), "view.section", &json!({"parent": parent, "line": line, "at": at})).unwrap();
    r["view"].as_str().unwrap().to_string()
}

fn owned<'a>(sc: &'a Scene, view: &str) -> impl Iterator<Item = &'a Item> + 'a {
    let want = format!("view:{view}");
    sc.items.iter().filter(move |i| String::from(i.owner().clone()) == want)
}

/// Sample points of `view`'s hatch, relative to the view's position.
fn hatch_points(d: &Draw, sc: &Scene, view: &str) -> Vec<[f64; 2]> {
    let at = d.doc.view(view).unwrap().at;
    let mut out = Vec::new();
    for i in owned(sc, view) {
        if let Item::Path { layer: Layer::Hatch, segs, .. } = i {
            for s in segs {
                let mut p = Vec::new();
                s.sample(0.05, &mut p);
                for w in p.windows(2) {
                    for k in 0..=20 {
                        let t = k as f64 / 20.0;
                        out.push([w[0][0] + (w[1][0] - w[0][0]) * t - at[0], w[0][1] + (w[1][1] - w[0][1]) * t - at[1]]);
                    }
                }
            }
        }
    }
    out
}

#[test]
fn section_through_holes_hatches_material_only() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = top(&mut cad);
    let s = section(&mut d, &mut cad, &v, json!([[150, 150], [250, 150]]), [200.0, 70.0]);
    let sc = d.scene(&sheet).unwrap();
    let pts = hatch_points(&d, &sc, &s);
    assert!(pts.len() > 100, "hatch drawn: {} points", pts.len());
    for p in &pts {
        assert!(p[0].abs() <= 40.0 + 1e-6 && p[1].abs() <= 3.0 + 1e-6, "hatch outside the plate section: {p:?}");
        for c in [-25.0, 25.0] {
            assert!((p[0] - c).abs() >= 3.3 - 1e-3, "hatch inside a 6.6 mm hole: {p:?}");
        }
    }
    // The section view is 80 x 6 on paper.
    let b = sc.views.iter().find(|x| x.id == s).unwrap().bbox;
    assert!(((b[2] - b[0]) - 80.0).abs() < 0.05 && ((b[3] - b[1]) - 6.0).abs() < 0.05, "{b:?}");
}

#[test]
fn section_line_and_label_are_drawn() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = top(&mut cad);
    let s = section(&mut d, &mut cad, &v, json!([[150, 150], [250, 150]]), [200.0, 70.0]);
    let sc = d.scene(&sheet).unwrap();
    let thick = owned(&sc, &s).filter(|i| matches!(i, Item::Path { layer: Layer::Section, .. })).count();
    let arrows = owned(&sc, &s).filter(|i| matches!(i, Item::Fill { .. })).count();
    let texts: Vec<&str> = owned(&sc, &s).filter_map(|i| if let Item::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect();
    assert_eq!(thick, 2, "two thick ends");
    assert_eq!(arrows, 2, "two arrows");
    assert_eq!(texts.iter().filter(|t| **t == "A").count(), 2, "{texts:?}");
    assert!(texts.contains(&"A-A"), "{texts:?}");
    // A second section takes the next letter.
    let r = d.call(Some(&mut cad), "view.section", &json!({"parent": v, "line": [[200, 110], [200, 190]], "at": [320, 150]})).unwrap();
    assert_eq!(r["label"], "B");
}

#[test]
fn adjacent_bodies_hatch_in_opposite_directions() {
    let mut cad = Session::default();
    fixtures::run(&mut cad, "solid.box", json!({"length": 40, "width": 50, "height": 6, "corner": [0, 0, 0], "body_name": "Left"}));
    fixtures::run(&mut cad, "solid.box", json!({"length": 40, "width": 50, "height": 6, "corner": [40, 0, 0], "body_name": "Right", "operation": "new_body"}));
    let (mut d, sheet, v) = top(&mut cad);
    let s = section(&mut d, &mut cad, &v, json!([[150, 150], [250, 150]]), [200.0, 70.0]);
    let sc = d.scene(&sheet).unwrap();
    let mut angles = std::collections::BTreeSet::new();
    for i in owned(&sc, &s) {
        if let Item::Path { layer: Layer::Hatch, segs, .. } = i {
            for g in segs {
                if let Seg::Line(a, b) = g {
                    let deg = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees().rem_euclid(180.0);
                    angles.insert(deg.round() as i64);
                }
            }
        }
    }
    assert_eq!(angles.into_iter().collect::<Vec<_>>(), vec![45, 135]);
}

#[test]
fn section_follows_a_design_change() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = top(&mut cad);
    let s = section(&mut d, &mut cad, &v, json!([[150, 150], [250, 150]]), [200.0, 70.0]);
    let near_centre = |d: &Draw| {
        let sc = d.scene(&sheet).unwrap();
        hatch_points(d, &sc, &s).into_iter().filter(|p| p[0].abs() < 3.8).count()
    };
    assert!(near_centre(&d) > 0);
    fixtures::run(&mut cad, "solid.hole", json!({"position": [40.0, 25.0, 6.0], "diameter": 8.0}));
    d.call(Some(&mut cad), "update", &json!({})).unwrap();
    assert_eq!(near_centre(&d), 0, "the new 8 mm hole is a gap in the section");
}

#[test]
fn line_missing_the_part_is_an_error() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, _sheet, v) = top(&mut cad);
    let e = d.call(Some(&mut cad), "view.section", &json!({"parent": v, "line": [[150, 230], [250, 230]], "at": [200, 280]})).unwrap_err();
    assert_eq!(e.code, "geometry");
    assert!(e.message.contains("does not cross the part"), "{}", e.message);
    assert_eq!(d.doc.sheets[0].views.len(), 1, "the failed section left no view");
}

#[test]
fn stepped_section_cuts_both_offset_holes() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet, v) = top(&mut cad);
    // Model (0, 25) to (30, 25) to (30, 35) to (80, 35): through the 6.6 mm hole at (15, 25) and
    // the tapped 5 mm hole at (40, 35).
    let s = section(&mut d, &mut cad, &v, json!([[160, 150], [190, 150], [190, 160], [240, 160]]), [200.0, 70.0]);
    let sc = d.scene(&sheet).unwrap();
    let pts = hatch_points(&d, &sc, &s);
    assert!(!pts.is_empty());
    assert!(pts.iter().all(|p| p[0].abs() >= 2.5 - 1e-3), "the tapped hole is a gap");
    let gap = |c: f64| pts.iter().all(|p| (p[0] - c).abs() >= 3.3 - 1e-3);
    assert!(gap(-25.0) != gap(25.0), "the 6.6 mm hole on the first segment is a gap, the one behind the step is not");
    let corners = owned(&sc, &s).filter(|i| matches!(i, Item::Path { layer: Layer::Section, .. })).count();
    assert_eq!(corners, 4, "two thick ends and two thick corners");
}

#[test]
fn stepped_line_with_a_backtrack_is_refused() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, _sheet, v) = top(&mut cad);
    let e = d.call(Some(&mut cad), "view.section", &json!({"parent": v, "line": [[160, 150], [190, 150], [190, 160], [170, 160]], "at": [200, 70]})).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    assert!(e.message.contains("segment 3"), "{}", e.message);
}

/// The 30 x 20 x 10 box from the front at 1:1 on [200, 150]: its top right corner at [215, 155].
fn box_front() -> (Session, Draw, String, String) {
    let mut cad = fixtures::box_part();
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [200, 150]})).unwrap();
    let v = r["view"].as_str().unwrap().to_string();
    (cad, d, sheet, v)
}

fn seg_len(s: &Seg) -> f64 {
    let mut p = Vec::new();
    s.sample(0.001, &mut p);
    p.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum()
}

#[test]
fn detail_magnifies_and_clips() {
    let (mut cad, mut d, sheet, v) = box_front();
    let r = d.call(Some(&mut cad), "view.detail", &json!({"parent": v, "centre": [215, 155], "radius_mm": 10, "scale": "2:1", "at": [320, 150], "label": "B"})).unwrap();
    let dv = r["view"].as_str().unwrap().to_string();
    let sc = d.scene(&sheet).unwrap();
    let mut longest: f64 = 0.0;
    for i in owned(&sc, &dv) {
        if let Item::Path { layer: Layer::Visible, segs, .. } = i {
            for s in segs {
                let mut p = Vec::new();
                s.sample(0.01, &mut p);
                for q in p {
                    assert!((q[0] - 320.0).hypot(q[1] - 150.0) <= 20.0 + 1e-6, "outside the 2:1 circle: {q:?}");
                }
                longest = longest.max(seg_len(s));
            }
        }
    }
    assert!((longest - 20.0).abs() < 1e-6, "the 10 mm of edge in the circle shows as 20 mm: {longest}");
}

#[test]
fn detail_label_carries_scale() {
    let (mut cad, mut d, sheet, v) = box_front();
    let r = d.call(Some(&mut cad), "view.detail", &json!({"parent": v, "centre": [215, 155], "radius_mm": 6, "scale": "2:1", "at": [320, 150], "label": "B"})).unwrap();
    let dv = r["view"].as_str().unwrap().to_string();
    let sc = d.scene(&sheet).unwrap();
    let texts: Vec<&str> = owned(&sc, &dv).filter_map(|i| if let Item::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect();
    assert!(texts.contains(&"B (2:1)"), "{texts:?}");
    assert!(texts.contains(&"B"), "the letter by the circle on the parent: {texts:?}");
}

#[test]
fn partial_view_keeps_inside_only() {
    let (mut cad, mut d, sheet, v) = box_front();
    d.call(Some(&mut cad), "view.partial", &json!({"view": v, "boundary": [[180, 140], [200, 140], [200, 160], [180, 160]]})).unwrap();
    let sc = d.scene(&sheet).unwrap();
    let mut n = 0;
    for i in owned(&sc, &v) {
        if let Item::Path { layer: Layer::Visible, segs, .. } = i {
            for s in segs {
                n += 1;
                assert!(s.start()[0] <= 200.0 + 1e-9 && s.end()[0] <= 200.0 + 1e-9, "{s:?}");
            }
        }
    }
    assert!(n >= 3, "the left half keeps its lines ({n})");
    assert!(owned(&sc, &v).any(|i| matches!(i, Item::Path { layer: Layer::Dim, .. })), "the boundary is drawn");
}

#[test]
fn partial_boundary_needs_three_points() {
    let (mut cad, mut d, _sheet, v) = box_front();
    let e = d.call(Some(&mut cad), "view.partial", &json!({"view": v, "boundary": [[180, 140], [200, 140]]})).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    assert!(e.message.contains("3 to 64"), "{}", e.message);
}
