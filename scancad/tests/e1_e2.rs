//! E1 (package, insert) and E2 (scale, align, section sketch).

mod common;

use common::{angle_deg, scan_of, tmp};
use viaform_measure::{MeasureRecord, Measurement, ScaleSource, Unit};
use viaform_scancad::geom::Xform;
use viaform_scancad::io::{self, MeshFormat};
use viaform_scancad::package::{self, FrameMode, ScanDoc};
use viaform_scancad::ransac::{Kind, Options};
use viaform_scancad::scan::{self, AlignTarget, InsertOptions, ScaleTarget};
use viaform_scancad::section::{self, Curve, PlaneFrame};
use viaform_scancad::{V3, synth};

fn part() -> viaform_scancad::Mesh {
    synth::plate_with_hole(80.0, 50.0, 10.0, 30.0, 25.0, 8.0, 160, 14, 8)
}

/// A ScanKit-like package: metres, Y up.
fn write_scankit_package(name: &str, mesh_mm: &viaform_scancad::Mesh, fmt: MeshFormat) -> std::path::PathBuf {
    let dir = tmp(name).join("part.vfscan");
    let mut m = mesh_mm.clone();
    m.transform(&Xform::from_frame(V3::X, V3::Z, -V3::Y, V3::ZERO).after(&Xform::scale(0.001)));
    let bytes = match fmt {
        MeshFormat::Ply => io::write_ply(&m),
        MeshFormat::Glb => io::write_glb(&m),
        MeshFormat::Obj => unreachable!(),
    };
    let mut rec = scan::import_record(&dir.join("mesh.ply"), &bytes, fmt, Unit::Metre, &m).unwrap();
    let mut doc = ScanDoc::new("", FrameMode::Gravity);
    package::write_package(&dir, &mut rec, &bytes, fmt, Some(&mut doc), None, &[]).unwrap();
    dir
}

#[test]
fn package_round_trip_and_insert() {
    for fmt in [MeshFormat::Ply, MeshFormat::Glb] {
        let dir = write_scankit_package(&format!("pkg-{}", fmt.extension()), &part(), fmt);
        // scan.json is a valid viaform.measure/1 scan record.
        let text = std::fs::read_to_string(dir.join("scan.json")).unwrap();
        let rec = MeasureRecord::from_json_validated(&text).unwrap();
        assert_eq!(rec.kind(), "scan");
        let pkg = package::read_package(&dir).unwrap();
        assert!(pkg.warnings.is_empty(), "{:?}", pkg.warnings);
        assert_eq!(pkg.doc.as_ref().unwrap().measure, rec.fingerprint());
        let s = scan::insert(&dir, "s", &InsertOptions::default()).unwrap();
        let r = s.reference();
        assert_eq!(r.units, "mm");
        // Gravity frame from cad.json: back to Z up mm, bbox within 0.01 mm.
        for (got, want) in r.bbox_mm.iter().zip([80.0, 50.0, 10.0]) {
            assert!((got - want).abs() < 0.01, "{:?}", r.bbox_mm);
        }
        assert!(!r.scale_verified);
        assert!(r.sigma_mm < 0.01, "sigma {}", r.sigma_mm);
    }
}

#[test]
fn tampered_mesh_is_refused() {
    let dir = write_scankit_package("tamper", &part(), MeshFormat::Ply);
    let mut b = std::fs::read(dir.join("mesh.ply")).unwrap();
    let n = b.len();
    b[n - 1] ^= 1;
    std::fs::write(dir.join("mesh.ply"), b).unwrap();
    let e = package::read_package(&dir).unwrap_err();
    assert!(e.contains("sha256"), "{e}");
}

#[test]
fn bare_files_insert_with_units() {
    let d = tmp("bare");
    let mut m = part();
    m.transform(&Xform::scale(0.1)); // cm
    let obj: String = m.positions.iter().map(|p| format!("v {} {} {}\n", p.x, p.y, p.z)).collect::<String>()
        + &m.triangles.iter().map(|t| format!("f {} {} {}\n", t[0] + 1, t[1] + 1, t[2] + 1)).collect::<String>();
    std::fs::write(d.join("part.obj"), obj).unwrap();
    let s = scan::insert(&d.join("part.obj"), "s", &InsertOptions { units: Some(Unit::Centimetre), ..Default::default() }).unwrap();
    assert!((s.reference().bbox_mm[0] - 80.0).abs() < 1e-6);
    assert!(s.record.validate().is_ok());
    assert!(scan::insert(&d.join("missing.stl"), "s", &InsertOptions::default()).is_err());
}

