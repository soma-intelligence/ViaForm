//! Port of SomaScan `Tests/ScanCoreTests/ParametricTests.swift` (in mm), plus the E3 criteria:
//! normals within 0.5 degree on noisy synthetic data, right radii, stable region ids.

mod common;

use common::{angle_deg, scan_of};
use viaform_scancad::V3;
use viaform_scancad::ransac::{self, Kind, Options};
use viaform_scancad::scan;
use viaform_scancad::synth;

/// `testFindsPlaneCylinderAndSphere`: a 400 x 300 mm table top, a cylinder (r 50, h 200) and a
/// sphere (r 80), with +/- 0.8 mm noise.
#[test]
fn finds_plane_cylinder_and_sphere() {
    let pts = synth::parametric_scene(42);
    let model = ransac::fit(&pts, &Options::default()).unwrap();
    let plane = model.primitives.iter().find(|p| p.kind == Kind::Plane).expect("a plane");
    // Swift: abs(axis.y) == 1 within 0.01. Here: within 0.5 degree.
    assert!((plane.axis.y.abs() - 1.0).abs() < 0.01);
    assert!(angle_deg(plane.axis, V3::Y) < 0.5, "plane normal off by {} deg", angle_deg(plane.axis, V3::Y));
    let rect = plane.rectangle.expect("the table top is a rectangle");
    assert!((rect[0].max(rect[1]) - 400.0).abs() < 20.0, "{rect:?}");
    assert!((rect[0].min(rect[1]) - 300.0).abs() < 20.0, "{rect:?}");
    let cyl = model.primitives.iter().find(|p| p.kind == Kind::Cylinder).expect("a cylinder");
    assert!((cyl.radius - 50.0).abs() < 2.0);
    assert!((cyl.height - 200.0).abs() < 10.0);
    assert!((cyl.axis.y.abs() - 1.0).abs() < 0.02);
    // Tighter than the Swift test: axis within 0.5 degree, radius within 0.25 mm.
    assert!(angle_deg(cyl.axis, V3::Y) < 0.5, "cylinder axis off by {} deg", angle_deg(cyl.axis, V3::Y));
    assert!((cyl.radius - 50.0).abs() < 0.25, "cylinder radius {}", cyl.radius);
    let sph = model.primitives.iter().find(|p| p.kind == Kind::Sphere).expect("a sphere");
    assert!((sph.radius - 80.0).abs() < 2.0);
    assert!((sph.radius - 80.0).abs() < 0.25, "sphere radius {}", sph.radius);
    assert!(sph.origin.dist(V3::new(-500.0, 900.0, 100.0)) < 0.5);
    assert!(model.coverage > 0.9, "coverage {}", model.coverage);
}

#[test]
fn same_seed_same_shapes() {
    let pts = synth::parametric_scene(7);
    let a = ransac::fit(&pts, &Options::default()).unwrap();
    let b = ransac::fit(&pts, &Options::default()).unwrap();
    assert_eq!(a.primitives, b.primitives);
    assert_eq!(a.inliers, b.inliers);
}

#[test]
fn kinds_can_be_restricted() {
    let pts = synth::parametric_scene(3);
    let opt = Options { kinds: vec![Kind::Plane], ..Options::default() };
    let m = ransac::fit(&pts, &opt).unwrap();
    assert!(m.primitives.iter().all(|p| p.kind == Kind::Plane));
}

#[test]
fn too_few_points_is_an_error() {
    let pts = &synth::parametric_scene(1)[..20];
    assert!(ransac::fit(pts, &Options::default()).is_err());
}

/// A noisy triangle mesh (sigma 0.05 mm on every vertex): six faces and the hole.
#[test]
fn noisy_mesh_normals_within_half_a_degree() {
    let mut m = synth::plate_with_hole(80.0, 50.0, 10.0, 30.0, 25.0, 8.0, 160, 14, 8);
    synth::add_noise(&mut m, 0.05, 5);
    let mut s = scan_of(&m, "noisy-mesh");
    let seg = scan::segment(&mut s, Options::default()).unwrap();
    let planes: Vec<_> = seg.fit.primitives.iter().filter(|p| p.kind == Kind::Plane).collect();
    assert!(planes.len() >= 6, "found {} planes", planes.len());
    for axis in [V3::X, V3::Y, V3::Z] {
        let best = planes.iter().map(|p| angle_deg(p.axis, axis)).fold(f64::INFINITY, f64::min);
        assert!(best < 0.5, "no plane within 0.5 deg of {axis:?} (best {best})");
    }
    for p in &planes {
        let a = [V3::X, V3::Y, V3::Z].iter().map(|&x| angle_deg(p.axis, x)).fold(f64::INFINITY, f64::min);
        assert!(a < 0.5, "plane {} normal off by {a} deg", p.id);
    }
    let hole = seg.fit.primitives.iter().find(|p| p.kind == Kind::Cylinder).expect("the hole");
    assert!((hole.radius - 8.0).abs() < 0.05, "hole radius {}", hole.radius);
    assert!(angle_deg(hole.axis, V3::Z) < 0.5, "hole axis off by {} deg", angle_deg(hole.axis, V3::Z));
    let c = hole.origin;
    assert!((c.x - 30.0).abs() < 0.05 && (c.y - 25.0).abs() < 0.05);
    // Regions: one per primitive and a free region 0; triangles mostly assigned.
    assert_eq!(seg.regions.len(), seg.fit.primitives.len() + 1);
    let free = seg.regions.iter().find(|r| r.id == 0).unwrap();
    let total: f64 = seg.regions.iter().map(|r| r.area_mm2).sum();
    assert!(free.area_mm2 / total < 0.05, "free area {} of {}", free.area_mm2, total);
}

#[test]
fn seed_point_picks_its_region() {
    let mut m = synth::plate_with_hole(80.0, 50.0, 10.0, 30.0, 25.0, 8.0, 160, 14, 8);
    synth::add_noise(&mut m, 0.02, 9);
    let mut s = scan_of(&m, "seed-pick");
    let seg = scan::segment(&mut s, Options::default()).unwrap();
    let r = scan::region_at(seg, V3::new(30.0 + 8.0, 25.0, 5.0)).unwrap();
    let p = seg.fit.primitives.iter().find(|p| Some(p.id) == r.primitive).unwrap();
    assert_eq!(p.kind, Kind::Cylinder);
}
