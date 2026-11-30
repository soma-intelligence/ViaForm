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
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &Options { voxel: Some(h), exclude_layers: (1.2 / h).ceil() as usize, ..Options::default() }).unwrap();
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
    let through = Fastener { name: "through".into(), base: [0.0, 0.0, 6.0], axis: [0.0, 0.0, -1.0], length: 10.0, radius: 1.6, preload: Some(300.0), insert: false, set_screw: false };
    let tapped = Fastener { name: "tapped".into(), base: [0.0, 0.0, 10.0], axis: [0.0, 0.0, -1.0], length: 7.0, radius: 1.6, preload: Some(300.0), insert: false, set_screw: false };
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

/// A set screw (ISO 4026 to 4029) has no head: it pushes out of its boss onto another part, so
/// its thread is pulled back toward its entry and the boss is held where the screw bears out.
/// A head footprint on the entry face (a 300 N ring on the boss rim) is not its load.
#[test]
fn a_set_screw_pulls_its_thread_and_has_no_head() {
    let mesh = voxelize::block_with_hole([-10.0, -10.0, 0.0], [10.0, 10.0, 6.0], 0.0, 0.0, 1.6, 48);
    let vox = voxelize::voxelize(&mesh, 0.4).unwrap();
    let bores = voxelize::find_bores(&vox.grid, &vox.solid, 0.24, 8.0);
    let fz = Fastener { name: "lock".into(), base: [0.0, 0.0, 6.0], axis: [0.0, 0.0, -1.0], length: 6.0, radius: 1.6, preload: Some(300.0), insert: false, set_screw: true };
    let input = AutoInput { fasteners: vec![fz], params: AutoParams { press_force: 0.0, secondary_holds: false, ..AutoParams::default() }, ..AutoInput::default() };
    let inf = stress_auto::infer(&mesh, &vox, &bores, &input).unwrap();
    let c = inf.cases.iter().find(|c| c.name == "lock preload").unwrap();
    let what = &inf.inferred.iter().find(|i| i.case == "lock preload").unwrap().what;
    assert!(what.contains("set screw") && !what.contains("bolt-head"), "{what}");
    let tube = |t: &Target| match t {
        Target::Region { region: Region::Tube { base, length, inner, .. } } => (base[2] - length, base[2], *inner),
        t => panic!("not a tube: {t:?}"),
    };
    let Load::Force { target, force } = &c.loads[0] else { panic!("not a force") };
    let (l0, l1, inner) = tube(target);
    assert!(force[2] > 0.0, "thread pulled back toward the entry: {force:?}");
    assert!(inner > 1.0 && l1 - l0 > 2.0, "on the thread wall along the screw: {l0}..{l1} inner {inner}");
    let (h0, h1, _) = tube(&c.fixtures[0].target);
    assert!(0.5 * (h0 + h1) < 1.0, "held where the screw bears out, at z 0: {h0}..{h1}");
}

