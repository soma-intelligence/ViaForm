//! `durability`: demonstration CLI over the `durability.*` and `motion.*` commands.
//!
//! ```text
//! durability demo rainflow|fatigue|plasticity|motion
//! durability run COMMAND PARAMS.json|-        any command, raw JSON in and out
//! durability schema [COMMAND]
//! ```

use std::io::Read;
use std::process::ExitCode;

use serde_json::{Value, json};
use viaform_durability::commands;

const USAGE: &str = "usage:
  durability demo rainflow|fatigue|plasticity|motion
  durability run COMMAND PARAMS.json|-
  durability schema [COMMAND]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match go(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn go(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("run") => {
            let id = args.get(1).ok_or(USAGE)?;
            let path = args.get(2).ok_or(USAGE)?;
            let text = if path == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?;
                s
            } else {
                std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?
            };
            let params: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            match commands::run(id, &params) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
                Err(e) => {
                    println!("{}", serde_json::to_string_pretty(&e.to_json()).unwrap_or_default());
                    return Err(e.message);
                }
            }
            Ok(())
        }
        Some("schema") => {
            let v = match args.get(1) {
                Some(id) => commands::schema(id).ok_or(format!("unknown command `{id}`"))?,
                None => commands::schemas(),
            };
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            Ok(())
        }
        Some("demo") => match args.get(1).map(String::as_str) {
            Some("rainflow") => demo_rainflow(),
            Some("fatigue") => demo_fatigue(),
            Some("plasticity") => demo_plasticity(),
            Some("motion") => demo_motion(),
            _ => Err(USAGE.into()),
        },
        _ => Err(USAGE.into()),
    }
}

fn call(id: &str, p: Value) -> Result<Value, String> {
    commands::run(id, &p).map_err(|e| e.to_string())
}

fn demo_rainflow() -> Result<(), String> {
    let r = call("durability.rainflow", json!({"history": [-2, 1, -3, 5, -1, 3, -4, 4, -2]}))?;
    println!("ASTM E1049 example -2 1 -3 5 -1 3 -4 4 -2");
    println!("  range  count");
    for h in r["histogram"].as_array().into_iter().flatten() {
        println!("  {:5}  {}", h["range"], h["count"]);
    }
    Ok(())
}

fn demo_fatigue() -> Result<(), String> {
    // Machined 6061-T6 bar, 20 mm, bending: 1000 cycles of a 0 to 120 MPa block plus 10 cycles
    // of 0 to 200 MPa per pass, 1e5 passes wanted.
    let mut s = Vec::new();
    for _ in 0..1000 {
        s.extend([0.0, 120.0]);
    }
    for _ in 0..10 {
        s.extend([0.0, 200.0]);
    }
    s.push(0.0);
    let r = call(
        "durability.life",
        json!({
            "material": "Al 6061-T6",
            "marin": {"surface": "machined", "section": {"shape": "round", "d": 20.0}, "rotating": true, "reliability": 0.9},
            "mean": "goodman",
            "target_repeats": 1.0e5,
            "history": {"kind": "uniaxial", "s": s}
        }),
    )?;
    println!("Al 6061-T6, machined, 20 mm, 90 % reliability, Goodman");
    println!("  Marin k            {:.3}", r["marin"]["k"].as_f64().unwrap_or(0.0));
    println!("  knee strength      {:.1} MPa at {:e} cycles", r["curve"]["se"].as_f64().unwrap_or(0.0), r["curve"]["n_e"].as_f64().unwrap_or(0.0));
    println!("  damage per pass    {:.3e}", r["damage_per_repeat"].as_f64().unwrap_or(0.0));
    println!("  passes to failure  {:.0}", r["repeats_to_failure"].as_f64().unwrap_or(f64::INFINITY));
    println!("  safety factor      {:.3} (1e5 passes)", r["safety_factor"].as_f64().unwrap_or(f64::INFINITY));
    for w in r["warnings"].as_array().into_iter().flatten() {
        println!("  note: {}", w.as_str().unwrap_or_default());
    }
    Ok(())
}

