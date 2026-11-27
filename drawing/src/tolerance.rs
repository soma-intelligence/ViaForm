//! Tolerances: symmetric, deviations, limits and ISO 286 fits. The ISO 286 values are computed
//! from the public formulas (standard tolerance factor, grade multipliers, fundamental deviation
//! formulas per letter) with a fixed rounding; nothing is copied from the standard's tables.
//! Cells the computation cannot reproduce (checked against openly published tables) are refused.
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

/// Grade multipliers of the standard tolerance factor, IT5 to IT10 (IT11 is ten times IT6).
const IT_MULT: [(u8, f64); 6] = [(5, 7.0), (6, 10.0), (7, 16.0), (8, 25.0), (9, 40.0), (10, 64.0)];

/// Cells (grade, band index) where the formula and the rounding below give a value other than
/// the one openly published tables print (see CLEANROOM.md): they are refused, never printed.
const REFUSED_IT: [(u8, usize); 14] = [(6, 0), (6, 1), (6, 11), (6, 12), (7, 0), (7, 2), (7, 3), (7, 12), (9, 0), (9, 1), (10, 0), (10, 1), (10, 2), (10, 3)];

/// Fundamental deviation cells (shaft letter, band index) refused for the same reason.
const REFUSED_FUND: [(&str, usize); 6] = [("f", 0), ("f", 11), ("f", 12), ("g", 0), ("n", 0), ("n", 7)];

/// Hole cells (class, band index) where the delta rule does not give the published value.
const REFUSED_HOLE: [(&str, usize); 1] = [("M6", 10)];

/// The band index of nominal size `d` (mm), `0 < d <= 500`.
pub fn band(d: f64) -> Result<usize> {
    if !(d > 0.0 && d <= 500.0) {
        return Err(DrawError::params(format!("ISO 286 fits cover sizes above 0 up to 500 mm, not {d} mm")));
    }
    Ok(BANDS.iter().position(|(lo, hi)| d > *lo && d <= *hi).unwrap_or(0))
}

fn band_text(b: usize) -> String {
    let (lo, hi) = BANDS[b];
    format!("over {lo} up to {hi} mm")
}

/// The geometric mean of a band (the first band uses 1 to 3 mm).
fn mean(b: usize) -> f64 {
    let (lo, hi) = BANDS[b];
    (lo.max(1.0) * hi).sqrt()
}

/// Half up to a multiple of `step`, keeping the sign.
fn to_step(v: f64, step: f64) -> f64 {
    (v.abs() / step + 0.5 - 1e-9).floor() * step * v.signum()
}

/// Rounding of computed standard tolerances (µm): 1 up to 100, 5 above 100 up to 200, 10 above.
fn round_it(v: f64) -> f64 {
    let a = v.abs();
    to_step(v, if a <= 100.0 { 1.0 } else if a <= 200.0 { 5.0 } else { 10.0 })
}

/// Rounding of computed fundamental deviations (µm): 1 up to 45, 2 above 45 up to 60, 5 above.
fn round_fund(v: f64) -> f64 {
    let a = v.abs();
    to_step(v, if a <= 45.0 { 1.0 } else if a <= 60.0 { 2.0 } else { 5.0 })
}

/// The standard tolerance IT`grade` of band `b` (µm): `i = 0.45 D^(1/3) + 0.001 D`, times the
/// grade multiplier, rounded; IT11 is ten times IT6 (from IT6 on, the tolerance is multiplied by
/// 10 every fifth grade). A cell the formula cannot reproduce is refused.
pub fn it(b: usize, grade: u8) -> Result<f64> {
    if grade == 11 {
        return it(b, 6).map(|v| v * 10.0).map_err(|_| refused_it(b, grade));
    }
    let m = IT_MULT.iter().find(|(g, _)| *g == grade).map(|x| x.1).ok_or_else(|| DrawError::params(format!("tolerance grade IT{grade}: grades IT5 to IT11 are available")))?;
    if REFUSED_IT.contains(&(grade, b)) {
        return Err(refused_it(b, grade));
    }
    let d = mean(b);
    Ok(round_it(m * (0.45 * d.cbrt() + 0.001 * d)))
}

