//! Board renders as SVG, drawn from the board geometry: top and bottom (mask, copper, pads,
//! holes, silkscreen) and a populated top view with the part bodies.

use crate::design;
use crate::silk;
use std::fmt::Write;
use viaform_pcb::model::{PadShape, Project};

const SCALE: f64 = 12.0; // px per mm
const MARGIN: f64 = 4.0; // mm

fn mm(v: i64) -> f64 {
    v as f64 / 1e6
}

struct Svg {
    o: String,
    mirror: bool,
}

impl Svg {
    fn new(title: &str, mirror: bool) -> Svg {
        let w = (design::BOARD_W + 2.0 * MARGIN) * SCALE;
        let h = w; // square, so Quick Look thumbnails keep the whole board
        let mut o = String::new();
        let _ = writeln!(o, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}">"#);
        let _ = writeln!(o, r##"<rect width="100%" height="100%" fill="#f4f4f2"/>"##);
        let _ = writeln!(o, r##"<text x="16" y="{:.0}" font-family="Helvetica, Arial, sans-serif" font-size="18" fill="#333">{title}</text>"##, (design::BOARD_H + 2.0 * MARGIN) * SCALE + 24.0);
        let tf = if mirror {
            format!("translate({:.2},{:.2}) scale(-{SCALE},{SCALE})", (design::BOARD_W + MARGIN) * SCALE, MARGIN * SCALE)
        } else {
            format!("translate({:.2},{:.2}) scale({SCALE})", MARGIN * SCALE, MARGIN * SCALE)
        };
        let _ = writeln!(o, r#"<g transform="{tf}">"#);
        Svg { o, mirror }
    }
    fn finish(mut self) -> String {
        self.o.push_str("</g>\n</svg>\n");
        self.o
    }
    fn path_rings(&mut self, rings: &[Vec<viaform_pcb::geom::Pt>], fill: &str, opacity: f64) {
        let mut d = String::new();
        for r in rings {
            for (i, p) in r.iter().enumerate() {
                let _ = write!(d, "{}{:.3},{:.3} ", if i == 0 { "M" } else { "L" }, mm(p.x), mm(p.y));
            }
            d.push_str("Z ");
        }
        let _ = writeln!(self.o, r#"<path d="{d}" fill="{fill}" fill-opacity="{opacity}" fill-rule="evenodd"/>"#);
    }
    fn text(&mut self, x: f64, y: f64, size: f64, fill: &str, s: &str) {
        // Text is never mirrored, even on the bottom view.
        let t = if self.mirror { format!(r#" transform="translate({x:.2},{y:.2}) scale(-1,1) translate({:.2},{:.2})""#, -x, -y) } else { String::new() };
        let _ = writeln!(self.o, r#"<text x="{x:.2}" y="{y:.2}" font-family="Helvetica, Arial, sans-serif" font-size="{size}" text-anchor="middle" dominant-baseline="middle" fill="{fill}"{t}>{s}</text>"#);
    }
}

fn copper(svg: &mut Svg, p: &Project, layer: &str, color: &str, pad_color: &str) {
    for z in p.board.zones.iter().filter(|z| z.layer == layer) {
        for s in &z.filled {
            svg.path_rings(s, color, 1.0);
        }
    }
    for t in p.board.tracks.iter().filter(|t| t.layer == layer) {
        let _ = writeln!(svg.o, r#"<line x1="{:.3}" y1="{:.3}" x2="{:.3}" y2="{:.3}" stroke="{color}" stroke-width="{:.3}" stroke-linecap="round"/>"#, mm(t.start.x), mm(t.start.y), mm(t.end.x), mm(t.end.y), mm(t.width));
    }
    for f in &p.board.footprints {
        for q in &f.pads {
            if !f.pad_layers(q).contains(&layer) {
                continue;
            }
            let at = f.pad_position(q);
            let (x, y) = (mm(at.x), mm(at.y));
            let rot = viaform_pcb::geom::to_deg(f.pad_rotation(q));
            let (w, h) = (mm(q.size.x), mm(q.size.y));
            match q.shape {
                PadShape::Circle => {
                    let _ = writeln!(svg.o, r#"<circle cx="{x:.3}" cy="{y:.3}" r="{:.3}" fill="{pad_color}"/>"#, w / 2.0);
                }
                s => {
                    let rx = if s == PadShape::Oval { w.min(h) / 2.0 } else if s == PadShape::RoundRect { w.min(h) * 0.25 } else { 0.0 };
                    let _ = writeln!(
                        svg.o,
                        r#"<rect x="{:.3}" y="{:.3}" width="{w:.3}" height="{h:.3}" rx="{rx:.3}" fill="{pad_color}" transform="rotate({:.1} {x:.3} {y:.3})"/>"#,
                        x - w / 2.0,
                        y - h / 2.0,
                        -rot
                    );
                }
            }
        }
    }
    for v in &p.board.vias {
        let _ = writeln!(svg.o, r#"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="{pad_color}"/>"#, mm(v.at.x), mm(v.at.y), mm(v.diameter) / 2.0);
    }
}

fn holes(svg: &mut Svg, p: &Project) {
    for f in &p.board.footprints {
        for q in &f.pads {
            if let Some(d) = q.drill {
                let at = f.pad_position(q);
                let _ = writeln!(svg.o, r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#151515"/>"##, mm(at.x), mm(at.y), mm(d) / 2.0);
            }
        }
    }
    for v in &p.board.vias {
        let _ = writeln!(svg.o, r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#151515"/>"##, mm(v.at.x), mm(v.at.y), mm(v.drill) / 2.0);
    }
    for c in &p.board.cutouts {
        let _ = writeln!(svg.o, r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#f4f4f2"/>"##, mm(c.center.x), mm(c.center.y), mm(c.radius));
    }
}

fn substrate(svg: &mut Svg, p: &Project, mask: &str) {
    let rings = vec![p.board.outline.clone()];
    svg.path_rings(&rings, mask, 1.0);
}

fn silk(svg: &mut Svg, p: &Project, bottom: bool, color: &str) {
    for s in silk::strokes_of(p).into_iter().filter(|s| s.bottom == bottom) {
        let pts: Vec<String> = s.pts.iter().map(|(x, y)| format!("{x:.3},{y:.3}")).collect();
        let _ = writeln!(svg.o, r#"<polyline points="{}" fill="none" stroke="{color}" stroke-width="{:.3}" stroke-linecap="round" stroke-linejoin="round"/>"#, pts.join(" "), s.width);
    }
}

/// Top or bottom view as the fab will make it: green mask, copper under mask, bare pads, silk.
pub fn side(p: &Project, bottom: bool) -> String {
    let layer = if bottom { "B.Cu" } else { "F.Cu" };
    let title = if bottom { "HandKit carrier, bottom side (seen from below, mirrored)" } else { "HandKit carrier, top side" };
    let mut svg = Svg::new(title, bottom);
    substrate(&mut svg, p, "#1d5a32");
    copper(&mut svg, p, layer, "#2f7d46", "#d8b25a");
    holes(&mut svg, p);
    silk(&mut svg, p, bottom, "#f2f2f2");
    svg.finish()
}

/// One copper layer in plain colours (fabrication check).
pub fn layer(p: &Project, layer: &str) -> String {
    let mut svg = Svg::new(&format!("HandKit carrier, {layer} copper (top view)"), false);
    substrate(&mut svg, p, "#e9e4d4");
    copper(&mut svg, p, layer, if layer == "F.Cu" { "#c0392b" } else { "#2e64b5" }, if layer == "F.Cu" { "#8e2418" } else { "#1b417a" });
    holes(&mut svg, p);
    svg.finish()
}

/// Populated top view: the board with the part bodies drawn to scale and labelled.
pub fn populated(p: &Project) -> String {
    let mut svg = Svg::new("HandKit carrier, populated top view (bodies to scale, heights in mm)", false);
    substrate(&mut svg, p, "#1d5a32");
    copper(&mut svg, p, "F.Cu", "#2f7d46", "#d8b25a");
    holes(&mut svg, p);
    silk(&mut svg, p, false, "#f2f2f2");
    let (x0, y0, x1, _y1) = design::BUCK_AREA;
    let _ = writeln!(svg.o, r##"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="#1a2a6b" fill-opacity="0.92" stroke="#000" stroke-width="0.1"/>"##, x0 + 0.0, y0 + 2.5, x1 - x0, 17.0);
    svg.text((x0 + x1) / 2.0, y0 + 11.0, 1.2, "#fff", "5 V buck module");
    let mut b = design::bodies();
    // Tall parts last so they sit on top; the Pico last of all.
    b.sort_by(|a, c| a.part.height.partial_cmp(&c.part.height).unwrap());
    if let Some(i) = b.iter().position(|x| x.reference == "U1") {
        let u1 = b.remove(i);
        b.push(u1);
    }
    for x in b.iter().filter(|x| !x.bottom) {
        let op = if x.reference == "U1" { 0.55 } else { 0.92 };
        if x.part.round {
            let _ = writeln!(svg.o, r##"<circle cx="{:.2}" cy="{:.2}" r="{:.2}" fill="{}" fill-opacity="{op}" stroke="#000" stroke-width="0.1"/>"##, x.cx, x.cy, x.w.min(x.h) / 2.0, x.part.color);
        } else {
            let _ = writeln!(svg.o, r##"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="0.3" fill="{}" fill-opacity="{op}" stroke="#000" stroke-width="0.1"/>"##, x.cx - x.w / 2.0, x.cy - x.h / 2.0, x.w, x.h, x.part.color);
        }
        let light = matches!(x.part.color, "#f2f2f2" | "#d0d0d0" | "#c8a77a" | "#d9a520");
        let fg = if light { "#111" } else { "#fff" };
        let size = if x.reference == "U1" { 2.2 } else if x.w.max(x.h) < 5.0 { 0.9 } else { 1.1 };
        let ty = if x.reference == "U1" { x.cy - 5.5 } else { x.cy };
        svg.text(x.cx, ty, size, fg, &x.reference);
        if x.reference == "U1" {
            svg.text(x.cx, x.cy - 2.5, 1.6, fg, "Raspberry Pi Pico 2 (on sockets, 13 mm)");
        }
    }
    svg.finish()
}
