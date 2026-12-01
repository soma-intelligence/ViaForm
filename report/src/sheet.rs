//! Engineering drawing sheet helpers on top of `Canvas`: sheet frame with zones and an ISO 7200
//! style title block, dimensions, leaders, balloons, tables, legends, notes and scale bars.
//!
//! Style: thin black lines (0.18 to 0.35 mm), one accent colour, sans font, small capital labels.

use crate::canvas::{fit_text, text_width_w, wrap_text, Align, Canvas, Path, Pt, Rect, Rgba, Stroke, TextStyle, VAlign, Weight};

/// Line widths used across sheets.
pub const THICK: f64 = 0.35;
pub const MEDIUM: f64 = 0.25;
pub const THIN: f64 = 0.18;
pub const HAIR: f64 = 0.1;
/// Margin between the paper edge and the drawing frame.
pub const MARGIN: f64 = 10.0;

/// Paper format. Landscape unless named otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Format {
    A4,
    A4Portrait,
    #[default]
    A3,
    A2,
    /// Width and height in millimetres.
    Custom(f64, f64),
}

impl Format {
    /// (width, height) in millimetres.
    pub fn size(&self) -> (f64, f64) {
        match *self {
            Format::A4 => (297.0, 210.0),
            Format::A4Portrait => (210.0, 297.0),
            Format::A3 => (420.0, 297.0),
            Format::A2 => (594.0, 420.0),
            Format::Custom(w, h) => (w, h),
        }
    }
    /// Short name ("A3").
    pub fn name(&self) -> &'static str {
        match self {
            Format::A4 | Format::A4Portrait => "A4",
            Format::A3 => "A3",
            Format::A2 => "A2",
            Format::Custom(..) => "custom",
        }
    }
}

/// Title block fields (ISO 7200 style).
#[derive(Clone, Debug, PartialEq)]
pub struct TitleBlock {
    pub title: String,
    pub subtitle: String,
    pub drawing_no: String,
    /// Sheet n of N.
    pub sheet: (usize, usize),
    /// For example "1:2".
    pub scale: String,
    pub units: String,
    pub project: String,
    pub revision: String,
    pub date: String,
    pub organisation: String,
    pub part_numbers: Vec<String>,
    pub notes: Vec<String>,
}

impl Default for TitleBlock {
    fn default() -> Self {
        TitleBlock {
            title: String::new(),
            subtitle: String::new(),
            drawing_no: String::new(),
            sheet: (1, 1),
            scale: "1:1".into(),
            units: "mm".into(),
            project: String::new(),
            revision: "A".into(),
            date: String::new(),
            organisation: String::new(),
            part_numbers: Vec::new(),
            notes: Vec::new(),
        }
    }
}

/// Title block size (width, height) without the notes box.
pub const TITLE_BLOCK: (f64, f64) = (180.0, 32.0);
const NOTE_SIZE: f64 = 2.2;

/// The drawing frame of a format (inside the 10 mm margin).
pub fn frame_rect(format: Format) -> Rect {
    let (w, h) = format.size();
    Rect::new(MARGIN, MARGIN, w - 2.0 * MARGIN, h - 2.0 * MARGIN)
}

/// Rectangle of the title block (bottom right of the frame).
pub fn title_block_rect(format: Format) -> Rect {
    let f = frame_rect(format);
    let w = TITLE_BLOCK.0.min(f.w);
    Rect::new(f.right() - w, f.bottom() - TITLE_BLOCK.1, w, TITLE_BLOCK.1)
}

/// Height of the notes box drawn above the title block (0 without notes).
pub fn notes_height(format: Format, tb: &TitleBlock) -> f64 {
    if tb.notes.is_empty() {
        return 0.0;
    }
    let w = title_block_rect(format).w - 4.0;
    let lines: usize = tb.notes.iter().enumerate().map(|(i, n)| wrap_text(NOTE_SIZE, &format!("{}. {n}", i + 1), w, Weight::Regular).len()).sum();
    6.0 + lines as f64 * NOTE_SIZE * 1.35 + 1.5
}

/// Creates a white sheet with frame, zone marks and title block. Returns the canvas and the
/// free drawing area (inside the frame, above the title block and notes, 4 mm padding).
pub fn sheet(format: Format, tb: &TitleBlock, accent: Rgba) -> (Canvas, Rect) {
    let (w, h) = format.size();
    let mut c = Canvas::new(w, h);
    c.rect(0.0, 0.0, w, h, Some(Rgba::WHITE), None);
    let f = frame_rect(format);
    draw_zones(&mut c, f);
    c.rect_r(f, None, Some(&Stroke::new(THICK, Rgba::BLACK)));
    let tbr = title_block_rect(format);
    draw_title_block(&mut c, tbr, tb, accent);
    let nh = notes_height(format, tb);
    if nh > 0.0 {
        draw_notes(&mut c, Rect::new(tbr.x, tbr.y - nh, tbr.w, nh), &tb.notes);
    }
    let free = Rect::new(f.x + 4.0, f.y + 4.0, f.w - 8.0, (tbr.y - nh - 4.0) - (f.y + 4.0));
    (c, free)
}

