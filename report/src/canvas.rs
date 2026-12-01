//! A vector drawing surface in millimetres (origin top-left, y down) that records drawing
//! operations, then renders them to PNG (tiny-skia) or PDF (see `pdf.rs`).
//!
//! Text is drawn as glyph outlines read from a TrueType font with ttf-parser, so the PDF and the
//! PNG look the same and no font is embedded. Font discovery: env `VIAFORM_FONT` (a path, with an
//! optional `#index` for collections) and `VIAFORM_FONT_BOLD`, else a list of common system
//! paths. Rendering is deterministic: the same canvas gives byte-identical files.

use crate::image::Image;
use std::collections::HashMap;
use std::path::Path as FsPath;
use std::sync::{Arc, Mutex, OnceLock};

/// A point in millimetres.
pub type Pt = (f64, f64);

/// A colour with straight alpha, every channel in 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub f64, pub f64, pub f64, pub f64);

impl Rgba {
    pub const BLACK: Rgba = Rgba(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Rgba = Rgba(1.0, 1.0, 1.0, 1.0);
    pub const TRANSPARENT: Rgba = Rgba(0.0, 0.0, 0.0, 0.0);
    /// Opaque RGB.
    pub const fn rgb(r: f64, g: f64, b: f64) -> Rgba {
        Rgba(r, g, b, 1.0)
    }
    /// Opaque grey, 0 is black and 1 is white.
    pub const fn grey(v: f64) -> Rgba {
        Rgba(v, v, v, 1.0)
    }
    /// Light grey used for grids and secondary lines.
    pub const fn light_grey() -> Rgba {
        Rgba::grey(0.85)
    }
    /// Mid grey used for secondary text.
    pub const fn mid_grey() -> Rgba {
        Rgba::grey(0.45)
    }
    /// Parses "#rrggbb", "#rrggbbaa" or "#rgb". Invalid input gives black.
    pub fn hex(s: &str) -> Rgba {
        let h = s.trim().trim_start_matches('#');
        let p = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n).unwrap_or("0"), 16).unwrap_or(0) as f64;
        match h.len() {
            3 => Rgba(p(0, 1) * 17.0 / 255.0, p(1, 1) * 17.0 / 255.0, p(2, 1) * 17.0 / 255.0, 1.0),
            6 => Rgba(p(0, 2) / 255.0, p(2, 2) / 255.0, p(4, 2) / 255.0, 1.0),
            8 => Rgba(p(0, 2) / 255.0, p(2, 2) / 255.0, p(4, 2) / 255.0, p(6, 2) / 255.0),
            _ => Rgba::BLACK,
        }
    }
    /// Same colour with another alpha.
    pub fn alpha(self, a: f64) -> Rgba {
        Rgba(self.0, self.1, self.2, a)
    }
    /// Mixes towards white by t (0 keeps the colour, 1 gives white). Keeps alpha.
    pub fn tint(self, t: f64) -> Rgba {
        self.mix(Rgba::WHITE, t).alpha(self.3)
    }
    /// Linear mix of two colours (t = 0 gives self).
    pub fn mix(self, o: Rgba, t: f64) -> Rgba {
        Rgba(
            self.0 + (o.0 - self.0) * t,
            self.1 + (o.1 - self.1) * t,
            self.2 + (o.2 - self.2) * t,
            self.3 + (o.3 - self.3) * t,
        )
    }
    pub fn to_u8(self) -> [u8; 4] {
        let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [c(self.0), c(self.1), c(self.2), c(self.3)]
    }
}

/// An axis-aligned rectangle in millimetres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn centre(&self) -> Pt {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    /// Shrinks by d on every side (negative grows).
    pub fn inset(&self, d: f64) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    /// Shrinks by separate amounts: left, top, right, bottom.
    pub fn inset4(&self, l: f64, t: f64, r: f64, b: f64) -> Rect {
        Rect::new(self.x + l, self.y + t, (self.w - l - r).max(0.0), (self.h - t - b).max(0.0))
    }
    pub fn contains(&self, p: Pt) -> bool {
        p.0 >= self.x && p.0 <= self.right() && p.1 >= self.y && p.1 <= self.bottom()
    }
    /// Splits horizontally at a fraction of the width: (left, right).
    pub fn split_x(&self, f: f64, gap: f64) -> (Rect, Rect) {
        let a = (self.w - gap) * f;
        (Rect::new(self.x, self.y, a, self.h), Rect::new(self.x + a + gap, self.y, self.w - a - gap, self.h))
    }
    /// Splits vertically at a fraction of the height: (top, bottom).
    pub fn split_y(&self, f: f64, gap: f64) -> (Rect, Rect) {
        let a = (self.h - gap) * f;
        (Rect::new(self.x, self.y, self.w, a), Rect::new(self.x, self.y + a + gap, self.w, self.h - a - gap))
    }
}

/// One path segment, coordinates in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    M(f64, f64),
    L(f64, f64),
    /// Quadratic: control, end.
    Q(f64, f64, f64, f64),
    /// Cubic: control 1, control 2, end.
    C(f64, f64, f64, f64, f64, f64),
    Z,
}

/// A vector path made of subpaths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path(pub Vec<Seg>);

