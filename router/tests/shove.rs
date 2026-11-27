mod common;

use common::*;
use viaform_router::demo;
use viaform_router::geom::{Pt, mm};
use viaform_router::model::{Item, Via};
use viaform_router::router::{Mode, Router, StartParams};
use viaform_router::shove::ShoveError;

#[test]
fn chain_shove_through_a_bundle_of_parallel_tracks() {
    let (b, nets, _) = demo::bundle(6);
    let original = b.clone();
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(15.0, 1.0), Mode::Shove);
    let rep = r.move_to(Pt::mm(15.0, 7.5)).unwrap();
    assert_eq!(rep.status, "ok", "{rep:?}");
    assert!(rep.reached);
    assert_eq!(rep.stats.lines_moved, 6, "every track of the bundle moves, the last one by chain");
    let preview = r.preview();
    assert_clean(&preview, "after the shove");
    // Each track now dips below its old position around the head, ends unchanged.
    for (i, net) in nets.iter().enumerate() {
        let y0 = mm(5.0 + 0.6 * i as f64);
        let ls = lines(&preview, *net);
        assert_eq!(ls.len(), 1);
        let l = &ls[0];
        assert_eq!(l[0], Pt::mm(2.0, 5.0 + 0.6 * i as f64));
        assert_eq!(*l.last().unwrap(), Pt::mm(28.0, 5.0 + 0.6 * i as f64));
        assert!(l.iter().map(|p| p.y).max().unwrap() > mm(7.5), "track {i} hugs the head tip");
        assert!(l.iter().all(|p| p.y >= y0), "track {i} only moves away from the head");
    }
    // Deeper tracks dip deeper: the chain keeps the bundle's order.
    let depth: Vec<i64> = nets.iter().map(|n| lines(&preview, *n)[0].iter().map(|p| p.y).max().unwrap()).collect();
    assert!(depth.windows(2).all(|w| w[0] < w[1]), "{depth:?}");
    r.commit().unwrap();
    assert_clean(&r.board, "after commit");
    r.undo().unwrap();
    assert_eq!(r.board, original, "undo restores the snapshot");
    r.redo().unwrap();
    assert_clean(&r.board, "after redo");
}

#[test]
fn pushed_tracks_spring_back_when_the_cursor_leaves() {
    let (b, nets, _) = demo::bundle(4);
    let mut r = Router::new(b.clone());
    start(&mut r, Pt::mm(15.0, 1.0), Mode::Shove);
    assert_eq!(r.move_to(Pt::mm(15.0, 6.5)).unwrap().status, "ok");
    assert_ne!(lines(&r.preview(), nets[0]), lines(&b, nets[0]));
    let rep = r.move_to(Pt::mm(15.0, 3.0)).unwrap();
    assert_eq!(rep.stats.lines_moved, 0);
    for n in &nets {
        assert_eq!(lines(&r.preview(), *n), lines(&b, *n));
    }
}

#[test]
fn no_violation_after_any_shove_step() {
    let (b, _, _) = demo::bundle(5);
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(15.0, 1.0), Mode::Shove);
    // A deterministic wander of the cursor over the bundle.
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut ok = 0;
    for _ in 0..40 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let x = 8.0 + ((seed >> 33) % 1400) as f64 / 100.0;
        let y = 2.0 + ((seed >> 17) % 700) as f64 / 100.0;
        let rep = r.move_to(Pt::mm(x, y)).unwrap();
        if rep.status == "ok" {
            ok += 1;
        }
        assert_eq!(rep.violations, 0);
        assert_clean(&r.preview(), &format!("cursor ({x}, {y}) {}", rep.status));
    }
    assert!(ok > 10, "most positions are reachable ({ok}/40)");
}

#[test]
fn refuses_cleanly_when_a_pad_is_in_the_way() {
    // Track T between two pads; the head comes down right next to T's start pad.
    let mut b = demo::empty();
    let sig = b.add_net("SIG", "default");
    let t = b.add_net("T", "default");
    demo::pad(&mut b, sig, Pt::mm(0.3, 1.0), 0.4);
    demo::pad(&mut b, t, Pt::mm(0.0, 5.0), 0.4);
    demo::pad(&mut b, t, Pt::mm(10.0, 5.0), 0.4);
    demo::track(&mut b, t, &[Pt::mm(0.0, 5.0), Pt::mm(10.0, 5.0)], 0);
    let before = lines(&b, t);
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(0.3, 1.0), Mode::Shove);
    let rep = r.move_to(Pt::mm(0.3, 6.0)).unwrap();
    assert_eq!(rep.status, "blocked");
    assert!(!rep.reached);
    assert!(matches!(rep.error, Some(ShoveError::Fixed { .. }) | Some(ShoveError::Anchored { .. })), "{rep:?}");
    // The head stopped short, nothing broke, the anchored track did not move.
    assert!(rep.head.last().unwrap().y < mm(5.0));
    assert_clean(&r.preview(), "after a refused shove");
    assert_eq!(lines(&r.preview(), t), before);
}

