//! `viaform-fea`: stress tests from the command line, with no one in the loop.
//!
//! ```text
//! viaform-fea <part.stl | assembly.json | study.json> [--auto] [--json] [--out DIR]
//!             [--params FILE] [--part NAME]... [--except NAME]... [--material NAME] [--voxel MM]
//!             [--target-elements N] [--build X,Y,Z] [--target SF] [--threads N] [--no-images]
//!             [--case NAME]... [--refine | --no-refine] [--refine-check] [--no-tcd]
//! ```
//!
//! - `part.stl --auto`: one part, automatic load cases from its own bores and extent.
//! - `assembly.json --auto`: every printed part of the assembly (CAD assembly file), automatic
//!   load cases from its joints, pins and the CAD's studies (`--part` limits the parts,
//!   `--except` leaves parts out, so a run can be split into parallel groups).
//! - `study.json`: a stress study written in full (`docs/generative/STRESS.md`).
//!
//! `--json` prints the summary document on standard output (otherwise a table). `--out DIR`
//! writes per part `<part>.json` (the full report) and `<part>.png` (safety map, worst case),
//! plus `results.json` (the summary). `--params FILE`: the auto parameters (AssemblyParams for
//! an assembly, AutoParams for one part). `--case NAME`: only the cases whose name contains
//! NAME. `--refine`: thin walls under the target are solved again in a cube round the critical
//! point at a finer voxel (a submodel, `Options::refine`; the assembly params may also turn it
//! on); `--refine-check` also solves each cube at a second voxel (1.5 times finer, or coarser
//! at the smallest voxel) and reports both. `--no-tcd`: judge the worst voxel instead of the
//! critical distance (`Options::tcd`; the voxel peak is reported either way).
//!
//! Exit codes: 0 every part keeps the safety target; 1 some part is under it or has an ill-posed
//! case (a case's `ill_posed` says why: held on one pin it turns about, or a solve that does not
//! converge); 2 bad arguments or input; 3 some part could not be solved (the others are still
//! reported).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use viaform_generative::solid::render::{self, Picture};
use viaform_generative::solid::stress::{self, Options, PrintMaterial, Setup, StressResult, StressStudy};
use viaform_generative::solid::stress_assembly::{self, AssemblyParams};
use viaform_generative::solid::stress_auto::{AutoInput, AutoParams};
use viaform_generative::solid::voxelize;

struct Args {
    input: PathBuf,
    auto: bool,
    json: bool,
    out: Option<PathBuf>,
    params: Option<PathBuf>,
    parts: Vec<String>,
    except: Vec<String>,
    material: Option<String>,
    voxel: Option<f64>,
    target_elements: Option<usize>,
    build: Option<[f64; 3]>,
    target: Option<f64>,
    threads: usize,
    images: bool,
    cases: Vec<String>,
    refine: Option<bool>,
    refine_check: bool,
    no_tcd: bool,
}

fn usage(msg: &str) -> ! {
    eprintln!("viaform-fea: {msg}\nusage: viaform-fea <part.stl | assembly.json | study.json> [--auto] [--json] [--out DIR] [--params FILE] [--part NAME]... [--except NAME]... [--material NAME] [--voxel MM] [--target-elements N] [--build X,Y,Z] [--target SF] [--threads N] [--no-images] [--case NAME]... [--refine | --no-refine] [--refine-check] [--no-tcd]");
    std::process::exit(2);
}