#[test]
fn length_parsing() {
    assert_eq!(scan::parse_length("42.30 mm").unwrap(), 42.3);
    assert!((scan::parse_length("1 in").unwrap() - 25.4).abs() < 1e-12);
    assert!((scan::parse_length("4.23cm").unwrap() - 42.3).abs() < 1e-9);
    assert_eq!(scan::parse_length("12").unwrap(), 12.0);
    assert!(scan::parse_length("12 Hz").is_err());
}

#[test]
fn scale_from_plane_pair_then_second_length_in_budget() {
    let mut m = part();
    synth::add_noise(&mut m, 0.03, 21);
    m.transform(&Xform::scale(1.02)); // 2 % scale error
    let mut s = scan_of(&m, "scale");
    scan::segment(&mut s, Options::default()).unwrap();
    let prims = s.segmentation.as_ref().unwrap().fit.primitives.clone();
    let ends: Vec<_> = prims.iter().filter(|p| p.kind == Kind::Plane && angle_deg(p.axis, V3::X) < 1.0).collect();
    assert_eq!(ends.len(), 2);
    let r = scan::scale(&mut s, &ScaleTarget::PlanePair(ends[0].id, ends[1].id), 80.0, 0.01, ScaleSource::Caliper, None).unwrap();
    assert!((r.factor - 1.0 / 1.02).abs() < 2e-4, "factor {}", r.factor);
    assert!((r.after_mm - 80.0).abs() < 1e-9);
    // Uncertainty: u(f)/f = sqrt((u_ref/ref)^2 + (u_scan/scan)^2).
    let want = ((0.01f64 / 80.0).powi(2) + (r.before_u_mm / r.before_mm).powi(2)).sqrt();
    assert!((r.relative_u - want).abs() < 1e-15);
    assert!(r.factor_u > 0.0 && r.u_per_100mm > 100.0 * r.relative_u);
    // A second length, the hole diameter, now lands within 0.05 mm.
    let hole = s.segmentation.as_ref().unwrap().fit.primitives.iter().find(|p| p.kind == Kind::Cylinder).unwrap().clone();
    assert!((2.0 * hole.radius - 16.0).abs() < 0.05, "diameter {}", 2.0 * hole.radius);
    // Recorded in the measure record, which still validates.
    let Measurement::Scan(c) = &s.record.measurement else { panic!() };
    assert_eq!(c.scale_references.len(), 1);
    assert!((c.scale_factor.unwrap() - r.factor).abs() < 1e-12);
    assert!(s.record.validate().is_ok(), "{:?}", s.record.validate());
    assert!(s.reference().scale_verified);
    // Two points work too.
    let r2 = scan::scale(&mut s, &ScaleTarget::Points(V3::ZERO, V3::new(10.0, 0.0, 0.0)), 10.0, 0.01, ScaleSource::Probe, None).unwrap();
    assert!((r2.factor - 1.0).abs() < 1e-12);
}

#[test]
fn align_floor_face_planes_principal() {
    let mut m = part();
    synth::add_noise(&mut m, 0.02, 4);
    let tilt = Xform::from_frame(
        V3::new(0.8, 0.6, 0.0),
        V3::new(-0.6 * 0.96, 0.8 * 0.96, 0.28),
        V3::new(0.6 * 0.28, -0.8 * 0.28, 0.96),
        V3::new(5.0, -7.0, 3.0),
    );
    m.transform(&tilt);
    let mut s = scan_of(&m, "align");
    scan::segment(&mut s, Options::default()).unwrap();
    let r = scan::align(&mut s, &AlignTarget::Floor { up: None }).unwrap();
    assert!(r.rms_mm < 0.05);
    let b = s.bounds();
    // Resting on Z = 0, part above, long side along X.
    assert!(b.min.z.abs() < 0.1 && (b.max.z - 10.0).abs() < 0.1, "{b:?}");
    assert!((b.size().x - 80.0).abs() < 0.2 && (b.size().y - 50.0).abs() < 0.2, "{b:?}");
    let top = s.segmentation.as_ref().unwrap().fit.primitives.iter()
        .filter(|p| p.kind == Kind::Plane)
        .max_by(|a, b| a.origin.z.partial_cmp(&b.origin.z).unwrap()).unwrap().clone();
    assert!(angle_deg(top.axis, V3::Z) < 0.5);
    // Datums: bottom, then the two end faces. Origin at their common corner.
    let prims = s.segmentation.as_ref().unwrap().fit.primitives.clone();
    let bottom = prims.iter().find(|p| p.kind == Kind::Plane && p.axis.z < -0.99).unwrap().id;
    let xmin = prims.iter().filter(|p| p.kind == Kind::Plane && p.axis.x < -0.99).map(|p| p.id).next().unwrap();
    let ymin = prims.iter().filter(|p| p.kind == Kind::Plane && p.axis.y < -0.99).map(|p| p.id).next().unwrap();
    scan::align(&mut s, &AlignTarget::Planes(vec![bottom, xmin, ymin])).unwrap();
    let b = s.bounds();
    assert!(b.min.x.abs() < 0.1 && b.min.y.abs() < 0.1 && b.min.z.abs() < 0.1, "{b:?}");
    // The record keeps one orthonormal alignment and still validates.
    assert!(s.record.validate().is_ok(), "{:?}", s.record.validate());
    // Face mode: the top face down.
    let top = s.segmentation.as_ref().unwrap().fit.primitives.iter()
        .find(|p| p.kind == Kind::Plane && p.axis.z > 0.99).unwrap().id;
    scan::align(&mut s, &AlignTarget::Face { id: top, down: true }).unwrap();
    assert!(s.bounds().min.z.abs() < 0.1 && (s.bounds().max.z - 10.0).abs() < 0.1);
    // Principal axes: X along the longest spread.
    scan::align(&mut s, &AlignTarget::Principal).unwrap();
    let sz = s.bounds().size();
    assert!(sz.x > sz.y && sz.y > sz.z, "{sz:?}");
}

