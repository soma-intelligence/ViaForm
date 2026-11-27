//! The lot's end-to-end check on the HandKit palm (spec 7.1: a dimensioned palm drawing). Ignored:
//! run with `VIAFORM_HAND=<design.solidcraft> cargo test --release -p viaform-drawing --test e2e
//! -- --ignored --nocapture`; it writes `target/drawing-e2e/palm.pdf` and `palm.dxf`.
//!
//! The HandKit sample's palm is a plain 84 x 22 x 92 block (feature Box1, parameters d1 to d3):
//! the check drills two screw holes into it in the session (the file is not changed) so the
//! drawing has a section, callouts and a fit to show.

mod fixtures;

use serde_json::{Value, json};
use solidcraft_engine::Session;
use viaform_drawing::Draw;

fn palm_box(cad: &Session) -> ([f64; 3], [f64; 3]) {
    let set = viaform_drawing::source::read(cad, &[], cad.revision).unwrap();
    let palm = &set.bodies[set.index("Palm").expect("a Palm body")];
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for v in &palm.record.vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v.point[k]);
            hi[k] = hi[k].max(v.point[k]);
        }
    }
    (lo, hi)
}

fn ref_at(d: &mut Draw, cad: &mut Session, sheet: &str, v: &str, p: [f64; 3]) -> Value {
    let at = d.frame(v).unwrap().paper(p);
    let r = d.call(Some(cad), "sheet.pick", &json!({"sheet": sheet, "at": at, "tolerance_mm": 1.0})).unwrap();
    let hit = r["hits"].as_array().unwrap().iter().find(|h| h["kind"] == "edge" && h["ref"]["body"] == "Palm").cloned();
    hit.map(|h| h["ref"].clone()).unwrap_or_else(|| panic!("no palm edge at {at:?} (model {p:?}): {r}"))
}