fn parse() -> Args {
    let mut a = Args { input: PathBuf::new(), auto: false, json: false, out: None, params: None, parts: Vec::new(), except: Vec::new(), material: None, voxel: None, target_elements: None, build: None, target: None, threads: 4, images: true, cases: Vec::new(), refine: None, refine_check: false, no_tcd: false };
    let mut it = std::env::args().skip(1);
    let mut input = None;
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().unwrap_or_else(|| usage(&format!("{name} needs a value")));
        match x.as_str() {
            "--auto" => a.auto = true,
            "--json" => a.json = true,
            "--no-images" => a.images = false,
            "--refine" => a.refine = Some(true),
            "--no-refine" => a.refine = Some(false),
            "--refine-check" => a.refine_check = true,
            "--no-tcd" => a.no_tcd = true,
            "--case" => a.cases.push(val("--case")),
            "--out" => a.out = Some(PathBuf::from(val("--out"))),
            "--params" => a.params = Some(PathBuf::from(val("--params"))),
            "--part" => a.parts.push(val("--part")),
            "--except" => a.except.push(val("--except")),
            "--material" => a.material = Some(val("--material")),
            "--voxel" => a.voxel = Some(val("--voxel").parse().unwrap_or_else(|_| usage("--voxel takes mm"))),
            "--target-elements" => a.target_elements = Some(val("--target-elements").parse().unwrap_or_else(|_| usage("--target-elements takes a count"))),
            "--target" => a.target = Some(val("--target").parse().unwrap_or_else(|_| usage("--target takes a safety factor"))),
            "--threads" => a.threads = val("--threads").parse().unwrap_or_else(|_| usage("--threads takes a count")),
            "--build" => {
                let v: Vec<f64> = val("--build").split(',').filter_map(|s| s.trim().parse().ok()).collect();
                if v.len() != 3 {
                    usage("--build takes X,Y,Z");
                }
                a.build = Some([v[0], v[1], v[2]]);
            }
            "-h" | "--help" => usage("help"),
            s if s.starts_with("--") => usage(&format!("unknown option {s}")),
            s => input = Some(PathBuf::from(s)),
        }
    }
    a.input = input.unwrap_or_else(|| usage("no input"));
    a
}

fn options(a: &Args, base: Option<Options>) -> Options {
    let mut o = base.unwrap_or_default();
    if a.voxel.is_some() {
        o.voxel = a.voxel;
    }
    if let Some(n) = a.target_elements {
        o.target_elements = n;
    }
    if let Some(b) = a.build {
        o.build = b;
    }
    if let Some(t) = a.target {
        o.safety_target = t;
    }
    match a.refine {
        Some(true) if o.refine.is_none() => o.refine = Some(stress::Refine::default()),
        Some(false) => o.refine = None,
        _ => {}
    }
    if a.refine_check {
        if let Some(r) = o.refine.as_mut() {
            r.check = true;
        }
    }
    if !a.cases.is_empty() {
        o.only_cases = a.cases.clone();
    }
    if a.no_tcd {
        o.tcd = false;
    }
    o
}

fn read_json(p: &Path) -> Result<Value, String> {
    let t = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))
}

/// Safe file stem.
fn stem(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

fn write_outputs(out: &Path, name: &str, r: &StressResult, images: bool) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let s = stem(name);
    let mut written = Vec::new();
    let j = serde_json::to_string_pretty(&r.report).map_err(|e| e.to_string())?;
    std::fs::write(out.join(format!("{s}.json")), j).map_err(|e| e.to_string())?;
    written.push(format!("{s}.json"));
    if images && !r.report.cases.is_empty() {
        let worst = StressResult::worst(&r.utilisation);
        let gi = r.report.cases.iter().position(|c| c.name == r.report.governing_case).unwrap_or(0);
        let gc = &r.report.cases[gi];
        let top = worst.iter().copied().fold(0.0f32, f32::max).max(0.5 / r.report.safety_target as f32) as f64;
        let title = vec![
            format!("{}  {}  SAFETY MAP (UTILISATION = 1/SF), WORST OF {} CASES", name.to_uppercase(), r.report.material.to_uppercase(), r.report.cases.len()),
            format!("MIN SF {:.2} IN {}  ({})  VOXEL {:.2} MM  BUILD +Z", r.report.min_safety_factor, gc.name.to_uppercase(), gc.mode.to_uppercase().replace('_', " "), r.report.voxel),
        ];
        let png = render::png(&Picture { mesh: &r.mesh, values: &worst, max: top, label: "1/SF", title: &title, mark: Some(gc.critical_at), width: 960, height: 520 });
        std::fs::write(out.join(format!("{s}.png")), png).map_err(|e| e.to_string())?;
        written.push(format!("{s}.png"));
        let vm = StressResult::worst(&r.von_mises);
        let vtop = vm.iter().copied().fold(0.0f32, f32::max).max(1e-3) as f64;
        let title = vec![
            format!("{}  VON MISES, WORST OF {} CASES", name.to_uppercase(), r.report.cases.len()),
            format!("PEAK {:.1} MPA (GOVERNING, CONTACT NODES LEFT OUT)", r.report.cases.iter().map(|c| c.max_von_mises).fold(0.0, f64::max)),
        ];
        let png = render::png(&Picture { mesh: &r.mesh, values: &vm, max: vtop, label: "MPA", title: &title, mark: Some(gc.von_mises_at), width: 960, height: 520 });
        std::fs::write(out.join(format!("{s}_von_mises.png")), png).map_err(|e| e.to_string())?;
        written.push(format!("{s}_von_mises.png"));
    }
    Ok(written)
}

