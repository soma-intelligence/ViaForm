//! Meanders reach the target within tolerance, without self-intersection, spacing or
//! clearance violations, and stay in their zone.

use viaform_ecadpro::geom::{P, length, segment_segment, segments_intersect};
use viaform_ecadpro::meander::{Obstacle, Options, Side, Style, tune, validate};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P> {
    vec![
        P::new(x0, y0),
        P::new(x1, y0),
        P::new(x1, y1),
        P::new(x0, y1),
    ]
}

/// Independent checks, not using the module's validator.
fn assert_clean(pts: &[P], width: f64, spacing: f64, zone: &[P]) {
    let n = pts.len();
    for i in 0..n - 1 {
        for j in i + 2..n - 1 {
            assert!(
                !segments_intersect(pts[i], pts[i + 1], pts[j], pts[j + 1]),
                "segments {i} and {j} cross"
            );
        }
    }
    // Parallel runs: any two segments that are parallel and do not share a vertex keep
    // width + spacing between centrelines.
    for i in 0..n - 1 {
        for j in i + 2..n - 1 {
            let (a, b) = (pts[i + 1].minus(pts[i]), pts[j + 1].minus(pts[j]));
            if a.cross(b).abs() < 1e-9 * a.norm() * b.norm() && a.dot(b) < 0.0 {
                let d = segment_segment(pts[i], pts[i + 1], pts[j], pts[j + 1]);
                assert!(
                    d >= width + spacing - 1e-5,
                    "antiparallel runs {i}, {j} at {d}"
                );
            }
        }
    }
    for p in pts {
        assert!(
            viaform_ecadpro::geom::in_polygon(*p, zone),
            "{p:?} outside the zone"
        );
    }
}

#[test]
fn trombone_reaches_target() {
    let track = [P::new(0.0, 0.0), P::new(30.0, 0.0)];
    let zone = rect(-1.0, -0.5, 31.0, 3.0);
    for (miter, target) in [
        (0.0, 40.0),
        (0.5, 40.0),
        (0.75, 52.5),
        (1.0, 52.5),
        (0.5, 30.7),
    ] {
        let mut o = Options::new(0.2);
        o.side = Side::Left;
        o.miter = miter;
        let r = tune(&track, 0.15, target, Some(&zone), &[], &o).unwrap();
        assert!(r.reached, "miter {miter} target {target}: {r:?}");
        assert!(
            (length(&r.points) - target).abs() <= o.tolerance,
            "{}",
            length(&r.points)
        );
        assert!(r.violations.is_empty(), "{:?}", r.violations);
        assert_clean(&r.points, 0.15, 0.2, &zone);
        assert_eq!(r.points.first(), Some(&P::new(0.0, 0.0)));
        assert_eq!(r.points.last(), Some(&P::new(30.0, 0.0)));
        // Points on the nanometre grid.
        assert!(
            r.points
                .iter()
                .all(|p| (p.x * 1e6 - (p.x * 1e6).round()).abs() < 1e-6)
        );
    }
}

#[test]
fn sawtooth_reaches_target() {
    let track = [P::new(0.0, 0.0), P::new(20.0, 0.0)];
    let zone = rect(-1.0, -2.0, 21.0, 2.0);
    let mut o = Options::new(0.15);
    o.style = Style::Sawtooth;
    let r = tune(&track, 0.1, 25.0, Some(&zone), &[], &o).unwrap();
    assert!(r.reached, "{r:?}");
    assert!((r.length_after - 25.0).abs() <= o.tolerance);
    assert!(r.violations.is_empty(), "{:?}", r.violations);
    assert_clean(&r.points, 0.1, 0.15, &zone);
}

