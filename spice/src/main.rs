//! `viaform-spice`: command-line front end.
//!
//! ```text
//! viaform-spice run FILE.cir [--json OUT.json] [--csv PREFIX]   simulate, print a summary
//! viaform-spice parse FILE.cir                                  check a netlist
//! viaform-spice command ID PARAMS.json|-                        any spice.* command, JSON in and out
//! viaform-spice schema [ID]
//! ```

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use serde_json::Value;
use viaform_spice::commands;

const USAGE: &str = "usage:
  viaform-spice run FILE.cir [--json OUT.json|-] [--csv PREFIX]
  viaform-spice parse FILE.cir
  viaform-spice command ID PARAMS.json|-
  viaform-spice schema [ID]";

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
            let path = args.get(1).ok_or(USAGE)?;
            let mut json_out = None;
            let mut csv_prefix = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--json" => json_out = Some(args.get(i + 1).ok_or(USAGE)?.clone()),
                    "--csv" => csv_prefix = Some(args.get(i + 1).ok_or(USAGE)?.clone()),
                    other => return Err(format!("unknown option `{other}`\n{USAGE}")),
                }
                i += 2;
            }
            let res = viaform_spice::run_file(Path::new(path)).map_err(|e| e.to_string())?;
            if let Some(out) = json_out {
                let text = serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?;
                if out == "-" {
                    println!("{text}");
                    return Ok(());
                }
                std::fs::write(&out, text).map_err(|e| format!("{out}: {e}"))?;
            }
            if let Some(prefix) = csv_prefix {
                for (k, d) in res.datasets.iter().enumerate() {
                    let same = res.datasets[..k].iter().filter(|o| o.analysis == d.analysis).count();
                    let suffix = if same > 0 { format!("_{same}") } else { String::new() };
                    let file = format!("{prefix}{}{suffix}.csv", d.analysis);
                    std::fs::write(&file, d.to_csv()).map_err(|e| format!("{file}: {e}"))?;
                    println!("wrote {file}");
                }
            }
            summary(&res);
            Ok(())
        }
        Some("parse") => {
            let path = args.get(1).ok_or(USAGE)?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let ckt = viaform_spice::parse_netlist(
                &text,
                Some(path),
                &viaform_spice::FsResolver { base: Path::new(path).parent().map(Path::to_path_buf) },
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}: {} nodes, {} elements, {} models, {} analyses, {} measures",
                ckt.title,
                ckt.node_count(),
                ckt.elements.len(),
                ckt.model_names.len(),
                ckt.analyses.len(),
                ckt.measures.len()
            );
            for w in &ckt.warnings {
                println!("warning: {w}");
            }
            Ok(())
        }
        Some("command") => {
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
                Some(id) => commands::schema(id).ok_or_else(|| format!("unknown command `{id}`"))?,
                None => commands::schemas(),
            };
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn summary(res: &viaform_spice::SimResult) {
    println!("{}", res.title);
    if let Some(op) = &res.op {
        println!("operating point ({}, {} iterations)", op.method, op.iterations);
        for (k, v) in op.nodes.iter().chain(&op.currents) {
            println!("  {k:<20} {v:>14.6e}");
        }
        for d in &op.devices {
            let vals: Vec<String> = d.values.iter().map(|(k, v)| format!("{k}={v:.4e}")).collect();
            let region = d.region.as_deref().map(|r| format!(" [{r}]")).unwrap_or_default();
            println!("  {} {}{}", d.name, vals.join(" "), region);
        }
    }
    for d in &res.datasets {
        let first = d.x.first().copied().unwrap_or(0.0);
        let last = d.x.last().copied().unwrap_or(0.0);
        println!("{}: {} points, {} from {first:e} to {last:e}, {} traces", d.analysis, d.x.len(), d.sweep, d.traces.len());
        for (k, v) in &d.scalars {
            println!("  {k} = {v:e}");
        }
    }
    for m in &res.measures {
        match (m.value, &m.error) {
            (Some(v), _) => println!("{} = {v:e}", m.name),
            (None, Some(e)) => println!("{}: {e}", m.name),
            _ => {}
        }
    }
    for w in &res.warnings {
        println!("warning: {w}");
    }
}
