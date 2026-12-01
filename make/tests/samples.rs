//! End to end on the shipped samples: the HandKit hand and the drone flight controller bundle,
//! verify, and (when the tools are installed) open in gerbv and KiCad. Slow, so ignored by
//! default: `cargo test -p viaform-make --test samples -- --ignored --nocapture`.

mod fixture;

use std::path::{Path, PathBuf};
use std::process::Command;

use fixture::tmp;
use viaform_make::{Report, Request, Settings, Severity};

fn ok(_: u64, _: u64, _: &str) -> bool {
    true
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// A copy of the sample `rel` in a fresh folder.
fn copy(rel: &str, tag: &str) -> PathBuf {
    let src = repo().join(rel);
    let dir = tmp(tag);
    let dst = dir.join(src.file_name().unwrap());
    std::fs::copy(&src, &dst).unwrap_or_else(|e| panic!("{}: {e}", src.display()));
    dst
}

fn req(p: &Path, out: &Path) -> Request {
    let s = Settings { bed_mm: [256.0, 256.0, 256.0], ..Settings::default() };
    Request { project: p.to_path_buf(), renders: None, out: Some(out.to_path_buf()), built_on: "2026-11-27".into(), settings: Some(s) }
}

fn print_checks(r: &Report) {
    for c in &r.checks {
        println!("{:?} {} {}: {} ({})", c.severity, c.id, c.title, c.detail, c.hint);
    }
}

fn which(tool: &str) -> bool {
    Command::new("which").arg(tool).output().map(|o| o.status.success()).unwrap_or(false)
}

#[test]
#[ignore = "slow: run with --ignored before a release"]
fn handkit_bundle_is_complete_and_reproducible() {
    let p = copy("apple/Resources/Samples/hand.viaform", "sample-hand");
    let out = tmp("sample-hand-out").join("bundle");
    let r = viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    print_checks(&r);
    let errors: Vec<_> = r.checks.iter().filter(|c| c.severity == Severity::Error).map(|c| c.id.clone()).collect();
    assert!(r.dir.is_some(), "errors block the HandKit bundle: {errors:?}");
    let step: Vec<_> = r.files.iter().filter(|f| f.path.starts_with("parts/step/")).collect();
    let with_bodies = r.parts.iter().filter(|p| !p.bodies.is_empty()).count();
    assert_eq!(step.len(), with_bodies, "one STEP per part with bodies");
    let guide = out.join("guide/assembly-guide.pdf");
    if guide.exists() {
        let pages = lopdf::Document::load(&guide).unwrap().get_pages().len();
        let steps = viaform_make::guide::steps(&viaform_make::source::Source::open(&p, None).unwrap()).unwrap().0.len();
        assert_eq!(pages, 1 + steps, "cover plus one page per step");
    }
    let v = viaform_make::verify(&out, &mut ok).unwrap();
    assert!(v.same && v.entries_match, "{v:?}");
}

#[test]
#[ignore = "slow: run with --ignored before a release"]
fn drone_bundle_has_board_files_that_gerbv_and_kicad_open() {
    let p = copy("samples/drone.viaform", "sample-drone");
    let out = tmp("sample-drone-out").join("bundle");
    let mut r = viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    let only_unrouted = r.errors > 0 && r.checks.iter().filter(|c| c.severity == Severity::Error).all(|c| c.id == "board.unrouted");
    if only_unrouted {
        // Route through a workspace, save, build again.
        let mut src = viaform_make::source::Source::open(&p, None).unwrap();
        src.ws.pcb_execute("route.auto", serde_json::json!({})).unwrap();
        viaform_core::project::save(&mut src.ws, &p).unwrap();
        r = viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    }
    print_checks(&r);
    assert!(r.dir.is_some(), "errors block the drone bundle");
    let gerbers: Vec<PathBuf> = r.files.iter().filter(|f| f.path.starts_with("board/gerber/") || f.path.starts_with("board/drill/")).map(|f| out.join(&f.path)).collect();
    assert!(!gerbers.is_empty(), "the drone bundle has board files");
    let v = viaform_make::verify(&out, &mut ok).unwrap();
    assert!(v.same && v.entries_match, "{v:?}");
    if which("gerbv") {
        let png = out.join("gerbv.png");
        let s = Command::new("gerbv").arg("--export=png").arg(format!("--output={}", png.display())).args(&gerbers).status().unwrap();
        assert!(s.success(), "gerbv opens the Gerber and drill files");
    } else {
        println!("gerbv not installed: skipped");
    }
    if which("kicad-cli") {
        let pcb = r.files.iter().find(|f| f.path.ends_with(".kicad_pcb")).map(|f| out.join(&f.path)).unwrap();
        let s = Command::new("kicad-cli").args(["pcb", "drc"]).arg(&pcb).status().unwrap();
        assert!(s.success(), "kicad-cli runs DRC on the .kicad_pcb");
    } else {
        println!("kicad-cli not installed: skipped");
    }
}
