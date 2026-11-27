//! `testlab`: demonstration CLI over the `test.*` commands.
//!
//! ```text
//! testlab synth bar.wav [--snr 30] [--hits 5]       synthetic aluminium bar tap (100 x 20 x 5 mm)
//! testlab ingest file.wav [--channel N] [--json]
//! testlab identify file.wav [--channel N] [--method fit|half_power] [--band LO:HI] [--json]
//! testlab calibrate request.json [--json]
//! testlab calibrate file.wav --support free --length 100 --width 20 --thickness 5 --mass 27
//!         [--nu 0.33] [--theory timoshenko|euler_bernoulli] [--json]
//! testlab apply request.json | testlab record request.json
//! testlab run test.<command> params.json|-          any command, raw JSON in and out
//! testlab schema [test.<command>]
//! ```

use std::collections::HashMap;
use std::io::Read;
use std::process::ExitCode;

use serde_json::{Value, json};
use viaform_testlab::commands;
use viaform_testlab::signal::synth::{SynthMode, SynthOptions, tap_signal};
use viaform_testlab::signal::wav;
use viaform_testlab::update::ForwardModel;
use viaform_testlab::update::beam::{BeamModel, BeamSupport, Theory};

const USAGE: &str = "usage:
  testlab synth OUT.wav [--snr DB] [--hits N]
  testlab ingest FILE.wav [--channel N] [--json]
  testlab identify FILE.wav [--channel N] [--method fit|half_power] [--band LO:HI] [--json]
  testlab calibrate REQUEST.json [--json]
  testlab calibrate FILE.wav --support free|clamped|simply_supported --length MM --width MM
          --thickness MM --mass G [--nu V] [--theory timoshenko|euler_bernoulli] [--json]
  testlab apply REQUEST.json
  testlab record REQUEST.json
  testlab run COMMAND PARAMS.json|-
  testlab schema [COMMAND]";

struct Args {
    positional: Vec<String>,
    flags: HashMap<String, String>,
    json: bool,
}

fn parse_args(raw: &[String]) -> Result<Args, String> {
    let mut positional = Vec::new();
    let mut flags = HashMap::new();
    let mut json = false;
    let mut i = 0;
    while i < raw.len() {
        let a = &raw[i];
        if a == "--json" {
            json = true;
        } else if let Some(name) = a.strip_prefix("--") {
            let v = raw.get(i + 1).ok_or(format!("--{name} needs a value"))?;
            flags.insert(name.to_string(), v.clone());
            i += 1;
        } else {
            positional.push(a.clone());
        }
        i += 1;
    }
    Ok(Args {
        positional,
        flags,
        json,
    })
}

fn num(args: &Args, name: &str) -> Result<Option<f64>, String> {
    args.flags
        .get(name)
        .map(|v| {
            v.parse::<f64>()
                .map_err(|_| format!("--{name}: `{v}` is not a number"))
        })
        .transpose()
}

fn read_json(path: &str) -> Result<Value, String> {
    let text = if path == "-" {
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .map_err(|e| e.to_string())?;
        s
    } else {
        std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?
    };
    serde_json::from_str(&text).map_err(|e| format!("`{path}` is not JSON: {e}"))
}

fn run(id: &str, params: &Value) -> Result<Value, String> {
    commands::run(id, params).map_err(|e| e.to_string())
}

fn wav_params(args: &Args) -> Result<Value, String> {
    let path = args.positional.get(1).ok_or("missing WAV file")?;
    let mut p = json!({"wav": path});
    if let Some(c) = args.flags.get("channel") {
        p["channel"] = json!(c.parse::<u64>().map_err(|_| "--channel needs an integer")?);
    }
    Ok(p)
}

fn print_identify(out: &Value) {
    let src = &out["source"];
    println!(
        "{}  {} Hz, {} bit {}, {:.2} s",
        src["path"].as_str().unwrap_or(""),
        src["rate_hz"],
        src["bits"],
        src["format"].as_str().unwrap_or(""),
        src["duration_s"].as_f64().unwrap_or(0.0)
    );
    let q = &out["quality"];
    println!(
        "hits kept {} / rejected {}, noise {:.1} dBFS, quality {}",
        q["hits_kept"],
        q["hits_rejected"],
        q["noise_dbfs"].as_f64().unwrap_or(0.0),
        q["grade"].as_str().unwrap_or("")
    );
    println!("  #   f (Hz)        u(f)      zeta       u(zeta)   hits");
    for m in out["modes"].as_array().into_iter().flatten() {
        println!(
            "  {:<3} {:<13.3} {:<9.3} {:<10.5} {:<9.5} {}",
            m["order"].as_u64().unwrap_or(0),
            m["f_hz"].as_f64().unwrap_or(0.0),
            m["sigma_hz"].as_f64().unwrap_or(0.0),
            m["zeta"].as_f64().unwrap_or(0.0),
            m["sigma_zeta"].as_f64().unwrap_or(0.0),
            m["hits"]
        );
    }
    for w in out["warnings"].as_array().into_iter().flatten() {
        println!("  ! {}", w.as_str().unwrap_or(""));
    }
}

