//! `ecadpro`: demonstration CLI over the `ecad.*` commands.
//!
//! ```text
//! ecadpro demo                              a walk through a JLCPCB four-layer board
//! ecadpro templates                         built-in stackups
//! ecadpro run ecad.<command> params.json|-  any command, raw JSON in and out
//! ecadpro schema [ecad.<command>]           input and output schemas
//! ```

use std::io::Read;
use std::process::ExitCode;

use serde_json::{Value, json};
use viaform_ecadpro::commands;

const USAGE: &str = "usage:
  ecadpro demo
  ecadpro templates
  ecadpro run COMMAND PARAMS.json|-
  ecadpro schema [COMMAND]";

fn call(id: &str, p: Value) -> Result<Value, String> {
    commands::run(id, &p).map_err(|e| e.to_string())
}

fn demo() -> Result<(), String> {
    let t = "jlcpcb_4l_jlc04161h_7628";
    println!("Stackup {t}");
    let v = call("ecad.stackup.validate", json!({"template": t}))?;
    println!(
        "  valid: {}, thickness {:.3} mm, layers {}",
        v["valid"],
        v["thickness_mm"].as_f64().unwrap_or(0.0),
        v["copper_layers"]
    );

    let s = call(
        "ecad.impedance.solve",
        json!({"template": t, "layer": "F.Cu", "width": 0.2, "target": 50.0}),
    )?;
    println!(
        "50 ohm microstrip on F.Cu: width {:.4} mm (formula, eeff {:.3})",
        s["width"].as_f64().unwrap_or(0.0),
        s["result"]["eps_eff"].as_f64().unwrap_or(0.0)
    );
    let c = call(
        "ecad.impedance.calc",
        json!({"template": t, "layer": "F.Cu", "width": s["width"], "method": "both"}),
    )?;
    println!(
        "  check: formula {:.2} ohm, solver {:.2} ohm with mask ({:+.2} %)",
        c["results"][0]["z0"].as_f64().unwrap_or(0.0),
        c["results"][1]["z0"].as_f64().unwrap_or(0.0),
        c["deviation_pct"].as_f64().unwrap_or(0.0)
    );
    let d = call(
        "ecad.impedance.solve",
        json!({"template": t, "layer": "F.Cu", "width": 0.15, "kind": "diff", "gap": 0.15, "target": 90.0, "variable": "gap", "method": "solver"}),
    )?;
    println!(
        "90 ohm USB pair, 0.15 mm lines: gap {:.4} mm (solver)",
        d["gap"].as_f64().unwrap_or(0.0)
    );

    let track = |y: f64, x1: f64| json!([{"x": 0.0, "y": y}, {"x": x1, "y": y}]);
    let nets = json!([
        {"name": "D0", "tracks": [{"layer": "F.Cu", "width": 0.15, "points": track(0.0, 40.0)}]},
        {"name": "D1", "tracks": [{"layer": "F.Cu", "width": 0.15, "points": track(3.0, 34.0)}]},
        {"name": "CLK", "tracks": [{"layer": "F.Cu", "width": 0.15, "points": track(6.0, 30.0)}]},
    ]);
    let zone = |y: f64| json!([{"x": 0.0, "y": y - 0.4}, {"x": 45.0, "y": y - 0.4}, {"x": 45.0, "y": y + 2.6}, {"x": 0.0, "y": y + 2.6}]);
    let r = call(
        "ecad.length.tune",
        json!({
            "template": t,
            "nets": nets,
            "group": {"name": "bus", "nets": ["D0", "D1", "CLK"], "target": "longest", "tolerance": {"ps": 1.0}},
            "tune": [{"net": "D1", "zone": zone(3.0)}, {"net": "CLK", "zone": zone(6.0)}],
            "meander": {"style": "trombone", "side": "left", "spacing": 0.2}
        }),
    )?;
    println!("Length group `bus` matched to the longest within 1 ps:");
    for (b, a) in r["before"]["members"]
        .as_array()
        .into_iter()
        .flatten()
        .zip(r["after"]["members"].as_array().into_iter().flatten())
    {
        println!(
            "  {:4} {:7.3} mm {:7.2} ps -> {:7.3} mm {:7.2} ps  {}",
            b["name"].as_str().unwrap_or(""),
            b["length"].as_f64().unwrap_or(0.0),
            b["delay"].as_f64().unwrap_or(0.0),
            a["length"].as_f64().unwrap_or(0.0),
            a["delay"].as_f64().unwrap_or(0.0),
            a["status"].as_str().unwrap_or("")
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res: Result<(), String> = match args.first().map(String::as_str) {
        Some("demo") => demo(),
        Some("templates") => call("ecad.stackup.templates", json!({}))
            .map(|v| println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default())),
        Some("schema") => match args.get(1) {
            Some(id) => commands::schema(id)
                .ok_or(format!("unknown command `{id}`"))
                .map(|s| println!("{}", serde_json::to_string_pretty(&s).unwrap_or_default())),
            None => {
                commands::COMMANDS.iter().for_each(|c| println!("{c}"));
                Ok(())
            }
        },
        Some("run") if args.len() == 3 => {
            let text = if args[2] == "-" {
                let mut s = String::new();
                std::io::stdin()
                    .read_to_string(&mut s)
                    .map(|_| s)
                    .map_err(|e| e.to_string())
            } else {
                std::fs::read_to_string(&args[2])
                    .map_err(|e| format!("cannot read `{}`: {e}", args[2]))
            };
            text.and_then(|t| {
                serde_json::from_str::<Value>(&t).map_err(|e| format!("bad JSON: {e}"))
            })
            .and_then(|p| {
                commands::run(&args[1], &p)
                    .map_err(|e| serde_json::to_string_pretty(&e.to_json()).unwrap_or_default())
            })
            .map(|v| println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()))
        }
        _ => Err(USAGE.into()),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
