//! Milestone M2: hidden lines, tangent edges, uncertain pieces settled against the mesh.

mod fixtures;

use serde_json::{Value, json};
use solidcraft_engine::Session;
use viaform_drawing::Draw;
use viaform_drawing::scene::{Item, Layer, Scene, Seg};

fn place(cad: &mut Session, orientation: &str, scale: &str, style: Value) -> (Draw, String, Scene) {
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d
        .call(Some(cad), "view.base", &json!({"sheet": sheet, "orientation": orientation, "scale": scale, "at": [200, 150], "style": style}))
        .unwrap();
    let v = r["view"].as_str().unwrap().to_string();
    let sc = d.scene(&sheet).unwrap();
    (d, v, sc)
}

fn paths<'a>(sc: &'a Scene, layer: Layer) -> Vec<&'a Vec<Seg>> {
    sc.items
        .iter()
        .filter_map(|i| match i {
            Item::Path { layer: l, segs, owner, .. } if *l == layer && owner.kind() == "view" => Some(segs),
            _ => None,
        })
        .collect()
}

fn len(segs: &[Seg]) -> f64 {
    segs.iter()
        .map(|s| {
            let mut p = Vec::new();
            s.sample(0.001, &mut p);
            p.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>()
        })
        .sum()
}

/// Joined vertical runs of one layer: (x, length), merged when they continue each other.
fn vertical_runs(sc: &Scene, layer: Layer) -> Vec<(f64, f64)> {
    let mut runs: Vec<(f64, f64, f64)> = Vec::new();
    for segs in paths(sc, layer) {
        for s in segs.iter() {
            let (a, b) = (s.start(), s.end());
            if (a[0] - b[0]).abs() > 1e-3 || (a[1] - b[1]).abs() < 1e-6 {
                continue;
            }
            let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
            match runs.iter_mut().find(|r| (r.0 - a[0]).abs() < 1e-3 && y0 <= r.2 + 1e-3 && y1 >= r.1 - 1e-3) {
                Some(r) => {
                    r.1 = r.1.min(y0);
                    r.2 = r.2.max(y1);
                }
                None => runs.push((a[0], y0, y1)),
            }
        }
    }
    let mut out: Vec<(f64, f64)> = runs.into_iter().map(|r| (r.0, r.2 - r.1)).collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[test]
fn hole_through_plate_shows_dashed_in_front_view() {
    let mut cad = fixtures::plate_with_holes();
    let (_, _, sc) = place(&mut cad, "front", "1:1", json!({"hidden": true, "threads": false}));
    let runs = vertical_runs(&sc, Layer::Hidden);
    // Three through holes (two 6.6 mm, one 5 mm tap drill): two dashed lines each, 6 mm long.
    assert_eq!(runs.len(), 6, "{runs:?}");
    assert!(runs.iter().all(|r| (r.1 - 6.0).abs() < 1e-3), "{runs:?}");
    let xs: Vec<f64> = runs.iter().map(|r| r.0).collect();
    let gaps: Vec<f64> = xs.chunks(2).map(|p| p[1] - p[0]).collect();
    assert!((gaps[0] - 6.6).abs() < 1e-3 && (gaps[1] - 5.0).abs() < 1e-3 && (gaps[2] - 6.6).abs() < 1e-3, "{xs:?}");
}

#[test]
fn hidden_off_drops_hidden_lines() {
    let mut cad = fixtures::plate_with_holes();
    let (_, _, sc) = place(&mut cad, "front", "1:1", json!({"hidden": false}));
    assert!(paths(&sc, Layer::Hidden).is_empty());
    assert!(!paths(&sc, Layer::Visible).is_empty());
}

#[test]
fn tangent_edges_follow_the_style() {
    let mut cad = fixtures::filleted_box();
    let (_, _, on) = place(&mut cad, "top", "1:1", json!({"tangent": true, "hidden": false}));
    let (_, _, off) = place(&mut cad, "top", "1:1", json!({"tangent": false, "hidden": false}));
    let lines = |sc: &Scene| paths(sc, Layer::Tangent).iter().filter(|s| len(s) > 1.0).count();
    assert_eq!(lines(&on), 2, "tangent edges of the fillet seen from the top");
    assert_eq!(lines(&off), 0);
    // Tangent edges are thin.
    assert!(Layer::Tangent.style().width_mm < Layer::Visible.style().width_mm);
}

#[test]
fn freeform_face_lines_are_resolved_not_dropped() {
    let mut cad = fixtures::loft();
    let (d, v, sc) = place(&mut cad, "front", "1:1", json!({"hidden": true}));
    // Every piece the exact pass left uncertain ends visible or hidden.
    assert_eq!(d.cache[&v].lines.lines.iter().filter(|l| !matches!(l.layer, Layer::Visible | Layer::Hidden | Layer::Tangent | Layer::Thread)).count(), 0);
    let drawn: f64 = [Layer::Visible, Layer::Hidden].iter().flat_map(|l| paths(&sc, *l)).map(|s| len(s)).sum();
    let reference = viaform_drawing::hidden::mesh_reference_length(&cad, "front").unwrap();
    assert!(drawn > 0.0);
    assert!((drawn - reference).abs() <= 0.02 * reference, "drawn {drawn:.2} mm, mesh-only reference {reference:.2} mm");
}

#[test]
fn precision_is_in_paper_mm() {
    let mut cad = fixtures::shaft();
    for (scale, f) in [("1:1", 1.0), ("5:1", 5.0)] {
        let (_, _, sc) = place(&mut cad, "top", scale, json!({}));
        let mut worst: f64 = 0.0;
        let mut n = 0;
        for segs in paths(&sc, Layer::Visible) {
            for s in segs.iter() {
                let mut pts = Vec::new();
                s.sample(0.0005, &mut pts);
                for p in pts {
                    let r = (p[0] - 200.0).hypot(p[1] - 150.0);
                    worst = worst.max((r - 10.0 * f).abs());
                    n += 1;
                }
            }
        }
        assert!(n > 0);
        assert!(worst <= 0.01, "scale {scale}: {worst} mm");
    }
}

#[test]
fn threaded_hole_draws_thread_line() {
    // M6x1 tapped into a 5 mm hole, seen from the top at 2:1. ISO 6410: for an internal thread the
    // thin three-quarter arc lies on the major diameter (the hole edge, thick, is the minor one).
    let mut cad = fixtures::plate_with_holes();
    let (_d, _v, sc) = place(&mut cad, "top", "2:1", json!({}));
    let arcs: Vec<(f64, f64)> = paths(&sc, Layer::Thread)
        .iter()
        .flat_map(|segs| segs.iter())
        .filter_map(|s| match *s {
            Seg::Arc { r, a0, a1, .. } => Some((r, a1 - a0)),
            _ => None,
        })
        .collect();
    assert_eq!(arcs.len(), 1, "one thread arc: {arcs:?}");
    assert!((arcs[0].0 - 3.0 * 2.0).abs() < 1e-6, "radius {}", arcs[0].0);
    assert!((arcs[0].1 - 270.0).abs() < 1e-6, "sweep {}", arcs[0].1);
    // Side view: two thin lines along the 5 mm threaded length (10 paper mm at 2:1).
    let (_d, _v, sc) = place(&mut cad, "front", "2:1", json!({"hidden": true}));
    let lines: Vec<f64> = paths(&sc, Layer::Thread).iter().map(|s| len(s)).collect();
    assert_eq!(lines.len(), 2, "two thread lines: {lines:?}");
    for l in lines {
        assert!((l - 10.0).abs() < 1e-6, "length {l}");
    }
}

fn three_views(cad: &mut Session) -> (Draw, String) {
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let r = d.call(Some(cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "scale": "1:1", "at": [100, 100]})).unwrap();
    let base = r["view"].as_str().unwrap().to_string();
    d.call(Some(cad), "view.projected", &json!({"parent": base, "at": [100, 200]})).unwrap();
    d.call(Some(cad), "view.projected", &json!({"parent": base, "at": [250, 100]})).unwrap();
    (d, sheet)
}