impl Path {
    pub fn new() -> Path {
        Path(Vec::new())
    }
    pub fn move_to(&mut self, x: f64, y: f64) -> &mut Self {
        self.0.push(Seg::M(x, y));
        self
    }
    pub fn line_to(&mut self, x: f64, y: f64) -> &mut Self {
        self.0.push(Seg::L(x, y));
        self
    }
    pub fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) -> &mut Self {
        self.0.push(Seg::Q(cx, cy, x, y));
        self
    }
    pub fn cubic_to(&mut self, c1x: f64, c1y: f64, c2x: f64, c2y: f64, x: f64, y: f64) -> &mut Self {
        self.0.push(Seg::C(c1x, c1y, c2x, c2y, x, y));
        self
    }
    pub fn close(&mut self) -> &mut Self {
        self.0.push(Seg::Z);
        self
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// A polyline, optionally closed.
    pub fn poly(pts: &[Pt], closed: bool) -> Path {
        let mut p = Path::new();
        for (i, q) in pts.iter().enumerate() {
            if i == 0 {
                p.move_to(q.0, q.1);
            } else {
                p.line_to(q.0, q.1);
            }
        }
        if closed && !pts.is_empty() {
            p.close();
        }
        p
    }
    /// Several closed rings in one path (for even-odd fills with holes).
    pub fn rings(rings: &[Vec<Pt>]) -> Path {
        let mut p = Path::new();
        for r in rings {
            if r.len() >= 2 {
                p.0.extend(Path::poly(r, true).0);
            }
        }
        p
    }
    pub fn rect(x: f64, y: f64, w: f64, h: f64) -> Path {
        Path::poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], true)
    }
    /// A full circle from four cubic arcs.
    pub fn circle(cx: f64, cy: f64, r: f64) -> Path {
        let mut p = Path::new();
        p.0.extend(Path::arc(cx, cy, r, 0.0, 360.0).0);
        p.close();
        p
    }
    /// An open circular arc. Angles in degrees, counter-clockwise as seen on the page
    /// (0 points right, 90 points up).
    pub fn arc(cx: f64, cy: f64, r: f64, a0: f64, a1: f64) -> Path {
        let mut p = Path::new();
        let sweep = a1 - a0;
        let n = ((sweep.abs() / 90.0).ceil() as usize).max(1);
        let da = (sweep / n as f64).to_radians();
        let k = 4.0 / 3.0 * (da / 4.0).tan();
        let pt = |a: f64| (cx + r * a.cos(), cy - r * a.sin());
        let mut a = a0.to_radians();
        let s = pt(a);
        p.move_to(s.0, s.1);
        for _ in 0..n {
            let b = a + da;
            let (p0, p3) = (pt(a), pt(b));
            let c1 = (p0.0 - k * r * a.sin(), p0.1 - k * r * a.cos());
            let c2 = (p3.0 + k * r * b.sin(), p3.1 + k * r * b.cos());
            p.cubic_to(c1.0, c1.1, c2.0, c2.1, p3.0, p3.1);
            a = b;
        }
        p
    }
    /// Applies an affine map to every point.
    pub fn map(&self, f: &dyn Fn(f64, f64) -> Pt) -> Path {
        Path(
            self.0
                .iter()
                .map(|s| match *s {
                    Seg::M(x, y) => {
                        let p = f(x, y);
                        Seg::M(p.0, p.1)
                    }
                    Seg::L(x, y) => {
                        let p = f(x, y);
                        Seg::L(p.0, p.1)
                    }
                    Seg::Q(a, b, x, y) => {
                        let (c, e) = (f(a, b), f(x, y));
                        Seg::Q(c.0, c.1, e.0, e.1)
                    }
                    Seg::C(a, b, c, d, x, y) => {
                        let (p1, p2, p3) = (f(a, b), f(c, d), f(x, y));
                        Seg::C(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1)
                    }
                    Seg::Z => Seg::Z,
                })
                .collect(),
        )
    }
}

/// Stroke style: width (mm), colour, optional dash pattern (mm), round caps.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub color: Rgba,
    pub dash: Option<Vec<f64>>,
    /// Round caps and joins instead of butt caps and miter joins.
    pub round: bool,
}

