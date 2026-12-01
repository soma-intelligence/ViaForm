//! A small built-in stroke font for silkscreen text.
//!
//! Each glyph is a few polylines on a cell 4 units wide and 6 units tall (y down, like the
//! board), drawn new for ViaForm (see `CLEANROOM.md`). Capitals, digits and a handful of
//! signs; lowercase maps to capitals and anything else draws a closed box.

use crate::geom::{MilliDeg, Nm, Pt};

/// Silkscreen text height (cap height).
pub const SILK_TEXT_HEIGHT: Nm = 1_000_000;
/// Silkscreen pen width.
pub const SILK_PEN: Nm = 150_000;

const CELL_W: i64 = 4;
const CELL_H: i64 = 6;
const ADVANCE: i64 = 5;

type Glyph = &'static [&'static [(i64, i64)]];

const BOX: Glyph = &[&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 0)]];
const RING: &[(i64, i64)] = &[(1, 0), (3, 0), (4, 1), (4, 5), (3, 6), (1, 6), (0, 5), (0, 1), (1, 0)];
const BOWL: &[(i64, i64)] = &[(0, 6), (0, 0), (3, 0), (4, 1), (4, 2), (3, 3), (0, 3)];

fn glyph(c: char) -> Glyph {
    match c {
        'A' => &[&[(0, 6), (0, 2), (2, 0), (4, 2), (4, 6)], &[(0, 4), (4, 4)]],
        'B' => &[&[(0, 6), (0, 0), (3, 0), (4, 1), (4, 2), (3, 3), (0, 3)], &[(3, 3), (4, 4), (4, 5), (3, 6), (0, 6)]],
        'C' => &[&[(4, 1), (3, 0), (1, 0), (0, 1), (0, 5), (1, 6), (3, 6), (4, 5)]],
        'D' => &[&[(0, 0), (0, 6), (2, 6), (4, 4), (4, 2), (2, 0), (0, 0)]],
        'E' => &[&[(4, 0), (0, 0), (0, 6), (4, 6)], &[(0, 3), (3, 3)]],
        'F' => &[&[(4, 0), (0, 0), (0, 6)], &[(0, 3), (3, 3)]],
        'G' => &[&[(4, 1), (3, 0), (1, 0), (0, 1), (0, 5), (1, 6), (3, 6), (4, 5), (4, 3), (2, 3)]],
        'H' => &[&[(0, 0), (0, 6)], &[(4, 0), (4, 6)], &[(0, 3), (4, 3)]],
        'I' => &[&[(1, 0), (3, 0)], &[(2, 0), (2, 6)], &[(1, 6), (3, 6)]],
        'J' => &[&[(4, 0), (4, 5), (3, 6), (1, 6), (0, 5)]],
        'K' => &[&[(0, 0), (0, 6)], &[(4, 0), (0, 4)], &[(1, 3), (4, 6)]],
        'L' => &[&[(0, 0), (0, 6), (4, 6)]],
        'M' => &[&[(0, 6), (0, 0), (2, 3), (4, 0), (4, 6)]],
        'N' => &[&[(0, 6), (0, 0), (4, 6), (4, 0)]],
        'O' => &[RING],
        'P' => &[BOWL],
        'Q' => &[RING, &[(2, 4), (4, 6)]],
        'R' => &[BOWL, &[(2, 3), (4, 6)]],
        'S' => &[&[(4, 1), (3, 0), (1, 0), (0, 1), (0, 2), (1, 3), (3, 3), (4, 4), (4, 5), (3, 6), (1, 6), (0, 5)]],
        'T' => &[&[(0, 0), (4, 0)], &[(2, 0), (2, 6)]],
        'U' => &[&[(0, 0), (0, 5), (1, 6), (3, 6), (4, 5), (4, 0)]],
        'V' => &[&[(0, 0), (2, 6), (4, 0)]],
        'W' => &[&[(0, 0), (1, 6), (2, 3), (3, 6), (4, 0)]],
        'X' => &[&[(0, 0), (4, 6)], &[(4, 0), (0, 6)]],
        'Y' => &[&[(0, 0), (2, 3), (4, 0)], &[(2, 3), (2, 6)]],
        'Z' => &[&[(0, 0), (4, 0), (0, 6), (4, 6)]],
        '0' => &[RING, &[(4, 1), (0, 5)]],
        '1' => &[&[(1, 1), (2, 0), (2, 6)], &[(1, 6), (3, 6)]],
        '2' => &[&[(0, 1), (1, 0), (3, 0), (4, 1), (4, 2), (0, 6), (4, 6)]],
        '3' => &[&[(0, 1), (1, 0), (3, 0), (4, 1), (4, 2), (3, 3), (1, 3)], &[(3, 3), (4, 4), (4, 5), (3, 6), (1, 6), (0, 5)]],
        '4' => &[&[(3, 6), (3, 0), (0, 4), (4, 4)]],
        '5' => &[&[(4, 0), (0, 0), (0, 3), (3, 3), (4, 4), (4, 5), (3, 6), (0, 6)]],
        '6' => &[&[(3, 0), (1, 0), (0, 1), (0, 5), (1, 6), (3, 6), (4, 5), (4, 4), (3, 3), (0, 3)]],
        '7' => &[&[(0, 0), (4, 0), (1, 6)]],
        '8' => &[&[(1, 3), (0, 2), (0, 1), (1, 0), (3, 0), (4, 1), (4, 2), (3, 3), (1, 3), (0, 4), (0, 5), (1, 6), (3, 6), (4, 5), (4, 4), (3, 3)]],
        '9' => &[&[(4, 3), (1, 3), (0, 2), (0, 1), (1, 0), (3, 0), (4, 1), (4, 5), (3, 6), (1, 6)]],
        ' ' => &[],
        '-' => &[&[(1, 3), (3, 3)]],
        '+' => &[&[(0, 3), (4, 3)], &[(2, 1), (2, 5)]],
        '.' => &[&[(2, 5), (2, 6)]],
        '/' => &[&[(0, 6), (4, 0)]],
        '_' => &[&[(0, 6), (4, 6)]],
        '(' => &[&[(3, 0), (2, 1), (2, 5), (3, 6)]],
        ')' => &[&[(1, 0), (2, 1), (2, 5), (1, 6)]],
        '#' => &[&[(1, 0), (1, 6)], &[(3, 0), (3, 6)], &[(0, 2), (4, 2)], &[(0, 4), (4, 4)]],
        '%' => &[&[(0, 6), (4, 0)], &[(0, 0), (1, 0), (1, 1), (0, 1), (0, 0)], &[(3, 5), (4, 5), (4, 6), (3, 6), (3, 5)]],
        ':' => &[&[(2, 1), (2, 2)], &[(2, 4), (2, 5)]],
        _ => BOX,
    }
}

