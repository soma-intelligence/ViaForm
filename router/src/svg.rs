//! SVG picture of a board (y down, millimetres), for the demo and for eyeballing tests.

use crate::geom::{Bbox, Pt, to_mm};
use crate::model::{Board, Item, PadShape};
use crate::shape::ArcGeom;
use std::fmt::Write;

fn colour(layer: usize, n: usize) -> &'static str {
    if layer == 0 {
        "#d14b4b"
    } else if layer + 1 == n {
        "#3d7bd9"
    } else {
        ["#d8a32e", "#38a169", "#9f7aea", "#ed64a6"][(layer - 1) % 4]
    }
}

fn f(v: i64) -> String {
    let s = format!("{:.4}", to_mm(v));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Render the board; `title` is written in the corner.
pub fn render(b: &Board, title: &str) -> String {
    let mut pts: Vec<Pt> = Vec::new();
    if let Some(o) = &b.outline {
        pts.extend(o.iter().copied());
    }
    for it in b.items().values() {
        let bb = it.shape().bbox();
        pts.push(bb.min);
        pts.push(bb.max);
    }
    if pts.is_empty() {
        pts.push(Pt::default());
    }
    let bb = Bbox::of_points(&pts).grow(1_000_000);
    let (w, h) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
    let mut s = String::new();
    let _ = writeln!(
        s,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}" width="{:.0}" height="{:.0}">"##,
        f(bb.min.x),
        f(bb.min.y),
        f(w),
        f(h),
        to_mm(w) * 30.0,
        to_mm(h) * 30.0
    );
    let _ = writeln!(s, r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#101418"/>"##, f(bb.min.x), f(bb.min.y), f(w), f(h));
    if let Some(o) = &b.outline {
        let p: Vec<String> = o.iter().map(|q| format!("{},{}", f(q.x), f(q.y))).collect();
        let _ = writeln!(s, r##"<polygon points="{}" fill="#1b2a1f" stroke="#e2e8f0" stroke-width="0.05"/>"##, p.join(" "));
    }
    let n = b.layers.len();
    for layer in (0..n).rev() {
        let c = colour(layer, n);
        let _ = writeln!(s, r#"<g id="{}" opacity="0.85">"#, b.layers[layer]);
        for it in b.items().values() {
            match it {
                Item::Segment(sg) if sg.layer as usize == layer => {
                    let _ = writeln!(
                        s,
                        r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{c}" stroke-width="{}" stroke-linecap="round"/>"#,
                        f(sg.a.x),
                        f(sg.a.y),
                        f(sg.b.x),
                        f(sg.b.y),
                        f(sg.width)
                    );
                }
                Item::Arc(a) if a.layer as usize == layer => {
                    if let Some(g) = ArcGeom::new(a.start, a.mid, a.end) {
                        let large = if g.sweep.abs() > std::f64::consts::PI { 1 } else { 0 };
                        let sweep = if g.sweep > 0.0 { 1 } else { 0 };
                        let r = f(g.rad.round() as i64);
                        let _ = writeln!(
                            s,
                            r#"<path d="M {} {} A {r} {r} 0 {large} {sweep} {} {}" fill="none" stroke="{c}" stroke-width="{}" stroke-linecap="round"/>"#,
                            f(a.start.x),
                            f(a.start.y),
                            f(a.end.x),
                            f(a.end.y),
                            f(a.width)
                        );
                    }
                }
                Item::Pad(p) if p.layers & (1 << layer) != 0 => match p.shape {
                    PadShape::Circle { diameter } => {
                        let _ = writeln!(s, r#"<circle cx="{}" cy="{}" r="{}" fill="{c}"/>"#, f(p.at.x), f(p.at.y), f(diameter / 2));
                    }
                    PadShape::Rect { w, h } => {
                        let _ = writeln!(
                            s,
                            r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{c}"/>"#,
                            f(p.at.x - w / 2),
                            f(p.at.y - h / 2),
                            f(w),
                            f(h)
                        );
                    }
                    PadShape::Oval { w, h } => {
                        let r = w.min(h) / 2;
                        let _ = writeln!(
                            s,
                            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{c}"/>"#,
                            f(p.at.x - w / 2),
                            f(p.at.y - h / 2),
                            f(w),
                            f(h),
                            f(r)
                        );
                    }
                },
                _ => {}
            }
        }
        let _ = writeln!(s, "</g>");
    }
    for it in b.items().values() {
        match it {
            Item::Via(v) => {
                let _ = writeln!(
                    s,
                    r##"<circle cx="{}" cy="{}" r="{}" fill="#c0c4c8"/><circle cx="{}" cy="{}" r="{}" fill="#101418"/>"##,
                    f(v.at.x),
                    f(v.at.y),
                    f(v.diameter / 2),
                    f(v.at.x),
                    f(v.at.y),
                    f(v.drill / 2)
                );
            }
            Item::Keepout(k) => {
                let p: Vec<String> = k.outline.iter().map(|q| format!("{},{}", f(q.x), f(q.y))).collect();
                let _ = writeln!(
                    s,
                    r##"<polygon points="{}" fill="#ff000022" stroke="#ff5555" stroke-width="0.05" stroke-dasharray="0.2 0.1"/>"##,
                    p.join(" ")
                );
            }
            _ => {}
        }
    }
    let _ = writeln!(
        s,
        r##"<text x="{}" y="{}" font-family="sans-serif" font-size="0.8" fill="#e2e8f0">{}</text>"##,
        f(bb.min.x + 300_000),
        f(bb.min.y + 900_000),
        title.replace('&', "&amp;").replace('<', "&lt;")
    );
    s.push_str("</svg>\n");
    s
}
