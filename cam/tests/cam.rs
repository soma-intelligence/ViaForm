mod common;

use common::replay;
use viaform_cam::commands::{commands, run};
use viaform_cam::geom::*;
use viaform_cam::mesh::{DropCutter, Mesh};
use viaform_cam::ops2d::*;
use viaform_cam::ops3d::*;
use viaform_cam::path::*;
use viaform_cam::post::{fanuc, grbl, PostOptions, PostProcessor};
use viaform_cam::sim::*;
use viaform_cam::tool::*;
use viaform_cam::CamError;

const SAFE: f64 = 5.0;

fn cut(tool: Tool, top: f64, bottom: f64, step: f64) -> Cut {
    Cut::new(tool, 12_000.0, 1200.0, 300.0, top, bottom, step, SAFE)
}

fn pocket_profile() -> Profile {
    Profile::rect(0.0, 0.0, 50.0, 30.0).with_hole(circle_loop(P2::new(25.0, 15.0), 5.0, 72))
}

fn program(tps: Vec<Toolpath>) -> Program {
    let mut p = Program::new("test", SAFE);
    p.toolpaths = tps;
    p
}

fn sim(p: &Program, stock: &Stock, cell: f64) -> (HeightMap, SimReport) {
    simulate(p, stock, &SimOptions { cell }).unwrap()
}

fn assert_clean(r: &SimReport) {
    assert!(r.collisions.is_empty(), "collisions: {:?}", r.collisions);
    assert_eq!(r.rapid_volume, 0.0, "rapids removed material");
}

/// Every feed move at cutting depth keeps the tool centre inside the region and `r` away
/// from its boundary (islands included).
fn assert_respects(tp: &Toolpath, loops: &[Loop], r: f64, below: f64) {
    let mut prev: Option<P3> = None;
    for m in &tp.moves {
        if let Some(a) = prev {
            if m.kind == MoveKind::Feed && m.to.z < below && a.z < below {
                for k in 0..=8 {
                    let q = a.lerp(m.to, k as f64 / 8.0).xy();
                    assert!(inside(loops, q), "tool centre outside the region at {q:?}");
                    let d = boundary_dist(loops, q);
                    assert!(d >= r - 0.011, "tool centre {d} from a wall at {q:?}");
                }
            }
        }
        prev = Some(m.to);
    }
}

/// Every cell the tool can reach (within r of an allowed centre) is cut to `bottom`; walls and
/// islands are untouched.
fn assert_pocket_cleared(hm: &HeightMap, loops: &[Loop], r: f64, top: f64, bottom: f64) {
    let allowed: Vec<bool> = (0..hm.ny)
        .flat_map(|j| (0..hm.nx).map(move |i| (i, j)))
        .map(|(i, j)| {
            let p = hm.xy(i, j);
            inside(loops, p) && boundary_dist(loops, p) >= r + 1e-9
        })
        .collect();
    let reach = ((r - 0.3) / hm.cell).floor() as i64;
    let mut checked = 0;
    for j in 0..hm.ny as i64 {
        for i in 0..hm.nx as i64 {
            let p = hm.xy(i as usize, j as usize);
            let h = hm.at(i as usize, j as usize);
            if !inside(loops, p) && boundary_dist(loops, p) > 0.3 {
                assert!((h - top).abs() < 1e-9, "wall cut at {p:?}: {h}");
                continue;
            }
            let mut ok = false;
            'n: for dj in -reach..=reach {
                for di in -reach..=reach {
                    let (a, b) = (i + di, j + dj);
                    if a < 0 || b < 0 || a >= hm.nx as i64 || b >= hm.ny as i64 {
                        continue;
                    }
                    if ((di * di + dj * dj) as f64).sqrt() * hm.cell <= r - 0.3
                        && allowed[b as usize * hm.nx + a as usize]
                    {
                        ok = true;
                        break 'n;
                    }
                }
            }
            if ok {
                checked += 1;
                assert!(
                    h <= bottom + 1e-6,
                    "material left at {p:?}: {h} above {bottom}"
                );
            }
        }
    }
    assert!(checked > 1000, "too few cells checked: {checked}");
}