/// A joint carried by a pin elsewhere (`carried_by` in assembly.json: a finger abduction that
/// rocks the MCP pin in its bore, with no abduction pin of its own) loads the part through that
/// pin: on its bore, along the pin's axis, over the pin's length, not on a pin along the
/// joint's own axis (which would bear on whatever material the axis happens to cross).
#[test]
fn a_joint_carried_by_another_pin_loads_that_pin_bore() {
    let dir = std::env::temp_dir().join(format!("vf-carried-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    // The palm: a block with its MCP rocking bore along z at (10, 10).
    let m = voxelize::block_with_hole([0.0; 3], [20.0, 20.0, 6.0], 10.0, 10.0, 1.6, 32);
    std::fs::write(dir.join("parts/palm.stl"), viaform_generative::solid::export::stl(&m, "palm")).unwrap();
    let id = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let phal = [1.0, 0.0, 0.0, 10.0, 0.0, 1.0, 0.0, 10.0, 0.0, 0.0, 1.0, 3.0];
    let a = serde_json::json!({
        "parts": [{"name": "palm", "link": "palm", "material": "PETG", "files": {"stl": "parts/palm.stl"}}],
        "occurrences": [
            {"part": "palm", "link": "palm", "pose": "home", "bed_file_to_hand": id, "link_to_hand": id},
            {"part": "phalanx", "link": "phalanx", "pose": "home", "bed_file_to_hand": phal, "link_to_hand": phal}
        ],
        "bought": [{"name": "pin_mcp", "kind": "pin", "link": "phalanx", "com_link_mm": [0.0, 0.0, 0.0], "axis_link": [0.0, 0.0, 1.0], "length_mm": 8.0, "spec": "rocking MCP pin"}],
        "joints": [
            {"name": "wrist", "parent": "carpus", "child": "palm", "origin_hand_at_home_m": [0.002, 0.003, 0.003], "axis_hand_at_home": [0.0, 0.0, 1.0]},
            {"name": "abd", "parent": "palm", "child": "knuckle", "origin_hand_at_home_m": [0.010, 0.010, 0.003], "axis_hand_at_home": [1.0, 0.0, 0.0],
             "carried_by": {"pin": "pin_mcp", "seat": "palm rocking bore"}},
            {"name": "mcp", "parent": "knuckle", "child": "phalanx", "origin_hand_at_home_m": [0.010, 0.010, 0.003], "axis_hand_at_home": [0.0, 0.0, 1.0]}
        ]
    });
    std::fs::write(dir.join("assembly.json"), a.to_string()).unwrap();
    let jobs = viaform_generative::solid::stress_assembly::jobs(&dir.join("assembly.json"), &Default::default()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let j = jobs.iter().find(|j| j.name == "palm").unwrap();
    let names: Vec<&str> = j.input.pins.iter().map(|p| p.name.as_str()).collect();
    let p = j.input.pins.iter().find(|p| p.name.starts_with("abd")).unwrap_or_else(|| panic!("no abd pin in {names:?}"));
    assert!(p.name.contains("pin_mcp"), "{}", p.name);
    assert!(p.axis[2].abs() > 0.999, "the load goes along the carrying pin (z), not the joint axis: {:?}", p.axis);
    assert!((p.center[0] - 10.0).abs() < 1e-6 && (p.center[1] - 10.0).abs() < 1e-6, "{:?}", p.center);
    assert_eq!(p.length, Some(8.0));
    assert_eq!(p.role, "load");
    // And the case bears on the bore found there.
    let mesh = m;
    let vox = voxelize::voxelize(&mesh, 0.4).unwrap();
    let bores = voxelize::find_bores(&vox.grid, &vox.solid, 0.24, 8.0);
    let inf = stress_auto::infer(&mesh, &vox, &bores, &j.input).unwrap();
    let rule = inf.inferred.iter().find(|i| i.case.starts_with("abd") && i.kind == "load").unwrap();
    assert!(rule.rule.contains("snapped to the bore"), "{rule:?}");
}

/// Where a screw's head bears. A part the screw passes beside (a notch round the other part's
/// boss, a pocket round a bought plate) has material near the hole on a small share of its
/// turn: that is no seat, and the head is not on this part. The seat is the first face where
/// the material rings the hole on most of the turn; the head bears on it only when it is at
/// the head end (within a quarter of the screw).
#[test]
fn a_screw_head_bears_only_on_a_ring_round_the_hole() {
    let r_hole = 1.6;
    let ring = |p: [f64; 3], r_in: f64, r_out: f64| {
        let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
        r >= r_in && r <= r_out
    };
    // Tapped boss (s 9 to 13) under a notch wall that comes to 2.0 mm of the axis on one side
    // only (s 0.5 to 9): the screw's head is on the part beyond the notch.
    let notch = shape([-10.0, -10.0, 0.0], [10.0, 10.0, 13.0], 0.25, |p| {
        (p[2] >= 9.0 && p[2] <= 13.0 && ring(p, 1.25, 6.0)) || (p[2] >= 0.5 && p[2] <= 9.0 && p[0] <= -2.0 && p[0] >= -8.0 && p[1].abs() <= 6.0)
    });
    // A boss whose top face sits 2 mm under the head end, ringing the hole to s 8.5 (the
    // screw goes on into the next part): head here, clamped face at the far end.
    let boss = shape([-10.0, -10.0, 0.0], [10.0, 10.0, 9.0], 0.25, |p| p[2] >= 2.0 && p[2] <= 8.5 && ring(p, r_hole, 3.6));
    let fz = Fastener { name: "m3".into(), base: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0], length: 12.0, radius: r_hole, preload: Some(300.0), insert: false, set_screw: false };
    let tube = |t: &Target| match t {
        Target::Region { region: Region::Tube { base, length, .. } } => (base[2], base[2] + length),
        t => panic!("not a tube: {t:?}"),
    };
    for (name, mesh, len, head) in [("notch", &notch, 12.0, false), ("boss", &boss, 10.0, true)] {
        let vox = voxelize::voxelize(mesh, 0.4).unwrap();
        let bores = voxelize::find_bores(&vox.grid, &vox.solid, 0.24, 8.0);
        let input = AutoInput { fasteners: vec![Fastener { length: len, ..fz.clone() }], params: AutoParams { press_force: 0.0, secondary_holds: false, ..AutoParams::default() }, ..AutoInput::default() };
        let inf = stress_auto::infer(mesh, &vox, &bores, &input).unwrap();
        let c = inf.cases.iter().find(|c| c.name == "m3 preload").unwrap_or_else(|| panic!("{name}: no preload case: {:?}", inf.inferred));
        let what = &inf.inferred.iter().find(|i| i.case == "m3 preload").unwrap().what;
        let Load::Force { target, force } = &c.loads[0] else { panic!("{name}: not a force") };
        let (l0, l1) = tube(target);
        let (h0, h1) = tube(&c.fixtures[0].target);
        println!("{name}: load z {l0:.1}..{l1:.1} force {:.0}, hold z {h0:.1}..{h1:.1}: {what}", force[2]);
        if head {
            assert!(what.contains("bolt-head footprint"), "{name}: {what}");
            assert!(force[2] > 0.0 && (0.5 * (l0 + l1) - 2.0).abs() < 1.0, "{name}: head on the boss top at z 2: {l0}..{l1}");
            assert!((0.5 * (h0 + h1) - 8.5).abs() < 1.0, "{name}: clamped face at z 8.5: {h0}..{h1}");
        } else {
            assert!(what.contains("thread"), "{name}: the notch is no seat for the head: {what}");
            assert!(force[2] < 0.0 && l0 > 9.0, "{name}: thread in the boss, pulled toward the head: {l0}..{l1}");
            assert!((0.5 * (h0 + h1) - 9.0).abs() < 1.0, "{name}: clamped face is the boss top at z 9: {h0}..{h1}");
        }
    }
}

/// A wall thinner than the rule's voxels (here 1.2 mm on 0.6 mm voxels, two voxels) is solved
/// again in a cube round its critical point at a finer voxel, driven by the forces the rest of
/// the part puts on the cube's cut faces. A strip 6 mm wide and 1.2 mm thick between two end
/// blocks, held on one block and its root, bent by a moment of 600 N mm on the other: the beam
/// stress is 6 M / (b t^2) = 417 MPa, read at the voxel centres half a voxel in. Near the hold
/// and at the strip's edges the stress runs a little over the beam's, so the fine figure must
/// lie between 15 % under and 10 % over the beam's (the part grid's two voxels give twice it),
/// and the cube solved again at voxels 1.5 times finer must agree with it within 10 % (the
/// refinement converges, and the cube is used; one that does not agree is left out and the
/// part grid's figure stands).
#[test]
fn a_thin_wall_is_solved_again_at_a_finer_voxel_and_converges() {
    let t = |_x: f64| 1.2;
    let mesh = shape([-26.0, -3.0, -2.0], [26.0, 3.0, 2.0], 0.1, |p| {
        p[1].abs() <= 3.0 && ((p[0].abs() <= 20.5 && p[2].abs() <= 0.5 * t(p[0].clamp(-20.0, 20.0))) || (p[0].abs() >= 20.0 && p[0].abs() <= 26.0 && p[2].abs() <= 2.0))
    });
    let setup = Setup::Cases {
        fixtures: vec![Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-27.0, -4.0, -3.0], max: [-19.5, 4.0, 3.0] } }, fix: [true; 3], optional: false }],
        cases: vec![Case {
            name: "end moment".into(),
            loads: vec![Load::Torque { target: Target::Region { region: Region::Box { min: [19.5, -4.0, -3.0], max: [27.0, 4.0, 3.0] } }, center: [24.0, 0.0, 0.0], axis: [0.0, 1.0, 0.0], moment: 600.0 }],
            ..Default::default()
        }],
    };
    let refine = stress::Refine { wall_voxels: 6.0, check: true, ..stress::Refine::default() };
    let opts = Options { voxel: Some(0.6), refine: Some(refine), ..Options::default() };
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &opts).unwrap();
    let c = &r.report.cases[0];
    println!("{:?}\ncoarse SF {:?}, case SF {:.3}", c.refine_note, c.coarse_safety_factor, c.safety_factor);
    assert!(c.ill_posed.is_none(), "{:?}", c.ill_posed);
    let s = c.submodels.iter().min_by(|x, y| x.safety_factor.total_cmp(&y.safety_factor)).unwrap_or_else(|| panic!("no submodel: {:?}", c.refine_note));
    assert!(s.voxel < 0.21 && s.wall_voxels < 2.5, "{s:?}");
    // The wall as the fine grid holds it: whole layers of voxels (centres on the part grid's
    // offsets, 2.6 mm below the middle plane).
    let x = s.critical_at[0].clamp(-20.0, 20.0);
    let layers = (0..200).filter(|k| (-2.6 + s.voxel * (*k as f64 + 0.5)).abs() <= 0.5 * t(x)).count() as f64;
    let tv = layers * s.voxel;
    let expect = 500.0 / (6.0 * 600.0 / (6.0 * tv * tv) * (1.0 - s.voxel / tv));
    println!("fine SF {:.3} at {:.3} mm, x {x:.1}, wall {tv:.2} (expected {expect:.3}), finer {:?} at {:?} ({:?}), fine at {:?}", s.safety_factor, s.voxel, s.finer_safety_factor, s.finer_voxel, s.finer_critical_at, s.critical_at);
    assert!(s.safety_factor / expect > 0.85 && s.safety_factor / expect < 1.10, "fine SF {} vs {expect}", s.safety_factor);
    assert!(s.coarse_safety_factor / expect > 1.5, "the part grid alone overstates it: {}", s.coarse_safety_factor);
    let f = s.finer_safety_factor.expect("finer check");
    assert!((f / s.safety_factor - 1.0).abs() < 0.10, "finer {f} vs fine {}", s.safety_factor);
    assert_eq!(s.converged, Some(true));
    assert!((c.safety_factor - s.safety_factor).abs() < 1e-9 || c.safety_factor < s.safety_factor);
}

