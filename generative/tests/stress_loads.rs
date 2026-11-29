//! How the stress test applies loads that stand for parts it does not model: a cord wrapped on
//! a drum (a pressure over the arc of contact), a cord bent over a plain site (the same arc,
//! its radius read from the real surface), a pin in a bore (a cosine bearing pressure), a
//! screw's preload (reacted on the clamped face, not by the part's pins), and a load that finds
//! no surface (the case fails as ill posed instead of loading one node).

use viaform_generative::solid::stress::{self, Case, Fixture, Load, Options, PrintMaterial, Setup, Target};
use viaform_generative::solid::stress_auto::{self, AutoInput, AutoParams, Fastener};
use viaform_generative::solid::{Grid, Mesh, Region, iso, voxelize};

/// A closed mesh of the points where `inside` holds, on a fine grid (vertices all over the
/// surface, so stresses can be read where they matter).
fn shape(min: [f64; 3], max: [f64; 3], h: f64, inside: impl Fn([f64; 3]) -> bool) -> Mesh {
    let grid = Grid::new(min.map(|x| x - 2.0 * h), max.map(|x| x + 2.0 * h), h);
    let density: Vec<f32> = (0..grid.elements())
        .map(|e| {
            let [i, j, k] = grid.element_ijk(e);
            let n = (0..27)
                .filter(|s| {
                    let o = [s % 3, (s / 3) % 3, s / 9];
                    let p: [f64; 3] = std::array::from_fn(|a| grid.origin[a] + grid.h * ([i, j, k][a] as f64 + (o[a] as f64 + 0.5) / 3.0));
                    inside(p)
                })
                .count();
            n as f32 / 27.0
        })
        .collect();
    iso::surface(&grid, &density, 0.5, 2)
}

fn iso_material() -> PrintMaterial {
    PrintMaterial::isotropic("test", 2000.0, 0.3, 1e-3, 500.0)
}

fn vertices(mesh: &Mesh) -> impl Iterator<Item = (usize, [f64; 3])> + '_ {
    mesh.positions.chunks(3).enumerate().map(|(i, p)| (i, [p[0] as f64, p[1] as f64, p[2] as f64]))
}

/// A cantilever 50 mm long, 6 wide (y) and 8 deep (z), ending in a drum of radius 5 about y at
/// x = 50. A cord over the drum with both legs pointing down (180 deg of wrap, 10 N each leg)
/// loads it with 20 N down through the drum's axis. The bending stress on the top face at x is
/// M c' / I with M = 20 (50 - x) and c' the depth of the voxel centres under the face.
#[test]
fn a_cord_wrapped_on_a_drum_bends_the_beam_as_beam_theory_says() {
    let mesh = shape([0.0, -3.0, -5.0], [55.0, 3.0, 5.0], 0.25, |p| {
        (p[1].abs() <= 3.0) && ((p[0] >= 0.0 && p[0] <= 50.0 && p[2].abs() <= 4.0) || ((p[0] - 50.0).powi(2) + p[2] * p[2] <= 25.0))
    });
    let h = 0.4;
    let setup = Setup::Cases {
        fixtures: vec![Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-1.0, -4.0, -6.0], max: [0.2, 4.0, 6.0] } }, fix: [true; 3], optional: false }],
        cases: vec![Case {
            name: "wrap".into(),
            loads: vec![Load::Wrap { target: Target::Arc { center: [50.0, 0.0, 0.0], axis: [0.0, 1.0, 0.0], radius: 5.0, width: 6.0, toward: [0.0, 0.0, 1.0], half_angle: 90.0 }, force: [0.0, 0.0, -20.0] }],
            ..Default::default()
        }],
    };
    let opts = Options { voxel: Some(h), exclude_layers: 2, ..Options::default() };
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &opts).unwrap();
    let c = &r.report.cases[0];
    assert!(c.ill_posed.is_none(), "{:?}", c.ill_posed);
    assert!((c.applied[2] + 20.0).abs() < 1e-6 && c.applied[0].abs() < 1e-6, "{:?}", c.applied);
    let i_area = 6.0 * 8f64.powi(3) / 12.0;
    let (mut sum, mut n) = (0.0, 0);
    for (i, p) in vertices(&mesh) {
        if (p[2] - 4.0).abs() < 0.2 && p[1].abs() < 2.0 && p[0] > 15.0 && p[0] < 35.0 {
            let expect = 20.0 * (50.0 - p[0]) * (4.0 - 0.5 * h) / i_area;
            sum += r.von_mises[0][i] as f64 / expect;
            n += 1;
        }
    }
    assert!(n > 20, "{n} vertices");
    let ratio = sum / n as f64;
    println!("wrap: FE over beam theory {ratio:.3} on {n} top-face vertices");
    assert!((ratio - 1.0).abs() < 0.10, "FE over beam theory {ratio}");
}