#[test]
fn offsets_do_not_cross_and_keep_their_distance() {
    // L-shaped outline with a round island and a square island.
    let outer = vec![
        P2::new(0.0, 0.0),
        P2::new(60.0, 0.0),
        P2::new(60.0, 25.0),
        P2::new(30.0, 25.0),
        P2::new(30.0, 45.0),
        P2::new(0.0, 45.0),
    ];
    let prof = Profile::new(outer)
        .with_hole(circle_loop(P2::new(15.0, 12.0), 4.0, 64))
        .with_hole(rect_loop(40.0, 8.0, 48.0, 16.0));
    let loops = prof.loops();
    for d in [-0.5, -2.0, -3.5, -6.0, 1.0, 3.0] {
        let tol = 0.01;
        let off = offset(&loops, d, tol);
        assert!(!off.is_empty(), "offset {d} vanished");
        for (a, l) in off.iter().enumerate() {
            assert!(!self_intersects(l), "offset {d}: loop {a} crosses itself");
            for (b, m) in off.iter().enumerate().skip(a + 1) {
                assert!(!loops_cross(l, m), "offset {d}: loops {a} and {b} cross");
            }
            let n = l.len();
            for i in 0..n {
                for p in [l[i], l[i].lerp(l[(i + 1) % n], 0.5)] {
                    let dist = boundary_dist(&loops, p);
                    assert!(
                        (dist - d.abs()).abs() <= tol + 1e-6,
                        "offset {d}: point {p:?} at {dist}"
                    );
                    assert_eq!(
                        inside(&loops, p),
                        d < 0.0,
                        "offset {d}: point {p:?} on the wrong side"
                    );
                }
            }
        }
    }
    // A neck narrower than twice the offset splits the region.
    let dumbbell = Profile::new(vec![
        P2::new(0.0, 0.0),
        P2::new(20.0, 0.0),
        P2::new(20.0, 8.0),
        P2::new(30.0, 8.0),
        P2::new(30.0, 0.0),
        P2::new(50.0, 0.0),
        P2::new(50.0, 20.0),
        P2::new(30.0, 20.0),
        P2::new(30.0, 12.0),
        P2::new(20.0, 12.0),
        P2::new(20.0, 20.0),
        P2::new(0.0, 20.0),
    ]);
    assert_eq!(offset(&dumbbell.loops(), -1.0, 0.01).len(), 1);
    assert_eq!(offset(&dumbbell.loops(), -3.0, 0.01).len(), 2);
    // Growing closes a small hole.
    let ring = Profile::rect(0.0, 0.0, 20.0, 20.0).with_hole(rect_loop(9.0, 9.0, 11.0, 11.0));
    assert_eq!(offset(&ring.loops(), 0.5, 0.01).len(), 2);
    assert_eq!(offset(&ring.loops(), 1.5, 0.01).len(), 1);
}

fn pocket_params(strategy: PocketStrategy, entry: Entry) -> PocketParams {
    PocketParams {
        profile: pocket_profile(),
        cut: cut(Tool::flat(2, 6.0, 3), 0.0, -4.0, 2.0),
        stepover: 2.4,
        strategy,
        entry,
        stock_to_leave: 0.0,
        climb: true,
    }
}

#[test]
fn offset_pocket_is_fully_cleared_with_islands() {
    let p = pocket_params(
        PocketStrategy::Offset,
        Entry::Helix {
            radius: 1.5,
            angle: 3.0,
        },
    );
    let tp = pocket(&p).unwrap();
    let loops = p.profile.loops();
    assert_respects(&tp, &loops, 3.0, -1e-9);
    let stock = Stock::new(P3::new(-5.0, -5.0, -10.0), P3::new(55.0, 35.0, 0.0));
    let (hm, rep) = sim(&program(vec![tp]), &stock, 0.25);
    assert_clean(&rep);
    assert_pocket_cleared(&hm, &loops, 3.0, 0.0, -4.0);
}

#[test]
fn zigzag_pocket_is_fully_cleared_with_islands() {
    let p = pocket_params(PocketStrategy::Zigzag, Entry::Ramp { angle: 5.0 });
    let tp = pocket(&p).unwrap();
    let loops = p.profile.loops();
    assert_respects(&tp, &loops, 3.0, -1e-9);
    let stock = Stock::new(P3::new(-5.0, -5.0, -10.0), P3::new(55.0, 35.0, 0.0));
    let (hm, rep) = sim(&program(vec![tp]), &stock, 0.25);
    assert_clean(&rep);
    assert_pocket_cleared(&hm, &loops, 3.0, 0.0, -4.0);
}

