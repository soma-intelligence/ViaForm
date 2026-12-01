mod fixture;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use fixture::{Fixture, tmp};
use viaform_make::{Request, Settings, Severity};

fn req(p: &Path, out: &Path) -> Request {
    Request { project: p.to_path_buf(), renders: None, out: Some(out.to_path_buf()), built_on: "2026-11-27".into(), settings: None }
}

fn ok(_: u64, _: u64, _: &str) -> bool {
    true
}

fn files_of(dir: &Path) -> Vec<(String, Vec<u8>)> {
    viaform_make::hash_tree(dir, &[]).unwrap().into_iter().map(|f| (f.path.clone(), std::fs::read(dir.join(&f.path)).unwrap())).collect()
}

#[test]
fn a_full_project_builds_every_section_and_verifies() {
    let p = fixture::project(&tmp("build-full"), Fixture::all());
    let out = tmp("build-full-out").join("bundle");
    let r = viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    assert_eq!(r.errors, 0, "{:#?}", r.checks);
    assert_eq!(r.dir.as_deref(), Some(out.to_str().unwrap()));
    for f in ["manifest.json", "checks.json", "bom.csv", "parts/print-hints.json", "guide/assembly-guide.pdf", "source/Robot.viaform"] {
        assert!(out.join(f).exists(), "{f}");
    }
    assert!(r.files.iter().any(|f| f.path.starts_with("parts/step/")));
    assert!(r.files.iter().any(|f| f.path.starts_with("parts/3mf/")));
    assert!(r.files.iter().any(|f| f.path.starts_with("board/gerber/")));
    assert!(r.files.iter().any(|f| f.path.ends_with(".kicad_pcb")));
    assert!(r.files.iter().any(|f| f.path.starts_with("drawings/") && f.path.ends_with(".dxf")));
    assert!(r.checks.iter().filter(|c| c.severity != Severity::Info).all(|c| !c.hint.is_empty()));
    assert!(r.manifest_sha256.is_some());
    let m = viaform_make::read_manifest(&out).unwrap();
    assert_eq!(m.notice, "Nothing is ordered automatically");
    assert!(m.sources.iter().any(|s| s.artifact == "assemble.assembly" && s.revision > 0));
    assert!(m.files.iter().all(|f| f.path != "manifest.json"));
    let v = viaform_make::verify(&out, &mut ok).unwrap();
    assert!(v.same && v.entries_match, "{v:?}");
}

#[test]
fn two_builds_on_different_days_differ_only_by_date_driven_files() {
    let p = fixture::project(&tmp("build-days"), Fixture::all());
    let a = tmp("build-days-a").join("b");
    let b = tmp("build-days-b").join("b");
    let c = tmp("build-days-c").join("b");
    viaform_make::build(&req(&p, &a), &mut ok).unwrap();
    viaform_make::build(&req(&p, &b), &mut ok).unwrap();
    viaform_make::build(&Request { built_on: "2027-06-01".into(), ..req(&p, &c) }, &mut ok).unwrap();
    assert_eq!(files_of(&a), files_of(&b));
    let fa = files_of(&a);
    let fc = files_of(&c);
    assert_eq!(fa.iter().map(|f| &f.0).collect::<Vec<_>>(), fc.iter().map(|f| &f.0).collect::<Vec<_>>());
    for ((path, x), (_, y)) in fa.iter().zip(&fc) {
        if path != "bom.csv" && path != "manifest.json" {
            assert_eq!(x, y, "{path} differs between build dates");
        }
    }
}

#[test]
fn an_error_blocks_the_export_and_writes_nothing() {
    let p = fixture::project(&tmp("build-err"), Fixture::all());
    let out = tmp("build-err-out").join("bundle");
    let s = Settings { bed_mm: [10.0, 10.0, 10.0], ..Settings::default() };
    let r = viaform_make::build(&Request { settings: Some(s), ..req(&p, &out) }, &mut ok).unwrap();
    assert!(r.errors > 0);
    assert!(r.checks.iter().any(|c| c.id == "print.bed_fit"));
    assert_eq!(r.dir, None);
    assert!(!out.exists());
    assert!(!out.with_extension("part").exists() && !PathBuf::from(format!("{}.part", out.display())).exists());
}

#[test]
fn warnings_never_block() {
    let p = fixture::project(&tmp("build-warn"), Fixture { bom: true, assembly: true, ..Fixture::default() });
    let out = tmp("build-warn-out").join("bundle");
    let r = viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    assert_eq!(r.errors, 0, "{:#?}", r.checks);
    assert!(r.warnings > 0);
    assert!(r.checks.iter().any(|c| c.id == "print.no_print_face"));
    assert!(r.dir.is_some());
}

/// The project at `p` rewritten without the entry `drop`.
fn without_entry(p: &Path, drop: &str) {
    let bytes = std::fs::read(p).unwrap();
    let mut zin = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(std::fs::File::create(p).unwrap());
    for i in 0..zin.len() {
        let mut e = zin.by_index(i).unwrap();
        let name = e.name().unwrap().to_string();
        if name == drop {
            continue;
        }
        let mut v = Vec::new();
        e.read_to_end(&mut v).unwrap();
        out.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(&v).unwrap();
    }
    out.finish().unwrap();
}