/// Polylines of `text` in board nanometres, centred on `at`, `height` tall. `mirror` flips the
/// text in x about `at` before the turn (back side, as seen from the front); `rotation` turns
/// it on the board (counterclockwise on screen, like footprints). Empty text gives no strokes.
pub fn text_strokes(text: &str, at: Pt, height: Nm, rotation: MilliDeg, mirror: bool) -> Vec<Vec<Pt>> {
    let chars: Vec<char> = text.chars().flat_map(|c| c.to_uppercase()).collect();
    if chars.is_empty() {
        return vec![];
    }
    let n = chars.len() as i64;
    let unit = height as f64 / CELL_H as f64;
    // Offsets in units so the text block (n cells plus gaps) is centred on the origin.
    let width = ADVANCE * n - (ADVANCE - CELL_W);
    let (ox, oy) = (-(width as f64) / 2.0, -(CELL_H as f64) / 2.0);
    let mut out = vec![];
    for (i, c) in chars.iter().enumerate() {
        let x0 = (ADVANCE * i as i64) as f64;
        for line in glyph(*c) {
            let pts: Vec<Pt> = line
                .iter()
                .map(|(x, y)| {
                    let lx = ((ox + x0 + *x as f64) * unit).round() as Nm;
                    let ly = ((oy + *y as f64) * unit).round() as Nm;
                    let local = Pt::new(if mirror { -lx } else { lx }, ly);
                    at.add(local.rotate_board(rotation))
                })
                .collect();
            out.push(pts);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Aabb, Pt};

    #[test]
    fn every_reference_character_has_strokes() {
        for c in "R1 C10 U3 J6 +3V3 GND".chars().filter(|c| *c != ' ') {
            assert!(!text_strokes(&c.to_string(), Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false).is_empty(), "{c}");
        }
    }

    #[test]
    fn font_falls_back_on_unknown_characters() {
        let box_glyph = text_strokes("?", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false);
        assert_eq!(text_strokes("µ", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false), box_glyph);
        assert_eq!(text_strokes("Ω", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false), box_glyph);
        assert_eq!(text_strokes("r1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false), text_strokes("R1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false));
        assert!(text_strokes("", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false).is_empty());
    }

    #[test]
    fn strokes_stay_inside_the_text_box_and_mirror() {
        let s = text_strokes("R1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false);
        let all: Vec<Pt> = s.iter().flatten().copied().collect();
        let b = Aabb::of(&all);
        assert!(b.max.y - b.min.y <= SILK_TEXT_HEIGHT && b.min.x < 0 && b.max.x > 0);
        let m = text_strokes("R1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, true);
        assert_eq!(m[0][0].x, -s[0][0].x);
    }
}