#[test]
fn pocket_leaves_stock_on_walls_and_plunges_cleanly() {
    let mut p = pocket_params(PocketStrategy::Offset, Entry::Plunge);
    p.stock_to_leave = 0.5;
    p.stepover = 10.0; // cut to the radius
    let tp = pocket(&p).unwrap();
    assert!(tp.warnings.iter().any(|w| w.contains("stepover")));
    assert_respects(&tp, &p.profile.loops(), 3.5, -1e-9);
    let stock = Stock::new(P3::new(-5.0, -5.0, -10.0), P3::new(55.0, 35.0, 0.0));
    let (_, rep) = sim(&program(vec![tp]), &stock, 0.5);
    assert_clean(&rep);
}

#[test]
fn outside_contour_climbs_with_tabs() {
    let prof = Profile::rect(0.0, 0.0, 40.0, 30.0);
    let p = ContourParams {
        profile: prof.clone(),
        cut: cut(Tool::flat(2, 6.0, 3), 0.0, -6.0, 2.0),
        side: Side::Outside,
        compensation: Compensation::Computer,
        climb: true,
        tabs: Some(Tabs {
            count: 4,
            width: 4.0,
            height: 1.5,
        }),
        entry: Entry::Ramp { angle: 5.0 },
        stock_to_leave: 0.0,
    };
    let tp = contour(&p).unwrap();
    // Climb outside = clockwise around the part.
    let lap: Vec<P2> = tp
        .moves
        .iter()
        .filter(|m| m.kind == MoveKind::Feed && (m.to.z + 2.0).abs() < 1e-9)
        .map(|m| m.to.xy())
        .collect();
    assert!(signed_area(&lap) < 0.0, "outside climb runs clockwise");
    for m in tp
        .moves
        .iter()
        .filter(|m| m.kind == MoveKind::Feed && m.to.z < -1e-9)
    {
        let d = boundary_dist(&prof.loops(), m.to.xy());
        assert!(
            (d - 3.0).abs() < 0.011 && !inside(&prof.loops(), m.to.xy()),
            "compensation off: {d}"
        );
    }
    let stock = Stock::new(P3::new(-10.0, -10.0, -6.0), P3::new(50.0, 40.0, 0.0));
    let (hm, rep) = sim(&program(vec![tp]), &stock, 0.25);
    assert_clean(&rep);
    let (mut tab_cells, mut through) = (0, 0);
    for j in 0..hm.ny {
        for i in 0..hm.nx {
            let q = hm.xy(i, j);
            let h = hm.at(i, j);
            let d = boundary_dist(&prof.loops(), q);
            if inside(&prof.loops(), q) && d > 0.2 {
                assert_eq!(h, 0.0, "part cut at {q:?}");
            } else if !inside(&prof.loops(), q) && d > 0.5 && d < 5.5 {
                assert!(h >= -6.0 - 1e-9);
                if h > -6.0 + 1e-6 {
                    assert!((h - -4.5).abs() < 1e-6 || h > -4.5, "tab at {q:?}: {h}");
                    tab_cells += 1;
                } else {
                    through += 1;
                }
            }
        }
    }
    assert!(
        tab_cells > 100 && through > tab_cells,
        "tabs {tab_cells}, through {through}"
    );
}

#[test]
fn drilling_pecks_and_reaches_depth() {
    let p = DrillParams {
        points: vec![P2::new(10.0, 10.0), P2::new(30.0, 10.0)],
        tool: Tool::drill(8, 5.0),
        rpm: 3000.0,
        feed: 200.0,
        top: 0.0,
        bottom: -10.0,
        peck: Some(3.0),
        safe_z: SAFE,
        clearance: 1.0,
        coolant: true,
    };
    let tp = drill(&p).unwrap();
    let pecks = tp.moves.iter().filter(|m| m.kind == MoveKind::Feed).count();
    assert_eq!(pecks, 8, "4 pecks per hole");
    let stock = Stock::new(P3::new(0.0, 0.0, -20.0), P3::new(40.0, 20.0, 0.0));
    let (hm, rep) = sim(&program(vec![tp]), &stock, 0.25);
    assert_clean(&rep);
    let h = hm.sample(10.1, 10.1).unwrap();
    assert!((-10.0..-9.5).contains(&h), "{h}");
    assert_eq!(hm.sample(20.0, 10.0).unwrap(), 0.0);
}