fn zone_count(len: f64) -> usize {
    2 * ((len / 100.0).round() as usize).max(1)
}

fn draw_zones(c: &mut Canvas, f: Rect) {
    let tick = Stroke::new(THIN, Rgba::grey(0.55));
    let centre = Stroke::new(THICK, Rgba::BLACK);
    let label = TextStyle::new(2.5).centre().middle().color(Rgba::grey(0.55));
    let (nx, ny) = (zone_count(f.w), zone_count(f.h));
    let m = MARGIN / 2.0;
    for i in 0..=nx {
        let x = f.x + f.w * i as f64 / nx as f64;
        let st = if i * 2 == nx { &centre } else { &tick };
        if i > 0 && i < nx {
            c.line((x, f.y), (x, f.y - m), st);
            c.line((x, f.bottom()), (x, f.bottom() + m), st);
        }
        if i < nx {
            let xm = x + f.w / nx as f64 / 2.0;
            let s = format!("{}", i + 1);
            c.text(xm, f.y - m, &s, &label);
            c.text(xm, f.bottom() + m, &s, &label);
        }
    }
    for j in 0..=ny {
        let y = f.y + f.h * j as f64 / ny as f64;
        let st = if j * 2 == ny { &centre } else { &tick };
        if j > 0 && j < ny {
            c.line((f.x, y), (f.x - m, y), st);
            c.line((f.right(), y), (f.right() + m, y), st);
        }
        if j < ny {
            let ym = y + f.h / ny as f64 / 2.0;
            let s = ((b'A' + (j % 26) as u8) as char).to_string();
            c.text(f.x - m, ym, &s, &label);
            c.text(f.right() + m, ym, &s, &label);
        }
    }
}

/// One labelled cell: small grey capital label at the top, value at the bottom.
fn field(c: &mut Canvas, r: Rect, label: &str, value: &str, size: f64, weight: Weight, color: Rgba) {
    let lab = TextStyle::new(1.7).color(Rgba::grey(0.45));
    c.text(r.x + 1.3, r.y + 2.5, &label.to_uppercase(), &lab);
    let v = fit_text(size, value, r.w - 2.6, weight);
    let mut st = TextStyle::new(size).color(color);
    st.weight = weight;
    c.text(r.x + 1.3, r.bottom() - 1.8, &v, &st);
}