impl Stroke {
    pub fn new(width: f64, color: Rgba) -> Stroke {
        Stroke { width, color, dash: None, round: false }
    }
    /// Thin black line.
    pub fn thin() -> Stroke {
        Stroke::new(0.18, Rgba::BLACK)
    }
    pub fn dashed(mut self, pattern: &[f64]) -> Stroke {
        self.dash = if pattern.is_empty() { None } else { Some(pattern.to_vec()) };
        self
    }
    /// Long dash, short dash (centre lines).
    pub fn dash_dot(self) -> Stroke {
        let w = self.width;
        self.dashed(&[8.0, 1.5, (w * 2.0).max(0.5), 1.5])
    }
    pub fn rounded(mut self) -> Stroke {
        self.round = true;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Centre,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VAlign {
    /// y is the baseline.
    #[default]
    Baseline,
    /// y is the middle of the capital letters.
    Middle,
    /// y is the top of the capital letters.
    Top,
    /// y is the bottom of the descenders.
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Weight {
    #[default]
    Regular,
    Bold,
}

/// Text style. `size` is the em size in millimetres (capitals are about 0.72 of it).
/// `rotation` is in degrees, counter-clockwise on the page, around the anchor point.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f64,
    pub align: Align,
    pub valign: VAlign,
    pub color: Rgba,
    pub weight: Weight,
    pub rotation: f64,
}

impl TextStyle {
    pub fn new(size: f64) -> TextStyle {
        TextStyle { size, align: Align::Left, valign: VAlign::Baseline, color: Rgba::BLACK, weight: Weight::Regular, rotation: 0.0 }
    }
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }
    pub fn centre(self) -> Self {
        self.align(Align::Centre)
    }
    pub fn right(self) -> Self {
        self.align(Align::Right)
    }
    pub fn valign(mut self, v: VAlign) -> Self {
        self.valign = v;
        self
    }
    pub fn middle(self) -> Self {
        self.valign(VAlign::Middle)
    }
    pub fn top(self) -> Self {
        self.valign(VAlign::Top)
    }
    pub fn bold(mut self) -> Self {
        self.weight = Weight::Bold;
        self
    }
    pub fn color(mut self, c: Rgba) -> Self {
        self.color = c;
        self
    }
    pub fn rot(mut self, deg: f64) -> Self {
        self.rotation = deg;
        self
    }
}

/// A recorded drawing operation.
#[derive(Clone, Debug)]
pub enum Op {
    Fill { path: Path, color: Rgba, even_odd: bool },
    Stroke { path: Path, stroke: Stroke },
    Text { x: f64, y: f64, text: String, style: TextStyle },
    Image { x: f64, y: f64, w: f64, h: f64, img: Arc<Image> },
    /// Intersects the clip with this path (non-zero rule) until the matching `Unclip`.
    Clip(Path),
    Unclip,
}

/// A page-sized drawing surface in millimetres.
#[derive(Clone, Debug, Default)]
pub struct Canvas {
    pub w: f64,
    pub h: f64,
    ops: Vec<Op>,
    clip_depth: usize,
}

impl Canvas {
    pub fn new(w: f64, h: f64) -> Canvas {
        Canvas { w, h, ops: Vec::new(), clip_depth: 0 }
    }
    /// The recorded operations, in drawing order.
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }
    pub fn push_op(&mut self, op: Op) {
        match op {
            Op::Clip(_) => self.clip_depth += 1,
            Op::Unclip => {
                if self.clip_depth == 0 {
                    return;
                }
                self.clip_depth -= 1;
            }
            _ => {}
        }
        self.ops.push(op);
    }

    // ---- paths -------------------------------------------------------------------------------