#[test]
fn refuses_to_move_an_anchored_track_end() {
    // A track with a free (anchored) end right under the head.
    let mut b = demo::empty();
    let sig = b.add_net("SIG", "default");
    let t = b.add_net("T", "default");
    demo::pad(&mut b, sig, Pt::mm(1.0, 1.0), 0.4);
    demo::pad(&mut b, t, Pt::mm(10.0, 5.0), 0.4);
    demo::track(&mut b, t, &[Pt::mm(1.0, 5.0), Pt::mm(10.0, 5.0)], 0);
    let mut r = Router::new(b.clone());
    start(&mut r, Pt::mm(1.0, 1.0), Mode::Shove);
    let rep = r.move_to(Pt::mm(1.0, 7.0)).unwrap();
    assert_eq!(rep.status, "blocked");
    assert!(matches!(rep.error, Some(ShoveError::Anchored { .. })), "{rep:?}");
    assert_clean(&r.preview(), "anchored");
    assert_eq!(lines(&r.preview(), t), lines(&b, t));
}

#[test]
fn iteration_limit_refuses_and_rolls_back() {
    let (b, nets, _) = demo::bundle(6);
    let mut r = Router::new(b.clone());
    let mut sp = StartParams::new(Pt::mm(15.0, 1.0), 0, Mode::Shove);
    sp.max_iterations = 2;
    r.start(sp).unwrap();
    let rep = r.move_to(Pt::mm(15.0, 7.5)).unwrap();
    assert_eq!(rep.status, "blocked");
    assert!(matches!(rep.error, Some(ShoveError::IterationLimit { limit: 2 })), "{rep:?}");
    assert_clean(&r.preview(), "limit");
    // The retreat found a shallower legal position that moves at most two tracks.
    assert!(rep.stats.lines_moved <= 2);
    r.cancel().unwrap();
    assert_eq!(r.board, b);
    let _ = nets;
}

#[test]
fn pushes_a_via_and_drags_its_track() {
    let mut b = demo::empty();
    let sig = b.add_net("SIG", "default");
    let x = b.add_net("X", "default");
    demo::pad(&mut b, sig, Pt::mm(5.0, 1.0), 0.4);
    let via = b.add(Item::Via(Via { net: x, at: Pt::mm(5.4, 5.0), diameter: mm(0.6), drill: mm(0.3), locked: false }));
    demo::pad(&mut b, x, Pt::mm(12.0, 5.0), 0.4);
    demo::track(&mut b, x, &[Pt::mm(5.4, 5.0), Pt::mm(12.0, 5.0)], 1);
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(5.0, 1.0), Mode::Shove);
    let rep = r.move_to(Pt::mm(5.0, 6.0)).unwrap();
    assert_eq!(rep.status, "ok", "{rep:?}");
    assert_eq!(rep.stats.vias_moved, 1);
    let p = r.preview();
    let Some(Item::Via(v)) = p.item(via) else { panic!("via kept") };
    assert!(v.at.x > mm(5.4), "via pushed away from the head: {:?}", v.at);
    let l = &lines(&p, x)[0];
    assert!(l.contains(&v.at), "the track still ends on the via");
    assert_clean(&p, "via push");
}

#[test]
fn arc_tracks_are_obstacles_that_never_move() {
    let mut b = demo::empty();
    let sig = b.add_net("SIG", "default");
    let a = b.add_net("A", "default");
    demo::pad(&mut b, sig, Pt::mm(5.0, 1.0), 0.4);
    b.add(Item::Arc(viaform_router::model::ArcTrack {
        net: a,
        layer: 0,
        start: Pt::mm(3.0, 5.0),
        mid: Pt::mm(5.0, 3.0),
        end: Pt::mm(7.0, 5.0),
        width: mm(0.2),
        locked: false,
    }));
    let mut r = Router::new(b.clone());
    start(&mut r, Pt::mm(5.0, 1.0), Mode::Shove);
    let rep = r.move_to(Pt::mm(5.0, 4.0)).unwrap();
    assert_eq!(rep.status, "blocked");
    assert!(matches!(rep.error, Some(ShoveError::Fixed { ref kind, .. }) if kind == "arc"), "{rep:?}");
    assert_clean(&r.preview(), "arc");
    r.cancel().unwrap();
    // Walkaround goes round it.
    start(&mut r, Pt::mm(5.0, 1.0), Mode::Walkaround);
    let rep = r.move_to(Pt::mm(5.0, 6.0)).unwrap();
    assert!(rep.reached, "{rep:?}");
    assert_clean(&r.preview(), "walk round the arc");
}
