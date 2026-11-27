use std::fs;
use std::path::PathBuf;

use viaform_make::{Area, Check, Severity};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vf-make-manifest-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_folder_hashes_and_zips_the_same_twice() {
    let root = tmp("zip");
    let dir = root.join("bundle");
    fs::create_dir_all(dir.join("a")).unwrap();
    fs::write(dir.join("a/b.txt"), b"bee").unwrap();
    fs::write(dir.join("c.txt"), b"sea").unwrap();
    fs::write(dir.join("manifest.json"), b"{}").unwrap();

    let files = viaform_make::hash_tree(&dir, &["manifest.json"]).unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["a/b.txt", "c.txt"]);
    assert_eq!(files[0].sha256, viaform_make::sha256_hex(b"bee"));
    assert_eq!(files[1].sha256, viaform_make::sha256_hex(b"sea"));
    assert_eq!(files[0].bytes, 3);

    let z1 = root.join("one.zip");
    let z2 = root.join("two.zip");
    viaform_make::zip_folder(&dir, &z1).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    viaform_make::zip_folder(&dir, &z2).unwrap();
    let b1 = fs::read(&z1).unwrap();
    assert!(!b1.is_empty());
    assert_eq!(b1, fs::read(&z2).unwrap());
    assert!(!root.join("one.zip.part").exists());
}

#[test]
fn a_manifest_round_trips_with_sorted_files() {
    let dir = tmp("round");
    let m = viaform_make::Manifest {
        format: "viaform-make".into(),
        version: 1,
        project: "Robot".into(),
        built_on: "2026-11-27".into(),
        app: "ViaForm 0.2.0".into(),
        notice: "Nothing is ordered automatically".into(),
        sources: vec![],
        entries: Default::default(),
        settings: serde_json::json!({}),
        files: vec![
            viaform_make::FileEntry { path: "z.txt".into(), sha256: "00".into(), bytes: 1 },
            viaform_make::FileEntry { path: "a.txt".into(), sha256: "11".into(), bytes: 2 },
        ],
        errors: 0,
        warnings: 1,
    };
    viaform_make::write_manifest(&dir, &m).unwrap();
    let text = fs::read_to_string(dir.join("manifest.json")).unwrap();
    assert!(text.ends_with('\n'));
    let back = viaform_make::read_manifest(&dir).unwrap();
    assert_eq!(back.files[0].path, "a.txt");
    assert_eq!(back.files[1].path, "z.txt");
    assert_eq!(back.project, "Robot");
}

#[test]
fn a_newer_manifest_is_refused() {
    let dir = tmp("newer");
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(&serde_json::json!({"format": "viaform-make", "version": 99})).unwrap(),
    )
    .unwrap();
    let err = viaform_make::read_manifest(&dir).unwrap_err();
    assert!(err.contains("newer ViaForm"), "{err}");

    fs::write(dir.join("manifest.json"), br#"{"format": "something-else", "version": 1}"#).unwrap();
    assert!(viaform_make::read_manifest(&dir).is_err());
}

#[test]
fn checks_sort_errors_first_and_stably() {
    let mut c = vec![
        Check::warning("print.overhang", Area::Print, "Overhang", "d", "h"),
        Check::error("board.unrouted", Area::Board, "Unrouted", "d", "h"),
        Check::info("guide.none", Area::Guide, "No guide", "d", "h"),
        Check::error("print.bed_fit", Area::Print, "Too big", "d", "h").at("design", Some("Base")),
    ];
    viaform_make::sort_checks(&mut c);
    let got: Vec<(Severity, Area)> = c.iter().map(|c| (c.severity, c.area)).collect();
    assert_eq!(
        got,
        [(Severity::Error, Area::Print), (Severity::Error, Area::Board), (Severity::Warning, Area::Print), (Severity::Info, Area::Guide)]
    );
    assert_eq!(c[0].target.as_ref().unwrap().object.as_deref(), Some("Base"));
    assert_eq!(serde_json::to_value(Severity::Warning).unwrap(), "warning");
}