    /// Fills a path (even-odd or non-zero rule).
    pub fn fill_path(&mut self, path: Path, color: Rgba, even_odd: bool) {
        if !path.is_empty() && color.3 > 0.0 {
            self.push_op(Op::Fill { path, color, even_odd });
        }
    }
    /// Strokes a path.
    pub fn stroke_path(&mut self, path: Path, stroke: &Stroke) {
        if !path.is_empty() && stroke.color.3 > 0.0 && stroke.width > 0.0 {
            self.push_op(Op::Stroke { path, stroke: stroke.clone() });
        }
    }
    pub fn line(&mut self, a: Pt, b: Pt, st: &Stroke) {
        self.stroke_path(Path::poly(&[a, b], false), st);
    }
    pub fn polyline(&mut self, pts: &[Pt], closed: bool, st: &Stroke) {
        if pts.len() >= 2 {
            self.stroke_path(Path::poly(pts, closed), st);
        }
    }
    /// Fills polygons given as rings with the even-odd rule (holes are rings inside rings),
    /// then strokes the outlines if a stroke is given.
    pub fn fill_polygon(&mut self, rings: &[Vec<Pt>], fill: Rgba, stroke: Option<&Stroke>) {
        let p = Path::rings(rings);
        self.fill_path(p.clone(), fill, true);
        if let Some(s) = stroke {
            self.stroke_path(p, s);
        }
    }
    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, fill: Option<Rgba>, stroke: Option<&Stroke>) {
        let p = Path::rect(x, y, w, h);
        if let Some(f) = fill {
            self.fill_path(p.clone(), f, false);
        }
        if let Some(s) = stroke {
            self.stroke_path(p, s);
        }
    }
    pub fn rect_r(&mut self, r: Rect, fill: Option<Rgba>, stroke: Option<&Stroke>) {
        self.rect(r.x, r.y, r.w, r.h, fill, stroke);
    }
    pub fn circle(&mut self, cx: f64, cy: f64, r: f64, fill: Option<Rgba>, stroke: Option<&Stroke>) {
        let p = Path::circle(cx, cy, r);
        if let Some(f) = fill {
            self.fill_path(p.clone(), f, false);
        }
        if let Some(s) = stroke {
            self.stroke_path(p, s);
        }
    }
    /// Circular arc, angles in degrees counter-clockwise on the page.
    pub fn arc(&mut self, cx: f64, cy: f64, r: f64, a0: f64, a1: f64, st: &Stroke) {
        self.stroke_path(Path::arc(cx, cy, r, a0, a1), st);
    }
    /// Filled arrowhead with its tip at `tip`, pointing away from `from`.
    pub fn arrow_head(&mut self, from: Pt, tip: Pt, len: f64, width: f64, color: Rgba) {
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let l = (dx * dx + dy * dy).sqrt();
        if l < 1e-9 {
            return;
        }
        let (ux, uy) = (dx / l, dy / l);
        let b = (tip.0 - ux * len, tip.1 - uy * len);
        let (nx, ny) = (-uy * width / 2.0, ux * width / 2.0);
        self.fill_path(Path::poly(&[tip, (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny)], true), color, false);
    }
    /// Line from a to b with a filled head at b (head length about 3.5 times the line width,
    /// at least 2 mm).
    pub fn arrow(&mut self, a: Pt, b: Pt, st: &Stroke) {
        let len = (st.width * 10.0).max(2.0);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-9);
        let k = ((l - len * 0.8) / l).max(0.0);
        self.line(a, (a.0 + dx * k, a.1 + dy * k), st);
        self.arrow_head(a, b, len, len / 3.0, st.color);
    }

    /// Hatches polygons (even-odd rings) with parallel lines at `angle_deg` (counter-clockwise
    /// on the page) every `spacing` mm. Lines are anchored to the page origin so that adjacent
    /// regions hatched with the same settings line up.
    pub fn hatch(&mut self, rings: &[Vec<Pt>], angle_deg: f64, spacing: f64, st: &Stroke) {
        let p = hatch_path(rings, angle_deg, spacing);
        self.stroke_path(p, st);
    }

    // ---- text --------------------------------------------------------------------------------

    /// Draws one line of text.
    pub fn text(&mut self, x: f64, y: f64, s: &str, style: &TextStyle) {
        if !s.trim().is_empty() && style.size > 0.0 {
            self.push_op(Op::Text { x, y, text: s.to_string(), style: style.clone() });
        }
    }
    /// Draws several lines; returns the height used. Line pitch is 1.35 times the size.
    pub fn text_lines(&mut self, x: f64, y: f64, lines: &[String], style: &TextStyle) -> f64 {
        let pitch = style.size * 1.35;
        for (i, l) in lines.iter().enumerate() {
            self.text(x, y + i as f64 * pitch, l, style);
        }
        lines.len() as f64 * pitch
    }
    /// Advance width in mm of `s` in the regular weight.
    pub fn text_width(size: f64, s: &str) -> f64 {
        text_width_w(size, s, Weight::Regular)
    }

    // ---- images and clipping ------------------------------------------------------------------

    /// Draws an image stretched into the rectangle (bilinear filtering in PNG output).
    pub fn image(&mut self, x: f64, y: f64, w: f64, h: f64, img: &Image) {
        self.image_arc(x, y, w, h, Arc::new(img.clone()));
    }
    /// Same as `image` but shares the pixels (no copy).
    pub fn image_arc(&mut self, x: f64, y: f64, w: f64, h: f64, img: Arc<Image>) {
        if img.w > 0 && img.h > 0 && w > 0.0 && h > 0.0 {
            self.push_op(Op::Image { x, y, w, h, img });
        }
    }
    /// Draws an image fitted inside the rectangle, keeping its aspect ratio, centred.
    /// Returns the rectangle actually used.
    pub fn image_fit(&mut self, r: Rect, img: &Image) -> Rect {
        if img.w == 0 || img.h == 0 {
            return Rect::new(r.x, r.y, 0.0, 0.0);
        }
        let s = (r.w / img.w as f64).min(r.h / img.h as f64);
        let (w, h) = (img.w as f64 * s, img.h as f64 * s);
        let out = Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h);
        self.image(out.x, out.y, out.w, out.h, img);
        out
    }
    pub fn push_clip_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.push_op(Op::Clip(Path::rect(x, y, w, h)));
    }
    pub fn push_clip(&mut self, path: Path) {
        self.push_op(Op::Clip(path));
    }
    pub fn pop_clip(&mut self) {
        self.push_op(Op::Unclip);
    }

    /// Copies another canvas into this one, scaled by `scale` then moved by (dx, dy).
    pub fn place(&mut self, other: &Canvas, dx: f64, dy: f64, scale: f64) {
        let f = move |x: f64, y: f64| (dx + x * scale, dy + y * scale);
        let start = self.clip_depth;
        for op in &other.ops {
            let o = match op {
                Op::Fill { path, color, even_odd } => Op::Fill { path: path.map(&f), color: *color, even_odd: *even_odd },
                Op::Stroke { path, stroke } => {
                    let mut s = stroke.clone();
                    s.width *= scale;
                    if let Some(d) = s.dash.as_mut() {
                        d.iter_mut().for_each(|v| *v *= scale);
                    }
                    Op::Stroke { path: path.map(&f), stroke: s }
                }
                Op::Text { x, y, text, style } => {
                    let mut st = style.clone();
                    st.size *= scale;
                    let p = f(*x, *y);
                    Op::Text { x: p.0, y: p.1, text: text.clone(), style: st }
                }
                Op::Image { x, y, w, h, img } => {
                    let p = f(*x, *y);
                    Op::Image { x: p.0, y: p.1, w: w * scale, h: h * scale, img: img.clone() }
                }
                Op::Clip(p) => Op::Clip(p.map(&f)),
                Op::Unclip => Op::Unclip,
            };
            self.push_op(o);
        }
        while self.clip_depth > start {
            self.pop_clip();
        }
    }

    // ---- rendering -----------------------------------------------------------------------------

    /// Rasterizes to an RGBA image at `dpi`. White background unless `transparent`.
    pub fn render(&self, dpi: f64, transparent: bool) -> Result<Image, String> {
        render_canvas(self, dpi, transparent)
    }
    /// Writes an anti-aliased PNG at `dpi` on a white background.
    pub fn to_png(&self, path: &FsPath, dpi: f64) -> Result<(), String> {
        self.to_png_opts(path, dpi, false)
    }
    /// Writes a PNG at `dpi`, with a transparent background if asked.
    pub fn to_png_opts(&self, path: &FsPath, dpi: f64, transparent: bool) -> Result<(), String> {
        let img = self.render(dpi, transparent)?;
        write_png(&img, path, !transparent)
    }
    /// Writes a one-page PDF of this canvas.
    pub fn to_pdf(&self, path: &FsPath, title: &str) -> Result<(), String> {
        let mut p = crate::pdf::Pdf::new(title);
        p.add_page(self.clone());
        p.write(path)
    }
}

