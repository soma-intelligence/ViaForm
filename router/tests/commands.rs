mod common;

use common::*;
use serde_json::{Value, json};
use std::time::Instant;
use viaform_router::commands::{COMMANDS, catalogue, run, schema};
use viaform_router::demo;
use viaform_router::geom::Pt;
use viaform_router::model::Board;
use viaform_router::router::{Mode, Router};

fn script() -> Vec<(&'static str, Value)> {
    vec![
        ("route.start", json!({"at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu", "mode": "shove"})),
        ("route.move", json!({"to": {"x": 14.0, "y": 6.0}})),
        ("route.move", json!({"to": {"x": 15.5, "y": 7.3}})),
        ("route.commit", json!({})),
        ("route.start", json!({"at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu", "net": "SIG", "mode": "walkaround"})),
        ("route.move", json!({"to": {"x": 22.0, "y": 3.0}})),
        ("route.cancel", json!({})),
        ("route.tune", json!({"net": "B4", "target": 29.0})),
        ("board.check", json!({})),
    ]
}

fn run_script() -> (String, Vec<Value>) {
    let (b, _, _) = demo::bundle(5);
    let mut r = Router::new(b);
    let mut replies = Vec::new();
    for (id, p) in script() {
        replies.push(run(&mut r, id, &p).unwrap_or_else(|e| panic!("{id}: {e:?}")));
    }
    (serde_json::to_string(&r.board).unwrap(), replies)
}

#[test]
fn same_inputs_same_board() {
    let (a, ra) = run_script();
    let (b, rb) = run_script();
    assert_eq!(a, b);
    assert_eq!(ra, rb);
    assert_eq!(ra.last().unwrap()["ok"], json!(true));
}

#[test]
fn every_command_has_a_schema_and_checks_its_input() {
    for c in COMMANDS {
        let s = schema(c).unwrap();
        assert_eq!(s["title"], json!(c));
        assert_eq!(s["type"], json!("object"));
    }
    assert_eq!(catalogue().as_array().unwrap().len(), COMMANDS.len());
    let mut r = Router::default();
    let e = run(&mut r, "route.move", &json!({})).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    let e = run(&mut r, "route.start", &json!({"at": {"x": 0, "y": 0}, "layer": "F.Cu", "mode": "teleport"})).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    let e = run(&mut r, "route.nope", &json!({})).unwrap_err();
    assert_eq!(e.code, "unknown_command");
    let e = run(&mut r, "route.commit", &json!({})).unwrap_err();
    assert_eq!(e.code, "no_route");
    let e = run(&mut r, "route.start", &json!({"at": {"x": 0, "y": 0}, "layer": "F.Cu"})).unwrap_err();
    assert_eq!(e.code, "cannot_start", "no net under the point");
}

#[test]
fn board_json_round_trip_and_load() {
    let (b, _, _) = demo::pair_case();
    let j = b.to_json();
    let back = Board::from_json(&j).unwrap();
    assert_eq!(back, b);
    assert_eq!(serde_json::to_string(&back).unwrap(), serde_json::to_string(&b).unwrap());
    let mut r = Router::default();
    run(&mut r, "board.load", &json!({"board": j})).unwrap();
    assert_eq!(r.board, b);
    let got = run(&mut r, "board.get", &json!({})).unwrap();
    assert_eq!(Board::from_json(&got).unwrap(), b);
    run(&mut r, "history.undo", &json!({})).unwrap();
    assert_eq!(r.board.items().len(), 0);
    let e = run(&mut r, "board.load", &json!({"board": {"layers": ["F.Cu"], "items": [{"id": 1, "kind": "segment", "net": 1, "layer": "X.Cu", "a": {"x": 0, "y": 0}, "b": {"x": 1, "y": 0}, "width": 0.2}]}})).unwrap_err();
    assert_eq!(e.code, "bad_board");
}

#[test]
fn pair_and_via_commands() {
    let (b, _, _) = demo::pair_case();
    let mut r = Router::new(b);
    run(&mut r, "route.start", &json!({"at": {"x": 2.0, "y": 4.825}, "layer": "F.Cu", "pair": {"at_n": {"x": 2.0, "y": 5.175}}})).unwrap();
    let rep = run(&mut r, "route.move", &json!({"to": {"x": 12.0, "y": 5.0}})).unwrap();
    assert_eq!(rep["status"], json!("ok"));
    assert!(rep["pair"]["gap_min"].as_f64().unwrap() > 0.1499);
    let e = run(&mut r, "route.via", &json!({"layer": "B.Cu"})).unwrap_err();
    assert_eq!(e.code, "via_refused");
    run(&mut r, "route.commit", &json!({})).unwrap();
    let t = run(&mut r, "route.tune", &json!({"net": "USB_N", "pair": true, "target": 14.0})).unwrap();
    assert_eq!(t["reached"], json!(true), "{t}");
    assert_eq!(run(&mut r, "board.check", &json!({})).unwrap()["ok"], json!(true));
}

/// Indicative timing: one shove step (a move that pushes 8 tracks or more) on a board of a few
/// thousand segments. Each position is computed three times and the best time is kept, so
/// that other processes on the machine do not decide the result; the median of the twelve
/// positions must stay under one 60 Hz frame.
#[test]
fn shove_step_is_interactive() {
    let (b, _) = demo::dense(60, 50);
    let n = segment_count(&b);
    assert_eq!(n, 3000);
    let mut r = Router::new(b);
    start(&mut r, Pt::mm(14.5, 1.0), Mode::Shove);
    let mut times = Vec::new();
    for k in 0..12 {
        let x = 14.5 + 0.1 * (k % 4) as f64;
        let y = 5.0 + 0.6 * 7.0 + 0.3 + 0.05 * (k % 3) as f64;
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let t0 = Instant::now();
            let rep = r.move_to(Pt::mm(x, y)).unwrap();
            best = best.min(t0.elapsed().as_secs_f64() * 1e3);
            assert_eq!(rep.status, "ok", "{rep:?}");
            assert!(rep.stats.lines_moved >= 8, "{:?}", rep.stats);
        }
        times.push(best);
    }
    assert_clean(&r.preview(), "dense shove");
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    println!("shove step on {n} segments: median {median:.2} ms, min {:.2}, max {:.2}", times[0], times[times.len() - 1]);
    assert!(median < 16.0, "median shove step {median:.2} ms");
}