#[test]
fn facing_flattens_the_top() {
    let p = FaceParams {
        min: P2::new(0.0, 0.0),
        max: P2::new(40.0, 30.0),
        cut: cut(Tool::flat(3, 10.0, 4), 0.0, -0.5, 1.0),
        stepover: 7.0,
    };
    let tp = face(&p).unwrap();
    let stock = Stock::new(P3::new(0.0, 0.0, -10.0), P3::new(40.0, 30.0, 0.0));
    let (hm, rep) = sim(&program(vec![tp]), &stock, 0.25);
    assert_clean(&rep);
    let (lo, hi) = hm.range();
    assert!(
        (lo + 0.5).abs() < 1e-9 && (hi + 0.5).abs() < 1e-9,
        "{lo} {hi}"
    );
}

#[test]
fn chamfer_cuts_a_45_degree_edge() {
    let p = ChamferParams {
        profile: Profile::rect(0.0, 0.0, 30.0, 20.0),
        tool: Tool::chamfer(11, 6.0, 90.0),
        rpm: 10_000.0,
        feed: 800.0,
        plunge: 200.0,
        top: 0.0,
        width: 1.0,
        side: Side::Outside,
        safe_z: SAFE,
        clearance: 1.0,
        extra_depth: 0.2,
        climb: true,
        tolerance: 0.01,
        coolant: false,
    };
    let tp = chamfer(&p).unwrap();
    let stock = Stock::new(P3::new(-5.0, -5.0, -10.0), P3::new(35.0, 25.0, 0.0));
    let (hm, rep) = sim(&program(vec![tp]), &stock, 0.25);
    assert_clean(&rep);
    // Cell centres 0.125 and 0.375 mm inside the left edge, away from the corners.
    for x in [0.125, 0.375, 0.625] {
        let h = hm.sample(x, 10.0).unwrap();
        assert!((h - -(1.0 - x)).abs() < 0.02, "x {x}: {h}");
    }
    assert_eq!(hm.sample(5.0, 10.0).unwrap(), 0.0);
}

#[test]
fn drop_cutter_on_a_sphere_and_an_inclined_plane() {
    let rr = 20.0;
    let sphere = Mesh::sphere(P3::new(0.0, 0.0, 0.0), rr, 160);
    let dc = DropCutter::new(&sphere, -100.0).unwrap();
    let ball = Tool::ball(5, 6.0, 2);
    let flat = Tool::flat(2, 6.0, 3);
    for (x, y) in [
        (0.0, 0.0),
        (5.0, 3.0),
        (10.0, -8.0),
        (15.0, 5.0),
        (-17.0, 2.0),
    ] {
        let rho = f64::hypot(x, y);
        let want = ((rr + 3.0) * (rr + 3.0) - rho * rho).sqrt() - 3.0;
        let got = dc.height(&ball, x, y).unwrap();
        assert!(
            (got - want).abs() < 0.02,
            "ball at ({x}, {y}): {got} vs {want}"
        );
        assert!(got <= want + 1e-9, "inscribed facets never lift the ball");
        let want_f = (rr * rr - (rho - 3.0).max(0.0).powi(2)).sqrt();
        let got_f = dc.height(&flat, x, y).unwrap();
        assert!(
            (got_f - want_f).abs() < 0.02,
            "flat at ({x}, {y}): {got_f} vs {want_f}"
        );
    }
    let (gx, gy) = (0.3, 0.2);
    let plane = Mesh::height_field(
        |x, y| gx * x + gy * y + 5.0,
        P2::new(-30.0, -30.0),
        P2::new(30.0, 30.0),
        6,
        6,
    );
    let dc = DropCutter::new(&plane, -100.0).unwrap();
    let g = (gx * gx + gy * gy).sqrt();
    for (x, y) in [(0.0, 0.0), (7.3, -4.1), (-12.0, 9.5)] {
        let z = gx * x + gy * y + 5.0;
        let b = dc.height(&ball, x, y).unwrap();
        assert!(
            (b - (z + 3.0 * ((1.0 + g * g).sqrt() - 1.0))).abs() < 1e-9,
            "ball {b}"
        );
        let f = dc.height(&flat, x, y).unwrap();
        assert!((f - (z + 3.0 * g)).abs() < 1e-9, "flat {f}");
    }
}