// ---- text helpers --------------------------------------------------------------------------------

/// Advance width in mm of `s` at `size` in the given weight. Without a font, an estimate.
pub fn text_width_w(size: f64, s: &str, weight: Weight) -> f64 {
    match fonts() {
        Ok(f) => {
            let face = f.face(weight);
            s.chars().map(|c| glyph(face, weight, c).advance).sum::<f64>() * size
        }
        Err(_) => s.chars().count() as f64 * size * 0.55,
    }
}

/// Shortens `s` with an ellipsis so it fits in `width` mm.
pub fn fit_text(size: f64, s: &str, width: f64, weight: Weight) -> String {
    if text_width_w(size, s, weight) <= width {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        n -= 1;
        let t: String = chars[..n].iter().collect::<String>().trim_end().to_string() + "\u{2026}";
        if text_width_w(size, &t, weight) <= width {
            return t;
        }
    }
    String::new()
}

/// Word-wraps text to lines no wider than `width` mm. Honours explicit newlines. Words longer
/// than the width are cut.
pub fn wrap_text(size: f64, s: &str, width: f64, weight: Weight) -> Vec<String> {
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if text_width_w(size, &cand, weight) <= width || line.is_empty() && text_width_w(size, word, weight) <= width {
                line = cand;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // The word alone may still be too long: cut it.
            let mut w = word.to_string();
            while text_width_w(size, &w, weight) > width && w.chars().count() > 1 {
                let chars: Vec<char> = w.chars().collect();
                let mut k = chars.len() - 1;
                while k > 1 && text_width_w(size, &chars[..k].iter().collect::<String>(), weight) > width {
                    k -= 1;
                }
                out.push(chars[..k].iter().collect());
                w = chars[k..].iter().collect();
            }
            line = w;
        }
        out.push(line);
    }
    out
}

/// Converts a text operation into a filled outline path (mm).
pub(crate) fn text_path(x: f64, y: f64, s: &str, st: &TextStyle) -> Result<Path, String> {
    let f = fonts()?;
    let face = f.face(st.weight);
    let size = st.size;
    let width: f64 = s.chars().map(|c| glyph(face, st.weight, c).advance).sum::<f64>() * size;
    let du = match st.align {
        Align::Left => 0.0,
        Align::Centre => -width / 2.0,
        Align::Right => -width,
    };
    let dv = match st.valign {
        VAlign::Baseline => 0.0,
        VAlign::Middle => face.cap / 2.0 * size,
        VAlign::Top => face.cap * size,
        VAlign::Bottom => -face.desc * size,
    };
    let th = st.rotation.to_radians();
    let (sn, cs) = th.sin_cos();
    let mut out = Path::new();
    let mut pen = 0.0;
    for c in s.chars() {
        let g = glyph(face, st.weight, c);
        let ox = du + pen * size;
        // Glyph units are y up; local v axis is y down.
        let m = |gx: f64, gy: f64| {
            let u = ox + gx * size;
            let v = dv - gy * size;
            (x + u * cs + v * sn, y - u * sn + v * cs)
        };
        out.0.extend(g.path.map(&m).0);
        pen += g.advance;
    }
    Ok(out)
}

// ---- fonts -----------------------------------------------------------------------------------------

pub(crate) struct FontFace {
    face: ttf_parser::Face<'static>,
    upem: f64,
    /// Cap height and descender as fractions of the em.
    cap: f64,
    desc: f64,
}

pub(crate) struct Fonts {
    regular: FontFace,
    bold: Option<FontFace>,
}

impl Fonts {
    fn face(&self, w: Weight) -> &FontFace {
        match (w, &self.bold) {
            (Weight::Bold, Some(b)) => b,
            _ => &self.regular,
        }
    }
}

struct Glyph {
    path: Path,
    advance: f64,
}

static FONTS: OnceLock<Result<Fonts, String>> = OnceLock::new();
static GLYPHS: OnceLock<Mutex<HashMap<(bool, char), Arc<Glyph>>>> = OnceLock::new();

/// Candidate (regular, bold) font files, in order of preference.
const FONT_PATHS: &[(&str, &str)] = &[
    ("/System/Library/Fonts/Helvetica.ttc", "/System/Library/Fonts/Helvetica.ttc"),
    ("/System/Library/Fonts/SFNS.ttf", ""),
    ("/Library/Fonts/Arial.ttf", "/Library/Fonts/Arial Bold.ttf"),
    ("/System/Library/Fonts/Supplemental/Arial.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf"),
    ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
    ("/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf"),
    ("/usr/share/fonts/dejavu/DejaVuSans.ttf", "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf"),
    ("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"),
    ("C:\\Windows\\Fonts\\arial.ttf", "C:\\Windows\\Fonts\\arialbd.ttf"),
];

