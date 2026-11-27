//! Tolerances: symmetric, deviations, limits and ISO 286 fits. The ISO 286 values are computed
//! from the public formulas (standard tolerance factor, grade multipliers, fundamental deviation
//! formulas per letter) with a fixed rounding; nothing is copied from the standard's tables.
//! `data/iso286.json` is this computation written out once and checked in (see CLEANROOM.md).

use crate::dims::{Part, format_value};
use crate::error::{DrawError, Result};
use crate::model::{FitShow, Tol};
use crate::symbols::Symbol;

/// The main size bands (mm): a size on a band edge belongs to the lower band.
pub const BANDS: [(f64, f64); 13] = [
    (0.0, 3.0),
    (3.0, 6.0),
    (6.0, 10.0),
    (10.0, 18.0),
    (18.0, 30.0),
    (30.0, 50.0),
    (50.0, 80.0),
    (80.0, 120.0),
    (120.0, 180.0),
    (180.0, 250.0),
    (250.0, 315.0),
    (315.0, 400.0),
    (400.0, 500.0),
];

/// Grade multipliers of the standard tolerance factor, IT5 to IT11.
const IT_MULT: [(u8, f64); 7] = [(5, 7.0), (6, 10.0), (7, 16.0), (8, 25.0), (9, 40.0), (10, 64.0), (11, 100.0)];

/// The band index of nominal size `d` (mm), `0 < d <= 500`.
pub fn band(d: f64) -> Result<usize> {
    if !(d > 0.0 && d <= 500.0) {
        return Err(DrawError::params(format!("ISO 286 fits cover sizes above 0 up to 500 mm, not {d} mm")));
    }
    Ok(BANDS.iter().position(|(lo, hi)| d > *lo && d <= *hi).unwrap_or(0))
}

/// The geometric mean of a band (the first band uses 1 to 3 mm).
fn mean(b: usize) -> f64 {
    let (lo, hi) = BANDS[b];
    (lo.max(1.0) * hi).sqrt()
}

/// Rounding of computed values (µm): to 1 µm up to 100 µm, to 10 µm above.
fn round_um(v: f64) -> f64 {
    let a = v.abs();
    let step = if a <= 100.0 { 1.0 } else { 10.0 };
    (a / step + 0.5 - 1e-9).floor() * step * v.signum()
}

/// The standard tolerance IT`grade` of band `b` (µm): `i = 0.45 D^(1/3) + 0.001 D`, times the
/// grade multiplier. Up to 18 mm, IT6 and IT7 round up to the next micrometre (the harmonised
/// values engineering references quote for the small bands).
pub fn it(b: usize, grade: u8) -> Result<f64> {
    let m = IT_MULT.iter().find(|(g, _)| *g == grade).map(|x| x.1).ok_or_else(|| DrawError::params(format!("tolerance grade IT{grade}: grades IT5 to IT11 are available")))?;
    let d = mean(b);
    let i = 0.45 * d.cbrt() + 0.001 * d;
    let v = m * i;
    if (grade == 6 || grade == 7) && BANDS[b].1 <= 18.0 {
        return Ok((v - 1e-9).ceil());
    }
    Ok(round_um(v))
}

/// A class split into its letters and grade: `"H7"` is (`"H"`, 7).
fn split(class: &str) -> Result<(String, u8)> {
    let i = class.find(|c: char| c.is_ascii_digit()).ok_or_else(|| DrawError::params(format!("tolerance class \"{class}\": write a letter and a grade, such as H7")))?;
    let (l, g) = class.split_at(i);
    let grade: u8 = g.parse().map_err(|_| DrawError::params(format!("tolerance class \"{class}\": the grade is not a number")))?;
    Ok((l.to_string(), grade))
}

/// The fundamental deviation of a shaft letter in band `b` (µm): (upper es) or (lower ei).
enum Fund {
    Upper(f64),
    Lower(f64),
    Js,
}

fn shaft_fund(letter: &str, b: usize, grade: u8) -> Result<Fund> {
    let d = mean(b);
    Ok(match letter {
        "f" => Fund::Upper(-round_um(5.5 * d.powf(0.41))),
        "g" => Fund::Upper(-round_um(2.5 * d.powf(0.34))),
        "h" => Fund::Upper(0.0),
        "js" => Fund::Js,
        "k" => Fund::Lower(if (4..=7).contains(&grade) { round_um(0.6 * d.cbrt()) } else { 0.0 }),
        "m" => Fund::Lower(it(b, 7)? - it(b, 6)?),
        "n" => Fund::Lower(round_um(5.0 * d.powf(0.34))),
        _ => {
            return Err(DrawError::params(format!(
                "shaft class \"{letter}{grade}\": f, g, h, js, k, m and n are available (p and s have tabulated deviations with no closed formula)"
            )));
        }
    })
}

