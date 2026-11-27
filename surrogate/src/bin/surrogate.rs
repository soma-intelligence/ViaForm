//! `surrogate <command> [params]`: runs one command and prints its JSON result.
//!
//! Commands: `train`, `predict`, `seed`, `synth` (or their full ids, `surrogate.train`...),
//! `schema`. Parameters are a JSON object, inline or `@file.json`; `-` reads standard input.

use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprintln!("usage: surrogate <train|predict|seed|synth|schema> ['{{json}}' | @params.json | -]");
        return ExitCode::from(2);
    };
    let id = if cmd.starts_with("surrogate.") { cmd.clone() } else { format!("surrogate.{cmd}") };
    let text = match args.get(1).map(String::as_str) {
        None => "{}".to_string(),
        Some("-") => {
            let mut s = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut s) {
                eprintln!("stdin: {e}");
                return ExitCode::from(2);
            }
            s
        }
        Some(a) if a.starts_with('@') => match std::fs::read_to_string(&a[1..]) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{}: {e}", &a[1..]);
                return ExitCode::from(2);
            }
        },
        Some(a) => a.to_string(),
    };
    let params: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("parameters are not JSON: {e}");
            return ExitCode::from(2);
        }
    };
    match viaform_surrogate::command::dispatch(&id, &params) {
        Ok(v) => {
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