fn draw_title_block(c: &mut Canvas, r: Rect, tb: &TitleBlock, accent: Rgba) {
    let thin = Stroke::new(THIN, Rgba::BLACK);
    c.rect_r(r, Some(Rgba::WHITE), Some(&Stroke::new(THICK, Rgba::BLACK)));
    // Accent rule along the top edge.
    c.line((r.x, r.y + 0.3), (r.right(), r.y + 0.3), &Stroke::new(0.6, accent));
    let lw = (r.w * 50.0 / 180.0).round();
    let (x0, x1) = (r.x, r.x + lw);
    let y = r.y;
    // Column split.
    c.line((x1, y), (x1, r.bottom()), &thin);
    // Left column: organisation, project, projection + scale + units.
    c.line((x0, y + 10.0), (x1, y + 10.0), &thin);
    c.line((x0, y + 20.0), (x1, y + 20.0), &thin);
    field(c, Rect::new(x0, y, lw, 10.0), "Organisation", &tb.organisation, 3.0, Weight::Bold, Rgba::BLACK);
    field(c, Rect::new(x0, y + 10.0, lw, 10.0), "Project", &tb.project, 2.8, Weight::Regular, Rgba::BLACK);
    let pw = lw * 0.44;
    let sw = (lw - pw) / 2.0;
    c.line((x0 + pw, y + 20.0), (x0 + pw, r.bottom()), &thin);
    c.line((x0 + pw + sw, y + 20.0), (x0 + pw + sw, r.bottom()), &thin);
    projection_symbol(c, Rect::new(x0, y + 20.0, pw, 12.0));
    field(c, Rect::new(x0 + pw, y + 20.0, sw, 12.0), "Scale", &tb.scale, 3.0, Weight::Regular, Rgba::BLACK);
    field(c, Rect::new(x0 + pw + sw, y + 20.0, sw, 12.0), "Units", &tb.units, 3.0, Weight::Regular, Rgba::BLACK);
    // Right column: title, part numbers, drawing no, revision, date, sheet.
    let rw = r.right() - x1;
    let tr = Rect::new(x1, y, rw, 14.0);
    let lab = TextStyle::new(1.7).color(Rgba::grey(0.45));
    c.text(tr.x + 1.3, tr.y + 2.5, "TITLE", &lab);
    let t = fit_text(4.6, &tb.title, rw - 2.6, Weight::Bold);
    c.text(tr.x + 1.3, tr.y + 8.6, &t, &TextStyle::new(4.6).bold());
    let st = fit_text(2.5, &tb.subtitle, rw - 2.6, Weight::Regular);
    c.text(tr.x + 1.3, tr.y + 12.4, &st, &TextStyle::new(2.5).color(Rgba::grey(0.3)));
    c.line((x1, y + 14.0), (r.right(), y + 14.0), &thin);
    field(c, Rect::new(x1, y + 14.0, rw, 7.5), "Part numbers", &tb.part_numbers.join(", "), 2.4, Weight::Regular, Rgba::BLACK);
    c.line((x1, y + 21.5), (r.right(), y + 21.5), &thin);
    let fr = Rect::new(x1, y + 21.5, rw, r.bottom() - y - 21.5);
    let ws = [0.43, 0.11, 0.25, 0.21];
    let mut x = fr.x;
    let sheet = format!("{} / {}", tb.sheet.0, tb.sheet.1);
    let items = [
        ("Drawing no.", tb.drawing_no.as_str(), Weight::Bold, accent),
        ("Rev", tb.revision.as_str(), Weight::Regular, Rgba::BLACK),
        ("Date", tb.date.as_str(), Weight::Regular, Rgba::BLACK),
        ("Sheet", sheet.as_str(), Weight::Regular, Rgba::BLACK),
    ];
    for (i, (l, v, wt, col)) in items.iter().enumerate() {
        let cw = fr.w * ws[i];
        if i > 0 {
            c.line((x, fr.y), (x, fr.bottom()), &thin);
        }
        field(c, Rect::new(x, fr.y, cw, fr.h), l, v, 2.9, *wt, *col);
        x += cw;
    }
}

fn draw_notes(c: &mut Canvas, r: Rect, notes: &[String]) {
    c.rect_r(r, Some(Rgba::WHITE), Some(&Stroke::new(THICK, Rgba::BLACK)));
    c.text(r.x + 1.3, r.y + 3.2, "NOTES", &TextStyle::new(1.7).color(Rgba::grey(0.45)));
    let mut y = r.y + 6.0 + NOTE_SIZE;
    let st = TextStyle::new(NOTE_SIZE);
    for (i, n) in notes.iter().enumerate() {
        let lines = wrap_text(NOTE_SIZE, &format!("{}. {n}", i + 1), r.w - 4.0, Weight::Regular);
        y += c.text_lines(r.x + 2.0, y, &lines, &st);
    }
}

/// First angle projection symbol (truncated cone side view, end view to its right) centred in r.
pub fn projection_symbol(c: &mut Canvas, r: Rect) {
    let s = (r.h * 0.5).min(r.w / 3.2).max(1.0);
    let (cx, cy) = r.centre();
    let line = Stroke::new(MEDIUM, Rgba::BLACK);
    let centre = Stroke::new(HAIR, Rgba::BLACK).dashed(&[1.6, 0.5, 0.3, 0.5]);
    // Cone: small end (height s/2) on the left, large end (height s) on the right.
    let len = s;
    let gap = s * 0.45;
    let total = len + gap + s;
    let x0 = cx - total / 2.0;
    let x1 = x0 + len;
    c.polyline(&[(x0, cy - s / 4.0), (x1, cy - s / 2.0), (x1, cy + s / 2.0), (x0, cy + s / 4.0)], true, &line);
    let ccx = x1 + gap + s / 2.0;
    c.circle(ccx, cy, s / 2.0, None, Some(&line));
    c.circle(ccx, cy, s / 4.0, None, Some(&line));
    c.line((x0 - 0.8, cy), (ccx + s / 2.0 + 0.8, cy), &centre);
    c.line((ccx, cy - s / 2.0 - 0.8), (ccx, cy + s / 2.0 + 0.8), &centre);
}

// ---- dimensions --------------------------------------------------------------------------------

/// Dimension style.
#[derive(Clone, Debug, PartialEq)]
pub struct DimStyle {
    pub line: f64,
    pub color: Rgba,
    pub text_size: f64,
    /// Arrowhead length (width is a third of it).
    pub arrow: f64,
    /// Gap between the feature and the extension line.
    pub gap: f64,
    /// Extension line overshoot past the dimension line.
    pub overshoot: f64,
}

