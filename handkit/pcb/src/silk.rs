//! Silkscreen: part outlines, pin 1 and polarity marks, references and labels in a small stroke
//! font, written as Gerber files (the engine does not export silkscreen, see GAPS.md).

use crate::design::{self, BodyBox};
use viaform_pcb::model::Project;
use std::fmt::Write;

/// A stroke: polyline in board millimetres (y down), with a pen width.
#[derive(Clone)]
pub struct Stroke {
    pub pts: Vec<(f64, f64)>,
    pub width: f64,
    pub bottom: bool,
}

/// Glyphs on a 4 x 6 grid, y up, as polylines.
fn glyph(c: char) -> Vec<Vec<(f64, f64)>> {
    let g: &[&[(f64, f64)]] = match c {
        '0' => &[&[(0., 0.), (4., 0.), (4., 6.), (0., 6.), (0., 0.)], &[(0., 0.), (4., 6.)]],
        '1' => &[&[(1., 5.), (2., 6.), (2., 0.)], &[(1., 0.), (3., 0.)]],
        '2' => &[&[(0., 6.), (4., 6.), (4., 3.), (0., 3.), (0., 0.), (4., 0.)]],
        '3' => &[&[(0., 6.), (4., 6.), (4., 0.), (0., 0.)], &[(1., 3.), (4., 3.)]],
        '4' => &[&[(0., 6.), (0., 3.), (4., 3.)], &[(4., 6.), (4., 0.)]],
        '5' => &[&[(4., 6.), (0., 6.), (0., 3.), (4., 3.), (4., 0.), (0., 0.)]],
        '6' => &[&[(4., 6.), (0., 6.), (0., 0.), (4., 0.), (4., 3.), (0., 3.)]],
        '7' => &[&[(0., 6.), (4., 6.), (1., 0.)]],
        '8' => &[&[(0., 0.), (4., 0.), (4., 6.), (0., 6.), (0., 0.)], &[(0., 3.), (4., 3.)]],
        '9' => &[&[(4., 3.), (0., 3.), (0., 6.), (4., 6.), (4., 0.), (0., 0.)]],
        'A' => &[&[(0., 0.), (0., 4.), (2., 6.), (4., 4.), (4., 0.)], &[(0., 3.), (4., 3.)]],
        'B' => &[&[(0., 0.), (0., 6.), (3., 6.), (4., 5.), (3., 3.), (0., 3.)], &[(3., 3.), (4., 2.), (4., 1.), (3., 0.), (0., 0.)]],
        'C' => &[&[(4., 6.), (0., 6.), (0., 0.), (4., 0.)]],
        'D' => &[&[(0., 0.), (0., 6.), (2., 6.), (4., 4.), (4., 2.), (2., 0.), (0., 0.)]],
        'E' => &[&[(4., 6.), (0., 6.), (0., 0.), (4., 0.)], &[(0., 3.), (3., 3.)]],
        'F' => &[&[(4., 6.), (0., 6.), (0., 0.)], &[(0., 3.), (3., 3.)]],
        'G' => &[&[(4., 6.), (0., 6.), (0., 0.), (4., 0.), (4., 3.), (2., 3.)]],
        'H' => &[&[(0., 0.), (0., 6.)], &[(4., 0.), (4., 6.)], &[(0., 3.), (4., 3.)]],
        'I' => &[&[(1., 6.), (3., 6.)], &[(2., 6.), (2., 0.)], &[(1., 0.), (3., 0.)]],
        'J' => &[&[(4., 6.), (4., 0.), (0., 0.), (0., 2.)]],
        'K' => &[&[(0., 0.), (0., 6.)], &[(4., 6.), (0., 3.), (4., 0.)]],
        'L' => &[&[(0., 6.), (0., 0.), (4., 0.)]],
        'M' => &[&[(0., 0.), (0., 6.), (2., 3.), (4., 6.), (4., 0.)]],
        'N' => &[&[(0., 0.), (0., 6.), (4., 0.), (4., 6.)]],
        'O' => &[&[(0., 0.), (4., 0.), (4., 6.), (0., 6.), (0., 0.)]],
        'P' => &[&[(0., 0.), (0., 6.), (4., 6.), (4., 3.), (0., 3.)]],
        'Q' => &[&[(0., 0.), (4., 0.), (4., 6.), (0., 6.), (0., 0.)], &[(2., 2.), (4., -1.)]],
        'R' => &[&[(0., 0.), (0., 6.), (4., 6.), (4., 3.), (0., 3.), (4., 0.)]],
        'S' => &[&[(4., 5.), (3., 6.), (0., 6.), (0., 3.), (4., 3.), (4., 0.), (0., 0.)]],
        'T' => &[&[(0., 6.), (4., 6.)], &[(2., 6.), (2., 0.)]],
        'U' => &[&[(0., 6.), (0., 0.), (4., 0.), (4., 6.)]],
        'V' => &[&[(0., 6.), (2., 0.), (4., 6.)]],
        'W' => &[&[(0., 6.), (1., 0.), (2., 3.), (3., 0.), (4., 6.)]],
        'X' => &[&[(0., 0.), (4., 6.)], &[(0., 6.), (4., 0.)]],
        'Y' => &[&[(0., 6.), (2., 3.), (4., 6.)], &[(2., 3.), (2., 0.)]],
        'Z' => &[&[(0., 6.), (4., 6.), (0., 0.), (4., 0.)]],
        '+' => &[&[(0., 3.), (4., 3.)], &[(2., 1.), (2., 5.)]],
        '-' => &[&[(0., 3.), (4., 3.)]],
        '.' => &[&[(2., 0.), (2., 0.4)]],
        '/' => &[&[(0., 0.), (4., 6.)]],
        ':' => &[&[(2., 1.), (2., 1.5)], &[(2., 4.5), (2., 5.)]],
        _ => &[],
    };
    g.iter().map(|s| s.to_vec()).collect()
}