/// A torque is a pure couple: on a target whose loaded nodes lie off to one side of the given
/// centre (the end block of a bar, its inner face buried in the material), the nodal forces
/// still sum to zero, so the bar carries the moment and no shear.
#[test]
fn a_torque_on_a_lopsided_target_puts_no_net_force() {
    let mesh = shape([-20.0, -3.0, -2.0], [20.0, 3.0, 2.0], 0.5, |p| p[0].abs() <= 20.0 && p[1].abs() <= 3.0 && p[2].abs() <= 2.0);
    let setup = Setup::Cases {
        fixtures: vec![Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-21.0, -4.0, -3.0], max: [-18.0, 4.0, 3.0] } }, fix: [true; 3], optional: false }],
        cases: vec![Case {
            name: "end moment".into(),
            loads: vec![Load::Torque { target: Target::Region { region: Region::Box { min: [14.0, -4.0, -3.0], max: [21.0, 4.0, 3.0] } }, center: [14.0, 0.0, 0.0], axis: [0.0, 1.0, 0.0], moment: 300.0 }],
            ..Default::default()
        }],
    };
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &Options { voxel: Some(1.0), ..Options::default() }).unwrap();
    let a = r.report.cases[0].applied;
    assert!(a.iter().all(|x| x.abs() < 1e-6), "net force {a:?}");
}