#[test]
fn missing_entry_the_flow_knows_is_an_error() {
    let p = fixture::project(&tmp("build-missing"), Fixture::all());
    without_entry(&p, "assembly.json");
    let r = viaform_make::check(&req(&p, &tmp("build-missing-out")), &mut ok).unwrap();
    let c = r.checks.iter().find(|c| c.id == "rev.missing_entry").unwrap_or_else(|| panic!("{:#?}", r.checks));
    assert_eq!(c.severity, Severity::Error);
    assert_eq!(c.hint, "Save the project again, then build");
    assert!(c.detail.starts_with("The saved file has no assembly, although Assembly"), "{}", c.detail);
}

#[test]
fn a_stale_input_is_an_error_with_the_pipeline_action() {
    let p = fixture::project(&tmp("build-stale"), Fixture::all());
    let mut flow = viaform_core::flow::persist::read_from(&p).unwrap().unwrap();
    flow.produce("generate.frame", viaform_core::flow::Build::summary("a new frame")).unwrap();
    viaform_core::flow::persist::write_into(&p, &flow).unwrap();
    let action = flow.action("assemble.assembly")["label"].as_str().unwrap().to_string();
    let r = viaform_make::check(&req(&p, &tmp("build-stale-out")), &mut ok).unwrap();
    let c = r.checks.iter().find(|c| c.id == "rev.stale" && c.target.as_ref().unwrap().object.as_deref() == Some("assemble.assembly")).unwrap_or_else(|| panic!("{:#?}", r.checks));
    assert_eq!(c.severity, Severity::Error);
    assert_eq!(c.hint, action);
    assert!(c.hint.starts_with("Re-run on"), "{}", c.hint);
    assert_eq!(c.target.as_ref().unwrap().stage, "assemble");
}

#[test]
fn design_only_project_exports_parts_and_bom() {
    let p = fixture::project(&tmp("build-design"), Fixture { bom: true, ..Fixture::default() });
    let out = tmp("build-design-out").join("bundle");
    let r = viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    assert_eq!(r.errors, 0, "{:#?}", r.checks);
    for id in ["drawing.none", "guide.no_assembly", "board.none", "rev.no_pipeline"] {
        let c = r.checks.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no {id}"));
        assert_eq!(c.severity, Severity::Info, "{id}");
    }
    assert_eq!(r.checks.iter().find(|c| c.id == "board.none").unwrap().hint, "Lay out a board in Electronics to include it");
    assert!(out.join("bom.csv").exists());
    assert!(out.join("parts/step").is_dir());
    assert!(!out.join("board").exists());
    assert!(!out.join("guide").exists());
}

#[test]
fn cancel_leaves_no_partial_bundle() {
    let p = fixture::project(&tmp("build-cancel"), Fixture::all());
    let out = tmp("build-cancel-out").join("bundle");
    let mut calls = 0;
    let e = viaform_make::build(&req(&p, &out), &mut |_, _, _| {
        calls += 1;
        calls < 3
    })
    .unwrap_err();
    assert_eq!(e, "cancelled");
    assert!(!out.exists());
    assert!(!PathBuf::from(format!("{}.part", out.display())).exists());
}

#[test]
fn refuses_to_overwrite_a_folder_that_is_not_a_bundle() {
    let p = fixture::project(&tmp("build-foreign"), Fixture { bom: true, ..Fixture::default() });
    let out = tmp("build-foreign-out").join("mine");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("notes.txt"), "keep me").unwrap();
    let r = viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    let c = r.checks.iter().find(|c| c.id == "output.foreign").unwrap();
    assert_eq!(c.severity, Severity::Error);
    assert_eq!(c.hint, "Choose an empty folder or an earlier bundle");
    assert_eq!(r.dir, None);
    assert_eq!(std::fs::read_to_string(out.join("notes.txt")).unwrap(), "keep me");
}

#[test]
fn an_earlier_bundle_is_replaced_and_a_zip_written() {
    let p = fixture::project(&tmp("build-again"), Fixture { bom: true, ..Fixture::default() });
    let out = tmp("build-again-out").join("bundle");
    viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    std::fs::write(out.join("stray.txt"), "old").unwrap();
    let mut s = Settings::default();
    s.outputs.zip = true;
    let r = viaform_make::build(&Request { settings: Some(s), ..req(&p, &out) }, &mut ok).unwrap();
    assert!(r.dir.is_some());
    assert!(!out.join("stray.txt").exists());
    let zip = r.zip.unwrap();
    let z = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
    let names: Vec<String> = z.file_names().map(|n| n.unwrap().to_string()).collect();
    assert!(names.contains(&"manifest.json".to_string()) && names.contains(&"bom.csv".to_string()), "{names:?}");
}

#[test]
fn a_tampered_bundle_fails_verify_and_names_the_file() {
    let p = fixture::project(&tmp("build-tamper"), Fixture { bom: true, ..Fixture::default() });
    let out = tmp("build-tamper-out").join("bundle");
    viaform_make::build(&req(&p, &out), &mut ok).unwrap();
    let mut f = std::fs::OpenOptions::new().append(true).open(out.join("bom.csv")).unwrap();
    f.write_all(b"x").unwrap();
    let v = viaform_make::verify(&out, &mut ok).unwrap();
    assert!(!v.same);
    assert_eq!(v.differing, ["bom.csv"]);
    assert!(v.missing.is_empty() && v.extra.is_empty() && v.entries_match, "{v:?}");
}
