//! Run a fluid case from the command line through the JSON facade, the same calls the app makes.
//!
//! `cargo run --release -p viaform-fluid --features gpu --example case -- <file.json> [out_dir] [--estimate] [--set key=value ...]`
//!
//! The file holds either a case, `{"case": ...}`, `{"cases": [...]}`, or a facade call
//! `{"op": "template", "params": {...}}` that yields one or two cases. `--set` overrides a
//! template parameter (JSON value, for example `--set cells_per_diameter=440 --set levels=5`).
//! Progress goes to stderr; each result is written to `<out_dir>/<name>.json`.

use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn call(op: &str, params: &Value) -> Value {
    match viaform_fluid::call(op, params) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{op} failed: {e}");
            std::process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: case <file.json> [out_dir] [--estimate] [--set key=value ...]");
        std::process::exit(2);
    };
    let mut out_dir = std::path::PathBuf::from("fluid-out");
    let mut estimate_only = false;
    let mut sets: Vec<(String, Value)> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--estimate" => estimate_only = true,
            "--set" => {
                i += 1;
                let (k, v) = args[i].split_once('=').expect("--set key=value");
                let v = serde_json::from_str(v).unwrap_or(Value::String(v.into()));
                sets.push((k.to_string(), v));
            }
            other => out_dir = other.into(),
        }
        i += 1;
    }
    let mut input: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("read case file")).expect("JSON");
    // Relative mesh paths in examples are relative to the repository root.
    if let Some(op) = input.get("op").and_then(Value::as_str).map(str::to_string) {
        if let Some(p) = input["params"].get_mut("params").and_then(Value::as_object_mut) {
            for (k, v) in &sets {
                p.insert(k.clone(), v.clone());
            }
        }
        input = call(&op, &input["params"]);
    }
    let cases: Vec<Value> = if let Some(c) = input.get("cases").and_then(Value::as_array) {
        c.clone()
    } else if let Some(c) = input.get("case") {
        vec![c.clone()]
    } else {
        vec![input]
    };
    std::fs::create_dir_all(&out_dir).expect("out dir");
    for (k, case) in cases.iter().enumerate() {
        let name = case
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| case["bodies"][0].get("name").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| format!("case{k}"));
        let file = name.replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        let v = call("validate", &json!({ "case": case }));
        for w in v["warnings"].as_array().into_iter().flatten().chain(v["errors"].as_array().into_iter().flatten()) {
            eprintln!("[{name}] {}: {}", w["code"].as_str().unwrap_or("?"), w["message"].as_str().unwrap_or(""));
        }
        let est = call("estimate", &json!({ "case": case }));
        eprintln!("[{name}] estimate: {}", serde_json::to_string(&est).unwrap());
        std::fs::write(out_dir.join(format!("{file}.case.json")), serde_json::to_string_pretty(case).unwrap()).unwrap();
        if estimate_only || !v["ok"].as_bool().unwrap_or(false) {
            continue;
        }
        let job = call("start", &json!({ "case": case }));
        let id = job["job"].clone();
        let t0 = Instant::now();
        let mut since = 0;
        let mut last_print = Instant::now() - Duration::from_secs(60);
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let p = call("poll", &json!({ "job": id, "since": since }));
            if let Some(n) = p.get("next").and_then(Value::as_u64) {
                since = n;
            }
            let state = p["state"].as_str().unwrap_or("?").to_string();
            if last_print.elapsed() > Duration::from_secs(30) || state != "running" {
                last_print = Instant::now();
                eprintln!("[{name}] {:.0} s {state} {}", t0.elapsed().as_secs_f64(), serde_json::to_string(&p["progress"]).unwrap());
            }
            if state != "running" && state != "cancelling" {
                break;
            }
        }
        let r = call("result", &json!({ "job": id }));
        std::fs::write(out_dir.join(format!("{file}.json")), serde_json::to_string(&r).unwrap()).unwrap();
        eprintln!("[{name}] done in {:.0} s, written to {}", t0.elapsed().as_secs_f64(), out_dir.join(format!("{file}.json")).display());
    }
}
