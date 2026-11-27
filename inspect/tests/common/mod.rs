#![allow(dead_code)]

use std::path::PathBuf;

use serde_json::{Value, json};
use viaform_inspect::Session;
use viaform_inspect::profile::{CompModel, Compensation};

/// A fresh temporary directory for one test.
pub fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("viaform-inspect-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn call(s: &mut Session, cmd: &str, params: Value) -> Value {
    match s.call(cmd, &params) {
        Ok(v) => v,
        Err(e) => panic!("{cmd} failed: {e}"),
    }
}

/// The printer as it really behaves: 0.48 % XY shrinkage, contours +0.04 mm, holes -0.11 mm a side.
pub fn a1_petg_truth() -> Compensation {
    Compensation {
        scale: [0.9952, 0.9961, 0.9985],
        contour_mm: 0.04,
        hole_mm: 0.11,
        ..Compensation::identity(CompModel::ScaleHoles)
    }
}

pub fn new_profile(s: &mut Session) {
    call(
        s,
        "compensate.profile.new",
        json!({
            "id": "a1-petg",
            "machine": {"vendor": "Bambu Lab", "model": "A1", "nozzle_mm": 0.4},
            "material": {"family": "PETG", "brand": "Bambu", "product": "PETG Basic"},
            "settings": {"layer_mm": 0.2, "walls": 3, "infill": 0.15},
            "default_tolerance_mm": 0.2,
            "default_form_tolerance_mm": 0.2
        }),
    );
}

pub fn caliper() -> Value {
    json!({"id": "caliper", "kind": "ble_caliper", "model": "Sylvac S_Cal EVO", "serial": "SY-118204", "resolution_mm": 0.01})
}