/// The process-wide font pair, loaded once. Errors when no usable font exists.
pub(crate) fn fonts() -> Result<&'static Fonts, String> {
    FONTS.get_or_init(load_fonts).as_ref().map_err(|e| e.clone())
}

/// Checks that a font is available (text rendering needs one).
pub fn font_available() -> Result<(), String> {
    fonts().map(|_| ())
}

fn split_index(spec: &str) -> (&str, Option<u32>) {
    match spec.rsplit_once('#') {
        Some((p, i)) if i.parse::<u32>().is_ok() => (p, i.parse().ok()),
        _ => (spec, None),
    }
}

fn read_leaked(path: &str) -> Option<&'static [u8]> {
    let data = std::fs::read(path).ok()?;
    Some(Box::leak(data.into_boxed_slice()))
}

/// Opens one face from a file. Without an explicit index, picks the face whose bold flag
/// matches `bold` (and that is not italic), else face 0.
fn open_face(path: &str, index: Option<u32>, bold: bool) -> Option<FontFace> {
    let data = read_leaked(path)?;
    let n = ttf_parser::fonts_in_collection(data).unwrap_or(1);
    let pick = match index {
        Some(i) => i,
        None => {
            let mut chosen = None;
            for i in 0..n {
                if let Ok(f) = ttf_parser::Face::parse(data, i) {
                    if f.is_bold() == bold && !f.is_italic() && !f.is_oblique() {
                        let w = f.weight().to_number();
                        // Prefer plain 400 / 700 weights over light or black variants.
                        let target = if bold { 700 } else { 400 };
                        if chosen.map(|(_, cw): (u32, u16)| (w as i32 - target).abs() < (cw as i32 - target).abs()).unwrap_or(true) {
                            chosen = Some((i, w));
                        }
                    }
                }
            }
            match chosen {
                Some((i, _)) => i,
                None if bold => return None,
                None => 0,
            }
        }
    };
    let face = ttf_parser::Face::parse(data, pick).ok()?;
    let upem = face.units_per_em() as f64;
    let cap = face.capital_height().map(|c| c as f64 / upem).filter(|c| *c > 0.2).unwrap_or(0.72);
    let desc = (-(face.descender() as f64) / upem).clamp(0.05, 0.5);
    face.glyph_index('A')?;
    Some(FontFace { face, upem, cap, desc })
}

fn load_fonts() -> Result<Fonts, String> {
    if let Ok(spec) = std::env::var("VIAFORM_FONT") {
        let (p, i) = split_index(&spec);
        let regular = open_face(p, i.or(Some(0)), false).ok_or_else(|| format!("VIAFORM_FONT: cannot read a TrueType face from {spec}"))?;
        let bold = match std::env::var("VIAFORM_FONT_BOLD") {
            Ok(b) => {
                let (bp, bi) = split_index(&b);
                open_face(bp, bi.or(Some(0)), true)
            }
            Err(_) if i.is_none() => open_face(p, None, true),
            Err(_) => None,
        };
        return Ok(Fonts { regular, bold });
    }
    for (reg, bold) in FONT_PATHS {
        if let Some(regular) = open_face(reg, None, false) {
            let b = if bold.is_empty() { None } else { open_face(bold, None, true) };
            return Ok(Fonts { regular, bold: b });
        }
    }
    Err("no TrueType font found: set VIAFORM_FONT to a .ttf or .ttc file (for example DejaVuSans.ttf)".into())
}