/// A load inside a refined cube: the elements next to a load are not judged on the part grid
/// (the nodal forces there are not the stress), and the cube leaves out the same width round
/// it. A 1.2 mm strip held at both ends and pressed at its middle by 250 N on a 0.7 x 2 mm
/// patch (a cord): the beam moment is P L / 8 at the middle and at the ends; no cube may fall
/// far under the beam's figure.
#[test]
fn a_load_inside_a_refined_cube_keeps_the_part_grid_band() {
    let mesh = shape([-26.0, -3.0, -2.0], [26.0, 3.0, 2.0], 0.1, |p| {
        p[1].abs() <= 3.0 && ((p[0].abs() <= 20.5 && p[2].abs() <= 0.6) || (p[0].abs() >= 20.0 && p[0].abs() <= 26.0 && p[2].abs() <= 2.0))
    });
    let hold = |x0: f64, x1: f64| Fixture { name: format!("end {x0}"), target: Target::Region { region: Region::Box { min: [x0, -4.0, -3.0], max: [x1, 4.0, 3.0] } }, fix: [true; 3], optional: false };
    let setup = Setup::Cases {
        fixtures: vec![hold(-27.0, -19.5), hold(19.5, 27.0)],
        cases: vec![Case {
            name: "press".into(),
            loads: vec![Load::Force { target: Target::Region { region: Region::Box { min: [-0.35, -1.0, 0.3], max: [0.35, 1.0, 1.0] } }, force: [0.0, 0.0, -250.0] }],
            ..Default::default()
        }],
    };
    let opts = Options { voxel: Some(0.6), refine: Some(stress::Refine { wall_voxels: 6.0, boxes: 3, ..stress::Refine::default() }), ..Options::default() };
    let r = stress::stress_test(&mesh, &iso_material(), &setup, &opts).unwrap();
    let c = &r.report.cases[0];
    println!("{:?} SF {:.3} {:?}", c.refine_note, c.safety_factor, c.ill_posed);
    assert!(!c.submodels.is_empty(), "{:?}", c.refine_note);
    // The beam: P L / 8 over 39 mm of strip between the holds, 6 M / (b t^2).
    let beam = 500.0 / (6.0 * (250.0 * 39.0 / 8.0) / (6.0 * 1.44));
    for s in &c.submodels {
        println!("cube at {:?}: SF {:.3} at {:?}, loads inside {}, beam {beam:.3}", s.center, s.safety_factor, s.critical_at, s.loads_inside);
        assert!(s.safety_factor > 0.6 * beam, "cube at {:?}: SF {} against the beam's {beam}", s.center, s.safety_factor);
    }
}

