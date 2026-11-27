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
        "table.bom", "table.edit", "table.delete", "balloon.add", "balloon.renumber", "balloon.delete",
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

// Task 3: reading the design.

mod fixtures;
use viaform_drawing::source;

#[test]
fn box_reads_twelve_named_edges() {
    let s = fixtures::box_part();
    let b = source::read(&s, &[], 1).unwrap();
    assert_eq!(b.bodies.len(), 1);
    assert_eq!(b.bodies[0].record.edges.len(), 12);
    assert_eq!(b.bodies[0].edge_names.len(), 12);
    assert!(b.bodies[0].edge_names.iter().all(|n| n.contains('|')), "{:?}", b.bodies[0].edge_names);
}

#[test]
fn names_follow_record_order() {
    for s in [fixtures::box_part(), fixtures::plate_with_holes()] {
        let b = source::read(&s, &[], 1).unwrap();
        let body = &b.bodies[0];
        assert_eq!(body.mesh.edges.len(), body.record.edges.len());
        for (i, poly) in body.mesh.edges.iter().enumerate() {
            for p in [poly[0], poly[poly.len() - 1]] {
                let d = source::distance_to_edge(&body.record, i, [p.x, p.y, p.z]).unwrap();
                assert!(d < 1e-6, "edge {i}: mesh end {p:?} is {d} mm off the record curve");
            }
        }
    }
}

#[test]
fn hidden_body_is_left_out() {
    let mut s = fixtures::box_part();
    fixtures::run(&mut s, "browser.visibility", json!({"items": ["Block"], "visible": false}));
    assert_eq!(source::read(&s, &[], 1).unwrap().bodies.len(), 0);
}

#[test]
fn unknown_body_is_named() {
    let s = fixtures::box_part();
    let e = source::read(&s, &["Nope".to_string()], 1).unwrap_err();
    assert_eq!(e.code, "not_found");
    assert!(e.message.contains("Nope"));
}

#[test]
fn occurrence_body_is_drawn_where_the_world_puts_it() {
    let s = fixtures::moved_component();
    let b = source::read(&s, &[], 1).unwrap();
    assert_eq!(b.bodies.len(), 1);
    let body = &b.bodies[0];
    // The world state carries placed records: every vertex lies in x 100 to 130, and the placement is the identity.
    for v in &body.record.vertices {
        assert!(v.point[0] >= 100.0 - 1e-6 && v.point[0] <= 130.0 + 1e-6, "{:?}", v.point);
    }
    assert!(body.placement.translation.x.abs() < 1e-12);
}

// Task 4: base, projected and isometric views.

use viaform_drawing::model::{Named, Orientation3};
use viaform_drawing::scene::Owner;

fn with_view(s: &mut solidcraft_engine::Session, size: &str, orientation: &str, scale: Option<&str>, projection: &str) -> (Draw, String, String) {
    let mut d = Draw::new();
    d.call(None, "drawing.new", &json!({"size": size, "projection": projection})).unwrap();
    let sheet = d.doc.sheets[0].id.clone();
    let mut p = json!({"sheet": sheet, "orientation": orientation, "at": [100, 150]});
    if let Some(sc) = scale {
        p["scale"] = json!(sc);
    }
    let r = d.call(Some(s), "view.base", &p).unwrap();
    (d, sheet, r["view"].as_str().unwrap().to_string())
}

fn view_items<'a>(sc: &'a Scene, view: &str, layer: Layer) -> Vec<&'a Vec<Seg>> {
    sc.items
        .iter()
        .filter_map(|i| match i {
            Item::Path { layer: l, segs, owner: Owner::View(v), .. } if *l == layer && v == view => Some(segs),
            _ => None,
        })
        .collect()
}

fn view_bbox(sc: &Scene, view: &str) -> [f64; 4] {
    bbox(view_items(sc, view, Layer::Visible).into_iter().flatten())
}