fn demo_plasticity() -> Result<(), String> {
    // Plane stress strip 100 x 10 mm, Q8, pulled to 1 % strain: bilinear curve.
    let (lx, ly, nx, ny) = (100.0, 10.0, 10, 2);
    let mut nodes = Vec::new();
    for j in 0..=2 * ny {
        for i in 0..=2 * nx {
            if i % 2 == 1 && j % 2 == 1 {
                continue;
            }
            nodes.push((i, j));
        }
    }
    let id = |i: usize, j: usize| nodes.iter().position(|&n| n == (i, j)).unwrap_or(0);
    let mut elements = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (2 * i, 2 * j);
            elements.push(vec![id(x, y), id(x + 2, y), id(x + 2, y + 2), id(x, y + 2), id(x + 1, y), id(x + 2, y + 1), id(x + 1, y + 2), id(x, y + 1)]);
        }
    }
    let coords: Vec<[f64; 2]> = nodes.iter().map(|&(i, j)| [lx * i as f64 / (2 * nx) as f64, ly * j as f64 / (2 * ny) as f64]).collect();
    let mut supports = Vec::new();
    let mut monitor = Vec::new();
    for (k, &(i, j)) in nodes.iter().enumerate() {
        if i == 0 {
            monitor.push(json!({"node": k, "dof": "x"}));
            supports.push(json!({"node": k, "dof": "x", "value": 0.0}));
            if j == 0 {
                supports.push(json!({"node": k, "dof": "y", "value": 0.0}));
            }
        }
        if i == 2 * nx {
            supports.push(json!({"node": k, "dof": "x", "value": 1.0}));
        }
    }
    let r = call(
        "durability.plasticity",
        json!({
            "model": {"type": "plate", "kind": "q8", "nodes": coords, "elements": elements, "thickness": 1.0,
                      "material": {"e": 200000.0, "nu": 0.3, "sy": 250.0, "h": 2020.2},
                      "supports": supports},
            "options": {"steps": 10},
            "monitor": monitor,
        }),
    )?;
    println!("Steel strip 100 x 10 x 1 mm, Q8, E 200 GPa, sy 250 MPa, Et 2 GPa, pulled 1 mm");
    println!("  strain %   stress MPa   (reaction / 10 mm²)");
    for p in r["path"].as_array().into_iter().flatten() {
        let lam = p["lambda"].as_f64().unwrap_or(0.0);
        // Reaction on the fixed left edge.
        let rx: f64 = p["force"].as_array().into_iter().flatten().filter_map(Value::as_f64).sum();
        println!("  {:8.3}   {:10.2}", lam, -rx / 10.0);
    }
    Ok(())
}

fn demo_motion() -> Result<(), String> {
    let (mech, _) = crank_slider();
    let r = call(
        "motion.loads",
        json!({
            "mechanism": mech,
            "options": {"t_end": 1.0, "dt": 1.0e-3, "record_every": 10},
            "joint": "crank_pin",
            "side": "a",
            "unit": [{"channel": "fx", "stress": [0.05, 0, 0, 0, 0, 0]}, {"channel": "fy", "stress": [0, 0, 0, 0.03, 0, 0]}],
            "fatigue": {"material": "AISI 1045 CD", "target_repeats": 3.6e7, "reduction": "signed_von_mises"}
        }),
    )?;
    let f = &r["wrench"]["force"];
    let peak = f.as_array().into_iter().flatten().map(|v| (0..3).map(|i| v[i].as_f64().unwrap_or(0.0).powi(2)).sum::<f64>().sqrt()).fold(0.0, f64::max);
    println!("Crank-slider r = 0.1 m, l = 0.3 m, 2 kg slider, 600 rpm, 1 s");
    println!("  peak crank pin force  {peak:.1} N");
    println!("  fatigue (1045 CD, 1000 h at 600 rpm, illustrative unit stresses)");
    println!("    damage per turn     {:.3e}", r["fatigue"]["damage_per_repeat"].as_f64().unwrap_or(0.0));
    println!("    safety factor       {:.2}", r["fatigue"]["safety_factor"].as_f64().unwrap_or(f64::INFINITY));
    Ok(())
}

/// Crank-slider in the xy plane (also used by the README).
fn crank_slider() -> (Value, f64) {
    let (r, l) = (0.1f64, 0.3f64);
    let th = 0.0f64;
    let a = [r * th.cos(), r * th.sin(), 0.0];
    let xb = r * th.cos() + (l * l - (r * th.sin()).powi(2)).sqrt();
    let mech = json!({
        "name": "crank-slider",
        "gravity": [0.0, -9.81, 0.0],
        "bodies": [
            {"name": "crank", "mass": 1.0, "inertia": [1e-4, 1.0 * r * r / 12.0, 1.0 * r * r / 12.0], "position": [a[0] / 2.0, a[1] / 2.0, 0.0]},
            {"name": "rod", "mass": 1.5, "inertia": [1e-4, 1.5 * l * l / 12.0, 1.5 * l * l / 12.0], "position": [(a[0] + xb) / 2.0, a[1] / 2.0, 0.0]},
            {"name": "slider", "mass": 2.0, "inertia": [1e-3, 1e-3, 1e-3], "position": [xb, 0.0, 0.0]}
        ],
        "joints": [
            {"name": "main", "type": "revolute", "body_a": "ground", "body_b": "crank", "point": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]},
            {"name": "crank_pin", "type": "revolute", "body_a": "crank", "body_b": "rod", "point": a, "axis": [0.0, 0.0, 1.0]},
            {"name": "wrist_pin", "type": "revolute", "body_a": "rod", "body_b": "slider", "point": [xb, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]},
            {"name": "guide", "type": "prismatic", "body_a": "ground", "body_b": "slider", "point": [xb, 0.0, 0.0], "axis": [1.0, 0.0, 0.0]}
        ],
        "motors": [{"name": "drive", "joint": "main", "law": {"type": "constant_velocity", "velocity": 20.0 * std::f64::consts::PI}}]
    });
    (mech, xb)
}