fn bump(x: f64, y: f64) -> f64 {
    12.0 * (-(x * x + y * y) / 200.0).exp()
}

#[test]
fn rough_then_finish_a_bump_without_gouging() {
    let mesh = Mesh::height_field(bump, P2::new(-25.0, -25.0), P2::new(25.0, 25.0), 50, 50);
    let stock = Stock::new(P3::new(-25.0, -25.0, 0.0), P3::new(25.0, 25.0, 14.0));
    let rough = rough_levels(&Rough3dParams {
        mesh: mesh.clone(),
        stock,
        cut: Cut::new(
            Tool::flat(2, 6.0, 3),
            12_000.0,
            1500.0,
            400.0,
            14.0,
            0.0,
            3.0,
            20.0,
        ),
        stepover: 4.0,
        stock_to_leave: 0.5,
        sample: 0.25,
        entry: Entry::Ramp { angle: 5.0 },
    })
    .unwrap();
    let finish = finish_raster(&Finish3dParams {
        mesh: mesh.clone(),
        tool: Tool::ball(5, 6.0, 2),
        rpm: 14_000.0,
        feed: 1800.0,
        plunge: 400.0,
        safe_z: 20.0,
        top: 14.0,
        stepover: 0.6,
        sample: 0.3,
        tolerance: 0.005,
        min: None,
        max: None,
        floor: None,
        clearance: 1.0,
        coolant: false,
    })
    .unwrap();
    let dc = DropCutter::new(&mesh, f64::NEG_INFINITY).unwrap();
    let mut prog = Program::new("bump", 20.0);
    prog.toolpaths = vec![rough.clone()];
    let (hm_r, rep_r) = sim(&prog, &stock, 0.4);
    assert_clean(&rep_r);
    let target = |x: f64, y: f64| Some(dc.surface(x, y));
    let after_rough = remaining(&hm_r, &target, 0.05);
    assert!(
        after_rough.max_gouge < 1e-6,
        "roughing gouged {}",
        after_rough.max_gouge
    );
    assert!(
        after_rough.max_thickness > 0.4,
        "roughing leaves the stock to leave"
    );
    prog.toolpaths.push(finish);
    let (hm, rep) = sim(&prog, &stock, 0.4);
    assert_clean(&rep);
    let left = remaining(&hm, &target, 0.08);
    assert!(left.max_gouge < 0.03, "finishing gouged {}", left.max_gouge);
    assert!(
        left.max_thickness < 0.08,
        "finishing left {}",
        left.max_thickness
    );
    assert!(rep.time.total_seconds > rep_r.time.total_seconds);
}

#[test]
fn time_estimate_adds_up() {
    let mut p = Program::new("t", 5.0);
    let tp = Toolpath {
        name: "x".into(),
        tool: Tool::flat(2, 6.0, 3),
        rpm: 10_000.0,
        coolant: false,
        moves: vec![
            Move {
                kind: MoveKind::Rapid,
                to: P3::new(10.0, 0.0, 5.0),
                feed: 0.0,
            },
            Move {
                kind: MoveKind::Feed,
                to: P3::new(10.0, 0.0, 0.0),
                feed: 100.0,
            },
            Move {
                kind: MoveKind::Feed,
                to: P3::new(20.0, 0.0, 0.0),
                feed: 600.0,
            },
        ],
        compensation: None,
        warnings: vec![],
    };
    p.toolpaths.push(tp.clone());
    let t = p.time();
    assert!(
        (t.total_seconds - (0.12 + 3.0 + 1.0)).abs() < 1e-12,
        "{t:?}"
    );
    let mut other = tp;
    other.tool = Tool::ball(5, 6.0, 2);
    p.toolpaths.push(other);
    assert!((p.time().tool_change_seconds - TOOL_CHANGE_SECONDS).abs() < 1e-12);
}

fn sample_program() -> (Program, Stock) {
    let pk = pocket(&pocket_params(
        PocketStrategy::Offset,
        Entry::Helix {
            radius: 1.5,
            angle: 3.0,
        },
    ))
    .unwrap();
    let ct = contour(&ContourParams {
        profile: Profile::rect(-2.0, -2.0, 52.0, 32.0),
        cut: cut(Tool::flat(2, 6.0, 3), 0.0, -4.0, 2.0),
        side: Side::Outside,
        compensation: Compensation::Computer,
        climb: true,
        tabs: None,
        entry: Entry::Ramp { angle: 5.0 },
        stock_to_leave: 0.0,
    })
    .unwrap();
    (
        program(vec![pk, ct]),
        Stock::new(P3::new(-10.0, -10.0, -10.0), P3::new(60.0, 40.0, 0.0)),
    )
}