#[test]
fn front_view_of_box_is_a_30_by_10_rectangle() {
    let mut s = fixtures::box_part();
    let (d, sheet, v) = with_view(&mut s, "A3", "front", Some("1:1"), "first");
    let sc = d.scene(&sheet).unwrap();
    let b = view_bbox(&sc, &v);
    assert!(((b[2] - b[0]) - 30.0).abs() < 1e-6 && ((b[3] - b[1]) - 10.0).abs() < 1e-6, "{b:?}");
    assert!(((b[0] + b[2]) / 2.0 - 100.0).abs() < 1e-6 && ((b[1] + b[3]) / 2.0 - 150.0).abs() < 1e-6, "{b:?}");
    let segs: Vec<&Seg> = view_items(&sc, &v, Layer::Visible).into_iter().flatten().collect();
    assert_eq!(segs.len(), 4, "{segs:?}");
    assert!(sc.views.iter().any(|vb| vb.id == v));
}

#[test]
fn scale_halves_the_view() {
    let mut s = fixtures::box_part();
    let (d, sheet, v) = with_view(&mut s, "A3", "front", Some("1:2"), "first");
    let b = view_bbox(&d.scene(&sheet).unwrap(), &v);
    assert!(((b[2] - b[0]) - 15.0).abs() < 1e-6 && ((b[3] - b[1]) - 5.0).abs() < 1e-6, "{b:?}");
}

#[test]
fn first_angle_puts_left_view_on_the_right() {
    for (projection, want) in [("first", Named::Left), ("third", Named::Right)] {
        let mut s = fixtures::box_part();
        let (mut d, sheet, v) = with_view(&mut s, "A3", "front", Some("1:1"), projection);
        let r = d.call(Some(&mut s), "view.projected", &json!({"parent": v, "at": [180, 152]})).unwrap();
        let c = r["view"].as_str().unwrap();
        let cv = d.doc.view(c).unwrap();
        assert_eq!(cv.orientation, Orientation3::Named(want), "{projection}");
        assert_eq!(cv.at, [180.0, 150.0], "snapped to the parent's row");
        // The side view is 20 wide (the box's depth) and 10 high.
        let b = view_bbox(&d.scene(&sheet).unwrap(), c);
        assert!(((b[2] - b[0]) - 20.0).abs() < 1e-6 && ((b[3] - b[1]) - 10.0).abs() < 1e-6, "{b:?}");
    }
}

