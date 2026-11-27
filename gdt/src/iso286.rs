//! ISO 286-1:2010 limits and fits for nominal sizes above 0 up to 500 mm.
//!
//! - Standard tolerance grades IT1 to IT18 (table 1).
//! - Fundamental deviations of shafts a, b, c, d, e, f, g, h, js, j (5 to 7), k, m, n, p, r, s,
//!   t, u (table 2 and 3) and of holes by the general rule (`EI = -es`), the special rule with
//!   delta for J to N up to IT8 and P to U up to IT7, and the J6, J7, J8 table.
//!
//! Every value is in micrometres in the tables; the API answers in millimetres too. A range
//! reads "above the previous bound, up to and including this one" (30 mm falls in 18-30).

use serde::{Deserialize, Serialize};

/// Upper bounds of the fine size ranges (mm), used where a deviation changes inside a main range.
const FINE: [f64; 25] = [
    3.0, 6.0, 10.0, 14.0, 18.0, 24.0, 30.0, 40.0, 50.0, 65.0, 80.0, 100.0, 120.0, 140.0, 160.0, 180.0, 200.0, 225.0,
    250.0, 280.0, 315.0, 355.0, 400.0, 450.0, 500.0,
];
/// Main range of each fine range: <=3, 3-6, 6-10, 10-18, 18-30, 30-50, 50-80, 80-120, 120-180,
/// 180-250, 250-315, 315-400, 400-500.
const MAIN_OF_FINE: [usize; 25] = [0, 1, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 8, 9, 9, 9, 10, 10, 11, 11, 12, 12];

/// Standard tolerance grades IT1..IT18 in micrometres, per main range.
const IT: [[f64; 13]; 18] = [
    [0.8, 1.0, 1.0, 1.2, 1.5, 1.5, 2.0, 2.5, 3.5, 4.5, 6.0, 7.0, 8.0],
    [1.2, 1.5, 1.5, 2.0, 2.5, 2.5, 3.0, 4.0, 5.0, 7.0, 8.0, 9.0, 10.0],
    [2.0, 2.5, 2.5, 3.0, 4.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 13.0, 15.0],
    [3.0, 4.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0],
    [4.0, 5.0, 6.0, 8.0, 9.0, 11.0, 13.0, 15.0, 18.0, 20.0, 23.0, 25.0, 27.0],
    [6.0, 8.0, 9.0, 11.0, 13.0, 16.0, 19.0, 22.0, 25.0, 29.0, 32.0, 36.0, 40.0],
    [10.0, 12.0, 15.0, 18.0, 21.0, 25.0, 30.0, 35.0, 40.0, 46.0, 52.0, 57.0, 63.0],
    [14.0, 18.0, 22.0, 27.0, 33.0, 39.0, 46.0, 54.0, 63.0, 72.0, 81.0, 89.0, 97.0],
    [25.0, 30.0, 36.0, 43.0, 52.0, 62.0, 74.0, 87.0, 100.0, 115.0, 130.0, 140.0, 155.0],
    [40.0, 48.0, 58.0, 70.0, 84.0, 100.0, 120.0, 140.0, 160.0, 185.0, 210.0, 230.0, 250.0],
    [60.0, 75.0, 90.0, 110.0, 130.0, 160.0, 190.0, 220.0, 250.0, 290.0, 320.0, 360.0, 400.0],
    [100.0, 120.0, 150.0, 180.0, 210.0, 250.0, 300.0, 350.0, 400.0, 460.0, 520.0, 570.0, 630.0],
    [140.0, 180.0, 220.0, 270.0, 330.0, 390.0, 460.0, 540.0, 630.0, 720.0, 810.0, 890.0, 970.0],
    [250.0, 300.0, 360.0, 430.0, 520.0, 620.0, 740.0, 870.0, 1000.0, 1150.0, 1300.0, 1400.0, 1550.0],
    [400.0, 480.0, 580.0, 700.0, 840.0, 1000.0, 1200.0, 1400.0, 1600.0, 1850.0, 2100.0, 2300.0, 2500.0],
    [600.0, 750.0, 900.0, 1100.0, 1300.0, 1600.0, 1900.0, 2200.0, 2500.0, 2900.0, 3200.0, 3600.0, 4000.0],
    [1000.0, 1200.0, 1500.0, 1800.0, 2100.0, 2500.0, 3000.0, 3500.0, 4000.0, 4600.0, 5200.0, 5700.0, 6300.0],
    [1400.0, 1800.0, 2200.0, 2700.0, 3300.0, 3900.0, 4600.0, 5400.0, 6300.0, 7200.0, 8100.0, 8900.0, 9700.0],
];