impl Default for DimStyle {
    fn default() -> Self {
        DimStyle { line: THIN, color: Rgba::BLACK, text_size: 2.5, arrow: 2.5, gap: 1.0, overshoot: 1.5 }
    }
}

impl DimStyle {
    fn stroke(&self) -> Stroke {
        Stroke::new(self.line, self.color)
    }
    fn head(&self, c: &mut Canvas, from: Pt, tip: Pt) {
        c.arrow_head(from, tip, self.arrow, self.arrow / 3.0, self.color);
    }
}

fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}
fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}
fn mul(a: Pt, k: f64) -> Pt {
    (a.0 * k, a.1 * k)
}
fn unit(a: Pt) -> Pt {
    let l = (a.0 * a.0 + a.1 * a.1).sqrt();
    if l < 1e-12 { (1.0, 0.0) } else { (a.0 / l, a.1 / l) }
}

/// Readable text angle (degrees counter-clockwise on the page) for a direction, in (-90, 90].
fn readable_angle(u: Pt) -> f64 {
    let mut th = (-u.1).atan2(u.0).to_degrees();
    if th > 90.0 + 1e-9 {
        th -= 180.0;
    }
    if th <= -90.0 + 1e-9 {
        th += 180.0;
    }
    th
}

/// Text placed along a line through `m`, above it as read.
fn text_along(c: &mut Canvas, m: Pt, u: Pt, text: &str, st: &DimStyle) {
    let th = readable_angle(u);
    let r = th.to_radians();
    let up = (-r.sin(), -r.cos());
    let p = add(m, mul(up, 0.9));
    c.text(p.0, p.1, text, &TextStyle::new(st.text_size).centre().color(st.color).rot(th));
}

/// Linear dimension between feature points a and b, with the dimension line offset by
/// `offset` mm (positive: to the left of a to b, which is above for a left-to-right pair).
/// Text is centred along the dimension line and rotated to read along it.
pub fn dim_linear(c: &mut Canvas, a: Pt, b: Pt, offset: f64, text: &str, st: &DimStyle) {
    let u = unit(sub(b, a));
    let n = (u.1, -u.0);
    let s = if offset >= 0.0 { 1.0 } else { -1.0 };
    let (da, db) = (add(a, mul(n, offset)), add(b, mul(n, offset)));
    let ln = st.stroke();
    if offset.abs() > st.gap {
        c.line(add(a, mul(n, s * st.gap)), add(da, mul(n, s * st.overshoot)), &ln);
        c.line(add(b, mul(n, s * st.gap)), add(db, mul(n, s * st.overshoot)), &ln);
    }
    dim_line(c, da, db, text, st);
}

/// A dimension line between two points with arrowheads and centred text (no extension lines).
pub fn dim_line(c: &mut Canvas, da: Pt, db: Pt, text: &str, st: &DimStyle) {
    let d = sub(db, da);
    let len = (d.0 * d.0 + d.1 * d.1).sqrt();
    let u = unit(d);
    let ln = st.stroke();
    if len >= 2.0 * st.arrow + 1.0 {
        c.line(add(da, mul(u, st.arrow * 0.8)), sub(db, mul(u, st.arrow * 0.8)), &ln);
        st.head(c, db, da);
        st.head(c, da, db);
    } else {
        // Too short: arrows outside, pointing in.
        let ext = st.arrow + 2.5;
        c.line(sub(da, mul(u, ext)), add(db, mul(u, ext)), &ln);
        st.head(c, sub(da, u), da);
        st.head(c, add(db, u), db);
    }
    text_along(c, mul(add(da, db), 0.5), u, text, st);
}

/// Diameter dimension across a circle at `angle_deg` (counter-clockwise on the page), arrows
/// on the circle from inside. Pass the text with its symbol, for example "Ø12".
pub fn dim_diameter(c: &mut Canvas, centre: Pt, r: f64, angle_deg: f64, text: &str, st: &DimStyle) {
    let a = angle_deg.to_radians();
    let u = (a.cos(), -a.sin());
    let p0 = sub(centre, mul(u, r));
    let p1 = add(centre, mul(u, r));
    dim_line(c, p0, p1, text, st);
}

