mod common;

use common::*;
use std::f64::consts::SQRT_2;
use viaform_router::demo;
use viaform_router::geom::{Pt, mm, polyline_length};
use viaform_router::model::{Item, Keepout, net_length_mm};
use viaform_router::pair;
use viaform_router::router::{Mode, Router, StartParams};
use viaform_router::tune::TuneParams;
use viaform_router::walk::MARGIN;

/// Clearance 0.2 + via radius 0.3 + half width 0.1 + the hull margin.
const R: f64 = 600_000.0 + MARGIN as f64;

#[test]
fn walkaround_shortest_path_round_one_via() {
    let (b, _) = demo::walk_case();
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(0.0, 0.0), Mode::Walkaround);
    let rep = r.move_to(Pt::mm(10.0, 0.0)).unwrap();
    assert!(rep.reached);
    // Straight, 45 degrees up to the octagon's flat side, along it, 45 degrees down.
    let want = 10e6 + 2.0 * R * (SQRT_2 - 1.0);
    let got = polyline_length(&rep.head);
    assert!((got - want).abs() < 5.0, "length {got} nm, expected {want} nm");
    assert_eq!(rep.head.len(), 4, "{:?}", rep.head);
    assert_clean(&r.preview(), "walkaround");
}

#[test]
fn walkaround_takes_the_open_side_and_straight_lines_when_free() {
    let (mut b, _) = demo::walk_case();
    // A second via just above the first closes the upper side (no room between them).
    let obs = b.net_by_name("OBS").unwrap();
    demo::via(&mut b, obs, Pt::mm(5.0, -1.0));
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(0.0, 0.0), Mode::Walkaround);
    let rep = r.move_to(Pt::mm(10.0, 0.0)).unwrap();
    assert!(rep.reached);
    assert!(rep.head.iter().all(|p| p.y >= 0), "goes round the open (lower, +y) side: {:?}", rep.head);
    let want = 10e6 + 2.0 * R * (SQRT_2 - 1.0);
    assert!((polyline_length(&rep.head) - want).abs() < 5.0);
    assert_clean(&r.preview(), "walkaround two vias");
    // A free run is the plain dogleg.
    let rep = r.move_to(Pt::mm(3.0, -4.0)).unwrap();
    assert_eq!(rep.head, vec![Pt::mm(0.0, 0.0), Pt::mm(3.0, -3.0), Pt::mm(3.0, -4.0)]);
}

#[test]
fn walkaround_round_a_wall_and_a_keepout() {
    let (mut b, _) = demo::walk_case();
    b.add(Item::Keepout(Keepout {
        outline: vec![Pt::mm(2.0, -3.0), Pt::mm(3.0, -3.0), Pt::mm(3.0, 3.0), Pt::mm(2.0, 3.0)],
        layers: 1,
    }));
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(0.0, 0.0), Mode::Walkaround);
    let rep = r.move_to(Pt::mm(10.0, 0.0)).unwrap();
    assert!(rep.reached);
    // Round the 6 mm wall: up to y = -(3 + 0.1 + margin) at least once.
    assert!(rep.head.iter().any(|p| p.y.abs() > mm(3.0)));
    assert_clean(&r.preview(), "keep-out");
    // A blocked goal: the path ends at the nearest reachable point, still legal.
    let rep = r.move_to(Pt::mm(2.5, 0.0)).unwrap();
    assert!(!rep.reached);
    assert_eq!(rep.status, "blocked");
    assert_clean(&r.preview(), "blocked goal");
}

#[test]
fn differential_pair_keeps_its_gap_while_shoving() {
    let (b, p, n) = demo::pair_case();
    let nb = b.net_by_name("NB").unwrap();
    let before_nb = lines(&b, nb);
    let mut r = Router::new(b);
    let mut sp = StartParams::new(Pt::mm(2.0, 4.825), 0, Mode::Shove);
    sp.pair_at = Some(Pt::mm(2.0, 5.175));
    r.start(sp).unwrap();
    let rep = r.move_to(Pt::mm(16.0, 5.9)).unwrap();
    assert_eq!(rep.status, "ok", "{rep:?}");
    assert!(rep.stats.lines_moved >= 1, "the neighbour track is pushed");
    let preview = r.preview();
    assert_ne!(lines(&preview, nb), before_nb);
    assert_clean(&preview, "pair shove");
    // ecadpro pair check: every coupled sample at the 0.15 mm gap (to the nanometre rounding).
    let head_n = rep.head_n.clone().unwrap();
    let chk = pair::check(&rep.head, &head_n, mm(0.2), &pair::gap_rule(mm(0.15))).unwrap();
    assert!(chk.gap_min >= 0.15 - 2e-6, "gap min {}", chk.gap_min);
    assert!(chk.coupled_length > 0.95 * chk.length_p.min(chk.length_n), "{chk:?}");
    // On the straight run the gap is exact.
    assert_eq!(rep.head[0].y, mm(4.825));
    assert_eq!(head_n[0].y, mm(5.175));
    assert_eq!(rep.head[1].y, mm(4.825));
    assert_eq!(head_n[1].y, mm(5.175));
    r.commit().unwrap();
    assert_eq!(lines(&r.board, p).len(), 1);
    assert_eq!(lines(&r.board, n).len(), 1);
}