struct Outline {
    path: Path,
    k: f64,
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(x as f64 * self.k, y as f64 * self.k);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(x as f64 * self.k, y as f64 * self.k);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let k = self.k;
        self.path.quad_to(x1 as f64 * k, y1 as f64 * k, x as f64 * k, y as f64 * k);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let k = self.k;
        self.path.cubic_to(x1 as f64 * k, y1 as f64 * k, x2 as f64 * k, y2 as f64 * k, x as f64 * k, y as f64 * k);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// Outline (em units, y up) and advance (em) of one character, cached.
fn glyph(face: &FontFace, w: Weight, c: char) -> Arc<Glyph> {
    let key = (w == Weight::Bold, c);
    let cache = GLYPHS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(g) = cache.lock().map(|m| m.get(&key).cloned()).ok().flatten() {
        return g;
    }
    let f = &face.face;
    let k = 1.0 / face.upem;
    let gid = f.glyph_index(c).or_else(|| if c == '\u{2026}' { None } else { f.glyph_index('?') });
    let g = match gid {
        Some(id) => {
            let mut o = Outline { path: Path::new(), k };
            f.outline_glyph(id, &mut o);
            Glyph { path: o.path, advance: f.glyph_hor_advance(id).unwrap_or(0) as f64 * k }
        }
        None if c == '\u{2026}' => {
            // No ellipsis glyph: draw three dots from the full stop.
            let dot = f.glyph_index('.');
            let mut path = Path::new();
            let mut adv = 0.0;
            if let Some(id) = dot {
                let a = f.glyph_hor_advance(id).unwrap_or(0) as f64 * k;
                for i in 0..3 {
                    let mut o = Outline { path: Path::new(), k };
                    f.outline_glyph(id, &mut o);
                    let off = a * i as f64;
                    path.0.extend(o.path.map(&|x, y| (x + off, y)).0);
                }
                adv = a * 3.0;
            }
            Glyph { path, advance: adv }
        }
        None => Glyph { path: Path::new(), advance: 0.5 },
    };
    let g = Arc::new(g);
    if let Ok(mut m) = cache.lock() {
        m.insert(key, g.clone());
    }
    g
}

// ---- hatching ----------------------------------------------------------------------------------

fn hatch_path(rings: &[Vec<Pt>], angle_deg: f64, spacing: f64) -> Path {
    let mut out = Path::new();
    if spacing <= 0.0 {
        return out;
    }
    // Rotate so the hatch lines become horizontal (constant v).
    let th = angle_deg.to_radians();
    let (s, c) = th.sin_cos();
    // Page direction of the lines (counter-clockwise on the page): (c, -s). Normal: (s, c).
    let to_uv = |p: Pt| (p.0 * c - p.1 * s, p.0 * s + p.1 * c);
    let from_uv = |u: f64, v: f64| (u * c + v * s, -u * s + v * c);
    let edges: Vec<(Pt, Pt)> = rings
        .iter()
        .filter(|r| r.len() >= 3)
        .flat_map(|r| (0..r.len()).map(move |i| (to_uv(r[i]), to_uv(r[(i + 1) % r.len()]))))
        .collect();
    if edges.is_empty() {
        return out;
    }
    let vmin = edges.iter().map(|e| e.0 .1).fold(f64::INFINITY, f64::min);
    let vmax = edges.iter().map(|e| e.0 .1).fold(f64::NEG_INFINITY, f64::max);
    let k0 = (vmin / spacing).ceil() as i64;
    let k1 = (vmax / spacing).floor() as i64;
    let mut xs = Vec::new();
    for k in k0..=k1 {
        let v = k as f64 * spacing;
        xs.clear();
        for &(a, b) in &edges {
            // Half-open rule so shared vertices count once.
            if (a.1 <= v && b.1 > v) || (b.1 <= v && a.1 > v) {
                let t = (v - a.1) / (b.1 - a.1);
                xs.push(a.0 + t * (b.0 - a.0));
            }
        }
        xs.sort_by(|p, q| p.total_cmp(q));
        for pair in xs.chunks(2) {
            if pair.len() == 2 && pair[1] - pair[0] > 1e-6 {
                let p0 = from_uv(pair[0], v);
                let p1 = from_uv(pair[1], v);
                out.move_to(p0.0, p0.1);
                out.line_to(p1.0, p1.1);
            }
        }
    }
    out
}

// ---- raster backend ----------------------------------------------------------------------------

fn sk_path(p: &Path, k: f64) -> Option<tiny_skia::Path> {
    let mut b = tiny_skia::PathBuilder::new();
    let f = |v: f64| (v * k) as f32;
    for s in &p.0 {
        match *s {
            Seg::M(x, y) => b.move_to(f(x), f(y)),
            Seg::L(x, y) => b.line_to(f(x), f(y)),
            Seg::Q(a, c, x, y) => b.quad_to(f(a), f(c), f(x), f(y)),
            Seg::C(a, c, d, e, x, y) => b.cubic_to(f(a), f(c), f(d), f(e), f(x), f(y)),
            Seg::Z => b.close(),
        }
    }
    b.finish()
}

fn sk_paint(c: Rgba) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    let u = c.to_u8();
    p.set_color_rgba8(u[0], u[1], u[2], u[3]);
    p.anti_alias = true;
    p
}

fn render_canvas(cv: &Canvas, dpi: f64, transparent: bool) -> Result<Image, String> {
    let k = dpi / 25.4;
    let (pw, ph) = ((cv.w * k).round().max(1.0) as u32, (cv.h * k).round().max(1.0) as u32);
    let mut pm = tiny_skia::Pixmap::new(pw, ph).ok_or("canvas too large to rasterize")?;
    if !transparent {
        pm.fill(tiny_skia::Color::WHITE);
    }
    let needs_font = cv.ops.iter().any(|o| matches!(o, Op::Text { .. }));
    if needs_font {
        fonts()?;
    }
    let mut clips: Vec<tiny_skia::Mask> = Vec::new();
    let id = tiny_skia::Transform::identity();
    for op in &cv.ops {
        let mask = clips.last();
        match op {
            Op::Fill { path, color, even_odd } => {
                if let Some(p) = sk_path(path, k) {
                    let rule = if *even_odd { tiny_skia::FillRule::EvenOdd } else { tiny_skia::FillRule::Winding };
                    pm.fill_path(&p, &sk_paint(*color), rule, id, mask);
                }
            }
            Op::Text { x, y, text, style } => {
                let path = text_path(*x, *y, text, style)?;
                if let Some(p) = sk_path(&path, k) {
                    pm.fill_path(&p, &sk_paint(style.color), tiny_skia::FillRule::Winding, id, mask);
                }
            }
            Op::Stroke { path, stroke } => {
                if let Some(p) = sk_path(path, k) {
                    let mut s = tiny_skia::Stroke { width: (stroke.width * k) as f32, ..Default::default() };
                    if stroke.round {
                        s.line_cap = tiny_skia::LineCap::Round;
                        s.line_join = tiny_skia::LineJoin::Round;
                    } else {
                        s.line_cap = tiny_skia::LineCap::Butt;
                        s.line_join = tiny_skia::LineJoin::Miter;
                        s.miter_limit = 4.0;
                    }
                    if let Some(d) = &stroke.dash {
                        let mut arr: Vec<f32> = d.iter().map(|v| (v * k) as f32).collect();
                        if arr.len() % 2 == 1 {
                            arr.extend(arr.clone());
                        }
                        s.dash = tiny_skia::StrokeDash::new(arr, 0.0);
                    }
                    // Very thin lines get a slightly lighter colour instead of vanishing.
                    let mut col = stroke.color;
                    if s.width < 0.7 {
                        col.3 *= (s.width / 0.7) as f64;
                        s.width = 0.7;
                    }
                    pm.stroke_path(&p, &sk_paint(col), &s, id, mask);
                }
            }
            Op::Image { x, y, w, h, img } => {
                let src = to_pixmap(img)?;
                let tr = tiny_skia::Transform::from_row(
                    (w * k / img.w as f64) as f32,
                    0.0,
                    0.0,
                    (h * k / img.h as f64) as f32,
                    (x * k) as f32,
                    (y * k) as f32,
                );
                let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                pm.draw_pixmap(0, 0, src.as_ref(), &paint, tr, mask);
            }
            Op::Clip(path) => {
                let mut m = match clips.last() {
                    Some(m) => m.clone(),
                    None => {
                        let mut m = tiny_skia::Mask::new(pw, ph).ok_or("mask")?;
                        m.data_mut().fill(255);
                        m
                    }
                };
                match sk_path(path, k) {
                    Some(p) => m.intersect_path(&p, tiny_skia::FillRule::Winding, true, id),
                    None => m.clear(),
                }
                clips.push(m);
            }
            Op::Unclip => {
                clips.pop();
            }
        }
    }
    let data = pm.take_demultiplied();
    Ok(Image { w: pw, h: ph, rgba: data })
}