/// Radius dimension: line from the centre to the circle at `angle_deg`, arrow on the circle,
/// then a short leader outside carrying the text (for example "R5").
pub fn dim_radius(c: &mut Canvas, centre: Pt, r: f64, angle_deg: f64, text: &str, st: &DimStyle) {
    let a = angle_deg.to_radians();
    let u = (a.cos(), -a.sin());
    let tip = add(centre, mul(u, r));
    let out = add(tip, mul(u, 4.0));
    let ln = st.stroke();
    c.line(centre, sub(tip, mul(u, st.arrow * 0.8)), &ln);
    st.head(c, centre, tip);
    c.line(tip, out, &ln);
    shoulder_text(c, out, if u.0 >= 0.0 { 1.0 } else { -1.0 }, text, st);
    c.circle(centre.0, centre.1, 0.35, Some(st.color), None);
}

fn shoulder_text(c: &mut Canvas, p: Pt, dir: f64, text: &str, st: &DimStyle) {
    let e = (p.0 + dir * 2.5, p.1);
    c.line(p, e, &st.stroke());
    let ts = TextStyle::new(st.text_size).middle().color(st.color).align(if dir > 0.0 { Align::Left } else { Align::Right });
    c.text(e.0 + dir * 0.8, e.1, text, &ts);
}

/// Leader: arrowhead on `from` (the feature), line to `to`, short horizontal shoulder, text.
pub fn leader(c: &mut Canvas, from: Pt, to: Pt, text: &str, st: &DimStyle) {
    let u = unit(sub(from, to));
    c.line(to, sub(from, mul(u, st.arrow * 0.8)), &st.stroke());
    st.head(c, to, from);
    let dir = if to.0 >= from.0 { 1.0 } else { -1.0 };
    shoulder_text(c, to, dir, text, st);
}

/// Item balloon: circle (4.5 mm, grows for long numbers) with the number, and an optional
/// leader ending in a small dot on the part.
pub fn balloon(c: &mut Canvas, centre: Pt, number: &str, leader_to: Option<Pt>, st: &DimStyle) {
    let size = st.text_size;
    let tw = text_width_w(size, number, Weight::Bold);
    let r = (4.5f64 / 2.0).max(tw / 2.0 + 0.9);
    let ln = st.stroke();
    if let Some(p) = leader_to {
        let u = unit(sub(p, centre));
        c.line(add(centre, mul(u, r)), p, &ln);
        c.circle(p.0, p.1, 0.45, Some(st.color), None);
    }
    c.circle(centre.0, centre.1, r, Some(Rgba::WHITE), Some(&Stroke::new(MEDIUM, st.color)));
    c.text(centre.0, centre.1, number, &TextStyle::new(size).centre().middle().bold().color(st.color));
}

// ---- tables, legends, notes ----------------------------------------------------------------------

/// Row height of a table at a font size.
pub fn table_row_height(size: f64) -> f64 {
    size * 2.1
}

/// Total height of a table with `rows` body rows.
pub fn table_height(rows: usize, size: f64) -> f64 {
    table_row_height(size) * (rows + 1) as f64
}

fn is_numeric(s: &str) -> bool {
    let t = s.trim().trim_end_matches('%').trim();
    !t.is_empty() && t.parse::<f64>().is_ok()
}