fn refused_it(b: usize, grade: u8) -> DrawError {
    DrawError::params(format!(
        "IT{grade} {}: the published formula and rounding do not reproduce the standard value here, so no deviation is printed (write the limits as deviations)",
        band_text(b)
    ))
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
    if REFUSED_FUND.contains(&(letter, b)) {
        return Err(DrawError::params(format!(
            "the fundamental deviation of {letter} {}: the published formula and rounding do not reproduce the standard value here, so no deviation is printed",
            band_text(b)
        )));
    }
    let d = mean(b);
    Ok(match letter {
        "f" => Fund::Upper(round_fund(-5.5 * d.powf(0.41))),
        "g" => Fund::Upper(round_fund(-2.5 * d.powf(0.34))),
        "h" => Fund::Upper(0.0),
        "js" => Fund::Js,
        // ei = 0 up to 3 mm and outside grades 4 to 7.
        "k" => Fund::Lower(if b > 0 && (4..=7).contains(&grade) { round_fund(0.6 * d.cbrt()) } else { 0.0 }),
        "m" => Fund::Lower(it(b, 7)? - it(b, 6)?),
        "n" => Fund::Lower(round_fund(5.0 * d.powf(0.34))),
        _ => {
            return Err(DrawError::params(format!(
                "shaft class \"{letter}{grade}\": f, g, h, js, k, m and n are available (p and s have tabulated deviations with no closed formula)"
            )));
        }
    })
}

/// The upper and lower deviations (mm) of `class` at nominal size `nominal_mm`. Holes are
/// capital letters (H, JS, K6 to K8, M6 to M8, N6 and up), shafts small ones (f, g, h, js, k, m,
/// n), grades IT5 to IT11. A cell the computation cannot reproduce is an error, never a guess.
pub fn deviations(nominal_mm: f64, class: &str) -> Result<(f64, f64)> {
    let (letter, grade) = split(class.trim())?;
    let b = band(nominal_mm)?;
    let ctx = |e: DrawError| DrawError::params(format!("class \"{class}\": {}", e.message));
    let t = it(b, grade).map_err(ctx)?;
    let um = |v: f64| (v / 1000.0 * 1e7).round() / 1e7;
    let hole = letter.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    let (upper, lower) = if !hole {
        match shaft_fund(&letter, b, grade).map_err(ctx)? {
            Fund::Upper(es) => (es, es - t),
            Fund::Lower(ei) => (ei + t, ei),
            Fund::Js => (t / 2.0, -t / 2.0),
        }
    } else {
        match letter.as_str() {
            "H" => (t, 0.0),
            "JS" => (t / 2.0, -t / 2.0),
            "K" | "M" | "N" => {
                let checked = match letter.as_str() {
                    "N" => grade >= 6,
                    _ => (6..=8).contains(&grade),
                };
                if !checked {
                    return Err(DrawError::params(format!("hole class \"{class}\": K and M are available in grades 6 to 8, N from grade 6")));
                }
                if REFUSED_HOLE.contains(&(format!("{letter}{grade}").as_str(), b)) {
                    return Err(DrawError::params(format!(
                        "class \"{class}\" {}: the delta rule does not give the standard value here, so no deviation is printed",
                        band_text(b)
                    )));
                }
                // The shaft letter's ei (k of grades 4 to 7 for K).
                let shaft = letter.to_lowercase();
                let ei = || match shaft_fund(&shaft, b, if shaft == "k" { 7 } else { grade }).map_err(ctx)? {
                    Fund::Lower(ei) => Ok(ei),
                    _ => Ok(0.0),
                };
                let es = if grade <= 8 {
                    // ES = -ei + delta (IT_n - IT_n-1) above 3 mm; delta is 0 up to 3 mm.
                    let delta = if b == 0 { 0.0 } else { t - it(b, grade - 1).map_err(ctx)? };
                    -ei()? + delta
                } else if b == 0 {
                    -ei()?
                } else {
                    0.0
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
        let its: serde_json::Map<String, serde_json::Value> = (5..=11u8).map(|g| (format!("IT{g}"), it(b, g).map_or(serde_json::Value::Null, |v| serde_json::json!(v)))).collect();
        let mut dev = serde_json::Map::new();
        for c in classes {
            for g in 5..=11u8 {
                if let Ok((u, l)) = deviations(*hi, &format!("{c}{g}")) {
                    dev.insert(format!("{c}{g}"), serde_json::json!([(u * 10000.0).round() / 10.0, (l * 10000.0).round() / 10.0]));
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