fn seg_dist3(p: P3, a: P3, b: P3) -> f64 {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y + ab.z * ab.z;
    let t = if l2 > 0.0 {
        (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y + (p.z - a.z) * ab.z) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.dist(a.lerp(b, t))
}

fn check_replay(post: &dyn PostProcessor) -> String {
    let (prog, stock) = sample_program();
    let g = post.post(&prog, &PostOptions::default()).unwrap();
    let r = replay(&g, prog.start_point(), prog.rapid_rate);
    assert!(r.arcs > 10, "{}: only {} arcs", post.name(), r.arcs);
    let last = prog.toolpaths.last().unwrap().moves.last().unwrap().to;
    assert!(
        r.end.dist(last) < 1e-3,
        "{}: ends at {:?}, not {last:?}",
        post.name(),
        r.end
    );
    let t = prog.time();
    let rt = t.feed_seconds + t.rapid_seconds;
    assert!(
        (r.seconds - rt).abs() / rt < 0.01,
        "{}: replay {} s vs estimate {rt} s",
        post.name(),
        r.seconds
    );
    // Every move end of the program lies on the replayed path, in order.
    let segs: Vec<(P3, P3)> = std::iter::once(prog.start_point())
        .chain(r.moves.iter().map(|m| m.to))
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[0], w[1]))
        .collect();
    let mut k = 0;
    for tp in &prog.toolpaths {
        for m in &tp.moves {
            let found = segs[k..]
                .iter()
                .position(|&(a, b)| seg_dist3(m.to, a, b) < 0.006);
            match found {
                Some(f) => k += f,
                None => panic!(
                    "{}: move to {:?} not on the replayed path",
                    post.name(),
                    m.to
                ),
            }
        }
    }
    let mut replayed = prog.clone();
    replayed.toolpaths.truncate(1);
    replayed.toolpaths[0].moves = r.moves.clone();
    let (hm_g, rep_g) = sim(&replayed, &stock, 0.5);
    assert_clean(&rep_g);
    let (hm_p, rep_p) = sim(&prog, &stock, 0.5);
    assert!((rep_g.removed_volume - rep_p.removed_volume).abs() / rep_p.removed_volume < 0.01);
    let diff = hm_g
        .z
        .iter()
        .zip(&hm_p.z)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(
        diff < 0.05,
        "{}: replayed heightmap differs by {diff}",
        post.name()
    );
    g
}

#[test]
fn grbl_gcode_replays_the_program() {
    let g = check_replay(&grbl());
    assert!(!g.contains("M6") && !g.contains("G43"));
    assert!(g
        .lines()
        .any(|l| l.starts_with("G2 ") || l.starts_with("G3 ")));
}

#[test]
fn fanuc_gcode_replays_the_program() {
    let g = check_replay(&fanuc());
    let lines: Vec<&str> = g.lines().collect();
    assert_eq!(lines[0], "%");
    assert!(lines[1].starts_with("O0001"));
    assert!(g.contains("T2 M06") && g.contains("G43") && g.contains("H2") && g.contains("M30"));
    assert_eq!(*lines.last().unwrap(), "%");
    assert!(lines
        .iter()
        .filter(|l| l.starts_with('N'))
        .all(|l| l.split(' ').next().unwrap()[1..].parse::<u32>().is_ok()));
}

#[test]
fn control_compensation_needs_a_capable_post() {
    let tp = contour(&ContourParams {
        profile: Profile::rect(0.0, 0.0, 40.0, 30.0),
        cut: cut(Tool::flat(2, 6.0, 3), 0.0, -2.0, 2.0),
        side: Side::Outside,
        compensation: Compensation::Control,
        climb: true,
        tabs: None,
        entry: Entry::Plunge,
        stock_to_leave: 0.0,
    })
    .unwrap();
    assert_eq!(tp.compensation, Some(CompSide::Left));
    let prog = program(vec![tp]);
    assert!(matches!(
        grbl().post(&prog, &PostOptions::default()),
        Err(CamError::Unsupported(_))
    ));
    let g = fanuc().post(&prog, &PostOptions::default()).unwrap();
    assert!(g.contains("G41 D2") && g.contains("G40"));
    let r = replay(&g, prog.start_point(), prog.rapid_rate);
    // The nominal profile is programmed.
    assert!(r
        .moves
        .iter()
        .any(|m| m.to.xy().dist(P2::new(0.0, 0.0)) < 1e-6));
}