/// Draws a table at (x, y) with total `width`. Columns share the width by `col_weights`
/// (missing weights count as 1). Header row is bold on a very light accent tint; cells are
/// truncated with an ellipsis to fit; columns whose cells are all numbers are right-aligned.
/// Returns the height used.
pub fn table(c: &mut Canvas, x: f64, y: f64, width: f64, headers: &[&str], rows: &[Vec<String>], col_weights: &[f64], size: f64, accent: Rgba) -> f64 {
    let n = headers.len().max(rows.iter().map(|r| r.len()).max().unwrap_or(0));
    if n == 0 {
        return 0.0;
    }
    let wsum: f64 = (0..n).map(|i| col_weights.get(i).copied().unwrap_or(1.0).max(0.0)).sum::<f64>().max(1e-9);
    let widths: Vec<f64> = (0..n).map(|i| width * col_weights.get(i).copied().unwrap_or(1.0).max(0.0) / wsum).collect();
    let numeric: Vec<bool> = (0..n)
        .map(|i| {
            let mut any = false;
            let all = rows.iter().all(|r| match r.get(i) {
                Some(s) if !s.trim().is_empty() => {
                    any = true;
                    is_numeric(s)
                }
                _ => true,
            });
            all && any
        })
        .collect();
    let rh = table_row_height(size);
    let total = rh * (rows.len() + 1) as f64;
    let pad = size * 0.5;
    c.rect(x, y, width, rh, Some(accent.tint(0.9)), None);
    for (ri, row) in rows.iter().enumerate() {
        if ri % 2 == 1 {
            c.rect(x, y + rh * (ri + 1) as f64, width, rh, Some(Rgba::grey(0.975)), None);
        }
        let _ = row;
    }
    // Rules.
    let rule = Stroke::new(HAIR, Rgba::grey(0.7));
    for ri in 1..=rows.len() {
        let yy = y + rh * (ri + 1) as f64;
        if ri < rows.len() {
            c.line((x, yy), (x + width, yy), &rule);
        }
    }
    let mut xx = x;
    for (i, w) in widths.iter().enumerate() {
        if i > 0 {
            c.line((xx, y), (xx, y + total), &rule);
        }
        xx += w;
    }
    let strong = Stroke::new(MEDIUM, Rgba::BLACK);
    c.line((x, y), (x + width, y), &strong);
    c.line((x, y + rh), (x + width, y + rh), &Stroke::new(THIN, Rgba::BLACK));
    c.line((x, y + total), (x + width, y + total), &strong);
    // Text.
    let cell = |c: &mut Canvas, i: usize, yrow: f64, s: &str, weight: Weight, col: Rgba| {
        let x0: f64 = x + widths[..i].iter().sum::<f64>();
        let w = widths[i];
        let t = fit_text(size, s, w - 2.0 * pad, weight);
        let mut st = TextStyle::new(size).middle().color(col);
        st.weight = weight;
        if numeric[i] {
            c.text(x0 + w - pad, yrow + rh / 2.0, &t, &st.right());
        } else {
            c.text(x0 + pad, yrow + rh / 2.0, &t, &st);
        }
    };
    for (i, h) in headers.iter().enumerate() {
        cell(c, i, y, h, Weight::Bold, Rgba::BLACK);
    }
    for (ri, row) in rows.iter().enumerate() {
        for (i, s) in row.iter().enumerate().take(n) {
            cell(c, i, y + rh * (ri + 1) as f64, s, Weight::Regular, Rgba::grey(0.1));
        }
    }
    total
}

/// Vertical legend: colour swatch then label per item. Returns (width, height) used.
pub fn legend(c: &mut Canvas, x: f64, y: f64, items: &[(Rgba, String)], size: f64) -> (f64, f64) {
    let pitch = size * 1.6;
    let sw = size * 1.6;
    let mut wmax: f64 = 0.0;
    for (i, (col, label)) in items.iter().enumerate() {
        let yy = y + pitch * i as f64 + pitch / 2.0;
        c.rect(x, yy - size * 0.35, sw, size * 0.7, Some(*col), None);
        c.text(x + sw + size * 0.6, yy, label, &TextStyle::new(size).middle());
        wmax = wmax.max(text_width_w(size, label, Weight::Regular));
    }
    (sw + size * 0.6 + wmax, pitch * items.len() as f64)
}

/// Word-wrapped paragraph (newlines respected). Returns the height used.
pub fn note(c: &mut Canvas, x: f64, y: f64, width: f64, text: &str, size: f64) -> f64 {
    let lines = wrap_text(size, text, width, Weight::Regular);
    c.text_lines(x, y + size * 0.75, &lines, &TextStyle::new(size).color(Rgba::grey(0.1)))
}

/// Scale bar at (x, y): `real_len` model units drawn at `scale` (paper mm per model unit, for
/// example 0.5 for 1:2), in four alternating segments, with labels below.
pub fn scale_bar(c: &mut Canvas, x: f64, y: f64, scale: f64, real_len: f64, units: &str) {
    let len = real_len * scale;
    let h = 1.5;
    let n = 4;
    let seg = len / n as f64;
    let st = Stroke::new(THIN, Rgba::BLACK);
    for i in 0..n {
        let fill = if i % 2 == 0 { Rgba::BLACK } else { Rgba::WHITE };
        c.rect(x + seg * i as f64, y, seg, h, Some(fill), Some(&st));
    }
    let ts = TextStyle::new(2.0).centre();
    for i in [0, n / 2, n] {
        let v = real_len * i as f64 / n as f64;
        c.text(x + seg * i as f64, y + h + 2.8, &trim_num(v), &ts);
    }
    c.text(x + len + 2.0, y + h, units, &TextStyle::new(2.0).valign(VAlign::Middle));
}

fn trim_num(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" { "0".into() } else { s }
}

/// Standard drawing scales (paper per model), largest first.
const SCALES: &[f64] = &[10.0, 5.0, 2.0, 1.0, 0.5, 0.2, 0.1, 0.05, 0.02, 0.01, 0.005, 0.002, 0.001];

/// Largest standard scale (ISO 5455 series 1, 2, 5) not above `fit` (paper mm per model mm).
pub fn standard_scale(fit: f64) -> f64 {
    SCALES.iter().copied().find(|s| *s <= fit * (1.0 + 1e-9)).unwrap_or(*SCALES.last().unwrap_or(&0.001))
}