/// A cord bent 90 deg over a plain site (no drum in the assembly): along the top face, then
/// down past the beam's rounded end (radius 5 about y at x = 50). The site is where the two
/// straight legs meet, the corner (55, 0, 5) off the surface. The contact read from the real
/// surface is the drum's own arc: radius 5 within 10 %, centred on the drum axis, and it
/// loads the part as the explicit arc of contact does (peak within 15 %), well under the peak
/// of the old 1.5 mm patch.
#[test]
fn a_cord_bent_over_a_plain_site_loads_its_arc_of_contact_on_the_surface() {
    let mesh = shape([0.0, -3.0, -5.0], [55.0, 3.0, 5.0], 0.25, |p| {
        (p[1].abs() <= 3.0) && ((p[0] >= 0.0 && p[0] <= 50.0 && p[2].abs() <= 4.0) || ((p[0] - 50.0).powi(2) + p[2] * p[2] <= 25.0))
    });
    let h = 0.4;
    let vox = voxelize::voxelize(&mesh, h).unwrap();
    let corner = [55.0, 0.0, 5.0];
    let force = [-10.0, 0.0, -10.0];
    let (site, what) = stress_auto::site_contact(&vox, corner, &[[-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]], force, 6.0).expect("a bend gives a contact");
    println!("site: {what}");
    let Load::Wrap { target: Target::Arc { center, radius, half_angle, .. }, force: f } = &site else { panic!("not an arc: {site:?}") };
    assert!((radius - 5.0).abs() < 0.5, "radius {radius}");
    assert!(((center[0] - 50.0).powi(2) + center[2].powi(2)).sqrt() < 0.6, "centre {center:?}");
    assert!((half_angle - 45.0).abs() < 1e-6 && *f == force, "{half_angle} {f:?}");
    let explicit = Load::Wrap { target: Target::Arc { center: [50.0, 0.0, 0.0], axis: [0.0, 1.0, 0.0], radius: 5.0, width: 6.0, toward: [0.7071, 0.0, 0.7071], half_angle: 45.0 }, force };
    let patch = Load::Force { target: Target::Patch { center: corner, radius: 1.5 }, force };
    let root = Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-1.0, -4.0, -6.0], max: [0.2, 4.0, 6.0] } }, fix: [true; 3], optional: false };
    let setup = Setup::Cases {
        fixtures: vec![root],
        cases: vec![
            Case { name: "site".into(), loads: vec![site.clone()], ..Default::default() },
            Case { name: "explicit".into(), loads: vec![explicit], ..Default::default() },
            Case { name: "patch".into(), loads: vec![patch], ..Default::default() },
        ],
    };
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &Options { voxel: Some(h), ..Options::default() }).unwrap();
    let by = |n: &str| r.report.cases.iter().find(|c| c.name == n).unwrap();
    for n in ["site", "explicit", "patch"] {
        let c = by(n);
        assert!(c.ill_posed.is_none(), "{n}: {:?}", c.ill_posed);
        assert!((c.applied[0] - force[0]).abs() < 1e-6 && (c.applied[2] - force[2]).abs() < 1e-6, "{n}: {:?}", c.applied);
    }
    // The contact peak: von Mises at the surface vertices within 3 mm of the arc's middle.
    let mid = [50.0 + 5.0 * 0.7071, 0.0, 5.0 * 0.7071];
    let ix = |n: &str| r.report.cases.iter().position(|c| c.name == n).unwrap();
    let peak = |n: &str| vertices(&mesh).filter(|(_, q)| (0..3).map(|a| (q[a] - mid[a]).powi(2)).sum::<f64>() < 9.0).map(|(i, _)| r.von_mises[ix(n)][i] as f64).fold(0.0, f64::max);
    let (s, e, p) = (peak("site"), peak("explicit"), peak("patch"));
    println!("contact peak: site {s:.2} MPa, explicit arc {e:.2}, 1.5 mm patch {p:.2}");
    assert!((s / e - 1.0).abs() < 0.15, "site {s} explicit {e}");
    assert!(s < 0.7 * p, "site {s} patch {p}");
}

