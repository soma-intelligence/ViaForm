//! E0: witness part, caliper readings, `scale_holes` fit, compensation in numbers, in a mesh and
//! in a 3MF. Design criterion: before about 0.5 mm on the 100 mm length, after under 0.1 mm on the
//! length and on the 3 to 10 mm holes.

mod common;

use common::*;
use serde_json::json;
use viaform_inspect::fit::{self, CaptureU, Criterion, FeatureKind};
use viaform_inspect::geom::{Rng, V3};
use viaform_inspect::mesh::Mesh;
use viaform_inspect::profile::{self, Compensation, DimKind};
use viaform_inspect::{Session, artifact, threemf};

/// Witness printed by the true printer, measured twice per dimension with a 0.01 mm caliper.
fn measured_witness(s: &mut Session, seed: u64) -> Vec<(String, DimKind, f64)> {
    new_profile(s);
    let w = call(s, "compensate.artifact.generate", json!({"profile_id": "a1-petg", "size": "m"}));
    call(s, "inspect.check.new", json!({"part": "witness-m", "revision": "w1", "profile_id": "a1-petg", "check_id": "w1"}));
    let truth = a1_petg_truth();
    let mut rng = Rng::new(seed);
    let mut dims = Vec::new();
    for e in w["characteristics"].as_array().unwrap() {
        let id = e["id"].as_str().unwrap().to_string();
        let nominal = e["nominal_mm"].as_f64().unwrap();
        let kind = match e["axis"].as_str().unwrap() {
            "x" => DimKind::Length(0),
            "y" => DimKind::Length(1),
            "z" => DimKind::Length(2),
            _ => DimKind::Hole,
        };
        for _ in 0..2 {
            let reading = truth.predict(kind, nominal) + 0.01 * rng.normal();
            call(
                s,
                "inspect.measure.add",
                json!({"check_id": "w1", "characteristic": id, "value_mm": (reading * 100.0).round() / 100.0,
                       "uncertainty_mm": 0.012, "instrument": caliper()}),
            );
        }
        dims.push((id, kind, nominal));
    }
    dims
}

#[test]
fn scale_holes_brings_the_witness_under_a_tenth() {
    let mut s = Session::new();
    let dims = measured_witness(&mut s, 7);
    let out = call(&mut s, "compensate.profile.fit", json!({"profile_id": "a1-petg", "model": "scale_holes", "checks": ["w1"]}));
    assert_eq!(out["profile_version"], 1);
    let comp: Compensation = serde_json::from_value(out["compensation"].clone()).unwrap();
    let truth = a1_petg_truth();
    for (id, kind, nominal) in &dims {
        let before = (truth.predict(*kind, *nominal) - nominal).abs();
        let after = (truth.predict(*kind, comp.compensate(*kind, *nominal)) - nominal).abs();
        assert!(after < 0.1, "{id}: after {after:.3} mm");
        if id == "LX" {
            assert!(before > 0.3, "LX before {before:.3} mm (expected near 0.5)");
            assert!(after < 0.05, "LX after {after:.3} mm");
        }
        if *kind == DimKind::Hole {
            assert!(before > 0.2 && after < before / 4.0, "{id}: {before:.3} -> {after:.3}");
        }
    }
    assert!(out["expected_error_after_mm"].as_f64().unwrap() < 0.05);
    // A second fit bumps the version the Make manifest cites.
    let again = call(&mut s, "compensate.profile.fit", json!({"profile_id": "a1-petg", "checks": ["w1"]}));
    assert_eq!(again["profile_version"], 2);
    // `field` is step E5.
    let e = s.call("compensate.profile.fit", &json!({"profile_id": "a1-petg", "model": "field", "checks": ["w1"]})).unwrap_err();
    assert_eq!(e.code, "unsupported");
}

fn plate_length(m: &Mesh) -> f64 {
    let xs = |r: &str| -> Vec<f64> { m.regions[r].iter().flat_map(|&t| m.tri(t as usize).map(|p| p[0])).collect() };
    let lo = xs("x-").iter().sum::<f64>() / xs("x-").len() as f64;
    let hi = xs("x+").iter().sum::<f64>() / xs("x+").len() as f64;
    hi - lo
}