#[test]
fn job_reports_progress_and_finishes() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, _sheet) = three_views(&mut cad);
    fixtures::run(&mut cad, "solid.hole", json!({"position": [40.0, 15.0, 6.0], "diameter": 4.0}));
    let job = d.begin_update(&cad).unwrap();
    let t0 = std::time::Instant::now();
    let fin = loop {
        let p = job.poll();
        assert!(p.done <= p.total);
        if let Some(f) = p.finished {
            assert_eq!((p.done, p.total), (3, 3));
            break f;
        }
        assert!(t0.elapsed().as_secs() < 60, "job never finished");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let n = d.finish_update(fin.unwrap());
    assert_eq!(n, 3);
    assert!(d.cache.values().all(|c| c.rev == cad.revision));
}

#[test]
fn cancel_keeps_previous_views() {
    let mut cad = fixtures::plate_with_holes();
    let (mut d, sheet) = three_views(&mut cad);
    let rev1 = cad.revision;
    let before = d.scene(&sheet).unwrap();
    fixtures::run(&mut cad, "solid.hole", json!({"position": [40.0, 15.0, 6.0], "diameter": 4.0}));
    let job = d.begin_update(&cad).unwrap();
    job.cancel();
    let t0 = std::time::Instant::now();
    let fin = loop {
        if let Some(f) = job.poll().finished {
            break f;
        }
        assert!(t0.elapsed().as_millis() < 1000, "cancel took over 1 s");
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert_eq!(fin.err().map(|e| e.code).as_deref(), Some("cancelled"));
    assert!(d.cache.values().all(|c| c.rev == rev1));
    assert_eq!(d.scene(&sheet).unwrap(), before);
}

/// Times the HandKit palm drawing (base, two projected and iso) through the background job.
/// Run with `VIAFORM_HAND=<design.solidcraft> cargo test --release -p viaform-drawing --test
/// hidden_lines handkit_palm -- --ignored --nocapture`.
#[test]
#[ignore]
fn handkit_palm_update_time() {
    let Ok(path) = std::env::var("VIAFORM_HAND") else { return };
    let mut cad = Session::default();
    fixtures::run(&mut cad, "doc.open", json!({"path": path}));
    let st = cad.world_state().unwrap();
    let names: Vec<String> = st.bodies.iter().map(|b| b.name.clone()).collect();
    println!("bodies: {names:?}");
    let palm = names.iter().find(|n| n.to_lowercase().contains("palm")).cloned().unwrap_or_else(|| names[0].clone());
    let mut d = Draw::new();
    let sheet = d.doc.sheets[0].id.clone();
    let t0 = std::time::Instant::now();
    let r = d.call(Some(&mut cad), "view.base", &json!({"sheet": sheet, "bodies": [palm], "orientation": "front", "scale": "1:1", "at": [120, 190], "style": {"hidden": true}})).unwrap();
    let base = r["view"].as_str().unwrap().to_string();
    d.call(Some(&mut cad), "view.projected", &json!({"parent": base, "at": [120, 80]})).unwrap();
    d.call(Some(&mut cad), "view.projected", &json!({"parent": base, "at": [280, 190]})).unwrap();
    d.call(Some(&mut cad), "view.projected", &json!({"parent": base, "at": [300, 80]})).unwrap();
    println!("placing 4 views (synchronous, first prepare included): {:.2} s", t0.elapsed().as_secs_f64());
    // Force every view stale and time one background update with a fresh prepare.
    d.cache.clear();
    d.prep = None;
    let t1 = std::time::Instant::now();
    let job = d.begin_update(&cad).unwrap();
    let fin = loop {
        if let Some(f) = job.poll().finished {
            break f;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let n = d.finish_update(fin.unwrap());
    println!("palm update of {n} views in the background: {:.2} s", t1.elapsed().as_secs_f64());
}