/// Text centred on (cx, cy), height `h` mm, turned by `deg` (counterclockwise on screen).
pub fn text(s: &str, cx: f64, cy: f64, h: f64, deg: f64, bottom: bool) -> Vec<Stroke> {
    let u = h / 6.0;
    let adv = 6.0 * u;
    let n = s.chars().count() as f64;
    let width = n * adv - 2.0 * u;
    let (sn, cs) = deg.to_radians().sin_cos();
    let mut out = vec![];
    for (i, c) in s.to_uppercase().chars().enumerate() {
        for line in glyph(c) {
            let pts = line
                .iter()
                .map(|(gx, gy)| {
                    // Local: x right, y up; centred.
                    let mut lx = i as f64 * adv + gx * u - width / 2.0;
                    let ly = gy * u - h / 2.0;
                    if bottom {
                        lx = -lx;
                    }
                    // Screen (y down): turn counterclockwise by deg.
                    let (x, y) = (lx, -ly);
                    (cx + x * cs + y * sn, cy - x * sn + y * cs)
                })
                .collect();
            out.push(Stroke { pts, width: 0.15, bottom });
        }
    }
    out
}

pub fn text_width(s: &str, h: f64) -> f64 {
    let u = h / 6.0;
    s.chars().count() as f64 * 6.0 * u - 2.0 * u
}

fn rect(cx: f64, cy: f64, w: f64, h: f64, bottom: bool) -> Stroke {
    let (x0, y0, x1, y1) = (cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0);
    Stroke { pts: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)], width: 0.15, bottom }
}

fn circle(cx: f64, cy: f64, r: f64, bottom: bool) -> Stroke {
    let pts = (0..=36).map(|i| {
        let a = i as f64 * 10.0f64.to_radians();
        (cx + r * a.cos(), cy + r * a.sin())
    });
    Stroke { pts: pts.collect(), width: 0.15, bottom }
}

/// Axis-aligned box: x0, y0, x1, y1 (mm).
type BoxMm = (f64, f64, f64, f64);