#[test]
fn tune_a_single_track_to_a_target_length() {
    let (b, nets, _) = demo::bundle(3);
    let original = b.clone();
    let mut r = Router::new(b);
    let rep = r
        .tune(&TuneParams { net: Some(nets[2]), target: Some(30.0), ..Default::default() })
        .unwrap();
    assert!(rep.reached, "{rep:?}");
    assert!(rep.bumps >= 1);
    let l = net_length_mm(r.board.items(), nets[2]);
    assert!((l - 30.0).abs() < 0.011, "net length {l}");
    assert_clean(&r.board, "after tuning");
    // Match another net's length.
    let rep = r
        .tune(&TuneParams { net: Some(nets[0]), match_net: Some(nets[2]), ..Default::default() })
        .unwrap();
    // The top track has no free room on its upper side? It has: the board edge is far.
    assert!(rep.length_after > rep.length_before);
    assert_clean(&r.board, "after matching");
    r.undo().unwrap();
    r.undo().unwrap();
    assert_eq!(r.board, original);
}

#[test]
fn tune_a_pair_keeps_the_gap() {
    let (b, p, _n) = demo::pair_case();
    let mut r = Router::new(b);
    let mut sp = StartParams::new(Pt::mm(2.0, 4.825), 0, Mode::Shove);
    sp.pair_at = Some(Pt::mm(2.0, 5.175));
    r.start(sp).unwrap();
    r.move_to(Pt::mm(16.0, 5.0)).unwrap();
    r.commit().unwrap();
    let rep = r
        .tune(&TuneParams { net: Some(p), pair: true, target: Some(20.0), ..Default::default() })
        .unwrap();
    assert!(rep.reached, "{rep:?}");
    let pr = rep.pair.unwrap();
    assert!(pr["gap_min"].as_f64().unwrap() >= 0.15 - 2e-6, "{pr}");
    // A straight pair meandered as one: both lines gain the same length.
    assert!(pr["skew"].as_f64().unwrap() < 1e-5, "{pr}");
    assert_clean(&r.board, "pair tuned");
}

#[test]
fn via_changes_layer_and_shoves() {
    let (b, nets, sig) = demo::bundle(4);
    for mode in [Mode::Walkaround, Mode::Shove] {
        let mut r = Router::new(b.clone());
        start(&mut r, Pt::mm(15.0, 1.0), mode);
        r.move_to(Pt::mm(15.0, 3.5)).unwrap();
        let at = r.via(1).unwrap();
        assert_eq!(at, Pt::mm(15.0, 3.5));
        let rep = r.move_to(Pt::mm(15.0, 9.0)).unwrap();
        assert!(rep.reached, "{mode:?} {rep:?}");
        let c = r.commit().unwrap();
        assert_eq!(c["vias"].as_array().unwrap().len(), 1);
        assert_clean(&r.board, "via route");
        // On the bottom layer nothing was in the way: bundle untouched.
        for n in &nets {
            assert_eq!(lines(&r.board, *n), lines(&b, *n));
        }
        let segs_b: usize = r
            .board
            .items()
            .values()
            .filter(|i| matches!(i, Item::Segment(s) if s.net == sig && s.layer == 1))
            .count();
        assert_eq!(segs_b, 1);
    }
    // In shove mode on the top layer, a via dropped inside the bundle pushes the tracks.
    let mut r = Router::new(b.clone());
    start(&mut r, Pt::mm(15.0, 1.0), Mode::Shove);
    assert_eq!(r.move_to(Pt::mm(15.0, 5.3)).unwrap().status, "ok");
    r.via(1).unwrap();
    assert_clean(&r.preview(), "via in the bundle");
}
