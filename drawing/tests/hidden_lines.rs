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
