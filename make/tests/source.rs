mod fixture;

use std::io::Read;

use fixture::{Fixture, tmp};
use viaform_make::Settings;

fn entry(path: &std::path::Path, name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut e = z.by_name(name).unwrap();
    let mut v = Vec::new();
    e.read_to_end(&mut v).unwrap();
    v
}

#[test]
fn settings_survive_save_and_keep_other_entries() {
    let p = fixture::project(&tmp("settings-keep"), Fixture { assembly: true, ..Fixture::default() });
    let before = entry(&p, "assembly.json");
    let s = Settings { nozzle_mm: 0.6, ..Settings::default() };
    viaform_make::settings::write_into(&p, &s).unwrap();
    assert_eq!(viaform_make::settings::read_from(&p).unwrap(), Some(s.clone()));
    assert_eq!(entry(&p, "assembly.json"), before);
    // Written again: one make.json, still the same.
    viaform_make::settings::write_into(&p, &s).unwrap();
    let z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
    assert_eq!(z.file_names().filter(|n| n.as_ref().is_ok_and(|n| n == viaform_make::settings::ENTRY)).count(), 1);
}

#[test]
fn defaults_apply_when_the_project_has_no_make_json() {
    let p = fixture::project(&tmp("settings-default"), Fixture::default());
    let s = viaform_make::Source::open(&p, None).unwrap();
    assert_eq!(s.settings.bed_mm, [256.0, 256.0, 256.0]);
    assert_eq!(s.settings.min_wall(), 0.8);
    assert!(s.entries.contains_key("design.solidcraft"));
    assert_eq!(s.stem, "Robot");
    assert!(s.assembly.is_none() && s.bom.is_none() && s.flow.is_none() && s.drawings.is_empty());
    assert!(s.renders.is_none());
}

#[test]
fn source_reads_every_entry_of_the_project() {
    let dir = tmp("source-all");
    let p = fixture::project(&dir, Fixture::all());
    let renders = dir.join("Robot.viaform-data").join("renders");
    std::fs::create_dir_all(&renders).unwrap();
    let s = viaform_make::Source::open(&p, None).unwrap();
    assert_eq!(s.assembly.as_ref().unwrap().joints.len(), 1);
    assert!(s.bom.is_some());
    assert_eq!(s.drawings.len(), 1);
    assert!(s.flow.is_some());
    for k in ["assembly.json", "bom.json", "flow.json", "viaform.json"] {
        assert!(s.entries.contains_key(k), "{k}: {:?}", s.entries.keys());
    }
    assert!(s.entries.keys().any(|k| k.starts_with("drawings/")));
    assert_eq!(s.entries["assembly.json"], viaform_make::sha256_hex(&entry(&p, "assembly.json")));
    assert_eq!(s.renders.as_deref(), Some(renders.as_path()));
}

#[test]
fn bad_settings_are_refused_with_a_reason() {
    let bad = Settings { nozzle_mm: 0.0, ..Settings::default() };
    assert!(bad.validate().unwrap_err().contains("nozzle"));
    let newer = Settings { version: 99, ..Settings::default() };
    assert!(newer.validate().unwrap_err().contains("newer ViaForm"));
    let p = fixture::project(&tmp("settings-bad"), Fixture::default());
    assert!(viaform_make::settings::write_into(&p, &bad).unwrap_err().contains("nozzle"));
    assert!(Settings { bed_mm: [256.0, 0.0, 256.0], ..Settings::default() }.validate().is_err());
    assert!(Settings { overhang_deg: 95.0, ..Settings::default() }.validate().is_err());
}