// Shaft upper deviations es (negative, given as magnitudes) for a to g, fine ranges.
const A: [f64; 25] = [
    270.0, 270.0, 280.0, 290.0, 290.0, 300.0, 300.0, 310.0, 320.0, 340.0, 360.0, 380.0, 410.0, 460.0, 520.0, 580.0,
    660.0, 740.0, 820.0, 920.0, 1050.0, 1200.0, 1350.0, 1500.0, 1650.0,
];
const B: [f64; 25] = [
    140.0, 140.0, 150.0, 150.0, 150.0, 160.0, 160.0, 170.0, 180.0, 190.0, 200.0, 220.0, 240.0, 260.0, 280.0, 310.0,
    340.0, 380.0, 420.0, 480.0, 540.0, 600.0, 680.0, 760.0, 840.0,
];
const C: [f64; 25] = [
    60.0, 70.0, 80.0, 95.0, 95.0, 110.0, 110.0, 120.0, 130.0, 140.0, 150.0, 170.0, 180.0, 200.0, 210.0, 230.0, 240.0,
    260.0, 280.0, 300.0, 330.0, 360.0, 400.0, 440.0, 480.0,
];
// Main ranges.
const D: [f64; 13] = [20.0, 30.0, 40.0, 50.0, 65.0, 80.0, 100.0, 120.0, 145.0, 170.0, 190.0, 210.0, 230.0];
const E: [f64; 13] = [14.0, 20.0, 25.0, 32.0, 40.0, 50.0, 60.0, 72.0, 85.0, 100.0, 110.0, 125.0, 135.0];
const F: [f64; 13] = [6.0, 10.0, 13.0, 16.0, 20.0, 25.0, 30.0, 36.0, 43.0, 50.0, 56.0, 62.0, 68.0];
const G: [f64; 13] = [2.0, 4.0, 5.0, 6.0, 7.0, 9.0, 10.0, 12.0, 14.0, 15.0, 17.0, 18.0, 20.0];

// Shaft lower deviations ei for j to u (main ranges unless noted).
const J56: [f64; 13] = [-2.0, -2.0, -2.0, -3.0, -4.0, -5.0, -7.0, -9.0, -11.0, -13.0, -16.0, -18.0, -20.0];
const J7: [f64; 13] = [-4.0, -4.0, -5.0, -6.0, -8.0, -10.0, -12.0, -15.0, -18.0, -21.0, -26.0, -28.0, -32.0];
/// k for IT4 to IT7 (0 at or below IT3 and above IT7).
const K: [f64; 13] = [0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0, 5.0];
const M: [f64; 13] = [2.0, 4.0, 6.0, 7.0, 8.0, 9.0, 11.0, 13.0, 15.0, 17.0, 20.0, 21.0, 23.0];
const N: [f64; 13] = [4.0, 8.0, 10.0, 12.0, 15.0, 17.0, 20.0, 23.0, 27.0, 31.0, 34.0, 37.0, 40.0];
const P: [f64; 13] = [6.0, 12.0, 15.0, 18.0, 22.0, 26.0, 32.0, 37.0, 43.0, 50.0, 56.0, 62.0, 68.0];
// Fine ranges.
const R: [f64; 25] = [
    10.0, 15.0, 19.0, 23.0, 23.0, 28.0, 28.0, 34.0, 34.0, 41.0, 43.0, 51.0, 54.0, 63.0, 65.0, 68.0, 77.0, 80.0, 84.0,
    94.0, 98.0, 108.0, 114.0, 126.0, 132.0,
];
const S: [f64; 25] = [
    14.0, 19.0, 23.0, 28.0, 28.0, 35.0, 35.0, 43.0, 43.0, 53.0, 59.0, 71.0, 79.0, 92.0, 100.0, 108.0, 122.0, 130.0,
    140.0, 158.0, 170.0, 190.0, 208.0, 232.0, 252.0,
];
/// t is not defined at or below 24 mm (NaN).
const T: [f64; 25] = [
    f64::NAN,
    f64::NAN,
    f64::NAN,
    f64::NAN,
    f64::NAN,
    f64::NAN,
    41.0,
    48.0,
    54.0,
    66.0,
    75.0,
    91.0,
    104.0,
    122.0,
    134.0,
    146.0,
    166.0,
    180.0,
    196.0,
    218.0,
    240.0,
    268.0,
    294.0,
    330.0,
    360.0,
];
const U: [f64; 25] = [
    18.0, 23.0, 28.0, 33.0, 33.0, 41.0, 48.0, 60.0, 70.0, 87.0, 102.0, 124.0, 144.0, 170.0, 190.0, 210.0, 236.0, 258.0,
    284.0, 315.0, 350.0, 390.0, 435.0, 490.0, 540.0,
];