fn hit(a: BoxMm, b: BoxMm) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Pad boxes (grown by `grow`) and hole boxes on one side, from the board.
/// Pad boxes with the side they block: None for through-hole pads (both sides), Some(bottom)
/// for SMD pads.
fn pad_boxes(p: &Project, grow: f64) -> Vec<(BoxMm, Option<bool>)> {
    let mut out = vec![];
    let bottoms: Vec<String> = design::placement().into_iter().filter(|x| x.bottom).map(|x| x.reference.to_string()).collect();
    for f in &p.board.footprints {
        let reference = p.components.iter().find(|c| c.id == f.component).map(|c| c.reference.clone()).unwrap_or_default();
        let on_bottom = bottoms.contains(&reference);
        for q in &f.pads {
            let side = if q.drill.is_some() { None } else { Some(on_bottom) };
            let at = f.pad_position(q);
            let (x, y) = (at.x as f64 / 1e6, at.y as f64 / 1e6);
            let turned = (viaform_pcb::geom::to_deg(f.pad_rotation(q)) / 90.0).round() as i64 % 2 != 0;
            let (mut w, mut h) = (q.size.x as f64 / 1e6, q.size.y as f64 / 1e6);
            if turned {
                std::mem::swap(&mut w, &mut h);
            }
            out.push(((x - w / 2.0 - grow, y - h / 2.0 - grow, x + w / 2.0 + grow, y + h / 2.0 + grow), side));
        }
    }
    for c in &p.board.cutouts {
        let (x, y, r) = (c.center.x as f64 / 1e6, c.center.y as f64 / 1e6, c.radius as f64 / 1e6 + 1.4);
        out.push(((x - r, y - r, x + r, y + r), None));
    }
    out
}

fn text_box(cx: f64, cy: f64, tw: f64, th: f64, vertical: bool) -> BoxMm {
    let (w, h) = if vertical { (th, tw) } else { (tw, th) };
    (cx - w / 2.0 - 0.1, cy - h / 2.0 - 0.1, cx + w / 2.0 + 0.1, cy + h / 2.0 + 0.1)
}

/// Board labels placed by hand: text, x, y, height, angle.
const LABELS: [(&str, f64, f64, f64, f64); 9] = [
    ("6V 20A", 78.6, 10.2, 0.9, 0.0),
    ("+", 89.0, 21.0, 1.0, 0.0),
    ("-", 89.0, 11.0, 1.0, 0.0),
    ("12 AWG", 78.6, 12.4, 0.8, 0.0),
    ("D", 6.4, 52.5, 0.9, 0.0),
    ("V+", 6.3, 55.0, 0.8, 0.0),
    ("G", 6.4, 57.5, 0.9, 0.0),
    ("BUCK MODULE AREA", 63.0, 25.0, 1.0, 90.0),
    ("SHUNTS ON BACK", 78.2, 58.9, 0.7, 0.0),
];