#[test]
#[ignore]
fn palm_drawing_end_to_end() {
    let Ok(path) = std::env::var("VIAFORM_HAND") else { return };
    let t0 = std::time::Instant::now();
    let mut cad = Session::default();
    fixtures::run(&mut cad, "doc.open", json!({"path": path}));
    let (lo, hi) = palm_box(&cad);
    println!("palm box {lo:?} to {hi:?}");
    let mid_x = (lo[0] + hi[0]) / 2.0;
    let z = lo[2] + 20.0;
    // Two screw holes through the 22 mm thickness, 30 mm either side of the middle.
    fixtures::run(&mut cad, "solid.hole", json!({"position": [mid_x - 30.0, hi[1], z], "diameter": 3.4, "targets": ["Palm"]}));
    fixtures::run(&mut cad, "solid.hole", json!({"position": [mid_x + 30.0, hi[1], z], "thread": "M3", "thread_depth": 8, "targets": ["Palm"]}));

    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    d.call(Some(&mut cad), "sheet.edit", &json!({"sheet": sheet, "scale": "1:2"})).unwrap();
    d.call(Some(&mut cad), "sheet.title", &json!({"sheet": sheet, "fields": {"title": "HandKit palm", "material": "PETG"}})).unwrap();
    let base = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "bodies": ["Palm"], "orientation": "front", "scale": "1:2", "at": [90, 170], "style": {"hidden": true}})).unwrap()["view"].as_str().unwrap().to_string();
    let top = d.call(Some(&mut cad), "view.projected", &json!({"parent": base, "at": [90, 80]})).unwrap()["view"].as_str().unwrap().to_string();
    d.call(Some(&mut cad), "view.projected", &json!({"parent": base, "at": [175, 170]})).unwrap();
    d.call(Some(&mut cad), "view.projected", &json!({"parent": base, "at": [190, 80]})).unwrap();
    // A section through both screw holes, cut on the top view (the holes run along y there).
    let f_top = d.frame(&top).unwrap();
    let a = f_top.paper([lo[0] - 5.0, (lo[1] + hi[1]) / 2.0, z]);
    let b = f_top.paper([hi[0] + 5.0, (lo[1] + hi[1]) / 2.0, z]);
    let fb = d.frame(&base).unwrap();
    let (ha, hb) = (fb.paper([mid_x - 30.0, lo[1], z]), fb.paper([mid_x + 30.0, lo[1], z]));
    println!("top cut line {a:?} {b:?}; holes in front at {ha:?} {hb:?}");
    let sec = d.call(Some(&mut cad), "view.section", &json!({"parent": base, "line": [[ha[0] - 30.0, ha[1]], [hb[0] + 30.0, hb[1]]], "at": [90, 245]})).unwrap();
    let detail = d.call(Some(&mut cad), "view.detail", &json!({"parent": base, "centre": hb, "radius_mm": 6, "scale": "2:1", "at": [300, 170]})).unwrap();
    println!("section {sec}; detail {detail}");

    // Five dimensions: width and height of the front view, thickness on the side view, the hole
    // diameter with an H7 fit, and an ordinate of the two holes from the left edge.
    let left = ref_at(&mut d, &mut cad, &sheet, &base, [lo[0], lo[1], (lo[2] + hi[2]) / 2.0]);
    let right = ref_at(&mut d, &mut cad, &sheet, &base, [hi[0], lo[1], (lo[2] + hi[2]) / 2.0]);
    let bottom = ref_at(&mut d, &mut cad, &sheet, &base, [mid_x, lo[1], lo[2]]);
    let topedge = ref_at(&mut d, &mut cad, &sheet, &base, [mid_x, lo[1], hi[2]]);
    let r_hole = 1.7 / 1.0;
    let hole = ref_at(&mut d, &mut cad, &sheet, &base, [mid_x - 30.0 + r_hole, lo[1], z]);
    let tapped = ref_at(&mut d, &mut cad, &sheet, &base, [mid_x + 30.0 + 1.25, lo[1], z]);
    let mut dims = Vec::new();
    let mut add = |d: &mut Draw, cad: &mut Session, p: Value| {
        let r = d.call(Some(cad), "dim.add", &p).unwrap_or_else(|e| panic!("dim.add {p}: {e}"));
        dims.push((r["dim"].as_str().unwrap().to_string(), r["value"].as_f64().unwrap()));
    };
    let below = fb.paper([mid_x, lo[1], lo[2]])[1] - 12.0;
    let beside = fb.paper([hi[0], lo[1], lo[2]])[0] + 12.0;
    add(&mut d, &mut cad, json!({"kind": "linear", "view": base, "refs": [left, right], "at": [fb.paper([mid_x, 0.0, 0.0])[0], below], "orient": "horizontal"}));
    add(&mut d, &mut cad, json!({"kind": "linear", "view": base, "refs": [bottom, topedge], "at": [beside, fb.paper([0.0, 0.0, (lo[2] + hi[2]) / 2.0])[1]], "orient": "vertical"}));
    add(&mut d, &mut cad, json!({"kind": "diameter", "view": base, "refs": [hole], "at": [ha[0] - 15.0, ha[1] + 15.0], "tol": {"kind": "fit", "class": "H7", "show": "both"}}));
    add(&mut d, &mut cad, json!({"kind": "ordinate", "view": base, "refs": [left, hole, tapped], "at": [fb.paper([mid_x, 0.0, 0.0])[0], below - 10.0], "orient": "horizontal"}));
    let ft = d.frame(&top).unwrap();
    let front_t = ref_at(&mut d, &mut cad, &sheet, &top, [mid_x + 10.0, lo[1], hi[2]]);
    let back_t = ref_at(&mut d, &mut cad, &sheet, &top, [mid_x + 10.0, hi[1], hi[2]]);
    let tp = ft.paper([hi[0], (lo[1] + hi[1]) / 2.0, hi[2]]);
    add(&mut d, &mut cad, json!({"kind": "linear", "view": top, "refs": [front_t, back_t], "at": [tp[0] + 12.0, tp[1]], "orient": "vertical"}));
    println!("dimensions {dims:?}");
    assert!((dims[0].1 - (hi[0] - lo[0])).abs() < 1e-6);
    assert!((dims[1].1 - (hi[2] - lo[2])).abs() < 1e-6);
    assert!((dims[2].1 - 3.4).abs() < 1e-6);
    assert!((dims[4].1 - (hi[1] - lo[1])).abs() < 1e-6);
    let c1 = d.call(Some(&mut cad), "annot.hole_callout", &json!({"view": base, "ref": hole, "at": [ha[0] - 20.0, ha[1] - 25.0]})).unwrap();
    let c2 = d.call(Some(&mut cad), "annot.hole_callout", &json!({"view": base, "ref": tapped, "at": [hb[0] + 20.0, hb[1] - 25.0]})).unwrap();
    println!("callouts {} / {}", c1["lines"], c2["lines"]);

    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/drawing-e2e");
    std::fs::create_dir_all(&out).unwrap();
    let pdf = out.join("palm.pdf");
    let dxf = out.join("palm.dxf");
    d.call(Some(&mut cad), "export.pdf", &json!({"path": pdf.to_str().unwrap()})).unwrap();
    d.call(Some(&mut cad), "export.dxf", &json!({"sheet": sheet, "path": dxf.to_str().unwrap()})).unwrap();
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-1.7"));
    let dxf_text = std::fs::read_to_string(&dxf).unwrap();
    assert!(solidcraft_engine::io::read_dxf(&dxf_text).is_ok(), "the DXF reads back through SolidCraft");

    // One palm parameter changes: the dimensions follow and none is orphan.
    fixtures::run(&mut cad, "parameters.change", json!({"name": "d1", "expression": "90 mm"}));
    d.call(Some(&mut cad), "update", &json!({})).unwrap();
    let o = d.call(Some(&mut cad), "orphans", &json!({})).unwrap();
    let width = d.measure_dim(&dims[0].0).unwrap().value;
    println!("after d1 = 90: width {width}, orphans {o}");
    assert!((width - 90.0).abs() < 1e-6, "{width}");
    assert!(o.as_array().unwrap().iter().all(|x| x["why"] == "unverified name"), "{o}");
    d.call(Some(&mut cad), "export.pdf", &json!({"path": out.join("palm-d1-90.pdf").to_str().unwrap()})).unwrap();
    let sc = d.scene(&sheet).unwrap();
    let boxes: Vec<_> = sc.views.iter().map(|v| (v.id.clone(), v.bbox)).collect();
    for (i, (a, ba)) in boxes.iter().enumerate() {
        for (b, bb) in &boxes[i + 1..] {
            let apart = ba[2] < bb[0] || bb[2] < ba[0] || ba[3] < bb[1] || bb[3] < ba[1];
            assert!(apart, "views {a} and {b} overlap: {ba:?} {bb:?}");
        }
    }
    println!("end to end in {:.2} s", t0.elapsed().as_secs_f64());
}