fn part_entry(name: &str, r: Result<StressResult, String>, out: Option<&Path>, images: bool, material: &str) -> (Value, i32) {
    match r {
        Ok(r) => {
            let files = match out {
                Some(o) => write_outputs(o, name, &r, images).unwrap_or_else(|e| vec![format!("error: {e}")]),
                None => Vec::new(),
            };
            let rep = &r.report;
            let cases: Vec<Value> = rep
                .cases
                .iter()
                .map(|c| json!({"name": c.name, "max_von_mises_mpa": c.max_von_mises, "max_von_mises_raw_mpa": c.max_von_mises_raw, "max_interlayer": c.max_interlayer, "safety_factor": c.safety_factor, "peak_safety_factor": c.peak_safety_factor, "peak_location_mm": c.peak_at, "critical_distance_mm": c.critical_distance, "mode": c.mode, "location_mm": c.critical_at, "von_mises_at_mm": c.von_mises_at, "max_displacement_mm": c.max_displacement, "displacement_at_mm": c.displacement_at, "rigid_share": c.rigid_share, "pivot_share": c.pivot_share, "ill_posed": c.ill_posed, "warnings": c.warnings, "coarse_safety_factor": c.coarse_safety_factor, "refine_note": c.refine_note, "submodels": c.submodels}))
                .collect();
            let status = if rep.passed { "pass" } else { "fail" };
            (
                json!({"name": name, "status": status, "material": rep.material, "min_safety_factor": rep.min_safety_factor, "governing_case": rep.governing_case, "voxel_mm": rep.voxel, "elements": rep.elements, "fill": rep.fill, "seconds": rep.seconds, "cases": cases, "inferred": rep.inferred, "warnings": rep.warnings, "files": files}),
                if rep.passed { 0 } else { 1 },
            )
        }
        Err(e) => (json!({"name": name, "status": "error", "material": material, "error": e}), 3),
    }
}