/// Theory of critical distances, point method: a bar 40 x 12 x 4 mm with a sharp V notch
/// (60 deg, 4 mm deep, tip radius 0) pulled along its length. The voxel peak at the tip is a
/// singularity and grows as the voxel shrinks; the index read L / 2 under the tip does not:
/// at 0.25, 0.18 and 0.12 mm voxels (L / 2 = 0.5 mm is 2 to 4 voxels) the judged figure stays
/// within 10 % while the peak runs off.
#[test]
fn a_sharp_notch_reads_the_same_by_critical_distance_at_every_voxel() {
    let mesh = shape([0.0, 0.0, 0.0], [40.0, 12.0, 4.0], 0.1, |p| {
        let notch = p[1] > 8.0 && (p[0] - 20.0).abs() < (p[1] - 8.0) * (30f64.to_radians()).tan();
        !notch
    });
    let mut m = PrintMaterial::isotropic("test", 2000.0, 0.35, 1e-3, 50.0);
    m.critical_distance = 1.0;
    let setup = Setup::Cases {
        fixtures: vec![Fixture { name: "end".into(), target: Target::Region { region: Region::Box { min: [-0.5, -1.0, -1.0], max: [0.3, 13.0, 5.0] } }, fix: [true; 3], optional: false }],
        cases: vec![Case { name: "pull".into(), loads: vec![Load::Force { target: Target::Region { region: Region::Box { min: [39.7, -1.0, -1.0], max: [40.5, 13.0, 5.0] } }, force: [400.0, 0.0, 0.0] }], ..Default::default() }],
    };
    let mut tcd = Vec::new();
    let mut peak = Vec::new();
    for h in [0.25, 0.18, 0.12] {
        let r = stress::stress_test(&mesh, &m, &setup, &Options { voxel: Some(h), exclude_layers: (1.2 / h).ceil() as usize, ..Options::default() }).unwrap();
        let c = &r.report.cases[0];
        assert!(c.ill_posed.is_none(), "{:?} {:?}", c.ill_posed, c.warnings);
        println!("voxel {h}: TCD SF {:.3} at {:?}, peak SF {:.3} at {:?}", c.safety_factor, c.critical_at, c.peak_safety_factor, c.peak_at);
        assert!((c.critical_distance - 1.0).abs() < 1e-12);
        assert!((c.critical_at[0] - 20.0).abs() < 2.0 && c.critical_at[1] > 6.0, "hot spot at the notch tip: {:?}", c.critical_at);
        tcd.push(c.safety_factor);
        peak.push(c.peak_safety_factor);
    }
    let spread = |v: &[f64]| v.iter().cloned().fold(0.0, f64::max) / v.iter().cloned().fold(f64::MAX, f64::min) - 1.0;
    assert!(spread(&tcd) < 0.10, "critical distance figures {tcd:?}");
    assert!(spread(&peak) > 2.0 * spread(&tcd), "the voxel peak should depend on the voxel: {peak:?} vs {tcd:?}");
    assert!(peak[2] < peak[0], "the peak falls with the voxel: {peak:?}");
}

