//! Demo: eye diagram and TDR plots as SVG or PNG.
//!
//! ```text
//! sipi-demo eye  --out eye.svg [--rate 10e9] [--length 0.2] [--df 0.02]
//! sipi-demo tdr  --out tdr.png [--z 75]
//! sipi-demo list                      # commands as JSON
//! sipi-demo run <command> <params.json>
//! ```

use serde_json::json;
use std::process::ExitCode;
use viaform_sipi::commands::{self, EyeParams, TdrParams};
use viaform_sipi::render;

fn arg(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned()
}

fn num(args: &[String], key: &str, default: f64) -> Result<f64, String> {
    match arg(args, key) {
        None => Ok(default),
        Some(s) => s.parse().map_err(|_| format!("{key} expects a number, got `{s}`")),
    }
}

fn save(plot: &render::Plot, out: &str) -> Result<(), String> {
    let bytes = if out.to_ascii_lowercase().ends_with(".png") {
        plot.png(900, 560)?
    } else {
        plot.svg(900, 560).into_bytes()
    };
    std::fs::write(out, bytes).map_err(|e| format!("cannot write {out}: {e}"))
}

fn main() -> ExitCode {
    match real_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sipi-demo: {e}");
            ExitCode::FAILURE
        }
    }
}

fn real_main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "eye" => {
            let out = arg(&args, "--out").unwrap_or_else(|| "eye.svg".into());
            let rate = num(&args, "--rate", 10e9)?;
            let length = num(&args, "--length", 0.2)?;
            let df = num(&args, "--df", 0.02)?;
            let p: EyeParams = serde_json::from_value(json!({
                "channel": {"linear": {"rs": 50, "load_r": 50, "blocks": [{"line": {
                    "z0": 50, "delay_per_m": 6.7e-9, "length": length,
                    "conductor": {"r_dc": 3.4, "r_ac_1ghz": 20}, "dielectric": {"df": df}}}]}},
                "bit_rate": rate, "max_traces": 250
            }))
            .map_err(|e| e.to_string())?;
            let e = commands::eye_run(&p)?;
            let title = format!("Eye, {:.1} Gb/s PRBS7, {:.0} mm FR-4 line", rate / 1e9, length * 1e3);
            save(&render::eye_plot(&e, &title), &out)?;
            println!(
                "{out}: height {:.1} mV, width {:.1} ps ({:.2} UI), DJ {:.1} ps",
                e.height * 1e3,
                e.width * 1e12,
                e.width_ui,
                e.dj_pp * 1e12
            );
        }
        "tdr" => {
            let out = arg(&args, "--out").unwrap_or_else(|| "tdr.svg".into());
            let z = num(&args, "--z", 75.0)?;
            let p: TdrParams = serde_json::from_value(json!({
                "lines": [{"z0": 50, "delay_per_m": 6.7e-9, "length": 0.05},
                          {"z0": z, "delay_per_m": 6.7e-9, "length": 0.03},
                          {"z0": 50, "delay_per_m": 6.7e-9, "length": 0.05}],
                "termination": {"r": 50}
            }))
            .map_err(|e| e.to_string())?;
            let t = commands::tdr(&p)?;
            let plot = render::wave_plot(&format!("TDR, 50 / {z:.0} / 50 ohm, 50 ohm load"), "Impedance (ohm)", t.dt, &[("impedance", "#c0392b", &t.impedance)]);
            save(&plot, &out)?;
            println!("{out}: {} samples, method {}", t.impedance.len(), t.method);
        }
        "list" => {
            let v: Vec<_> = commands::commands().into_iter().map(|c| json!({"id": c.id, "summary": c.summary, "schema": c.schema})).collect();
            println!("{}", serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?);
        }
        "run" => {
            let id = args.get(1).ok_or("run needs a command id")?;
            let path = args.get(2).ok_or("run needs a parameter file")?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
            let params = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            println!("{}", commands::to_json(&commands::run(id, params)?));
        }
        _ => {
            println!("usage: sipi-demo eye|tdr --out FILE.svg|FILE.png [options] | list | run <command> <params.json>");
        }
    }
    Ok(())
}