fn print_calibration(out: &Value) {
    println!("{}", out["model"].as_str().unwrap_or(""));
    for p in out["params"].as_array().into_iter().flatten() {
        if p["free"] == true {
            println!(
                "  {} = {:.4} {} (u {:.4}, 95 % [{:.4}, {:.4}]){}",
                p["name"].as_str().unwrap_or(""),
                p["value"].as_f64().unwrap_or(0.0),
                p["unit"].as_str().unwrap_or(""),
                p["sigma"].as_f64().unwrap_or(0.0),
                p["interval95"][0].as_f64().unwrap_or(0.0),
                p["interval95"][1].as_f64().unwrap_or(0.0),
                if p["identifiable"] == true {
                    ""
                } else {
                    "  poorly determined"
                }
            );
        }
    }
    println!("  obs    model      measured     before      after   err after");
    for r in out["residuals"].as_array().into_iter().flatten() {
        println!(
            "  {:<6} {:<10} {:<12.3} {:<11.3} {:<10.3} {:+.3} %",
            r["id"].as_str().unwrap_or(""),
            r["model"].as_str().unwrap_or(""),
            r["measured"].as_f64().unwrap_or(0.0),
            r["before"].as_f64().unwrap_or(0.0),
            r["after"].as_f64().unwrap_or(0.0),
            r["error_after_pct"].as_f64().unwrap_or(0.0)
        );
    }
    if let Some(a) = out["astm_e1876"].as_object() {
        println!(
            "  ASTM E1876: E = {:.3} GPa from f1 = {:.2} Hz ({:+.2} % vs calibrated)",
            a["e_gpa"].as_f64().unwrap_or(0.0),
            a["f_hz"].as_f64().unwrap_or(0.0),
            a["delta_pct"].as_f64().unwrap_or(0.0)
        );
    }
    for w in out["warnings"].as_array().into_iter().flatten() {
        println!("  ! {}", w.as_str().unwrap_or(""));
    }
}

fn emit(out: &Value, json: bool, pretty: fn(&Value)) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(out).expect("serialisable")
        );
    } else {
        pretty(out);
    }
}

fn synth(args: &Args) -> Result<(), String> {
    let path = args.positional.get(1).ok_or("missing output path")?;
    let snr = num(args, "snr")?.unwrap_or(30.0);
    let hits = num(args, "hits")?.unwrap_or(5.0) as usize;
    // Aluminium bar, free-free, Timoshenko: E 69 GPa, rho 2700 kg/m3, 100 x 20 x 5 mm (27 g).
    let bar = BeamModel {
        theory: Theory::Timoshenko,
        support: BeamSupport::Free,
        length_mm: 100.0,
        width_mm: 20.0,
        thickness_mm: 5.0,
        mass_g: Some(27.0),
        density_kg_m3: None,
        nu: 0.33,
        flex_thickness: 3,
        flex_width: 0,
        torsion: 0,
        loads: Vec::new(),
    };
    let r = bar.evaluate(&[("e_gpa".to_string(), 69.0)].into_iter().collect())?;
    let modes: Vec<SynthMode> = r
        .modes
        .iter()
        .zip([0.002, 0.0025, 0.003])
        .zip([0.3, 0.2, 0.15])
        .map(|((m, zeta), amp)| SynthMode {
            f_hz: m.f_hz,
            zeta,
            amp,
            phase: 0.0,
        })
        .collect();
    let mut o = SynthOptions::evenly(48_000.0, modes.clone(), hits, 1.2);
    o.snr_db = Some(snr);
    let x = tap_signal(&o);
    let bytes = wav::write(48_000, 24, wav::SampleFormat::Pcm, &[x]);
    std::fs::write(path, bytes).map_err(|e| format!("cannot write `{path}`: {e}"))?;
    println!("wrote {path}: aluminium bar 100 x 20 x 5 mm, 27 g, free-free, E = 69 GPa");
    for m in &modes {
        println!("  mode {:.2} Hz, zeta {}", m.f_hz, m.zeta);
    }
    println!(
        "try: testlab calibrate {path} --support free --length 100 --width 20 --thickness 5 --mass 27"
    );
    Ok(())
}