fn main() {
    let a = parse();
    let _ = rayon::ThreadPoolBuilder::new().num_threads(a.threads.max(1)).build_global();
    let ext = a.input.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let mut entries = Vec::new();
    let mut code = 0;
    let target: f64;
    if ext == "stl" {
        if !a.auto {
            usage("an STL needs --auto (or write a study JSON)");
        }
        let mesh = voxelize::load_stl(&a.input).unwrap_or_else(|e| usage(&e));
        let params: AutoParams = match &a.params {
            Some(p) => serde_json::from_value(read_json(p).unwrap_or_else(|e| usage(&e))).unwrap_or_else(|e| usage(&format!("params: {e}"))),
            None => AutoParams::default(),
        };
        let m = a.material.as_deref().unwrap_or("PETG");
        let material = PrintMaterial::preset(m).unwrap_or_else(|| usage(&format!("no material preset {m}")));
        let o = options(&a, None);
        target = o.safety_target;
        let name = a.input.file_stem().and_then(|s| s.to_str()).unwrap_or("part").to_string();
        let r = stress::stress_test(&mesh, &material, &Setup::Auto(AutoInput { params, ..AutoInput::default() }), &o);
        let (e, c) = part_entry(&name, r, a.out.as_deref(), a.images, &material.name);
        entries.push(e);
        code = code.max(c);
    } else {
        let v = read_json(&a.input).unwrap_or_else(|e| usage(&e));
        if v.get("parts").is_some() && v.get("occurrences").is_some() {
            if !a.auto {
                usage("an assembly needs --auto");
            }
            let params: AssemblyParams = match &a.params {
                Some(p) => serde_json::from_value(read_json(p).unwrap_or_else(|e| usage(&e))).unwrap_or_else(|e| usage(&format!("params: {e}"))),
                None => AssemblyParams::default(),
            };
            let o = options(&a, params.options.clone());
            target = o.safety_target;
            let jobs = stress_assembly::jobs(&a.input, &params).unwrap_or_else(|e| usage(&e));
            for j in jobs {
                if (!a.parts.is_empty() && !a.parts.iter().any(|p| *p == j.name)) || a.except.iter().any(|p| *p == j.name) {
                    continue;
                }
                if let Some(why) = &j.skip {
                    entries.push(json!({"name": j.name, "status": "skipped", "reason": why}));
                    continue;
                }
                let material = match &a.material {
                    Some(m) => PrintMaterial::preset(m).unwrap_or(j.material.clone()),
                    None => j.material.clone(),
                };
                if !a.json {
                    eprintln!("viaform-fea: {} ({})", j.name, material.name);
                }
                let mut oj = o.clone();
                if j.infill.is_some() {
                    oj.infill = j.infill;
                }
                let r = j.mesh.clone().map(Ok).unwrap_or_else(|| voxelize::load_stl(&j.stl)).and_then(|mesh| stress::stress_test(&mesh, &material, &Setup::Auto(j.input.clone()), &oj));
                let (e, c) = part_entry(&j.name, r, a.out.as_deref(), a.images, &material.name);
                entries.push(e);
                code = code.max(c);
            }
        } else {
            let mut study: StressStudy = serde_json::from_value(v).unwrap_or_else(|e| usage(&format!("study: {e}")));
            study.options = options(&a, Some(study.options.clone()));
            target = study.options.safety_target;
            let name = if study.name.is_empty() { a.input.file_stem().and_then(|s| s.to_str()).unwrap_or("part").to_string() } else { study.name.clone() };
            let r = stress::run_study(&study, a.input.parent());
            let m = study.material.resolve().map(|m| m.name).unwrap_or_default();
            let (e, c) = part_entry(&name, r, a.out.as_deref(), a.images, &m);
            entries.push(e);
            code = code.max(c);
        }
    }
    let mut ranked: Vec<(String, f64)> = entries.iter().filter_map(|e| Some((e["name"].as_str()?.to_string(), e["min_safety_factor"].as_f64()?))).collect();
    ranked.sort_by(|x, y| x.1.total_cmp(&y.1));
    let summary = json!({
        "tool": "viaform-fea",
        "schema": 1,
        "input": a.input.display().to_string(),
        "safety_target": target,
        "passed": code == 0,
        "exit_code": code,
        "parts": entries,
        "worst": ranked.iter().take(10).map(|(n, s)| json!({"part": n, "safety_factor": s})).collect::<Vec<_>>(),
    });
    if let Some(o) = &a.out {
        let _ = std::fs::create_dir_all(o);
        let _ = std::fs::write(o.join("results.json"), serde_json::to_string_pretty(&summary).unwrap_or_default());
    }
    if a.json {
        println!("{summary}");
    } else {
        println!("{:<34} {:>8} {:>9}  governing case", "part", "status", "min SF");
        for e in summary["parts"].as_array().into_iter().flatten() {
            println!("{:<34} {:>8} {:>9}  {}", e["name"].as_str().unwrap_or(""), e["status"].as_str().unwrap_or(""), e["min_safety_factor"].as_f64().map(|s| format!("{s:.2}")).unwrap_or_else(|| "-".into()), e["governing_case"].as_str().or(e["error"].as_str()).or(e["reason"].as_str()).unwrap_or(""));
        }
    }
    std::process::exit(code);
}