/// Every silkscreen stroke of the board: outlines, marks, references placed clear of pads,
/// holes and each other, and the board labels. Returns the strokes and the references that
/// found no free spot (drawn anyway, on the body centre).
pub fn layout(p: &Project) -> (Vec<Stroke>, Vec<String>) {
    let mut out = vec![];
    let mut texts: Vec<(BoxMm, bool)> = vec![];
    let pads = pad_boxes(p, 0.2);
    let bodies = design::bodies();
    let mut misplaced = vec![];
    let free = |b: BoxMm, bottom: bool, texts: &Vec<(BoxMm, bool)>| -> bool {
        b.0 > 0.4 && b.1 > 0.4 && b.2 < design::BOARD_W - 0.4 && b.3 < design::BOARD_H - 0.4 && !pads.iter().any(|(q, side)| side.map_or(true, |sb| sb == bottom) && hit(*q, b)) && !texts.iter().any(|(t, s)| *s == bottom && hit(*t, b))
    };
    // Fixed labels first.
    for (s, x, y, h, deg) in LABELS {
        let b = text_box(x, y, text_width(s, h), h, deg != 0.0);
        texts.push((b, false));
        out.extend(text(s, x, y, h, deg, false));
    }
    for (i, x) in design::SERVO_X.iter().enumerate() {
        let names = ["INDEX", "MIDDLE", "RING", "LITTLE", "THUMB", "THUMB", "W 17", "W 18", "PALM"];
        let h = 0.8;
        let b = text_box(*x, 50.75, text_width(names[i], h), h, false);
        texts.push((b, false));
        out.extend(text(names[i], *x, 50.75, h, 0.0, false));
    }
    for (i, s) in ["IN", "G", "G", "OUT"].iter().enumerate() {
        let (x, y) = (57.69 + i as f64 * 2.54, 14.3);
        texts.push((text_box(x, y, text_width(s, 0.8), 0.8, false), false));
        out.extend(text(s, x, y, 0.8, 0.0, false));
    }
    for b in &bodies {
        let BodyBox { cx, cy, w, h, bottom, part, .. } = b;
        if part.round {
            out.push(circle(*cx, *cy, w.min(*h) / 2.0, *bottom));
        } else {
            out.push(rect(*cx, *cy, *w, *h, *bottom));
        }
        match part.name {
            "HK_CP_D10_P5" => out.extend(text("+", cx - 3.4, cy - 2.6, 1.2, 0.0, false)),
            "HK_74HC126_DIP14" | "HK_CD4051_DIP16" | "HK_MCP6002_DIP8" => {
                let x0 = cx - w / 2.0;
                out.push(Stroke { pts: (0..=18).map(|i| { let a = (-90.0 + i as f64 * 10.0f64).to_radians(); (x0 + 0.8 * a.cos(), cy + 0.8 * a.sin()) }).collect(), width: 0.15, bottom: false });
            }
            "HK_D_DO41_P10.16" => {
                let x = cx - w / 2.0 + 0.6;
                out.push(Stroke { pts: vec![(x, cy - h / 2.0), (x, cy + h / 2.0)], width: 0.4, bottom: false });
            }
            "HK_LED_3MM" => {
                let x = cx - w / 2.0 + 0.3;
                out.push(Stroke { pts: vec![(x, cy - 1.4), (x, cy + 1.4)], width: 0.3, bottom: false });
            }
            _ => {}
        }
    }
    // References, biggest parts first so small ones fill the gaps.
    let mut order: Vec<&BodyBox> = bodies.iter().collect();
    order.sort_by(|a, b| (b.w * b.h).partial_cmp(&(a.w * a.h)).unwrap());
    for b in order {
        let label = match b.reference.as_str() {
            "U1" => "U1 PICO 2".to_string(),
            r => r.to_string(),
        };
        let th = if b.reference == "U1" { 1.4 } else { 1.0 };
        let tw = text_width(&label, th);
        let (cx, cy, w, h) = (b.cx, b.cy, b.w, b.h);
        let g = 0.35;
        let mut cands: Vec<(f64, f64, bool)> = vec![
            (cx, cy, false),
            (cx, cy, true),
            (cx, cy - h / 2.0 + th / 2.0 + 0.3, false),
            (cx, cy + h / 2.0 - th / 2.0 - 0.3, false),
            (cx, cy - h / 2.0 - th / 2.0 - g, false),
            (cx, cy + h / 2.0 + th / 2.0 + g, false),
            (cx - w / 2.0 - th / 2.0 - g, cy, true),
            (cx + w / 2.0 + th / 2.0 + g, cy, true),
            (cx - w / 2.0 - tw / 2.0 - g, cy, false),
            (cx + w / 2.0 + tw / 2.0 + g, cy, false),
        ];
        if b.part.name == "HK_SERVO_5267_3" {
            let right = cands.remove(7);
            cands.insert(0, right);
        }
        let others: Vec<BoxMm> = bodies
            .iter()
            .filter(|o| o.reference != b.reference && o.reference != "U1" && o.bottom == b.bottom)
            .map(|o| (o.cx - o.w / 2.0, o.cy - o.h / 2.0, o.cx + o.w / 2.0, o.cy + o.h / 2.0))
            .collect();
        let inside = |c: &(f64, f64, bool)| {
            let t = text_box(c.0, c.1, tw, th, c.2);
            t.0 >= cx - w / 2.0 && t.2 <= cx + w / 2.0 && t.1 >= cy - h / 2.0 && t.3 <= cy + h / 2.0
        };
        let ok = |c: &(f64, f64, bool), strict: bool| {
            let t = text_box(c.0, c.1, tw, th, c.2);
            free(t, b.bottom, &texts) && (!strict || !others.iter().any(|o| hit(*o, t))) && (b.reference != "U1" || !inside(c))
        };
        let pick = cands.iter().find(|c| ok(c, true)).or_else(|| cands.iter().find(|c| ok(c, false)));
        let c = match pick {
            Some(c) => *c,
            None => {
                misplaced.push(b.reference.clone());
                (cx, cy, h > w)
            }
        };
        texts.push((text_box(c.0, c.1, tw, th, c.2), b.bottom));
        out.extend(text(&label, c.0, c.1, th, if c.2 { 90.0 } else { 0.0 }, b.bottom));
    }
    let (x0, y0, x1, y1) = design::BUCK_AREA;
    out.push(Stroke { pts: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)], width: 0.15, bottom: false });
    out.extend(text("HANDKIT CARRIER V1", 40.0, 30.0, 1.6, 0.0, true));
    out.extend(text("VIAFORM HANDKIT-PCB 2026-11", 40.0, 33.0, 1.0, 0.0, true));
    (out, misplaced)
}

