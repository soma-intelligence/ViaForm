//! Helvetica advance widths (Adobe Core 14 AFM metrics, units of 1/1000 em) for the WinAnsi
//! character set, so text layout is worked out once for screen, PDF and DXF.

/// ASCII 32 to 126.
const ASCII: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, // space to /
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // 0 to 9
    278, 278, 584, 584, 584, 556, 1015, // : to @
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, // A to Z
    278, 278, 278, 469, 556, 333, // [ to `
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, // a to z
    334, 260, 334, 584, // { to ~
];

/// Latin-1 160 to 255.
const LATIN1: [u16; 96] = [
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, // 160 to 175
    400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611, // 176 to 191
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, // 192 to 207
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, // 208 to 223
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, // 224 to 239
    556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500, // 240 to 255
];

/// WinAnsi bytes 128 to 159 that are characters: (code, Unicode scalar, width).
const WIN_EXTRA: [(u8, u32, u16); 27] = [
    (0x80, 0x20AC, 556),
    (0x82, 0x201A, 222),
    (0x83, 0x0192, 556),
    (0x84, 0x201E, 333),
    (0x85, 0x2026, 1000),
    (0x86, 0x2020, 556),
    (0x87, 0x2021, 556),
    (0x88, 0x02C6, 333),
    (0x89, 0x2030, 1000),
    (0x8A, 0x0160, 667),
    (0x8B, 0x2039, 333),
    (0x8C, 0x0152, 1000),
    (0x8E, 0x017D, 611),
    (0x91, 0x2018, 222),
    (0x92, 0x2019, 222),
    (0x93, 0x201C, 333),
    (0x94, 0x201D, 333),
    (0x95, 0x2022, 350),
    (0x96, 0x2013, 556),
    (0x97, 0x2014, 1000),
    (0x98, 0x02DC, 333),
    (0x99, 0x2122, 1000),
    (0x9A, 0x0161, 500),
    (0x9B, 0x203A, 333),
    (0x9C, 0x0153, 944),
    (0x9E, 0x017E, 500),
    (0x9F, 0x0178, 667),
];

/// The WinAnsi byte of `c`, if it has one.
pub fn winansi(c: char) -> Option<u8> {
    let u = c as u32;
    match u {
        32..=126 | 160..=255 => Some(u as u8),
        _ => WIN_EXTRA.iter().find(|(_, s, _)| *s == u).map(|(b, _, _)| *b),
    }
}

/// The advance width of `c` in 1/1000 em, if Helvetica in WinAnsi has it.
pub fn width_units(c: char) -> Option<u16> {
    let u = c as u32;
    match u {
        32..=126 => Some(ASCII[(u - 32) as usize]),
        160..=255 => Some(LATIN1[(u - 160) as usize]),
        _ => WIN_EXTRA.iter().find(|(_, s, _)| *s == u).map(|(_, _, w)| *w),
    }
}

/// The width of `text` set in Helvetica `height_mm` high (the em); characters outside WinAnsi
/// count as a digit.
pub fn text_width(text: &str, height_mm: f64) -> f64 {
    text.chars().map(|c| width_units(c).unwrap_or(556) as f64).sum::<f64>() / 1000.0 * height_mm
}