fn calibrate_from_wav(args: &Args) -> Result<Value, String> {
    let ident = run("test.identify", &wav_params(args)?)?;
    let need = |n: &str| num(args, n)?.ok_or(format!("--{n} is required"));
    let support = args.flags.get("support").map_or("free", String::as_str);
    let theory = args
        .flags
        .get("theory")
        .map_or("timoshenko", String::as_str);
    let modes = ident["modes"].as_array().cloned().unwrap_or_default();
    let mut model = json!({
        "type": "beam",
        "theory": theory,
        "support": support,
        "length_mm": need("length")?,
        "width_mm": need("width")?,
        "thickness_mm": need("thickness")?,
        "mass_g": need("mass")?,
        "flex_thickness": modes.len().max(1),
    });
    if let Some(nu) = num(args, "nu")? {
        model["nu"] = json!(nu);
    }
    if !args.json {
        print_identify(&ident);
        println!();
    }
    run(
        "test.calibrate",
        &json!({
            "model": model,
            "params": [{"name": "e_gpa", "initial": 10.0}],
            "modes": modes,
        }),
    )
}

fn main_inner(raw: &[String]) -> Result<(), String> {
    let args = parse_args(raw)?;
    let cmd = args.positional.first().map(String::as_str).ok_or(USAGE)?;
    match cmd {
        "synth" => synth(&args),
        "ingest" => {
            let out = run("test.ingest", &wav_params(&args)?)?;
            emit(&out, args.json, |o| {
                println!(
                    "{} hit(s) kept, {} rejected, noise {:.1} dBFS",
                    o["hits_kept"],
                    o["hits_rejected"],
                    o["noise_dbfs"].as_f64().unwrap_or(0.0)
                );
                for h in o["hits"].as_array().into_iter().flatten() {
                    println!(
                        "  hit {} at {:.3} s, peak {:.3}, SNR {:.1} dB {}",
                        h["index"],
                        h["t_s"].as_f64().unwrap_or(0.0),
                        h["peak_amp"].as_f64().unwrap_or(0.0),
                        h["snr_db"].as_f64().unwrap_or(0.0),
                        if h["kept"] == true {
                            "kept".to_string()
                        } else {
                            format!("rejected {}", h["reasons"])
                        }
                    );
                }
            });
            Ok(())
        }
        "identify" => {
            let mut p = wav_params(&args)?;
            if let Some(m) = args.flags.get("method") {
                p["method"] = json!(m);
            }
            if let Some(b) = args.flags.get("band") {
                let (lo, hi) = b.split_once(':').ok_or("--band takes LO:HI")?;
                let lo: f64 = lo.parse().map_err(|_| "--band: bad low edge")?;
                let hi: f64 = hi.parse().map_err(|_| "--band: bad high edge")?;
                p["band_hz"] = json!([lo, hi]);
            }
            let out = run("test.identify", &p)?;
            emit(&out, args.json, print_identify);
            Ok(())
        }
        "calibrate" => {
            let src = args
                .positional
                .get(1)
                .ok_or("missing request or WAV file")?;
            let out = if src.to_ascii_lowercase().ends_with(".wav") {
                calibrate_from_wav(&args)?
            } else {
                run("test.calibrate", &read_json(src)?)?
            };
            emit(&out, args.json, print_calibration);
            Ok(())
        }
        "apply" | "record" => {
            let src = args.positional.get(1).ok_or("missing request file")?;
            let out = run(&format!("test.{cmd}"), &read_json(src)?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&out).expect("serialisable")
            );
            Ok(())
        }
        "run" => {
            let id = args.positional.get(1).ok_or("missing command")?;
            let params = read_json(args.positional.get(2).map_or("-", String::as_str))?;
            match commands::run(id, &params) {
                Ok(v) => println!(
                    "{}",
                    serde_json::to_string_pretty(&v).expect("serialisable")
                ),
                Err(e) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&e.to_json()).expect("serialisable")
                    );
                    return Err(e.message);
                }
            }
            Ok(())
        }
        "schema" => {
            let v = match args.positional.get(1) {
                Some(id) => commands::schema(id).ok_or(format!("unknown command `{id}`"))?,
                None => commands::schemas(),
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&v).expect("serialisable")
            );
            Ok(())
        }
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command `{other}`\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    match main_inner(&raw) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("testlab: {e}");
            ExitCode::FAILURE
        }
    }
}