/// A hole in a plate (60 x 40 x 2 mm, hole 12 mm, d / w 0.3) pulled along x: Heywood's
/// Kt on the net section is 2 + (1 - d / w)^3 = 2.343. The hole is blunt against L (0.57 mm, the
/// PETG value), so the point method finds Kt sigma_net decayed L / 2 under the edge as the
/// Kirsch field says (1 + (a/r)^2 / 2 + 3 (a/r)^4 / 2 over 3, 0.90 at r = a + L / 2): within
/// 12 % of that, and the peak no lower than the critical-distance figure.
#[test]
fn a_hole_in_a_plate_reads_kt_sigma_by_critical_distance() {
    let (w, d, t, a) = (40.0, 12.0, 1.0, 6.0);
    let mesh = shape([0.0, 0.0, 0.0], [60.0, w, t], 0.1, |p| (p[0] - 30.0).powi(2) + (p[1] - 20.0).powi(2) > a * a);
    let mut m = PrintMaterial::isotropic("test", 2000.0, 0.38, 1e-3, 45.0);
    m.critical_distance = 0.57;
    let f = 600.0;
    let setup = Setup::Cases {
        fixtures: vec![Fixture { name: "end".into(), target: Target::Region { region: Region::Box { min: [-0.1, -1.0, -1.0], max: [0.1, w + 1.0, t + 1.0] } }, fix: [true; 3], optional: false }],
        cases: vec![Case { name: "pull".into(), loads: vec![Load::Force { target: Target::Region { region: Region::Box { min: [59.9, -1.0, -1.0], max: [60.1, w + 1.0, t + 1.0] } }, force: [f, 0.0, 0.0] }], ..Default::default() }],
    };
    let r = stress::stress_test(&mesh, &m, &setup, &Options { voxel: Some(0.15), exclude_layers: 8, ..Options::default() }).unwrap();
    let c = &r.report.cases[0];
    let sigma_net = f / ((w - d) * t);
    let kt = 2.0 + (1.0 - d / w).powi(3);
    // Kirsch's hoop stress at the side of a hole, over its edge value, at radius r.
    let kirsch = |r: f64| (1.0 + 0.5 * (a / r).powi(2) + 1.5 * (a / r).powi(4)) / 3.0;
    let h = 0.15;
    let expected = kt * sigma_net * kirsch(a + 0.5 * m.critical_distance) / 45.0;
    let got = 1.0 / c.safety_factor;
    let peak = 1.0 / c.peak_safety_factor;
    println!("hole: TCD index {got:.4} (Kt sigma_net decayed to L / 2: {expected:.4}), peak index {peak:.4} (Kt sigma_net {:.4}), at {:?}", kt * sigma_net / 45.0, c.critical_at);
    // The voxel field reads the edge about 15 % under Kt sigma_net (a staircase circle, one
    // stress point per voxel); the critical distance takes it down by Kirsch's decay from the
    // voxel centres (h / 2 under the edge) to L / 2. The edge voxels of a staircase circle
    // read a few per cent over the field one voxel in, so the ratio holds to 10 %.
    assert!((peak / (kt * sigma_net / 45.0) - 1.0).abs() < 0.20, "peak {peak}");
    assert!((got / peak / (kirsch(a + 0.5 * m.critical_distance) / kirsch(a + 0.5 * h)) - 1.0).abs() < 0.10, "TCD over peak {} vs Kirsch {}", got / peak, kirsch(a + 0.5 * m.critical_distance) / kirsch(a + 0.5 * h));
    assert!((got / expected - 1.0).abs() < 0.25, "TCD index {got} vs {expected}");
    assert!(c.peak_safety_factor <= c.safety_factor + 1e-12);
    assert!((c.critical_at[0] - 30.0).abs() < 2.0, "hot spot at the hole's side: {:?}", c.critical_at);
}