fn hole_diameter(m: &Mesh, region: &str) -> f64 {
    let pts: Vec<V3> = m.regions[region]
        .iter()
        .flat_map(|&t| {
            let [a, b, c] = m.tri(t as usize);
            // Face centres and corners: points on the polygonal wall.
            [a, b, c, [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0]]
        })
        .collect();
    let cap = CaptureU { surface_mm: 0.0, scale_rel: 0.0 };
    fit::fit(FeatureKind::Cylinder, &pts, Criterion::LeastSquares, Some([0.0, 0.0, 1.0]), cap)
        .unwrap()
        .size_mm
        .unwrap()
}

#[test]
fn precompensated_mesh_prints_at_size() {
    let mut s = Session::new();
    measured_witness(&mut s, 11);
    let out = call(&mut s, "compensate.profile.fit", json!({"profile_id": "a1-petg", "checks": ["w1"]}));
    let comp: Compensation = serde_json::from_value(out["compensation"].clone()).unwrap();
    let truth = a1_petg_truth();
    let design = artifact::generate(artifact::Size::M).mesh;
    let raw = profile::simulate_print(&design, &truth);
    let fixed = profile::simulate_print(&profile::compensate_mesh(&design, &comp), &truth);
    let l0 = plate_length(&design);
    let (before, after) = ((plate_length(&raw) - l0).abs(), (plate_length(&fixed) - l0).abs());
    assert!(before > 0.3 && after < 0.1, "length {before:.3} -> {after:.3}");
    for d in ["3", "5", "8", "10"] {
        let region = format!("hole_d{d}");
        let nominal = hole_diameter(&design, &region);
        let b = (hole_diameter(&raw, &region) - nominal).abs();
        let a = (hole_diameter(&fixed, &region) - nominal).abs();
        assert!(b > 0.2 && a < 0.1, "hole {d}: {b:.3} -> {a:.3}");
    }
    // The tower is an outer contour, not a hole, though the plate is beside it.
    let tw = |m: &Mesh| {
        let b = viaform_inspect::mesh::Aabb::of(&m.regions["tower_x+"].iter().flat_map(|&t| m.tri(t as usize)).collect::<Vec<_>>());
        b.max[0]
    };
    assert!(tw(&profile::grow_xy(&design, 0.1, -0.1)) > tw(&design));
}

#[test]
fn apply_writes_a_3mf_with_settings_or_a_compensated_mesh() {
    let dir = tmp("apply");
    let mut s = Session::new();
    measured_witness(&mut s, 3);
    call(&mut s, "compensate.profile.fit", json!({"profile_id": "a1-petg", "checks": ["w1"]}));
    let preview = call(&mut s, "compensate.preview", json!({"profile_id": "a1-petg", "part": "witness-m"}));
    assert!(preview["predicted_without_compensation_mm"]["max_abs"].as_f64().unwrap() > 0.2);
    let p1 = dir.join("slicer.3mf");
    let out = call(&mut s, "compensate.apply", json!({"profile_id": "a1-petg", "part": "witness-m", "make_item": p1.to_str().unwrap(), "target": "slicer_params"}));
    assert_eq!(out["profile_version"], 1);
    let parts = threemf::unzip_stored(&std::fs::read(&p1).unwrap()).unwrap();
    let get = |n: &str| String::from_utf8(parts.iter().find(|(k, _)| k == n).unwrap().1.clone()).unwrap();
    let model = get("3D/3dmodel.model");
    assert!(model.contains("<metadata name=\"viaform:profile_id\">a1-petg</metadata>"));
    assert!(model.contains("<metadata name=\"viaform:profile_version\">1</metadata>"));
    assert!(model.contains("transform=\"1.00"), "the build item carries the per-axis scale");
    let settings: serde_json::Value = serde_json::from_str(&get("Metadata/project_settings.config")).unwrap();
    let hole: f64 = settings["xy_hole_compensation"].as_str().unwrap().parse().unwrap();
    assert!(hole > 0.05, "holes enlarged: {hole}");
    assert!(get("Metadata/Slic3r_PE.config").contains("xy_size_compensation"));

    let p2 = dir.join("mesh.3mf");
    call(&mut s, "compensate.apply", json!({"profile_id": "a1-petg", "part": "witness-m", "make_item": p2.to_str().unwrap(), "target": "mesh"}));
    let parts = threemf::unzip_stored(&std::fs::read(&p2).unwrap()).unwrap();
    let model = String::from_utf8(parts.iter().find(|(k, _)| k == "3D/3dmodel.model").unwrap().1.clone()).unwrap();
    assert!(model.contains("transform=\"1 0 0 0 1 0 0 0 1 0 0 0\""));
    assert!(model.contains("<metadata name=\"viaform:compensation_target\">mesh</metadata>"));
}