/// A pin pushing 300 N on the lower half of a 6 mm bore through a 2 mm plate held at its far
/// end. The bearing estimate is the load over the projected area, F / (d t) = 25 MPa; the
/// cosine pressure behind it peaks at p0 = 4 F / (pi d t) = 31.8 MPa on the load line. The wall
/// within 30 deg of the load line must read the bearing estimate within 15 % (elasticity puts
/// it between 1.06 and 1.22 times the estimate there, plane stress with a compressive hoop
/// stress; the voxel wall reads lower, see the report), and no node may peak far above p0, as a
/// load on one node would.
#[test]
fn a_pin_bears_on_its_bore_with_the_bearing_pressure() {
    let (r_hole, t, f) = (3.0, 2.0, 300.0);
    let mesh = shape([-12.0, -20.0, 0.0], [12.0, 12.0, t], 0.2, |p| p[0].abs() <= 12.0 && p[1] >= -20.0 && p[1] <= 12.0 && p[2] >= 0.0 && p[2] <= t && p[0] * p[0] + p[1] * p[1] >= r_hole * r_hole);
    let h = 0.2;
    let setup = Setup::Cases {
        fixtures: vec![Fixture { name: "far end".into(), target: Target::Region { region: Region::Box { min: [-13.0, -21.0, -1.0], max: [13.0, -19.8, t + 1.0] } }, fix: [true; 3], optional: false }],
        cases: vec![Case { name: "pin".into(), loads: vec![Load::Bearing { target: Target::Bore { base: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0], radius: r_hole, length: t }, force: [0.0, -f, 0.0] }], ..Default::default() }],
    };
    let opts = Options { voxel: Some(h), exclude_layers: 1, ..Options::default() };
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &opts).unwrap();
    let c = &r.report.cases[0];
    assert!(c.ill_posed.is_none(), "{:?}", c.ill_posed);
    assert!((c.applied[1] + f).abs() < 1e-6, "{:?}", c.applied);
    let sigma_br = f / (2.0 * r_hole * t);
    let p0 = 4.0 * f / (std::f64::consts::PI * 2.0 * r_hole * t);
    let (mut sum, mut n) = (0.0, 0);
    for (i, p) in vertices(&mesh) {
        let rho = (p[0] * p[0] + p[1] * p[1]).sqrt();
        let th = p[0].atan2(-p[1]).to_degrees();
        if (rho - r_hole).abs() < 0.3 && th.abs() < 30.0 && p[2] > 0.5 && p[2] < t - 0.5 {
            sum += r.von_mises[0][i] as f64;
            n += 1;
        }
    }
    assert!(n >= 3, "{n} vertices");
    let wall = sum / n as f64;
    println!("bearing: wall von Mises {wall:.1} MPa, bearing estimate {sigma_br:.1} MPa (ratio {:.3}), cosine peak {p0:.1} MPa (ratio {:.3}), max raw {:.1}", wall / sigma_br, wall / p0, c.max_von_mises_raw);
    // A point load (the old fallback) would put the raw peak far above the cosine peak.
    assert!(c.max_von_mises_raw < 1.5 * p0, "raw peak {}", c.max_von_mises_raw);
    assert!((wall / sigma_br - 1.0).abs() < 0.15, "wall {wall} bearing estimate {sigma_br}");
}

/// A load placed far from the part (5 mm off its surface) and a hold that lands nowhere fail
/// their case as ill posed; neither is moved onto the nearest surface node.
#[test]
fn a_load_or_hold_far_from_any_surface_fails_its_case() {
    let mesh = voxelize::box_mesh([0.0; 3], [40.0, 4.0, 4.0]);
    let root = Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-0.1, -1.0, -1.0], max: [0.1, 5.0, 5.0] } }, fix: [true; 3], optional: false };
    let far_patch = Load::Force { target: Target::Patch { center: [30.0, 2.0, 9.0], radius: 1.5 }, force: [0.0, 0.0, -10.0] };
    let far_arc = Load::Wrap { target: Target::Arc { center: [30.0, 2.0, 2.0], axis: [0.0, 1.0, 0.0], radius: 12.0, width: 2.0, toward: [0.0, 0.0, 1.0], half_angle: 60.0 }, force: [0.0, 0.0, -10.0] };
    let near_patch = Load::Force { target: Target::Patch { center: [30.0, 2.0, 5.0], radius: 1.5 }, force: [0.0, 0.0, -10.0] };
    let setup = Setup::Cases {
        fixtures: vec![root.clone()],
        cases: vec![
            Case { name: "far patch".into(), loads: vec![far_patch], ..Default::default() },
            Case { name: "far arc".into(), loads: vec![far_arc], ..Default::default() },
            Case { name: "patch just off".into(), loads: vec![near_patch.clone()], ..Default::default() },
            Case {
                name: "hold nowhere".into(),
                fixtures: vec![root.clone(), Fixture { name: "air".into(), target: Target::Patch { center: [20.0, 2.0, 12.0], radius: 1.5 }, fix: [true; 3], optional: false }],
                loads: vec![near_patch],
                ..Default::default()
            },
        ],
    };
    let opts = Options { voxel: Some(0.5), ..Options::default() };
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &opts).unwrap();
    let by = |n: &str| r.report.cases.iter().find(|c| c.name == n).unwrap();
    assert!(by("far patch").ill_posed.as_deref().is_some_and(|w| w.contains("no place")), "{:?}", by("far patch").ill_posed);
    assert!(by("far arc").ill_posed.as_deref().is_some_and(|w| w.contains("no place")), "{:?}", by("far arc").ill_posed);
    assert!(by("hold nowhere").ill_posed.as_deref().is_some_and(|w| w.contains("lands on no surface")), "{:?}", by("hold nowhere").ill_posed);
    // 1 mm off the face: the patch slides onto the surface whole (not one node).
    let ok = by("patch just off");
    assert!(ok.ill_posed.is_none() && (ok.applied[2] + 10.0).abs() < 1e-6, "{:?} {:?}", ok.ill_posed, ok.applied);
    assert!(!r.report.passed);
}

