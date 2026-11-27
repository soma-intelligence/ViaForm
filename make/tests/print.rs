mod fixture;

use fixture::{Fixture, tmp};
use serde_json::json;
use viaform_make::parts::{self, Part};
use viaform_make::{Check, Severity, Source, print};

fn checks_of(src: &Source, part: &Part) -> Vec<Check> {
    let (pos, tris, _, _) = parts::laid_mesh(src, part).unwrap();
    print::check_part(part, &(pos, tris), &src.settings)
}

#[test]
fn a_part_larger_than_the_bed_is_an_error_with_a_hint() {
    let p = fixture::project(&tmp("print-bed"), Fixture { assembly: true, ..Fixture::default() });
    let mut src = Source::open(&p, None).unwrap();
    src.settings.bed_mm = [30.0, 30.0, 30.0];
    let (list, _) = parts::list(&src);
    let arm = list.iter().find(|p| p.key == "Arm").unwrap();
    assert!(checks_of(&src, arm).iter().all(|c| c.id != "print.bed_fit"));
    let base = list.iter().find(|p| p.key == "Base").unwrap();
    let c = checks_of(&src, base);
    let fit = c.iter().find(|c| c.id == "print.bed_fit").expect("Base does not fit a 30 mm bed");
    assert_eq!(fit.severity, Severity::Error);
    assert!(fit.hint.contains("Split"), "{}", fit.hint);
    assert!(fit.detail.contains("40 x 20 x 10"), "{}", fit.detail);
    assert_eq!(fit.target.as_ref().unwrap().stage, "design");
}

#[test]
fn bed_fit_uses_the_laid_orientation() {
    let dir = tmp("print-laid");
    let upright = fixture::project(&dir, Fixture { assembly: true, ..Fixture::default() });
    let mut src = Source::open(&upright, None).unwrap();
    src.settings.bed_mm = [35.0, 35.0, 20.0];
    let (list, _) = parts::list(&src);
    let arm = list.iter().find(|p| p.key == "Arm").unwrap();
    assert!(checks_of(&src, arm).iter().any(|c| c.id == "print.bed_fit"), "30 mm tall does not fit under 20 mm");

    let mut ws = fixture::workspace(false);
    ws.cad_execute("body.print_face", &json!({"body": "Arm", "point": [15, 10, 25]})).unwrap();
    let side = dir.join("Side.viaform");
    fixture::save(&mut ws, &side, Fixture { assembly: true, ..Fixture::default() });
    let mut src = Source::open(&side, None).unwrap();
    src.settings.bed_mm = [35.0, 35.0, 20.0];
    let (list, _) = parts::list(&src);
    let arm = list.iter().find(|p| p.key == "Arm").unwrap();
    let c = checks_of(&src, arm);
    assert!(c.iter().all(|c| c.id != "print.bed_fit"), "{c:?}");
}

#[test]
fn thin_walls_and_overhangs_are_warnings_not_errors() {
    let dir = tmp("print-thin");
    let mut ws = viaform_core::Workspace::default();
    ws.cad_execute("solid.box", &json!({"length": 20, "width": 20, "height": 0.5, "body_name": "Plate"})).unwrap();
    ws.cad_execute("solid.box", &json!({"length": 20, "width": 20, "height": 20, "corner": [100, 0, 0], "body_name": "Tilt", "operation": "new"}))
        .unwrap();
    ws.cad_execute("solid.move", &json!({"bodies": ["Tilt"], "axis": [1, 0, 0], "angle": 60})).unwrap();
    let p = dir.join("Thin.viaform");
    {
        let _held = viaform_make::source::project_lock();
        viaform_core::project::save(&mut ws, &p).unwrap();
    }
    let src = Source::open(&p, None).unwrap();
    let (list, _) = parts::list(&src);
    let plate = list.iter().find(|p| p.key == "Plate").unwrap();
    let c = checks_of(&src, plate);
    let thin = c.iter().find(|c| c.id == "print.min_wall").unwrap_or_else(|| panic!("{c:?}"));
    assert_eq!(thin.severity, Severity::Warning);
    assert!(!thin.hint.is_empty());
    assert!(c.iter().all(|c| c.severity != Severity::Error), "{c:?}");

    let tilt = list.iter().find(|p| p.key == "Tilt").unwrap();
    let c = checks_of(&src, tilt);
    let over = c.iter().find(|c| c.id == "print.overhang").unwrap_or_else(|| panic!("{c:?}"));
    assert_eq!(over.severity, Severity::Warning);
    assert!(over.hint.contains("Print Face"));
    assert!(c.iter().all(|c| c.severity != Severity::Error), "{c:?}");
}

#[test]
fn bought_parts_are_not_checked() {
    let p = fixture::project(&tmp("print-buy"), Fixture { assembly: true, ..Fixture::default() });
    let mut src = Source::open(&p, None).unwrap();
    src.settings.bed_mm = [1.0, 1.0, 1.0];
    src.settings.parts.insert("Base".into(), viaform_make::settings::PartSettings { process: Some("buy".into()), ..Default::default() });
    let (list, _) = parts::list(&src);
    let base = list.iter().find(|p| p.key == "Base").unwrap();
    assert!(checks_of(&src, base).is_empty());
}
