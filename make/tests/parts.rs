mod fixture;

use std::io::Read;

use fixture::{Fixture, tmp};
use serde_json::json;
use viaform_make::parts::{self, Orientation, Process};
use viaform_make::{Severity, Source};

fn entry(path: &std::path::Path, name: &str) -> String {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut e = z.by_name(name).unwrap();
    let mut v = String::new();
    e.read_to_string(&mut v).unwrap();
    v
}

#[test]
fn every_part_gets_a_step_and_printed_parts_a_3mf() {
    let dir = tmp("parts-all");
    let p = fixture::project(&dir, Fixture::all());
    let mut src = Source::open(&p, None).unwrap();
    let (list, checks) = parts::list(&src);
    let keys: Vec<&str> = list.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["Arm", "Base"]);
    assert_eq!(list[0].process, Process::Print);
    assert_eq!(list[0].material, "PETG");
    assert_eq!(list[1].process, Process::Unknown);
    assert_eq!(list[1].material, "PLA");
    let unknown: Vec<_> = checks.iter().filter(|c| c.id == "print.process_unknown").collect();
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].severity, Severity::Warning);
    assert!(!unknown[0].hint.is_empty());

    let out = dir.join("bundle");
    for part in &list {
        parts::write_step(&mut src, part, &out).unwrap();
        parts::write_3mf(&src, part, &out).unwrap();
    }
    parts::write_hints(&list, &src.settings, &out).unwrap();
    for f in ["parts/step/Arm.step", "parts/step/Base.step", "parts/3mf/Arm.3mf", "parts/3mf/Base.3mf", "parts/print-hints.json"] {
        assert!(out.join(f).is_file(), "{f}");
    }
    let step = std::fs::read_to_string(out.join("parts/step/Arm.step")).unwrap();
    assert!(step.starts_with("ISO-10303-21;"));
    let model = entry(&out.join("parts/3mf/Arm.3mf"), "3D/3dmodel.model");
    assert!(model.contains("viaform:material") && model.contains("PETG"), "{}", &model[..model.len().min(800)]);
    assert!(model.contains("viaform:quantity"));
    let hints: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(out.join("parts/print-hints.json")).unwrap()).unwrap();
    assert_eq!(hints["parts"].as_array().unwrap().len(), 2);
    assert_eq!(hints["parts"][0]["file"], "Arm");
}

#[test]
fn a_part_laid_on_its_print_face_rests_at_z_zero() {
    let dir = tmp("parts-face");
    let mut ws = fixture::workspace(false);
    // The Arm's -X side face (Arm spans x 15..25, y 5..15, z 10..40).
    ws.cad_execute("body.print_face", &json!({"body": "Arm", "point": [15, 10, 25]})).unwrap();
    let p = dir.join("Robot.viaform");
    fixture::save(&mut ws, &p, Fixture { assembly: true, ..Fixture::default() });
    let src = Source::open(&p, None).unwrap();
    let (list, _) = parts::list(&src);
    let arm = list.iter().find(|p| p.key == "Arm").unwrap();
    let (pos, _, orientation, warning) = parts::laid_mesh(&src, arm).unwrap();
    assert!(warning.is_none());
    match orientation {
        Orientation::PrintFace { down, .. } => assert!((down[0] + 1.0).abs() < 1e-9 && down[1].abs() < 1e-9 && down[2].abs() < 1e-9, "{down:?}"),
        o => panic!("{o:?}"),
    }
    let (lo, hi) = parts::bounds(&pos);
    assert!(lo[2].abs() < 1e-6, "{lo:?}");
    assert!((hi[2] - 10.0).abs() < 1e-6, "lying on its side the arm is 10 mm tall: {hi:?}");
    let mut xy = [hi[0] - lo[0], hi[1] - lo[1]];
    xy.sort_by(f64::total_cmp);
    assert!((xy[0] - 10.0).abs() < 1e-6 && (xy[1] - 30.0).abs() < 1e-6, "{lo:?} {hi:?}");
    assert!((lo[0] + hi[0]).abs() < 1e-6 && (lo[1] + hi[1]).abs() < 1e-6, "centred: {lo:?} {hi:?}");
}

#[test]
fn part_without_print_face_is_written_as_modelled_with_a_warning() {
    let p = fixture::project(&tmp("parts-noface"), Fixture { assembly: true, ..Fixture::default() });
    let src = Source::open(&p, None).unwrap();
    let (list, _) = parts::list(&src);
    let arm = list.iter().find(|p| p.key == "Arm").unwrap();
    assert_eq!(arm.orientation, Orientation::AsModelled);
    let (pos, _, orientation, warning) = parts::laid_mesh(&src, arm).unwrap();
    assert_eq!(orientation, Orientation::AsModelled);
    let w = warning.unwrap();
    assert_eq!(w.id, "print.no_print_face");
    assert_eq!(w.severity, Severity::Warning);
    assert!(!w.hint.is_empty());
    let (lo, hi) = parts::bounds(&pos);
    assert!(lo[2].abs() < 1e-9 && (hi[2] - 30.0).abs() < 1e-6, "{lo:?} {hi:?}");
}

#[test]
fn step_and_3mf_are_byte_identical_across_builds() {
    let dir = tmp("parts-same");
    let p = fixture::project(&dir, Fixture::all());
    let mut outs = Vec::new();
    for n in 0..2 {
        let out = dir.join(format!("out{n}"));
        let mut src = Source::open(&p, None).unwrap();
        let (list, _) = parts::list(&src);
        for part in &list {
            parts::write_step(&mut src, part, &out).unwrap();
            parts::write_3mf(&src, part, &out).unwrap();
        }
        parts::write_hints(&list, &src.settings, &out).unwrap();
        outs.push(out);
    }
    let a = viaform_make::hash_tree(&outs[0], &[]).unwrap();
    let b = viaform_make::hash_tree(&outs[1], &[]).unwrap();
    assert_eq!(a.len(), 5);
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x, y, "{} differs between builds", x.path);
    }
}