/// "1:2", "1:1" or "5:1".
pub fn format_scale(s: f64) -> String {
    if s >= 1.0 {
        format!("{}:1", trim_num(s))
    } else {
        format!("1:{}", trim_num(1.0 / s))
    }
}

/// Centre-line cross (dash-dot) for a hole or axis at p, half-size `r` plus 2 mm.
pub fn centre_mark(c: &mut Canvas, p: Pt, r: f64) {
    let st = Stroke::new(HAIR + 0.03, Rgba::BLACK).dashed(&[4.0, 1.0, 0.5, 1.0]);
    let e = r + 2.0;
    c.line((p.0 - e, p.1), (p.0 + e, p.1), &st);
    c.line((p.0, p.1 - e), (p.0, p.1 + e), &st);
}

/// Section cut line with labelled arrows (for example "A") from a to b; arrows show the
/// viewing direction (to the left of a to b).
pub fn section_line(c: &mut Canvas, a: Pt, b: Pt, label: &str, accent: Rgba) {
    let u = unit(sub(b, a));
    let n = (u.1, -u.0);
    c.line(a, b, &Stroke::new(THIN, Rgba::BLACK).dashed(&[6.0, 1.0, 0.6, 1.0]));
    for p in [a, b] {
        let thick_end = if p == a { add(p, mul(u, 5.0)) } else { sub(p, mul(u, 5.0)) };
        c.line(p, thick_end, &Stroke::new(0.7, Rgba::BLACK));
        let tail = add(p, mul(n, -1.0));
        let tip = add(p, mul(n, 6.0));
        c.line(tail, sub(tip, mul(n, 1.5)), &Stroke::new(THIN, Rgba::BLACK));
        c.arrow_head(p, tip, 2.5, 1.0, Rgba::BLACK);
        let lp = add(tip, mul(n, 2.2));
        c.text(lp.0, lp.1, label, &TextStyle::new(3.5).centre().middle().bold().color(accent));
    }
}

/// View caption under a view: bold name and optional scale, for example "SECTION A-A  1:2".
pub fn view_label(c: &mut Canvas, x: f64, y: f64, name: &str, scale: Option<&str>, accent: Rgba) {
    let st = TextStyle::new(3.0).centre().bold().color(accent);
    match scale {
        Some(s) if !s.is_empty() => {
            let w1 = text_width_w(3.0, name, Weight::Bold);
            let w2 = text_width_w(2.4, s, Weight::Regular);
            let total = w1 + 2.0 + w2;
            let x0 = x - total / 2.0;
            c.text(x0, y, name, &TextStyle::new(3.0).bold().color(accent));
            c.text(x0 + w1 + 2.0, y, s, &TextStyle::new(2.4).color(Rgba::grey(0.3)));
        }
        _ => c.text(x, y, name, &st),
    }
}

/// Polygon outline helper used by views: closed path of the points.
pub fn outline(c: &mut Canvas, pts: &[Pt], width: f64) {
    c.stroke_path(Path::poly(pts, true), &Stroke::new(width, Rgba::BLACK));
}