/// Delta for holes, IT3..IT8, per main range.
const DELTA: [[f64; 6]; 13] = [
    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [1.0, 1.5, 1.0, 3.0, 4.0, 6.0],
    [1.0, 1.5, 2.0, 3.0, 6.0, 7.0],
    [1.0, 2.0, 3.0, 3.0, 7.0, 9.0],
    [1.5, 2.0, 3.0, 4.0, 8.0, 12.0],
    [1.5, 3.0, 4.0, 5.0, 9.0, 14.0],
    [2.0, 3.0, 5.0, 6.0, 11.0, 16.0],
    [2.0, 4.0, 5.0, 7.0, 13.0, 19.0],
    [3.0, 4.0, 6.0, 7.0, 15.0, 23.0],
    [3.0, 4.0, 6.0, 9.0, 17.0, 26.0],
    [4.0, 4.0, 7.0, 9.0, 20.0, 29.0],
    [4.0, 5.0, 7.0, 11.0, 21.0, 32.0],
    [5.0, 5.0, 7.0, 13.0, 23.0, 34.0],
];

/// Upper deviations ES of holes J6, J7, J8, per main range.
const HJ6: [f64; 13] = [2.0, 5.0, 5.0, 6.0, 8.0, 10.0, 13.0, 16.0, 18.0, 22.0, 25.0, 29.0, 33.0];
const HJ7: [f64; 13] = [4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 18.0, 22.0, 26.0, 30.0, 36.0, 39.0, 43.0];
const HJ8: [f64; 13] = [6.0, 10.0, 12.0, 15.0, 20.0, 24.0, 28.0, 34.0, 41.0, 47.0, 55.0, 60.0, 66.0];

#[derive(Debug, Clone, PartialEq)]
pub struct Iso286Error(pub String);