/// A screw's preload is reacted inside the clamped stack: through a plate into a part beneath,
/// the head footprint pushes on the top face and the plate's bottom face (the clamped face) is
/// held; screwed into the plate from a part above, the thread pulls up and the top face is
/// held. The plate's bore (its only pin) does not react either.
#[test]
fn a_screw_preload_is_reacted_on_the_clamped_face() {
    let mesh = voxelize::block_with_hole([-10.0, -10.0, 0.0], [10.0, 10.0, 6.0], 0.0, 0.0, 1.6, 48);
    let opts = Options { voxel: Some(0.4), ..Options::default() };
    let vox = voxelize::voxelize(&mesh, 0.4).unwrap();
    let bores = voxelize::find_bores(&vox.grid, &vox.solid, 0.24, 8.0);
    let through = Fastener { name: "through".into(), base: [0.0, 0.0, 6.0], axis: [0.0, 0.0, -1.0], length: 10.0, radius: 1.6, preload: Some(300.0), insert: false };
    let tapped = Fastener { name: "tapped".into(), base: [0.0, 0.0, 10.0], axis: [0.0, 0.0, -1.0], length: 7.0, radius: 1.6, preload: Some(300.0), insert: false };
    let input = AutoInput { fasteners: vec![through, tapped], params: AutoParams { press_force: 0.0, ..AutoParams::default() }, ..AutoInput::default() };
    let inf = stress_auto::infer(&mesh, &vox, &bores, &input).unwrap();
    let case = |n: &str| inf.cases.iter().find(|c| c.name == n).unwrap_or_else(|| panic!("no case {n}"));
    let tube_z = |t: &Target| match t {
        Target::Region { region: Region::Tube { base, length, .. } } => base[2] - 0.5 * length,
        t => panic!("not a tube: {t:?}"),
    };
    for (name, hold_z, load_z, up) in [("through preload", 0.0, 6.0, false), ("tapped preload", 6.0, 3.5, true)] {
        let c = case(name);
        assert_eq!(c.fixtures.len(), 1, "{name}: {:?}", c.fixtures);
        assert_eq!(c.fixtures[0].name, "clamped face");
        assert!((tube_z(&c.fixtures[0].target) - hold_z).abs() < 1.0, "{name} hold at {}", tube_z(&c.fixtures[0].target));
        let Load::Force { target, force } = &c.loads[0] else { panic!("{name}: not a force") };
        assert!((tube_z(target) - load_z).abs() < 1.6, "{name} load at {}", tube_z(target));
        assert!((force[2] - if up { 300.0 } else { -300.0 }).abs() < 1e-9, "{name}: {force:?}");
    }
    let r = stress::stress_test(&mesh, &PrintMaterial::preset("PETG").unwrap(), &Setup::Auto(input), &opts).unwrap();
    for name in ["through preload", "tapped preload"] {
        let c = r.report.cases.iter().find(|c| c.name == name).unwrap();
        assert!(c.ill_posed.is_none(), "{name}: {:?}", c.ill_posed);
        assert!((c.applied[2].abs() - 300.0).abs() < 3.0, "{name}: {:?}", c.applied);
        assert!(c.warnings.iter().all(|w| !w.contains("held nodes")), "{name}: {:?}", c.warnings);
        println!("{name}: SF {:.2}, max von Mises {:.1} MPa", c.safety_factor, c.max_von_mises);
    }
}
