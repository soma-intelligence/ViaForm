//! ISO 286 values checked against openly published tables (sources in CLEANROOM.md, at least two
//! per check). Every cell the computation ships must equal the public value; a cell the published
//! formula and rounding cannot reproduce must be refused, and the refused cells are pinned here.

use viaform_drawing::tolerance::{BANDS, deviations, it};

/// IT5 to IT11 (µm) per band, as printed by Wikipedia "IT Grade", Engineers Edge
/// "International Tolerance (IT) Grades" and mechsheet.com "ISO 286 IT grade table".
const PUBLIC_IT: [(u8, [u32; 13]); 7] = [
    (5, [4, 5, 6, 8, 9, 11, 13, 15, 18, 20, 23, 25, 27]),
    (6, [6, 8, 9, 11, 13, 16, 19, 22, 25, 29, 32, 36, 40]),
    (7, [10, 12, 15, 18, 21, 25, 30, 35, 40, 46, 52, 57, 63]),
    (8, [14, 18, 22, 27, 33, 39, 46, 54, 63, 72, 81, 89, 97]),
    (9, [25, 30, 36, 43, 52, 62, 74, 87, 100, 115, 130, 140, 155]),
    (10, [40, 48, 58, 70, 84, 100, 120, 140, 160, 185, 210, 230, 250]),
    (11, [60, 75, 90, 110, 130, 160, 190, 220, 250, 290, 320, 360, 400]),
];

/// The (grade, band index) cells the computation refuses.
const REFUSED_IT: [(u8, usize); 18] = [
    (6, 0), (6, 1), (6, 11), (6, 12),
    (7, 0), (7, 2), (7, 3), (7, 12),
    (9, 0), (9, 1),
    (10, 0), (10, 1), (10, 2), (10, 3),
    (11, 0), (11, 1), (11, 11), (11, 12),
];

/// Limit deviations (µm, upper/lower) per band, as printed by Mitsubishi Materials and MISUMI
/// fit tolerance tables, mechsheet.com, RoyMech ISO 286-2 tables and Miki Pulley (see
/// CLEANROOM.md for which source covers which class).
const PUBLIC_DEV: [(&str, &str); 18] = [
    ("f7", "-6/-16 -10/-22 -13/-28 -16/-34 -20/-41 -25/-50 -30/-60 -36/-71 -43/-83 -50/-96 -56/-108 -62/-119 -68/-131"),
    ("g6", "-2/-8 -4/-12 -5/-14 -6/-17 -7/-20 -9/-25 -10/-29 -12/-34 -14/-39 -15/-44 -17/-49 -18/-54 -20/-60"),
    ("k5", "4/0 6/1 7/1 9/1 11/2 13/2 15/2 18/3 21/3 24/4 27/4 29/4 32/5"),
    ("k6", "6/0 9/1 10/1 12/1 15/2 18/2 21/2 25/3 28/3 33/4 36/4 40/4 45/5"),
    ("k7", "10/0 13/1 16/1 19/1 23/2 27/2 32/2 38/3 43/3 50/4 56/4 61/4 68/5"),
    ("m6", "8/2 12/4 15/6 18/7 21/8 25/9 30/11 35/13 40/15 46/17 52/20 57/21 63/23"),
    ("n6", "10/4 16/8 19/10 23/12 28/15 33/17 39/20 45/23 52/27 60/31 66/34 73/37 80/40"),
    ("js6", "3/-3 4/-4 4.5/-4.5 5.5/-5.5 6.5/-6.5 8/-8 9.5/-9.5 11/-11 12.5/-12.5 14.5/-14.5 16/-16 18/-18 20/-20"),
    ("K6", "0/-6 2/-6 2/-7 2/-9 2/-11 3/-13 4/-15 4/-18 4/-21 5/-24 5/-27 7/-29 8/-32"),
    ("K7", "0/-10 3/-9 5/-10 6/-12 6/-15 7/-18 9/-21 10/-25 12/-28 13/-33 16/-36 17/-40 18/-45"),
    ("K8", "0/-14 5/-13 6/-16 8/-19 10/-23 12/-27 14/-32 16/-38 20/-43 22/-50 25/-56 28/-61 29/-68"),
    ("M6", "-2/-8 -1/-9 -3/-12 -4/-15 -4/-17 -4/-20 -5/-24 -6/-28 -8/-33 -8/-37 -9/-41 -10/-46 -10/-50"),
    ("M7", "-2/-12 0/-12 0/-15 0/-18 0/-21 0/-25 0/-30 0/-35 0/-40 0/-46 0/-52 0/-57 0/-63"),
    ("M8", "-2/-16 2/-16 1/-21 2/-25 4/-29 5/-34 5/-41 6/-48 8/-55 9/-63 9/-72 11/-78 11/-86"),
    ("N6", "-4/-10 -5/-13 -7/-16 -9/-20 -11/-24 -12/-28 -14/-33 -16/-38 -20/-45 -22/-51 -25/-57 -26/-62 -27/-67"),
    ("N7", "-4/-14 -4/-16 -4/-19 -5/-23 -7/-28 -8/-33 -9/-39 -10/-45 -12/-52 -14/-60 -14/-66 -16/-73 -17/-80"),
    ("N8", "-4/-18 -2/-20 -3/-25 -3/-30 -3/-36 -3/-42 -4/-50 -4/-58 -4/-67 -5/-77 -5/-86 -5/-94 -6/-103"),
    ("N9", "-4/-29 0/-30 0/-36 0/-43 0/-52 0/-62 0/-74 0/-87 0/-100 0/-115 0/-130 0/-140 0/-155"),
];