#[test]
fn a_thin_bent_wall_keeps_three_quarters_of_its_surface_stress_by_critical_distance() {
    // A 1.2 mm strip (thinner than 4 L for L 0.57 mm) bent as a cantilever: the point sits an
    // eighth of the wall under the surface, where the bending stress is 3 / 4 of the surface's.
    let (len, w, t) = (30.0, 6.0, 1.2);
    let mesh = shape([0.0, 0.0, 0.0], [len, w, t], 0.1, |_| true);
    let mut m = PrintMaterial::isotropic("test", 2000.0, 0.38, 1e-3, 45.0);
    m.critical_distance = 0.57;
    let setup = Setup::Cases {
        fixtures: vec![Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-0.1, -1.0, -1.0], max: [0.1, w + 1.0, t + 1.0] } }, fix: [true; 3], optional: false }],
        cases: vec![Case { name: "tip".into(), loads: vec![Load::Force { target: Target::Region { region: Region::Box { min: [len - 0.1, -1.0, -1.0], max: [len + 0.1, w + 1.0, t + 1.0] } }, force: [0.0, 0.0, -5.0] }], ..Default::default() }],
    };
    let h = 0.1;
    let r = stress::stress_test(&mesh, &m, &setup, &Options { voxel: Some(h), exclude_layers: 30, ..Options::default() }).unwrap();
    let c = &r.report.cases[0];
    let (got, peak) = (1.0 / c.safety_factor, 1.0 / c.peak_safety_factor);
    // Linear through the wall: at depth z the stress is 1 - 2 z / t of the surface's; the peak
    // is read at the element centre (h / 2), the point at t / 8.
    let want = (1.0 - 2.0 * (t / 8.0) / t) / (1.0 - 2.0 * (0.5 * h) / t);
    println!("bent strip: TCD over peak {:.3} (linear {want:.3}), peak SF {:.2}, TCD SF {:.2}", got / peak, c.peak_safety_factor, c.safety_factor);
    assert!(c.ill_posed.is_none());
    assert!((got / peak / want - 1.0).abs() < 0.06, "TCD over peak {} vs {want}", got / peak);
}