/// The upper and lower deviations (mm) of `class` at nominal size `nominal_mm`. Holes are
/// capital letters (H, JS, K, M, N), shafts small ones (f, g, h, js, k, m, n), grades IT5 to IT11.
pub fn deviations(nominal_mm: f64, class: &str) -> Result<(f64, f64)> {
    let (letter, grade) = split(class.trim())?;
    let b = band(nominal_mm)?;
    let t = it(b, grade).map_err(|e| DrawError::params(format!("class \"{class}\": {}", e.message)))?;
    let um = |v: f64| (v / 1000.0 * 1e6).round() / 1e6;
    let hole = letter.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    let (upper, lower) = if !hole {
        match shaft_fund(&letter, b, grade).map_err(|e| DrawError::params(format!("{} (class \"{class}\")", e.message)))? {
            Fund::Upper(es) => (es, es - t),
            Fund::Lower(ei) => (ei + t, ei),
            Fund::Js => {
                let h = ((t / 2.0) * 1.0).floor().max(0.0);
                let h = if (t as i64) % 2 == 1 { (t - 1.0) / 2.0 } else { h };
                (h, -h)
            }
        }
    } else {
        match letter.as_str() {
            "H" => (t, 0.0),
            "JS" => {
                let h = if (t as i64) % 2 == 1 { (t - 1.0) / 2.0 } else { t / 2.0 };
                (h, -h)
            }
            "K" | "M" | "N" => {
                // The special rule up to IT8: ES = -ei of the shaft letter + delta (IT_n - IT_n-1).
                let shaft = letter.to_lowercase();
                let ei = match shaft_fund(&shaft, b, grade)? {
                    Fund::Lower(ei) => ei,
                    _ => 0.0,
                };
                let es = if grade <= 8 {
                    -ei + (t - it(b, grade - 1)?)
                } else if letter == "N" {
                    0.0
                } else {
                    -ei
                };
                (es, es - t)
            }
            _ => return Err(DrawError::params(format!("hole class \"{class}\": H, JS, K, M and N are available"))),
        }
    };
    Ok((um(upper), um(lower)))
}

/// A deviation as written on a drawing: `+0.021`, `-0.007`, `0`.
pub fn signed(v: f64) -> String {
    if v.abs() < 1e-12 {
        return "0".into();
    }
    let s = format_value(v.abs(), 3);
    if v > 0.0 { format!("+{s}") } else { format!("-{s}") }
}

/// The parts a tolerance adds after the value: inline parts and stacked deviations (upper,
/// lower).
pub fn tol_parts(t: &Tol, nominal: f64) -> (Vec<Part>, Vec<Part>) {
    match t {
        Tol::Symmetric { value } => (vec![Part::Sym(Symbol::PlusMinus), Part::Text(format_value(*value, 3))], vec![]),
        Tol::Deviation { upper, lower } => (vec![], vec![Part::Text(signed(*upper)), Part::Text(signed(*lower))]),
        Tol::Limits { upper, lower } => (vec![], vec![Part::Text(format_value(nominal + upper, 3)), Part::Text(format_value(nominal + lower, 3))]),
        Tol::Fit { class, show } => {
            let dev = deviations(nominal, class.split('/').next().unwrap_or(class)).ok();
            let inline = vec![Part::Text(format!(" {class}"))];
            let stack = dev.map(|(u, l)| vec![Part::Text(signed(u)), Part::Text(signed(l))]).unwrap_or_default();
            match show {
                FitShow::Class => (inline, vec![]),
                FitShow::Deviations => (vec![], stack),
                FitShow::Both => (inline, stack),
            }
        }
    }
}

/// The table written to `data/iso286.json`: bands, IT values (µm) per grade, and every class's
/// deviations (µm) per band.
pub fn table() -> serde_json::Value {
    let mut bands = Vec::new();
    let classes = ["H", "JS", "K", "M", "N", "f", "g", "h", "js", "k", "m", "n"];
    for (b, (lo, hi)) in BANDS.iter().enumerate() {
        let its: serde_json::Map<String, serde_json::Value> = IT_MULT.iter().map(|(g, _)| (format!("IT{g}"), serde_json::json!(it(b, *g).unwrap_or(f64::NAN)))).collect();
        let mut dev = serde_json::Map::new();
        for c in classes {
            for g in 5..=11u8 {
                if let Ok((u, l)) = deviations(*hi, &format!("{c}{g}")) {
                    dev.insert(format!("{c}{g}"), serde_json::json!([(u * 1000.0).round(), (l * 1000.0).round()]));
                }
            }
        }
        bands.push(serde_json::json!({"over": lo, "up_to": hi, "it_um": its, "deviations_um": dev}));
    }
    serde_json::json!({
        "format": "viaform-iso286/1",
        "source": "computed by viaform-drawing tolerance.rs from the ISO 286-1 formulas (see CLEANROOM.md); not copied from the standard",
        "bands": bands,
    })
}
