//! Demo: a synthetic lumpy bracket, smoothed, written as STL (or 3MF), report on stdout.
//!
//! ```sh
//! cargo run --release --bin smooth-demo -- [OUT.stl|OUT.3mf] [--method surface|taubin] [--min-thickness MM]
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use viaform_smooth::command::{Output, Request, run};
use viaform_smooth::{Aabb, Method, SurfaceParams, TaubinParams, synth};

fn main() -> ExitCode {
    let mut out = PathBuf::from("smooth-demo.stl");
    let mut method = "surface".to_string();
    let mut min_thickness = Some(2.0);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--method" => method = args.next().unwrap_or_default(),
            "--min-thickness" => min_thickness = args.next().and_then(|s| s.parse().ok()),
            "-h" | "--help" => {
                eprintln!("usage: smooth-demo [OUT.stl|OUT.3mf] [--method surface|taubin] [--min-thickness MM]");
                return ExitCode::SUCCESS;
            }
            _ => out = PathBuf::from(a),
        }
    }
    let method = match method.as_str() {
        "taubin" => Method::Taubin(TaubinParams::default()),
        "surface" => Method::Surface(SurfaceParams { min_thickness_mm: min_thickness, post_passes: 2, ..SurfaceParams::default() }),
        other => {
            eprintln!("unknown method {other:?}: surface or taubin");
            return ExitCode::FAILURE;
        }
    };
    let grid = synth::lumpy_bracket(7);
    // Support face (bottom of the base plate) and load face (top of the pad) stay put.
    let frozen = vec![Aabb::new([-1.0, -1.0, -1.0], [61.0, 25.0, 0.6]), Aabb::new([23.0, 3.0, 27.4], [37.0, 21.0, 29.0])];
    let req = Request { grid: Some(grid), mesh: None, method, level: 0.5, frozen, density_g_mm3: 2.7e-3, output: Some(Output { path: out, format: None, name: Some("demo bracket".into()) }), return_mesh: false };
    match run(&req) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
