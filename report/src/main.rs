//! viaform-report CLI.
//!
//!   viaform-report <project or config> [--out DIR] [--config FILE] [--preview] [--only a,b]
//!                  [--no-photo] [--json]
//!
//! <project> is an assembly JSON, a GLB, an STL or a folder; a `*.report.json` or any JSON
//! with an `input` key is taken as a config. Prints a one-line summary per stage on stderr and,
//! with --json, the full report (the same as OUT/index.json) on stdout.
//! Exit codes: 0 all checks pass, 1 a check failed, 2 bad input or config, 3 a render backend
//! failed.

use std::path::PathBuf;
use viaform_report::{dossier, Config};

fn usage() -> ! {
    eprintln!("usage: viaform-report <project or config> [--out DIR] [--config FILE] [--preview] [--only views,sections,...] [--no-photo] [--json]");
    std::process::exit(dossier::EXIT_BAD_INPUT);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut cfg_path: Option<PathBuf> = None;
    let (mut preview, mut json, mut no_photo) = (false, false, false);
    let mut only: Vec<String> = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut next = || {
            i += 1;
            args.get(i).cloned().unwrap_or_else(|| usage())
        };
        match a.as_str() {
            "--out" | "-o" => out = Some(PathBuf::from(next())),
            "--config" | "-c" => cfg_path = Some(PathBuf::from(next())),
            "--only" => only = next().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            "--preview" => preview = true,
            "--json" => json = true,
            "--no-photo" => no_photo = true,
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => usage(),
            s => input = Some(PathBuf::from(s)),
        }
        i += 1;
    }
    // A JSON input with an `input` key (or named *.report.json) is a config.
    if cfg_path.is_none() {
        if let Some(p) = &input {
            let is_cfg = p.to_string_lossy().ends_with(".report.json")
                || (p.extension().map(|e| e == "json").unwrap_or(false)
                    && std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).map(|v| v.get("input").is_some()).unwrap_or(false));
            if is_cfg {
                cfg_path = input.take();
            }
        }
    }
    let mut cfg = match &cfg_path {
        Some(p) => match Config::load(p) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(dossier::EXIT_BAD_INPUT);
            }
        },
        None => Config::default(),
    };
    if preview {
        cfg.quality = Some("preview".into());
    }
    if !only.is_empty() {
        cfg.only = only;
    }
    if no_photo {
        cfg.photo.enabled = Some(false);
    }
    let out = out.unwrap_or_else(|| PathBuf::from("viaform-report-out"));
    let rep = dossier::generate(input.as_deref(), &cfg, &out);
    for e in &rep.errors {
        eprintln!("error: {e}");
    }
    for k in &rep.checks {
        eprintln!("check {:<28} {:?}: {}", k.id, k.status, k.summary);
    }
    eprintln!("{} files in {}, exit {}", rep.files.len(), out.display(), rep.exit_code);
    if json {
        println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
    }
    std::process::exit(rep.exit_code);
}
