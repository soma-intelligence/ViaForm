//! E1: scan import, sphere scale, rigid ICP, deviation map. Design criterion: a mesh moved by
//! 0.30 mm and noisy, deviation found within 0.02 mm, scale within 0.05 %.

mod common;

use common::*;
use serde_json::json;
use viaform_inspect::geom::{Rigid, V3, rotation_from_vector};
use viaform_inspect::{Session, artifact, deviation, io, synth};

fn posed() -> Rigid {
    Rigid {
        r: rotation_from_vector([0.01, -0.008, 0.06]),
        t: [14.0, -9.0, 0.3],
    }
}

fn write_cloud(dir: &std::path::Path, name: &str, pts: &[V3]) -> String {
    let p = dir.join(name);
    std::fs::write(&p, io::write_ply(pts, None, &[])).unwrap();
    p.to_str().unwrap().to_string()
}

#[test]
fn moved_face_found_within_two_hundredths_and_scale_within_005_percent() {
    let dir = tmp("e1-face");
    let design = artifact::generate(artifact::Size::M).mesh.refined(4.0, 2);
    let scan_scale = 1.004;
    let spec = synth::SynthSpec {
        seed: 21,
        points: 45_000,
        noise_mm: 0.03,
        offsets: vec![("top".into(), 0.30)],
        pose: posed(),
        scan_scale,
        sphere_centers: synth::equilateral_spheres([14.0, -9.0, 0.0], 150.0, 12.7),
        ..synth::SynthSpec::default()
    };
    let path = write_cloud(&dir, "scan.ply", &synth::scan(&design, &spec));
    let mut s = Session::new();
    call(&mut s, "inspect.check.new", json!({"part": "witness", "revision": "r1", "part_mesh": {
        "vertices": design.vertices, "triangles": design.triangles, "regions": design.regions}}));
    let imp = call(&mut s, "inspect.scan.import", json!({"check_id": "check-1", "path": path, "source": "photo_full", "units": "mm"}));
    assert_eq!(imp["kind"], "cloud");
    let sc = call(&mut s, "inspect.scale.solve", json!({"check_id": "check-1", "sphere_diameter_mm": 12.7, "sphere_spacing_mm": 150.0}));
    let factor = sc["factor"].as_f64().unwrap();
    // Triangle side of the synthetic mat is exactly 150 mm.
    assert!((factor * scan_scale - 1.0).abs() < 5e-4, "scale off by {:.4} %", (factor * scan_scale - 1.0) * 100.0);
    assert_eq!(sc["accepted"], true, "{}", sc["problems"]);
    let al = call(&mut s, "inspect.align", json!({"check_id": "check-1", "method": "datums", "datums": ["bottom", "y-", "x-"]}));
    assert_eq!(al["allow_scale"], false);
    assert_eq!(al["converged"], true);
    call(&mut s, "inspect.deviation", json!({"check_id": "check-1", "patch_mm": 1.5}));
    let check = s.check("check-1").unwrap();
    let d = check.deviation.as_ref().unwrap();
    let mean_on = |region: &str| deviation::region_mean(&check.model, &d.per_vertex, &check.model.region_interior_vertices(region)).unwrap().0;
    let top = mean_on("top");
    let bottom = mean_on("bottom");
    assert!((top - 0.30).abs() < 0.02, "top face reads {top:.4} mm, moved 0.30 mm");
    assert!(bottom.abs() < 0.02, "datum A reads {bottom:.4} mm");
    assert!(mean_on("tower_top").abs() < 0.02);
    assert!(d.stats.coverage > 0.95);
    let worst = d.worst.as_ref().unwrap();
    assert!(worst.deviation_mm > 0.2);
}

#[test]
fn rigidly_moved_scan_comes_back_and_reads_zero() {
    let dir = tmp("e1-rigid");
    let design = artifact::generate(artifact::Size::M).mesh;
    // Moved by 0.30 mm (and a little rotation), noisy, given in metres with Y up as ScanKit writes.
    let shift = Rigid {
        r: rotation_from_vector([0.0, 0.0, 0.002]),
        t: [0.30, 0.0, 0.0],
    };
    let spec = synth::SynthSpec {
        seed: 5,
        points: 30_000,
        noise_mm: 0.03,
        pose: shift,
        ..synth::SynthSpec::default()
    };
    let pts: Vec<V3> = synth::scan(&design, &spec)
        .into_iter()
        .map(|p| [p[0] / 1000.0, p[2] / 1000.0, -p[1] / 1000.0])
        .collect();
    let path = write_cloud(&dir, "scan_m_yup.ply", &pts);
    let mut s = Session::new();
    call(&mut s, "compensate.artifact.generate", json!({"size": "m"}));
    call(&mut s, "inspect.check.new", json!({"part": "witness-m", "revision": "r1"}));
    let imp = call(&mut s, "inspect.scan.import", json!({"check_id": "check-1", "path": path, "source": "external", "units": "m", "up_axis": "y"}));
    let size = imp["bbox_mm"]["size"].as_array().unwrap();
    assert!((size[0].as_f64().unwrap() - 100.0).abs() < 0.5, "converted to mm, Z up: {size:?}");
    let al = call(&mut s, "inspect.align", json!({"check_id": "check-1", "method": "best_fit"}));
    let t = s.check("check-1").unwrap().align.as_ref().unwrap().transform;
    // The alignment undoes the move: check it on the part's far corner.
    let corner = [50.0, 8.3, 4.0];
    let back = t.apply(shift.apply(corner));
    assert!(viaform_inspect::geom::dist(back, corner) < 0.02, "corner off by {:?}", viaform_inspect::geom::sub(back, corner));
    assert!(al["rms_mm"].as_f64().unwrap() < 0.04);
    let dv = call(&mut s, "inspect.deviation", json!({"check_id": "check-1"}));
    assert!(dv["stats"]["mean_mm"].as_f64().unwrap().abs() < 0.02);
    assert!(dv["stats"]["rms_mm"].as_f64().unwrap() < 0.03);
}