pub fn strokes_of(p: &Project) -> Vec<Stroke> {
    layout(p).0
}

/// One Gerber file per silkscreen side.
pub fn gerber(p: &Project, bottom: bool) -> String {
    let ss: Vec<Stroke> = strokes_of(p).into_iter().filter(|s| s.bottom == bottom).collect();
    gerber_from(&ss, bottom)
}

/// Silkscreen Gerber from any strokes of one side (used by the HK-MD board too).
pub fn gerber_from(ss: &[Stroke], bottom: bool) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "%TF.GenerationSoftware,ViaForm,handkit-pcb,{}*%", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(o, "%TF.FileFunction,Legend,{}*%", if bottom { "Bot" } else { "Top" });
    let _ = writeln!(o, "%TF.FilePolarity,Positive*%");
    let _ = writeln!(o, "%FSLAX46Y46*%");
    let _ = writeln!(o, "%MOMM*%");
    let _ = writeln!(o, "G04 HandKit silkscreen, ViaForm handkit-pcb*");
    let _ = writeln!(o, "%LPD*%");
    let _ = writeln!(o, "G01*");
    let mut widths: Vec<i64> = vec![];
    for s in ss {
        let w = (s.width * 1e6).round() as i64;
        if !widths.contains(&w) {
            widths.push(w);
        }
    }
    widths.sort();
    for (i, w) in widths.iter().enumerate() {
        let _ = writeln!(o, "%ADD{}C,{:.3}*%", 10 + i, *w as f64 / 1e6);
    }
    let nm = |v: f64| (v * 1e6).round() as i64;
    for s in ss {
        if s.pts.len() < 2 {
            continue;
        }
        let w = (s.width * 1e6).round() as i64;
        let d = 10 + widths.iter().position(|x| *x == w).unwrap();
        let _ = writeln!(o, "D{d}*");
        // The bottom legend is drawn in board coordinates (seen from the top), like copper.
        let (x, y) = s.pts[0];
        let _ = writeln!(o, "X{}Y{}D02*", nm(x), -nm(y));
        for (x, y) in &s.pts[1..] {
            let _ = writeln!(o, "X{}Y{}D01*", nm(*x), -nm(*y));
        }
    }
    let _ = writeln!(o, "M02*");
    o
}