#[test]
fn feeds_follow_the_formulas() {
    let al = material("aluminium_6061").unwrap();
    let t = Tool::flat(2, 6.0, 3);
    let f = feeds(&t, &al, 24_000.0).unwrap();
    let rpm = 250.0 * 1000.0 / (std::f64::consts::PI * 6.0);
    assert!((f.rpm - rpm).abs() < 1e-9);
    assert!((f.feed - rpm * 3.0 * 0.05).abs() < 1e-9);
    let capped = feeds(&Tool::flat(1, 1.0, 2), &al, 24_000.0).unwrap();
    assert_eq!(capped.rpm, 24_000.0);
    assert!(capped.cutting_speed < al.cutting_speed);
    assert!(library().iter().all(|t| t.validate().is_ok()));
}

#[test]
fn commands_have_schemas_and_run_on_json() {
    let cmds = commands();
    let mut names: Vec<&str> = cmds.iter().map(|c| c.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), cmds.len());
    for c in &cmds {
        assert!(c.name.starts_with("cam."));
        assert_eq!(c.schema["type"], "object", "{}", c.name);
        for req in c.schema["required"].as_array().unwrap() {
            assert!(
                c.schema["properties"].get(req.as_str().unwrap()).is_some(),
                "{} requires an undeclared {req}",
                c.name
            );
        }
    }
    let tools = run("cam.tools", &serde_json::json!({})).unwrap();
    assert!(tools.as_array().unwrap().len() >= 10);
    let f = run(
        "cam.feeds",
        &serde_json::json!({"tool": Tool::flat(2, 6.0, 3), "material": "pom"}),
    )
    .unwrap();
    assert!(f["rpm"].as_f64().unwrap() > 0.0);
    let input = serde_json::to_value(pocket_params(
        PocketStrategy::Zigzag,
        Entry::Ramp { angle: 4.0 },
    ))
    .unwrap();
    let tp = run("cam.pocket", &input).unwrap();
    let prog = serde_json::json!({"name": "json", "safe_z": SAFE, "toolpaths": [tp]});
    let g = run(
        "cam.post",
        &serde_json::json!({"program": prog, "post": "grbl"}),
    )
    .unwrap();
    assert!(g["gcode"].as_str().unwrap().contains("G1"));
    let s = run("cam.simulate", &serde_json::json!({"program": prog, "stock": {"min": [-5, -5, -10], "max": [55, 35, 0]}, "cell": 0.5})).unwrap();
    assert_eq!(s["report"]["collisions"].as_array().unwrap().len(), 0);
    assert!(matches!(
        run("cam.nope", &serde_json::json!({})),
        Err(CamError::Invalid(_))
    ));
    assert!(matches!(
        run("cam.pocket", &serde_json::json!({"profile": 3})),
        Err(CamError::Invalid(_))
    ));
}

#[test]
fn json_round_trip_is_exact() {
    let (prog, _) = sample_program();
    let s = serde_json::to_string(&prog).unwrap();
    let back: Program = serde_json::from_str(&s).unwrap();
    assert_eq!(back, prog);
}

#[test]
fn bad_inputs_are_refused() {
    let mut p = pocket_params(PocketStrategy::Offset, Entry::Plunge);
    p.cut.tool = Tool::drill(8, 5.0);
    assert!(pocket(&p).is_err());
    let mut p = pocket_params(PocketStrategy::Offset, Entry::Plunge);
    p.profile = Profile::rect(0.0, 0.0, 4.0, 4.0);
    assert!(
        pocket(&p).is_err(),
        "a 6 mm tool does not fit a 4 mm pocket"
    );
    let mut p = pocket_params(PocketStrategy::Offset, Entry::Plunge);
    p.cut.bottom = -40.0;
    assert!(pocket(&p).is_err(), "deeper than the flutes");
}