fn to_pixmap(img: &Image) -> Result<tiny_skia::Pixmap, String> {
    let mut data = Vec::with_capacity(img.rgba.len());
    for c in img.rgba.chunks_exact(4) {
        let a = c[3] as u32;
        let pm = |v: u8| ((v as u32 * a + 127) / 255) as u8;
        data.extend_from_slice(&[pm(c[0]), pm(c[1]), pm(c[2]), c[3]]);
    }
    let size = tiny_skia::IntSize::from_wh(img.w, img.h).ok_or("empty image")?;
    tiny_skia::Pixmap::from_vec(data, size).ok_or_else(|| "bad image size".to_string())
}

/// Writes an image as PNG; `opaque` drops the alpha channel (smaller files).
pub fn write_png(img: &Image, path: &FsPath, opaque: bool) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.w, img.h);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    // Resolution chunk is left out on purpose; only pixels define the file.
    if opaque {
        enc.set_color(png::ColorType::Rgb);
        let rgb: Vec<u8> = img.rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&rgb).map_err(|e| e.to_string())?;
    } else {
        enc.set_color(png::ColorType::Rgba);
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&img.rgba).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parses() {
        assert_eq!(Rgba::hex("#ff0000").to_u8(), [255, 0, 0, 255]);
        assert_eq!(Rgba::hex("#0f08").to_u8(), [0, 0, 0, 255]);
        assert_eq!(Rgba::hex("#1f6feb80").to_u8()[3], 128);
    }

    #[test]
    fn hatch_square_has_lines() {
        let sq = vec![vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]];
        let p = hatch_path(&sq, 45.0, 1.0);
        let n = p.0.iter().filter(|s| matches!(s, Seg::M(..))).count();
        assert!(n > 10 && n < 20, "{n}");
    }

    #[test]
    fn wrap_and_fit() {
        let l = wrap_text(3.0, "one two three four five six seven", 25.0, Weight::Regular);
        assert!(l.len() >= 2);
        let f = fit_text(3.0, "a very long label that cannot fit", 20.0, Weight::Regular);
        assert!(text_width_w(3.0, &f, Weight::Regular) <= 20.0 + 1e-9);
    }

    #[test]
    fn canvas_png_deterministic() {
        let mut c = Canvas::new(60.0, 40.0);
        c.rect(5.0, 5.0, 50.0, 30.0, Some(Rgba::hex("#1f6feb").tint(0.85)), Some(&Stroke::thin()));
        c.line((5.0, 20.0), (55.0, 20.0), &Stroke::new(0.25, Rgba::BLACK).dash_dot());
        c.circle(30.0, 20.0, 8.0, None, Some(&Stroke::new(0.35, Rgba::hex("#d1242f"))));
        c.hatch(&[vec![(10.0, 8.0), (20.0, 8.0), (20.0, 18.0), (10.0, 18.0)]], 45.0, 1.2, &Stroke::thin());
        c.arrow((40.0, 30.0), (52.0, 26.0), &Stroke::thin());
        c.push_clip_rect(5.0, 5.0, 20.0, 20.0);
        c.circle(5.0, 5.0, 10.0, Some(Rgba::hex("#2da44e").alpha(0.5)), None);
        c.pop_clip();
        let mut img = Image::new(4, 4, [255, 0, 0, 255]);
        img.put(1, 1, [0, 0, 255, 128]);
        c.image(42.0, 6.0, 10.0, 10.0, &img);
        c.text(30.0, 36.0, "Canvas test 0123", &TextStyle::new(3.0).centre());
        let dir = std::env::temp_dir().join("viaform_report_canvas_test");
        let (a, b) = (dir.join("a.png"), dir.join("b.png"));
        c.to_png(&a, 200.0).unwrap();
        c.to_png(&b, 200.0).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    }
}