#[test]
fn scan_mesh_shrinkage_map_and_rejections() {
    let dir = tmp("e1-mesh");
    let design = artifact::generate(artifact::Size::S).mesh;
    // A whole-part uniform growth of 0.2 mm along the normals, given as a mesh (STL).
    let made = deviation::offset_along_normals(&design.refined(3.0, 2), |_| 0.2);
    let pose = posed();
    let path = dir.join("scan.stl");
    std::fs::write(&path, io::write_stl(&made.transformed(|p| pose.apply(p)))).unwrap();
    let mut s = Session::new();
    let part = dir.join("part.obj");
    std::fs::write(&part, io::write_obj(&design)).unwrap();
    call(&mut s, "inspect.check.new", json!({"part": "witness-s", "revision": "r1", "part_path": part.to_str().unwrap()}));
    let imp = call(&mut s, "inspect.scan.import", json!({"check_id": "check-1", "path": path.to_str().unwrap(), "source": "external"}));
    assert_eq!(imp["kind"], "mesh");
    // A scaled alignment is refused by the schema and by the command.
    let e = s.call("inspect.align", &json!({"check_id": "check-1", "allow_scale": true})).unwrap_err();
    assert_eq!(e.code, "bad_params");
    assert!(s.call("inspect.align", &json!({"check_id": "check-1", "method": "markers"})).is_err());
    call(&mut s, "inspect.align", json!({"check_id": "check-1", "method": "datums", "datums": ["bottom", "y-", "x-"]}));
    let dv = call(&mut s, "inspect.deviation", json!({"check_id": "check-1", "patch_mm": 0.0}));
    let check = s.check("check-1").unwrap();
    let d = check.deviation.as_ref().unwrap();
    // Datums fix the bottom, the y- and x- faces at their grown position: the top reads twice the growth.
    let top = deviation::region_mean(&check.model, &d.per_vertex, &check.model.region_interior_vertices("top")).unwrap().0;
    assert!((top - 0.4).abs() < 0.03, "top {top:.3}");
    assert!(dv["histogram"]["counts"].as_array().unwrap().len() > 1);
    // usdz is not read yet.
    let e = s
        .call("inspect.scan.import", &json!({"check_id": "check-1", "path": "x.usdz", "format": "usdz", "source": "photo_full"}))
        .unwrap_err();
    assert_eq!(e.code, "unsupported");
}

#[test]
fn a_moved_sphere_rejects_the_capture() {
    let dir = tmp("e1-reject");
    let design = artifact::generate(artifact::Size::S).mesh;
    let mut centers = synth::equilateral_spheres([0.0, 0.0, 0.0], 150.0, 12.7);
    centers[2][0] += 0.6; // a ball rolled 0.6 mm
    let spec = synth::SynthSpec {
        seed: 9,
        points: 15_000,
        sphere_centers: centers,
        ..synth::SynthSpec::default()
    };
    let path = write_cloud(&dir, "scan.ply", &synth::scan(&design, &spec));
    let mut s = Session::new();
    call(&mut s, "compensate.artifact.generate", json!({"size": "s"}));
    call(&mut s, "inspect.check.new", json!({"part": "witness-s", "revision": "r1"}));
    call(&mut s, "inspect.scan.import", json!({"check_id": "check-1", "path": path, "source": "photo_full"}));
    let sc = call(&mut s, "inspect.scale.solve", json!({"check_id": "check-1", "sphere_diameter_mm": 12.7, "sphere_spacing_mm": 150.0}));
    assert_eq!(sc["accepted"], false);
    assert!(!sc["problems"].as_array().unwrap().is_empty());
    // A wrong diameter finds no sphere, or fake ones on the part that the checks reject.
    let r = s.call("inspect.scale.solve", &json!({"check_id": "check-1", "sphere_diameter_mm": 25.4}));
    assert!(r.is_err() || r.as_ref().unwrap()["accepted"] == false);
}
