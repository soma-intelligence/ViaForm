//! Printability checks on each printed part, laid as it will be printed: open or doubled
//! surfaces and parts larger than the bed block the export; overhangs and thin walls warn.
//! The figures come from the checks Generate's maps paint (`viaform_generative::solid::checks`).

use viaform_generative::solid::Mesh;
use viaform_generative::solid::checks::{CheckRequest, Status, check};

use crate::check::{Area, Check};
use crate::parts::{Part, bounds};
use crate::settings::Settings;

/// Shortest decimal form of a length, for the messages.
fn mm(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    format!("{r}")
}

/// The checks for one part from its laid mesh. Parts that are not printed get none.
pub fn check_part(part: &Part, laid: &(Vec<[f64; 3]>, Vec<[u32; 3]>), s: &Settings) -> Vec<Check> {
    if !part.process.printed() {
        return Vec::new();
    }
    let key = &part.key;
    let object = part.bodies.first().map(String::as_str);
    let at = |c: Check| c.at("design", object);
    let mut out = Vec::new();

    let (pos, tris) = laid;
    let mesh = Mesh {
        positions: pos.iter().flat_map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect(),
        indices: tris.iter().flat_map(|t| *t).collect(),
        stress: Vec::new(),
    };
    let min_wall = s.min_wall_mm.unwrap_or(2.0 * part.nozzle_mm);
    let req = CheckRequest {
        process: "additive".into(),
        build: Some([0.0, 0.0, 1.0]),
        overhang: s.overhang_deg,
        min_wall: Some(min_wall),
        max_bodies: usize::MAX,
        ..Default::default()
    };
    let report = check(&mesh, &req);
    let repair = format!("Repair {key} in Design: close the open edges or remove the doubled faces");
    for c in &report.checks {
        match (c.id.as_str(), c.status) {
            ("watertight", Status::Fail) => {
                out.push(at(Check::error("print.watertight", Area::Print, &format!("{key} is not watertight"), &c.detail, &repair)));
            }
            ("manifold", Status::Fail) => {
                out.push(at(Check::error("print.manifold", Area::Print, &format!("{key} has doubled or open faces"), &c.detail, &repair)));
            }
            ("overhangs", Status::Fail | Status::Warning) => {
                out.push(at(Check::warning(
                    "print.overhang",
                    Area::Print,
                    &format!("{key} overhangs past {} degrees", mm(s.overhang_deg)),
                    &c.detail,
                    &format!("Turn {key} with Print Face in Design, or allow supports in your slicer"),
                )));
            }
            ("min_wall", Status::Fail | Status::Warning) => {
                out.push(at(Check::warning(
                    "print.min_wall",
                    Area::Print,
                    &format!("{key} has walls under {} mm", mm(min_wall)),
                    &c.detail,
                    &format!("Thicken walls under {} mm in {key}, or choose a {} mm nozzle in Print Settings", mm(min_wall), mm(part.nozzle_mm / 2.0)),
                )));
            }
            _ => {}
        }
    }

    if let Some(size) = size(pos) {
        let bed = s.bed_mm;
        if fit(size, bed).is_none() {
            out.push(at(Check::error(
                "print.bed_fit",
                Area::Print,
                &format!("{key} is larger than the bed"),
                &format!(
                    "{key} is {} x {} x {} mm; the bed is {} x {} x {} mm",
                    mm(size[0]),
                    mm(size[1]),
                    mm(size[2]),
                    mm(bed[0]),
                    mm(bed[1]),
                    mm(bed[2])
                ),
                &format!("Split {key} in Design, turn it with Print Face, or choose a larger printer in Print Settings"),
            )));
        }
    }
    out
}

fn size(pos: &[[f64; 3]]) -> Option<[f64; 3]> {
    if pos.is_empty() {
        return None;
    }
    let (lo, hi) = bounds(pos);
    Some([hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]])
}

/// How the laid part fits the bed: Some(0) as it lies, Some(90) turned a quarter turn about Z,
/// None when it does not fit either way.
fn fit(size: [f64; 3], bed: [f64; 3]) -> Option<u32> {
    const EPS: f64 = 1e-6;
    if size[2] > bed[2] + EPS {
        return None;
    }
    if size[0] <= bed[0] + EPS && size[1] <= bed[1] + EPS {
        Some(0)
    } else if size[1] <= bed[0] + EPS && size[0] <= bed[1] + EPS {
        Some(90)
    } else {
        None
    }
}

/// `Some(90)` when the laid part fits the bed only turned a quarter turn about Z (the print
/// hints note it as `turn_on_bed`), else None.
pub fn turn_on_bed(laid: &(Vec<[f64; 3]>, Vec<[u32; 3]>), s: &Settings) -> Option<u32> {
    size(&laid.0).and_then(|sz| fit(sz, s.bed_mm)).filter(|t| *t == 90)
}