/// Demo sheet used by tests in other modules.
#[cfg(test)]
pub(crate) fn tests_demo() -> Canvas {
    tests::demo_sheet()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Rgba;

    pub(crate) fn demo_sheet() -> Canvas {
        let accent = Rgba::hex("#1f6feb");
        let tb = TitleBlock {
            title: "Bracket assembly".into(),
            subtitle: "General arrangement, orthographic views".into(),
            drawing_no: "VF-0001-GA".into(),
            sheet: (1, 3),
            scale: "1:2".into(),
            project: "Demo project".into(),
            date: "2026-11-27".into(),
            organisation: "ViaForm".into(),
            part_numbers: vec!["VF-101".into(), "VF-102".into(), "VF-103".into()],
            notes: vec!["Break all sharp edges 0.2 mm.".into(), "Tolerances ISO 2768-m unless stated.".into()],
            ..Default::default()
        };
        let (mut c, free) = sheet(Format::A3, &tb, accent);
        // A part outline with a hole, section hatch and dimensions.
        let (x, y) = (free.x + 30.0, free.y + 40.0);
        let outer = vec![(x, y), (x + 80.0, y), (x + 80.0, y + 30.0), (x + 50.0, y + 50.0), (x, y + 50.0)];
        let hole: Vec<Pt> = (0..48).map(|i| {
            let a = i as f64 / 48.0 * std::f64::consts::TAU;
            (x + 20.0 + 8.0 * a.cos(), y + 25.0 + 8.0 * a.sin())
        }).collect();
        c.fill_polygon(&[outer.clone(), hole.clone()], accent.tint(0.93), Some(&Stroke::new(THICK, Rgba::BLACK)));
        c.hatch(&[outer.clone(), hole], 45.0, 2.0, &Stroke::new(HAIR, Rgba::grey(0.3)));
        centre_mark(&mut c, (x + 20.0, y + 25.0), 8.0);
        let ds = DimStyle::default();
        dim_linear(&mut c, (x, y), (x + 80.0, y), 10.0, "80", &ds);
        dim_linear(&mut c, (x, y + 50.0), (x, y), 10.0, "50", &ds);
        dim_linear(&mut c, (x + 80.0, y + 30.0), (x + 80.0, y), -6.0, "30", &ds);
        dim_linear(&mut c, (x + 50.0, y + 50.0), (x + 53.0, y + 50.0), -8.0, "3", &ds);
        dim_diameter(&mut c, (x + 20.0, y + 25.0), 8.0, 30.0, "Ø16", &ds);
        dim_radius(&mut c, (x + 65.0, y + 15.0), 5.0, 45.0, "R5", &ds);
        c.circle(x + 65.0, y + 15.0, 5.0, None, Some(&Stroke::new(THICK, Rgba::BLACK)));
        leader(&mut c, (x + 65.0, y + 40.0), (x + 100.0, y + 60.0), "Chamfer 2x45°", &ds);
        balloon(&mut c, (x + 110.0, y + 10.0), "1", Some((x + 78.0, y + 5.0)), &ds);
        balloon(&mut c, (x + 110.0, y + 25.0), "12", Some((x + 75.0, y + 25.0)), &ds);
        view_label(&mut c, x + 40.0, y + 75.0, "SECTION A-A", Some("1:2"), accent);
        section_line(&mut c, (x - 5.0, y + 25.0), (x + 85.0, y + 25.0), "A", accent);
        scale_bar(&mut c, x, y + 90.0, 0.5, 100.0, "mm");
        // Parts table.
        let rows = vec![
            vec!["1".into(), "VF-101".into(), "Base plate with a rather long description that will not fit".into(), "PETG".into(), "1".into(), "42.5".into()],
            vec!["2".into(), "VF-102".into(), "Bracket".into(), "6061-T6".into(), "2".into(), "18.2".into()],
            vec!["3".into(), "VF-103".into(), "M4 x 12 socket head screw".into(), "A2-70".into(), "8".into(), "1.1".into()],
        ];
        let tx = free.right() - 170.0;
        let h = table(&mut c, tx, free.y, 170.0, &["Item", "Part no.", "Description", "Material", "Qty", "Mass g"], &rows, &[0.6, 1.2, 3.0, 1.2, 0.6, 0.9], 2.5, accent);
        legend(&mut c, tx, free.y + h + 6.0, &[(accent, "Section face".into()), (Rgba::hex("#d1242f"), "Interference".into())], 2.5);
        note(&mut c, tx, free.y + h + 20.0, 80.0, "All dimensions in millimetres. Generated automatically from the CAD model; check against the model before manufacture.", 2.3);
        c
    }

    #[test]
    fn sheet_png_pdf_deterministic() {
        let c = demo_sheet();
        let dir = std::env::temp_dir().join("viaform_report_sheet_test");
        let png = dir.join("sheet.png");
        c.to_png(&png, 100.0).unwrap();
        assert!(png.exists());
        let p1 = dir.join("a.pdf");
        let p2 = dir.join("b.pdf");
        c.to_pdf(&p1, "Sheet").unwrap();
        demo_sheet().to_pdf(&p2, "Sheet").unwrap();
        let (a, b) = (std::fs::read(&p1).unwrap(), std::fs::read(&p2).unwrap());
        assert!(a.starts_with(b"%PDF"));
        assert_eq!(a, b);
    }

    #[test]
    fn scales() {
        assert_eq!(standard_scale(0.7), 0.5);
        assert_eq!(format_scale(0.5), "1:2");
        assert_eq!(format_scale(2.0), "2:1");
        assert_eq!(standard_scale(1.0), 1.0);
    }

    #[test]
    #[ignore]
    fn write_demo() {
        let out = std::env::var("VIAFORM_DEMO_OUT").unwrap_or_else(|_| std::env::temp_dir().join("sheet_demo").display().to_string());
        let c = demo_sheet();
        c.to_png(std::path::Path::new(&format!("{out}.png")), 150.0).unwrap();
        c.to_pdf(std::path::Path::new(&format!("{out}.pdf")), "Sheet demo").unwrap();
    }
}
