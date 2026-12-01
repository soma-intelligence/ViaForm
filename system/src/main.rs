//! `viaform-system` CLI.
//!
//! ```text
//! viaform-system demo                 two boards on a ribbon, a rigid-flex folded at 90 degrees, two variants
//! viaform-system commands             command ids
//! viaform-system schema <command>     input and output schemas
//! viaform-system run <command> [file] runs a command on JSON from a file or stdin
//! ```

use std::io::Read;
use std::process::ExitCode;

use serde_json::{Value, json};
use viaform_system::{commands, demo, flex, variant};

fn print_issues(title: &str, v: &Value) {
    println!("{title}: {} error(s), {} warning(s)", v["errors"], v["warnings"]);
    for i in v["issues"].as_array().into_iter().flatten() {
        println!("  [{}] {}: {}", i["severity"].as_str().unwrap_or(""), i["code"].as_str().unwrap_or(""), i["message"].as_str().unwrap_or(""));
    }
}

fn run(cmd: &str, params: Value) -> Result<Value, commands::CommandError> {
    commands::execute(cmd, &params)
}

fn demo() -> Result<(), commands::CommandError> {
    // 1. Two boards on a ribbon.
    let p = serde_json::to_value(demo::two_boards()).unwrap_or_default();
    println!("== Two boards on a ribbon (W1, IDC 2x5) ==");
    let text = run("system.export", json!({"project": p, "format": "netlist_text"}))?;
    print!("{}", text["content"].as_str().unwrap_or(""));
    print_issues("system.check", &run("system.check", json!({"project": p}))?);
    let csv = run("system.export", json!({"project": p, "format": "wiring_csv"}))?;
    println!("wire list:\n{}", csv["content"].as_str().unwrap_or(""));
    let mut flipped = demo::two_boards();
    flipped.links[0].b.flipped = true;
    print_issues("same, sensor end plugged reversed", &run("system.check", json!({"project": flipped}))?);

    // 2. Rigid-flex folded at 90 degrees.
    println!("\n== Rigid-flex folded at 90 degrees ==");
    let rf = demo::rigid_flex_90();
    let b = serde_json::to_value(&rf).unwrap_or_default();
    let r = run("flex.min_bend_radius", json!({"stackup": demo::flex_2l(), "coverlay_mm": 0.0275, "use": "static"}))?;
    println!(
        "IPC-2223 minimum radius: {} mm ({} layers, {} mm, {}:1); bend radius {} mm",
        r["min_radius_mm"], r["copper_layers"], r["thickness_mm"], r["ratio"], rf.bends[0].radius_mm
    );
    print_issues("flex.check", &run("flex.check", json!({"board": b}))?);
    let folded = run("flex.fold", json!({"board": b}))?;
    for z in folded["rigid"].as_array().into_iter().flatten() {
        println!("zone {}: rotation {} deg about {}, matrix {}", z["zone"].as_str().unwrap_or(""), z["angle_deg"], z["axis"], z["matrix"]);
    }
    let mut bad = rf.clone();
    bad.vias.push(flex::Via { at: [25.0, 5.0], drill_mm: 0.2, net: None });
    bad.bends[0].radius_mm = 1.0;
    print_issues("with a via in the bend and a 1 mm radius", &run("flex.check", json!({"board": bad}))?);

    // 3. Variants.
    println!("\n== Assembly variants ==");
    let a = serde_json::to_value(demo::assembly()).unwrap_or_default();
    for v in ["full", "lite"] {
        let bom = run("variant.bom", json!({"assembly": a, "variant": v, "format": "csv"}))?;
        println!("BOM {v}:\n{}", bom["content"].as_str().unwrap_or(""));
        let pnp = run("variant.placement", json!({"assembly": a, "variant": v, "format": "csv"}))?;
        println!("placement {v}:\n{}", pnp["content"].as_str().unwrap_or(""));
    }
    let checks = run("variant.check", json!({"assembly": a}))?;
    for (name, res) in checks["results"].as_object().into_iter().flatten() {
        print_issues(&format!("variant.check {name}"), res);
    }
    let mut broken = demo::assembly();
    broken.variants[2].fit.clear();
    let iss = variant::check(&broken, Some("battery")).unwrap_or_default();
    let errors = iss.iter().filter(|i| i.severity == viaform_system::Severity::Error).count();
    print_issues("battery variant without its holder", &json!({"issues": iss, "errors": errors, "warnings": iss.len() - errors}));
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res: Result<(), String> = match args.first().map(String::as_str) {
        Some("demo") | None => demo().map_err(|e| e.to_string()),
        Some("commands") => {
            for c in commands::COMMANDS {
                println!("{c}");
            }
            Ok(())
        }
        Some("schema") => match args.get(1).and_then(|c| commands::schema(c)) {
            Some((i, o)) => {
                println!("{}", serde_json::to_string_pretty(&json!({"input": i, "output": o})).unwrap_or_default());
                Ok(())
            }
            None => Err("usage: viaform-system schema <command>".into()),
        },
        Some("run") => (|| {
            let cmd = args.get(1).ok_or("usage: viaform-system run <command> [file]")?;
            let mut text = String::new();
            match args.get(2).map(String::as_str) {
                Some(f) if f != "-" => text = std::fs::read_to_string(f).map_err(|e| e.to_string())?,
                _ => {
                    std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
                }
            }
            let params: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            match commands::execute(cmd, &params) {
                Ok(v) => {
                    println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
                    Ok(())
                }
                Err(e) => {
                    println!("{}", e.to_json());
                    Err(e.message)
                }
            }
        })(),
        Some(other) => Err(format!("unknown subcommand {other}; try demo, commands, schema, run")),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
