//! `viaform-router`: demo and script runner.
//!
//! * `viaform-router demo <dir>`: runs the built-in scenarios and writes before/after SVGs.
//! * `viaform-router run <script.json> <dir>`: `{"board": {...}, "commands": [{"id", "params"}]}`,
//!   writes `before.svg`, `after.svg` and prints each reply.
//! * `viaform-router schema`: prints every command with its JSON Schema.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use viaform_router::commands::{catalogue, run};
use viaform_router::router::Router;
use viaform_router::{demo, svg};

fn write(dir: &Path, name: &str, body: &str) {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap_or_else(|e| panic!("cannot write {}: {e}", p.display()));
    println!("wrote {}", p.display());
}

fn script(r: &mut Router, cmds: &[(&str, Value)]) {
    for (id, p) in cmds {
        match run(r, id, p) {
            Ok(v) => {
                let s = v.to_string();
                println!("{id}: {}", if s.len() > 300 { format!("{}...", &s[..300]) } else { s });
            }
            Err(e) => println!("{id}: error {} {}", e.code, e.message),
        }
    }
}

fn scenario(dir: &Path, name: &str, board: viaform_router::model::Board, cmds: &[(&str, Value)]) {
    let mut r = Router::new(board);
    write(dir, &format!("{name}-before.svg"), &svg::render(&r.board, &format!("{name}: before")));
    script(&mut r, cmds);
    write(dir, &format!("{name}-after.svg"), &svg::render(&r.preview(), &format!("{name}: after")));
}

fn demo_all(dir: &Path) {
    std::fs::create_dir_all(dir).expect("output dir");
    let (b, _, _) = demo::bundle(6);
    scenario(dir, "shove-bundle", b, &[
        ("route.start", json!({"at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu", "mode": "shove"})),
        ("route.move", json!({"to": {"x": 15.0, "y": 7.5}})),
        ("route.commit", json!({})),
        ("board.check", json!({})),
    ]);
    let (b, _) = demo::walk_case();
    scenario(dir, "walkaround", b, &[
        ("route.start", json!({"at": {"x": 0.0, "y": 0.0}, "layer": "F.Cu", "mode": "walkaround"})),
        ("route.move", json!({"to": {"x": 10.0, "y": 0.0}})),
        ("route.commit", json!({})),
    ]);
    let (b, _, _) = demo::pair_case();
    scenario(dir, "diff-pair", b, &[
        ("route.start", json!({"at": {"x": 2.0, "y": 4.825}, "layer": "F.Cu", "mode": "shove", "pair": {"at_n": {"x": 2.0, "y": 5.175}}})),
        ("route.move", json!({"to": {"x": 16.0, "y": 5.9}})),
        ("route.commit", json!({})),
        ("route.tune", json!({"net": "USB_P", "pair": true, "target": 20.0})),
        ("board.check", json!({})),
    ]);
    let (b, nets, _) = demo::bundle(3);
    scenario(dir, "tune", b, &[
        ("route.tune", json!({"net": nets[2], "target": 30.0})),
        ("board.check", json!({})),
    ]);
    let (b, _, _) = demo::bundle(4);
    scenario(dir, "via", b, &[
        ("route.start", json!({"at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu", "mode": "walkaround"})),
        ("route.move", json!({"to": {"x": 15.0, "y": 3.5}})),
        ("route.via", json!({"layer": "B.Cu"})),
        ("route.move", json!({"to": {"x": 15.0, "y": 9.0}})),
        ("route.commit", json!({})),
        ("board.check", json!({})),
    ]);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("demo") => demo_all(&PathBuf::from(args.get(2).map(String::as_str).unwrap_or("router-demo"))),
        Some("schema") => println!("{}", serde_json::to_string_pretty(&catalogue()).expect("json")),
        Some("run") if args.len() >= 4 => {
            let text = std::fs::read_to_string(&args[2]).expect("script file");
            let v: Value = serde_json::from_str(&text).expect("script JSON");
            let board = viaform_router::model::Board::from_json(&v["board"]).expect("board");
            let dir = PathBuf::from(&args[3]);
            std::fs::create_dir_all(&dir).expect("output dir");
            let mut r = Router::new(board);
            write(&dir, "before.svg", &svg::render(&r.board, "before"));
            let cmds: Vec<(String, Value)> = v["commands"]
                .as_array()
                .map(|a| a.iter().map(|c| (c["id"].as_str().unwrap_or("").to_string(), c.get("params").cloned().unwrap_or(json!({})))).collect())
                .unwrap_or_default();
            let refs: Vec<(&str, Value)> = cmds.iter().map(|(i, p)| (i.as_str(), p.clone())).collect();
            script(&mut r, &refs);
            write(&dir, "after.svg", &svg::render(&r.preview(), "after"));
        }
        _ => {
            eprintln!("usage: viaform-router demo <dir> | run <script.json> <dir> | schema");
            std::process::exit(2);
        }
    }
}