#[test]
fn section_closes_with_lines_and_circle() {
    let mut m = part();
    synth::add_noise(&mut m, 0.03, 8);
    let s = scan_of(&m, "section");
    let tol = (6.0 * s.sigma_mm).max(0.05);
    let sec = section::section(&s.mesh, &PlaneFrame::named("XY", 5.0).unwrap(), tol);
    assert!(sec.closed, "{sec:#?}");
    assert_eq!(sec.profiles.len(), 2);
    let mut lines = 0;
    let mut circles = Vec::new();
    for p in &sec.profiles {
        assert!(p.closed);
        for c in &p.curves {
            match c {
                Curve::Line { .. } => lines += 1,
                Curve::Circle { center, radius } => circles.push((*center, *radius)),
                Curve::Arc { .. } => panic!("unexpected arc in {:?}", p.curves),
            }
        }
        // Consecutive curves share their end points exactly.
        for w in p.curves.windows(2) {
            assert_eq!(w[0].end(), w[1].start());
        }
    }
    assert_eq!(lines, 4);
    assert_eq!(circles.len(), 1);
    let (c, r) = circles[0];
    assert!((r - 8.0).abs() < 0.05 && (c[0] - 30.0).abs() < 0.05 && (c[1] - 25.0).abs() < 0.05, "{c:?} {r}");
    // Corners where the fitted lines meet.
    let outer = sec.profiles.iter().find(|p| p.curves.len() == 4).unwrap();
    for corner in [[0.0, 0.0], [80.0, 0.0], [80.0, 50.0], [0.0, 50.0]] {
        let d = outer.curves.iter().map(|c| ((c.start()[0] - corner[0]).powi(2) + (c.start()[1] - corner[1]).powi(2)).sqrt()).fold(f64::INFINITY, f64::min);
        assert!(d < 0.1, "corner {corner:?} off by {d}");
    }
    assert!(sec.max_mm <= tol);
}

#[test]
fn slanted_section_with_rounded_profile() {
    // A boss cut along its axis gives a rectangle; across it, a circle.
    let m = synth::boss(0.0, 0.0, 0.0, 12.0, 30.0, 180, 20);
    let across = section::section(&m, &PlaneFrame::from_normal(V3::new(0.0, 0.0, 15.0), V3::Z), 0.05);
    assert!(matches!(across.profiles[0].curves.as_slice(), [Curve::Circle { radius, .. }] if (radius - 12.0).abs() < 0.01));
    let along = section::section(&m, &PlaneFrame::named("XZ", 0.0).unwrap(), 0.05);
    // Side walls and top cap cut, open at the bottom (the boss has no bottom cap).
    assert!(!along.profiles.is_empty());
    assert!(along.profiles.iter().all(|p| !p.closed));
}

#[test]
fn sigma_estimate_tracks_noise() {
    for sigma in [0.0, 0.02, 0.05, 0.1] {
        let mut m = part();
        if sigma > 0.0 {
            synth::add_noise(&mut m, sigma, 13);
        }
        let mut mm = m.clone();
        mm.compute_normals();
        let est = scan::estimate_sigma(&mm);
        eprintln!("sigma {sigma} estimated {est}");
        assert!((est - sigma).abs() < 0.3 * sigma + 0.005, "sigma {sigma} estimated {est}");
    }
}