#[test]
fn auto_side_picks_room_and_obstacles_are_cleared() {
    let track = [P::new(0.0, 0.0), P::new(20.0, 0.0)];
    let zone = rect(-1.0, -3.0, 21.0, 3.0);
    // A track above at y = 1.2 limits the left side; the right side is free down to -3.
    let obstacle = Obstacle {
        points: vec![P::new(0.0, 1.2), P::new(20.0, 1.2)],
        width: 0.2,
    };
    let o = Options::new(0.2);
    let r = tune(
        &track,
        0.15,
        30.0,
        Some(&zone),
        std::slice::from_ref(&obstacle),
        &o,
    )
    .unwrap();
    assert!(r.reached && r.violations.is_empty(), "{r:?}");
    assert!(
        r.points.iter().all(|p| p.y <= 1e-9),
        "bumps went right (y < 0)"
    );
    // Forced to the left, bumps stay under the obstacle with clearance.
    let mut o = Options::new(0.2);
    o.side = Side::Left;
    let r = tune(
        &track,
        0.15,
        24.0,
        Some(&zone),
        std::slice::from_ref(&obstacle),
        &o,
    )
    .unwrap();
    assert!(r.violations.is_empty(), "{:?}", r.violations);
    let top = r.points.iter().map(|p| p.y).fold(f64::MIN, f64::max);
    assert!(top <= 1.2 - 0.1 - 0.075 - 0.2 + 1e-5, "top {top}");
}

#[test]
fn bent_track_is_meandered_on_its_segments() {
    let track = [P::new(0.0, 0.0), P::new(15.0, 0.0), P::new(15.0, 15.0)];
    let zone = rect(-1.0, -4.0, 19.0, 16.0);
    let mut o = Options::new(0.2);
    o.side = Side::Right; // outside of the corner
    let r = tune(&track, 0.15, 45.0, Some(&zone), &[], &o).unwrap();
    assert!(r.reached, "{r:?}");
    assert!(r.violations.is_empty(), "{:?}", r.violations);
    assert_clean(&r.points, 0.15, 0.2, &zone);
}

#[test]
fn small_zone_is_reported() {
    let track = [P::new(0.0, 0.0), P::new(10.0, 0.0)];
    let zone = rect(-1.0, -0.2, 11.0, 0.8);
    let mut o = Options::new(0.2);
    o.side = Side::Left;
    let r = tune(&track, 0.15, 30.0, Some(&zone), &[], &o).unwrap();
    assert!(!r.reached);
    assert!(r.length_after > 10.0 && r.length_after < 30.0);
    assert!(
        r.violations.iter().any(|v| v.contains("zone too small")),
        "{:?}",
        r.violations
    );
    // Too long already: untouched.
    let r = tune(&track, 0.15, 8.0, Some(&zone), &[], &o).unwrap();
    assert!(!r.reached && r.points.len() == 2);
}

#[test]
fn validator_rejects_bad_meanders() {
    // Legs 0.2 mm apart for 0.15 + 0.2 = 0.35 needed.
    let bad = vec![
        P::new(0.0, 0.0),
        P::new(1.0, 0.0),
        P::new(1.0, 2.0),
        P::new(1.2, 2.0),
        P::new(1.2, 0.0),
        P::new(3.0, 0.0),
    ];
    let v = validate(&bad, 0.15, 0.2, None, 0.0, &[], 0.2);
    assert!(v.iter().any(|m| m.starts_with("spacing")), "{v:?}");
    let crossing = vec![
        P::new(0.0, 0.0),
        P::new(5.0, 0.0),
        P::new(5.0, 3.0),
        P::new(2.0, -1.0),
    ];
    let v = validate(&crossing, 0.15, 0.2, None, 0.0, &[], 0.2);
    assert!(v.iter().any(|m| m.contains("self-intersection")), "{v:?}");
    let ok = vec![
        P::new(0.0, 0.0),
        P::new(1.0, 0.0),
        P::new(1.0, 2.0),
        P::new(1.35, 2.0),
        P::new(1.35, 0.0),
        P::new(3.0, 0.0),
    ];
    assert!(validate(&ok, 0.15, 0.2, None, 0.0, &[], 0.2).is_empty());
}