/// A size inside band `b` (its upper edge belongs to it).
fn size(b: usize) -> f64 {
    BANDS[b].1
}

#[test]
fn every_it_cell_matches_the_public_tables_or_is_refused() {
    let mut refused = Vec::new();
    for (grade, row) in PUBLIC_IT {
        for (b, want) in row.iter().enumerate() {
            match it(b, grade) {
                Ok(v) => assert_eq!(v, f64::from(*want), "IT{grade} band {b}"),
                Err(_) => refused.push((grade, b)),
            }
        }
    }
    assert_eq!(refused, REFUSED_IT.to_vec());
}

#[test]
fn every_deviation_cell_matches_the_public_tables_or_is_refused() {
    let mut refused = Vec::new();
    for (class, row) in PUBLIC_DEV {
        for (b, cell) in row.split(' ').enumerate() {
            let (u, l) = cell.split_once('/').unwrap();
            let want = (u.parse::<f64>().unwrap() / 1000.0, l.parse::<f64>().unwrap() / 1000.0);
            match deviations(size(b), class) {
                Ok(got) => assert!((got.0 - want.0).abs() < 1e-9 && (got.1 - want.1).abs() < 1e-9, "{class} band {b}: {got:?} vs {want:?}"),
                Err(_) => refused.push(format!("{class}:{b}")),
            }
        }
    }
    let expected = "f7:0 f7:2 f7:3 f7:11 f7:12 g6:0 g6:1 g6:11 g6:12 k6:0 k6:1 k6:11 k6:12 k7:0 k7:2 k7:3 k7:12 \
        m6:0 m6:1 m6:2 m6:3 m6:11 m6:12 n6:0 n6:1 n6:7 n6:11 n6:12 js6:0 js6:1 js6:11 js6:12 \
        K6:0 K6:1 K6:11 K6:12 K7:0 K7:1 K7:2 K7:3 K7:11 K7:12 K8:2 K8:3 K8:12 \
        M6:0 M6:1 M6:2 M6:3 M6:10 M6:11 M6:12 M7:0 M7:1 M7:2 M7:3 M7:11 M7:12 M8:0 M8:1 M8:2 M8:3 M8:11 M8:12 \
        N6:0 N6:1 N6:7 N6:11 N6:12 N7:0 N7:1 N7:2 N7:3 N7:7 N7:11 N7:12 N8:0 N8:2 N8:3 N8:7 N8:12 N9:0 N9:1";
    assert_eq!(refused.join(" "), expected.split_whitespace().collect::<Vec<_>>().join(" "));
}

#[test]
fn h7_at_2_mm_is_refused_not_printed_as_nine_microns() {
    let e = deviations(2.0, "H7").unwrap_err();
    assert!(e.message.contains("IT7") && e.message.contains("3 mm"), "{}", e.message);
}

#[test]
fn the_reviewed_cells() {
    assert_eq!(it(9, 9).unwrap(), 115.0, "IT9 over 180 up to 250 mm");
    assert!(it(12, 6).is_err(), "IT6 over 400 up to 500 mm cannot be derived");
    assert_eq!(it(9, 11).unwrap(), 290.0, "IT11 is ten times IT6");
    assert!(deviations(3.0, "k6").is_err() && deviations(3.0, "K6").is_err() && deviations(3.0, "g6").is_err());
    assert_eq!(deviations(3.0, "k5").unwrap(), (0.004, 0.0), "k has ei 0 up to 3 mm");
    assert_eq!(deviations(25.0, "K8").unwrap(), (0.010, -0.023), "K8 takes k's ei of grades 4 to 7 under the delta rule");
    assert_eq!(deviations(8.0, "js6").unwrap(), (0.0045, -0.0045), "js is plus or minus half the IT, exactly");
}

#[test]
fn grades_and_letters_not_checked_are_refused() {
    for c in ["K5", "M5", "N5", "K9", "M9", "p6", "P7"] {
        assert!(deviations(25.0, c).is_err(), "{c}");
    }
}