#[test]
fn diagonal_projection_is_isometric() {
    let mut s = fixtures::box_part();
    let (mut d, sheet, v) = with_view(&mut s, "A3", "front", Some("1:1"), "first");
    let r = d.call(Some(&mut s), "view.projected", &json!({"parent": v, "at": [160, 210]})).unwrap();
    let c = r["view"].as_str().unwrap().to_string();
    let o = d.doc.view(&c).unwrap().orientation;
    assert!(matches!(o, Orientation3::Named(n) if n.is_iso()), "{o:?}");
    // The iso projection of a 30 x 20 x 10 box: the screen extents of its corners.
    let hv = viaform_drawing::views::view_basis(&o).unwrap();
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for x in [0.0, 30.0] {
        for y in [0.0, 20.0] {
            for z in [0.0, 10.0] {
                let p = hv.screen(solidcore_record::Vec3::new(x, y, z));
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
    }
    let b = view_bbox(&d.scene(&sheet).unwrap(), &c);
    assert!(((b[2] - b[0]) - (hi[0] - lo[0])).abs() < 1e-6 && ((b[3] - b[1]) - (hi[1] - lo[1])).abs() < 1e-6, "{b:?} vs {lo:?} {hi:?}");
}

#[test]
fn moving_base_drags_aligned_children() {
    let mut s = fixtures::box_part();
    let (mut d, _sheet, v) = with_view(&mut s, "A3", "front", Some("1:1"), "first");
    let up = d.call(Some(&mut s), "view.projected", &json!({"parent": v, "at": [101, 220]})).unwrap()["view"].as_str().unwrap().to_string();
    let right = d.call(Some(&mut s), "view.projected", &json!({"parent": v, "at": [180, 150]})).unwrap()["view"].as_str().unwrap().to_string();
    d.call(Some(&mut s), "view.move", &json!({"view": v, "at": [110, 155]})).unwrap();
    assert_eq!(d.doc.view(&up).unwrap().at, [110.0, 220.0]);
    assert_eq!(d.doc.view(&right).unwrap().at, [180.0, 155.0]);
}

#[test]
fn deleting_a_parent_with_children_needs_consent() {
    let mut s = fixtures::box_part();
    let (mut d, sheet, v) = with_view(&mut s, "A3", "front", Some("1:1"), "first");
    let c = d.call(Some(&mut s), "view.projected", &json!({"parent": v, "at": [180, 150]})).unwrap()["view"].as_str().unwrap().to_string();
    let e = d.call(None, "view.delete", &json!({"view": v})).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    assert!(e.message.contains(&c), "{}", e.message);
    d.call(None, "view.delete", &json!({"view": v, "with_children": true})).unwrap();
    assert_eq!(d.doc.sheet(&sheet).unwrap().views.len(), 0);
}

#[test]
fn first_view_fits_the_sheet() {
    let mut s = fixtures::plate_with_holes();
    let (d, sheet, v) = with_view(&mut s, "A4", "top", None, "first");
    let sh = d.doc.sheet(&sheet).unwrap();
    let presets = ["50:1", "20:1", "10:1", "5:1", "2:1", "1:1", "1:2", "1:5", "1:10"];
    assert!(presets.contains(&sh.scale.as_str()), "{}", sh.scale);
    let area = viaform_drawing::sheet::drawing_area(sh).unwrap();
    let b = view_bbox(&d.scene(&sheet).unwrap(), &v);
    assert!(b[2] - b[0] <= 0.6 * (area[2] - area[0]) + 1e-9 && b[3] - b[1] <= 0.6 * (area[3] - area[1]) + 1e-9, "{b:?} in {area:?}");
}

// Task 7: drawings saved inside the project.

use std::io::{Read as _, Write as _};

fn project(tag: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("vf-drawing-store-{tag}-{}.viaform", std::process::id()));
    let mut w = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    w.start_file("viaform.json", o).unwrap();
    w.write_all(br#"{"format":"viaform/1","design":{}}"#).unwrap();
    w.start_file("assembly.json", o).unwrap();
    w.write_all(br#"{"components":[1,2,3]}"#).unwrap();
    w.finish().unwrap();
    path
}

fn entry(path: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut e = z.by_name(name).ok()?;
    let mut v = Vec::new();
    e.read_to_end(&mut v).unwrap();
    Some(v)
}

#[test]
fn drawing_survives_save_and_keeps_other_entries() {
    let path = project("keep");
    let before = (entry(&path, "viaform.json").unwrap(), entry(&path, "assembly.json").unwrap());
    let mut d = new_drawing();
    d.call(None, "sheet.add", &json!({"size": "A4", "orientation": "portrait"})).unwrap();
    let r = d.call(None, "save", &json!({"path": path.to_str().unwrap()})).unwrap();
    assert_eq!(r["saved"], json!(d.doc.id));
    assert_eq!(entry(&path, "viaform.json").unwrap(), before.0);
    assert_eq!(entry(&path, "assembly.json").unwrap(), before.1);
    let back = viaform_drawing::store::read_all(&path).unwrap();
    assert_eq!(back, vec![d.doc.clone()]);
    // Saving again replaces the drawing, never doubles it.
    d.call(None, "save", &json!({"path": path.to_str().unwrap()})).unwrap();
    assert_eq!(viaform_drawing::store::read_all(&path).unwrap().len(), 1);
    let mut e = Draw::new();
    let r = e.call(None, "open", &json!({"path": path.to_str().unwrap()})).unwrap();
    assert_eq!(r["drawing"]["sheets"].as_array().unwrap().len(), 2);
    assert_eq!(e.doc, d.doc);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn not_a_project_is_refused() {
    let path = std::env::temp_dir().join(format!("vf-drawing-store-bad-{}.zip", std::process::id()));
    let mut w = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    w.start_file("other.txt", zip::write::SimpleFileOptions::default()).unwrap();
    w.write_all(b"x").unwrap();
    w.finish().unwrap();
    let mut d = new_drawing();
    let e = d.call(None, "save", &json!({"path": path.to_str().unwrap()})).unwrap_err();
    assert!(e.message.contains("viaform.json"), "{}", e.message);
    assert!(entry(&path, "other.txt").is_some());
    let text = std::env::temp_dir().join(format!("vf-drawing-store-txt-{}.viaform", std::process::id()));
    std::fs::write(&text, b"not a zip").unwrap();
    let e = viaform_drawing::store::read_all(&text).unwrap_err();
    assert!(e.message.contains("not a ViaForm project"), "{}", e.message);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&text);
}

#[test]
fn two_drawings_live_side_by_side() {
    let path = project("two");
    let p = path.to_str().unwrap();
    let mut a = new_drawing();
    a.call(None, "drawing.new", &json!({"name": "Plate"})).unwrap();
    let mut b = Draw::new();
    b.call(None, "drawing.new", &json!({"name": "Shaft"})).unwrap();
    assert_ne!(a.doc.id, b.doc.id);
    a.call(None, "save", &json!({"path": p})).unwrap();
    b.call(None, "save", &json!({"path": p})).unwrap();
    let list = a.call(None, "list", &json!({"path": p})).unwrap();
    let mut names: Vec<&str> = list.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Plate", "Shaft"]);
    let mut c = Draw::new();
    assert!(c.call(None, "open", &json!({"path": p})).unwrap_err().message.contains("give `id`"));
    c.call(None, "open", &json!({"path": p, "id": b.doc.id})).unwrap();
    assert_eq!(c.doc.name, "Shaft");
    viaform_drawing::store::remove_from(&path, &a.doc.id).unwrap();
    assert_eq!(viaform_drawing::store::read_all(&path).unwrap().len(), 1);
    assert_eq!(viaform_drawing::store::remove_from(&path, &a.doc.id).unwrap_err().code, "not_found");
    let _ = std::fs::remove_file(&path);
}

/// Review finding: deleting the body a view names made every update fail `not_found`, with
/// nothing in Review. The view is now orphaned (listed by `orphans`) and the others update.
#[test]
fn a_view_whose_body_is_deleted_is_orphaned_and_the_others_update() {
    let mut s = fixtures::box_part();
    fixtures::run(&mut s, "solid.box", json!({"length": 10, "width": 10, "height": 10, "corner": [50, 0, 0], "body_name": "Other", "operation": "new_body"}));
    let mut d = Draw::new();
    d.call(None, "drawing.new", &json!({"size": "A3"})).unwrap();
    let sheet = d.doc.sheets[0].id.clone();
    let a = d.call(Some(&mut s), "view.base", &json!({"sheet": sheet, "orientation": "front", "at": [100, 150], "bodies": ["Block"], "scale": "1:1"})).unwrap()["view"].as_str().unwrap().to_string();
    let b = d.call(Some(&mut s), "view.base", &json!({"sheet": sheet, "orientation": "front", "at": [300, 150], "bodies": ["Other"], "scale": "1:1"})).unwrap()["view"].as_str().unwrap().to_string();
    fixtures::run(&mut s, "solid.remove", json!({"bodies": ["Block"]}));
    fixtures::run(&mut s, "solid.box", json!({"length": 20, "width": 10, "height": 10, "corner": [50, 0, 0], "body_name": "Third", "operation": "new_body"}));
    d.call(Some(&mut s), "update", &json!({})).unwrap();
    let o = d.call(Some(&mut s), "orphans", &json!({})).unwrap();
    let views: Vec<&serde_json::Value> = o.as_array().unwrap().iter().filter(|x| x["kind"] == "view").collect();
    assert_eq!(views.len(), 1, "{o}");
    assert_eq!(views[0]["owner"], format!("view:{a}"));
    assert!(views[0]["why"].as_str().unwrap().contains("Block"), "{o}");
    let sc = d.scene(&sheet).unwrap();
    let bb = view_bbox(&sc, &b);
    assert!(((bb[2] - bb[0]) - 10.0).abs() < 1e-6, "the other view still draws: {bb:?}");
    // The background update takes the same path.
    let job = d.begin_update(&s).unwrap();
    let done = loop {
        if let Some(r) = job.poll().finished {
            break r;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    d.finish_update(done.unwrap());
    assert_eq!(d.orphans().iter().filter(|x| x["kind"] == "view").count(), 1);
}
