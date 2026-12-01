//! Drawing symbols as stroke glyphs (proportions after ISO 7083 and ISO 129-1), the same on
//! screen, in PDF and in DXF: diameter, depth, counterbore, countersink, square, degree and
//! plus-minus. A glyph's cell starts at `at` (its lower-left corner, on the baseline) and is as
//! high as the text beside it (the em); [`width`] says how far the text after it starts.

use crate::scene::{CAP_OF_EM, Seg, circle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    Diameter,
    Depth,
    Counterbore,
    Countersink,
    Square,
    Degree,
    PlusMinus,
}

/// The advance of a glyph set `height` high.
pub fn width(sym: Symbol, height: f64) -> f64 {
    match sym {
        Symbol::Degree => 0.4 * height,
        Symbol::PlusMinus => 0.584 * height,
        _ => 0.75 * height,
    }
}

/// The strokes of `sym` in a cell starting at `at`, `height` high.
pub fn glyph(sym: Symbol, at: [f64; 2], height: f64) -> Vec<Seg> {
    let cap = height * CAP_OF_EM;
    let p = |x: f64, y: f64| [at[0] + x * height, at[1] + y * cap];
    let l = |a: [f64; 2], b: [f64; 2]| Seg::Line(a, b);
    match sym {
        Symbol::Diameter => {
            let c = p(0.375, 0.5);
            let r = 0.42 * cap;
            vec![circle(c, r), l([c[0] - r * 0.95, c[1] - r * 1.25], [c[0] + r * 0.95, c[1] + r * 1.25])]
        }
        Symbol::Depth => {
            // A vertical line ending on a bar, with a filled-looking arrowhead drawn as two strokes.
            vec![
                l(p(0.375, 1.0), p(0.375, 0.0)),
                l(p(0.1, 0.0), p(0.65, 0.0)),
                l(p(0.375, 0.0), p(0.2, 0.35)),
                l(p(0.375, 0.0), p(0.55, 0.35)),
            ]
        }
        Symbol::Counterbore => vec![l(p(0.1, 1.0), p(0.1, 0.1)), l(p(0.1, 0.1), p(0.65, 0.1)), l(p(0.65, 0.1), p(0.65, 1.0))],
        Symbol::Countersink => vec![l(p(0.05, 1.0), p(0.375, 0.1)), l(p(0.375, 0.1), p(0.7, 1.0))],
        Symbol::Square => {
            let (a, b) = (p(0.1, 0.0), p(0.65, 1.0));
            vec![l(a, [b[0], a[1]]), l([b[0], a[1]], b), l(b, [a[0], b[1]]), l([a[0], b[1]], a)]
        }
        Symbol::Degree => vec![circle(p(0.2, 0.85), 0.14 * cap)],
        Symbol::PlusMinus => vec![
            l(p(0.05, 0.6), p(0.53, 0.6)),
            l(p(0.29, 0.95), p(0.29, 0.25)),
            l(p(0.05, 0.05), p(0.53, 0.05)),
        ],
    }
}