impl std::fmt::Display for Iso286Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(msg: impl Into<String>) -> Result<T, Iso286Error> {
    Err(Iso286Error(msg.into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureSide {
    Hole,
    Shaft,
}

/// A tolerance class such as `H7` or `g6`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToleranceClass {
    pub side: FeatureSide,
    /// Fundamental deviation letter(s), lower case for shafts, upper case for holes.
    pub letter: String,
    pub grade: u8,
}

impl ToleranceClass {
    pub fn parse(s: &str) -> Result<Self, Iso286Error> {
        let s = s.trim();
        let split = s.find(|c: char| c.is_ascii_digit()).ok_or_else(|| {
            Iso286Error(format!("`{s}` is not a tolerance class: expected a letter and a grade, like H7 or g6"))
        })?;
        let (letter, grade) = s.split_at(split);
        if letter.is_empty() || !letter.chars().all(|c| c.is_ascii_alphabetic()) {
            return err(format!("`{s}` is not a tolerance class: the deviation letter comes first (H7, g6, js5)"));
        }
        let side = if letter.chars().all(|c| c.is_ascii_uppercase()) {
            FeatureSide::Hole
        } else if letter.chars().all(|c| c.is_ascii_lowercase()) {
            FeatureSide::Shaft
        } else {
            return err(format!("`{s}`: write holes in upper case (JS7) and shafts in lower case (js7)"));
        };
        let grade: u8 = grade.parse().map_err(|_| Iso286Error(format!("`{s}`: the grade must be a number (IT1 to IT18)")))?;
        if !(1..=18).contains(&grade) {
            return err(format!("`{s}`: grade IT{grade} is outside IT1 to IT18"));
        }
        Ok(ToleranceClass {
            side,
            letter: letter.to_string(),
            grade,
        })
    }

    pub fn name(&self) -> String {
        format!("{}{}", self.letter, self.grade)
    }
}

fn fine_index(nominal: f64) -> Result<usize, Iso286Error> {
    if nominal.is_nan() || nominal <= 0.0 || !nominal.is_finite() {
        return err(format!("nominal size {nominal} mm must be above 0"));
    }
    FINE.iter()
        .position(|&ub| nominal <= ub)
        .ok_or_else(|| Iso286Error(format!("nominal size {nominal} mm is above 500 mm: ISO 286 tables beyond 500 mm are not built in yet")))
}

/// Standard tolerance IT`grade` in micrometres for a nominal size in mm.
pub fn it_um(nominal: f64, grade: u8) -> Result<f64, Iso286Error> {
    if !(1..=18).contains(&grade) {
        return err(format!("grade IT{grade} is outside IT1 to IT18"));
    }
    let m = MAIN_OF_FINE[fine_index(nominal)?];
    Ok(IT[grade as usize - 1][m])
}

fn delta(main: usize, grade: u8) -> Result<f64, Iso286Error> {
    if !(3..=8).contains(&grade) {
        return err(format!("the delta of the special hole rule is defined for IT3 to IT8, not IT{grade}"));
    }
    Ok(DELTA[main][grade as usize - 3])
}

/// Limits of a tolerance class at a nominal size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub class: String,
    pub side: FeatureSide,
    pub nominal_mm: f64,
    pub it_um: f64,
    /// The deviation closest to zero line given by the table (es or ei for shafts, EI or ES for holes).
    pub fundamental_deviation_um: f64,
    pub upper_um: f64,
    pub lower_um: f64,
    pub upper_mm: f64,
    pub lower_mm: f64,
    pub max_mm: f64,
    pub min_mm: f64,
}

/// Shaft deviations (es, ei) in micrometres, and the fundamental one.
fn shaft(letter: &str, grade: u8, nominal: f64) -> Result<(f64, f64, f64), Iso286Error> {
    let fi = fine_index(nominal)?;
    let m = MAIN_OF_FINE[fi];
    let it = IT[grade as usize - 1][m];
    let upper_based = |es: f64| Ok((es, es - it, es));
    let lower_based = |ei: f64| Ok((ei + it, ei, ei));
    match letter {
        "a" => {
            if nominal <= 1.0 {
                return err("deviation a is not defined at or below 1 mm");
            }
            upper_based(-A[fi])
        }
        "b" => {
            if nominal <= 1.0 {
                return err("deviation b is not defined at or below 1 mm");
            }
            upper_based(-B[fi])
        }
        "c" => upper_based(-C[fi]),
        "d" => upper_based(-D[m]),
        "e" => upper_based(-E[m]),
        "f" => upper_based(-F[m]),
        "g" => upper_based(-G[m]),
        "h" => upper_based(0.0),
        "js" => Ok((it / 2.0, -it / 2.0, it / 2.0)),
        "j" => match grade {
            5 | 6 => lower_based(J56[m]),
            7 => lower_based(J7[m]),
            _ => err(format!("j{grade} is not tabulated: ISO 286 gives j5, j6 and j7 (use js for other grades)")),
        },
        "k" => lower_based(if (4..=7).contains(&grade) { K[m] } else { 0.0 }),
        "m" => lower_based(M[m]),
        "n" => lower_based(N[m]),
        "p" => lower_based(P[m]),
        "r" => lower_based(R[fi]),
        "s" => lower_based(S[fi]),
        "t" => {
            if T[fi].is_nan() {
                return err("deviation t is not defined at or below 24 mm (use u)");
            }
            lower_based(T[fi])
        }
        "u" => lower_based(U[fi]),
        "cd" | "ef" | "fg" | "v" | "x" | "y" | "z" | "za" | "zb" | "zc" => {
            err(format!("shaft deviation `{letter}` is not built in yet (a to u are)"))
        }
        _ => err(format!("`{letter}` is not an ISO 286 deviation letter")),
    }
}

/// Hole deviations (ES, EI) in micrometres, and the fundamental one.
fn hole(letter: &str, grade: u8, nominal: f64) -> Result<(f64, f64, f64), Iso286Error> {
    let fi = fine_index(nominal)?;
    let m = MAIN_OF_FINE[fi];
    let it = IT[grade as usize - 1][m];
    let lower = letter.to_ascii_lowercase();
    let lower_based = |ei: f64| Ok((ei + it, ei, ei));
    let upper_based = |es: f64| Ok((es, es - it, es));
    match letter {
        "A" | "B" | "C" | "D" | "E" | "F" | "G" | "H" => {
            // General rule: EI = -es of the same letter.
            let (es, _, _) = shaft(&lower, grade, nominal)?;
            lower_based(-es)
        }
        "JS" => Ok((it / 2.0, -it / 2.0, it / 2.0)),
        "J" => match grade {
            6 => upper_based(HJ6[m]),
            7 => upper_based(HJ7[m]),
            8 => upper_based(HJ8[m]),
            _ => err(format!("J{grade} is not tabulated: ISO 286 gives J6, J7 and J8 (use JS for other grades)")),
        },
        "K" => {
            if grade <= 8 {
                let ei_k = K[m];
                upper_based(-ei_k + delta(m, grade)?)
            } else {
                upper_based(0.0)
            }
        }
        "M" => {
            if grade <= 8 {
                upper_based(-M[m] + delta(m, grade)?)
            } else {
                upper_based(-M[m])
            }
        }
        "N" => {
            if grade <= 8 {
                upper_based(-N[m] + delta(m, grade)?)
            } else if nominal <= 3.0 {
                upper_based(-4.0)
            } else {
                upper_based(0.0)
            }
        }
        "P" | "R" | "S" | "T" | "U" => {
            let (_, ei, _) = shaft(&lower, 7, nominal)?;
            if grade <= 7 { upper_based(-ei + delta(m, grade)?) } else { upper_based(-ei) }
        }
        _ => {
            if letter.chars().all(|c| c.is_ascii_uppercase()) {
                match shaft(&lower, grade, nominal) {
                    Err(e) => Err(Iso286Error(e.0.replace("shaft", "hole"))),
                    Ok(_) => err(format!("hole deviation `{letter}` is not built in yet")),
                }
            } else {
                err(format!("`{letter}` is not an ISO 286 deviation letter"))
            }
        }
    }
}

/// Limits of a tolerance class (`H7`, `g6`, `js5`) at a nominal size in mm.
pub fn limits(nominal: f64, class: &str) -> Result<Limits, Iso286Error> {
    let tc = ToleranceClass::parse(class)?;
    let it = it_um(nominal, tc.grade)?;
    let (upper, lower, fd) = match tc.side {
        FeatureSide::Shaft => shaft(&tc.letter, tc.grade, nominal)?,
        FeatureSide::Hole => hole(&tc.letter, tc.grade, nominal)?,
    };
    // `+ 0.0` turns a negative zero (EI = -es of h) into a plain zero in the JSON.
    let (upper, lower, fd) = (upper + 0.0, lower + 0.0, fd + 0.0);
    let r = |x: f64| (x * 1e4).round() / 1e4 + 0.0;
    Ok(Limits {
        class: tc.name(),
        side: tc.side,
        nominal_mm: nominal,
        it_um: it,
        fundamental_deviation_um: fd,
        upper_um: upper,
        lower_um: lower,
        upper_mm: r(upper / 1000.0),
        lower_mm: r(lower / 1000.0),
        max_mm: r(nominal + upper / 1000.0),
        min_mm: r(nominal + lower / 1000.0),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitType {
    Clearance,
    Transition,
    Interference,
}

/// A hole and shaft pair (`H7/g6`) at one nominal size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fit {
    pub fit: String,
    pub nominal_mm: f64,
    pub hole: Limits,
    pub shaft: Limits,
    /// Largest hole minus smallest shaft (positive: clearance).
    pub max_clearance_mm: f64,
    /// Smallest hole minus largest shaft (negative: interference).
    pub min_clearance_mm: f64,
    pub fit_type: FitType,
    /// Hole basis (H), shaft basis (h), or neither.
    pub system: String,
}

/// A fit such as `H7/g6` at a nominal size in mm.
pub fn fit(nominal: f64, fit: &str) -> Result<Fit, Iso286Error> {
    let (h, s) = fit
        .split_once('/')
        .ok_or_else(|| Iso286Error(format!("`{fit}` is not a fit: write hole/shaft, like H7/g6")))?;
    let hole = limits(nominal, h)?;
    let shaft = limits(nominal, s)?;
    if hole.side != FeatureSide::Hole || shaft.side != FeatureSide::Shaft {
        return err(format!("`{fit}`: the hole class comes first in upper case, then the shaft in lower case (H7/g6)"));
    }
    let r = |x: f64| (x * 1e4).round() / 1e4;
    let max_c = r((hole.upper_um - shaft.lower_um) / 1000.0);
    let min_c = r((hole.lower_um - shaft.upper_um) / 1000.0);
    let fit_type = if min_c >= 0.0 {
        FitType::Clearance
    } else if max_c <= 0.0 {
        FitType::Interference
    } else {
        FitType::Transition
    };
    let system = if hole.class.starts_with('H') && !hole.class.starts_with("HJ") {
        "hole_basis"
    } else if shaft.class.starts_with('h') {
        "shaft_basis"
    } else {
        "none"
    };
    Ok(Fit {
        fit: format!("{}/{}", hole.class, shaft.class),
        nominal_mm: nominal,
        hole,
        shaft,
        max_clearance_mm: max_c,
        min_clearance_mm: min_c,
        fit_type,
        system: system.to_string(),
    })
}
