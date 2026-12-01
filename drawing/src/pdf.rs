//! A small deterministic PDF writer (ISO 32000-1 subset): one page per sheet, strokes and fills of
//! lines and cubic Béziers, and Helvetica in WinAnsi (a standard 14 font, nothing embedded). The
//! same scenes give the same bytes: no dates, no `/ID`, objects in a fixed order, numbers with at
//! most three decimals. Paper millimetres become points only here.

use std::fmt::Write as _;

use crate::error::{DrawError, Result};
use crate::font::{text_width, winansi};
use crate::scene::{CAP_OF_EM, Item, Scene, Seg, Style};

const PT: f64 = 72.0 / 25.4;

/// A number with at most three decimals, trailing zeros trimmed.
pub fn num(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    let r = if r == 0.0 { 0.0 } else { r };
    let mut s = format!("{r:.3}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

fn pt(v: f64) -> String {
    num(v * PT)
}

/// The cubic Béziers of a counter-clockwise arc, each at most 90 degrees.
pub fn arc_cubics(c: [f64; 2], r: f64, a0: f64, a1: f64) -> Vec<[[f64; 2]; 4]> {
    let sweep = a1 - a0;
    let n = ((sweep.abs() / 90.0).ceil() as usize).max(1);
    let step = (sweep / n as f64).to_radians();
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    (0..n)
        .map(|i| {
            let t0 = a0.to_radians() + step * i as f64;
            let t1 = t0 + step;
            let (s0, c0) = t0.sin_cos();
            let (s1, c1) = t1.sin_cos();
            let p0 = [c[0] + r * c0, c[1] + r * s0];
            let p3 = [c[0] + r * c1, c[1] + r * s1];
            [p0, [p0[0] - k * r * s0, p0[1] + k * r * c0], [p3[0] + k * r * s1, p3[1] - k * r * c1], p3]
        })
        .collect()
}

/// `text` as a PDF string in WinAnsi; a character outside it is an error naming it.
fn pdf_string(text: &str) -> Result<String> {
    let mut s = String::from("(");
    for ch in text.chars() {
        let b = winansi(ch).ok_or_else(|| {
            DrawError::format(format!("the PDF cannot hold the character \"{ch}\" (U+{:04X}) of \"{text}\": use Latin letters", ch as u32))
        })?;
        match b {
            b'(' | b')' | b'\\' => {
                s.push('\\');
                s.push(b as char);
            }
            32..=126 => s.push(b as char),
            _ => {
                let _ = write!(s, "\\{b:03o}");
            }
        }
    }
    s.push(')');
    Ok(s)
}

#[derive(Default)]
struct Pen {
    width: Option<String>,
    dash: Option<String>,
    stroke: Option<[u8; 3]>,
    fill: Option<[u8; 3]>,
}

fn rgb(c: [u8; 3]) -> String {
    format!("{} {} {}", num(c[0] as f64 / 255.0), num(c[1] as f64 / 255.0), num(c[2] as f64 / 255.0))
}

impl Pen {
    fn stroke_style(&mut self, out: &mut String, st: &Style) {
        let w = pt(st.width_mm);
        if self.width.as_deref() != Some(w.as_str()) {
            let _ = writeln!(out, "{w} w");
            self.width = Some(w);
        }
        let dash = format!("[{}] 0 d", st.dash_mm.iter().map(|d| pt(*d)).collect::<Vec<_>>().join(" "));
        if self.dash.as_deref() != Some(dash.as_str()) {
            let _ = writeln!(out, "{dash}");
            self.dash = Some(dash);
        }
        if self.stroke != Some(st.color) {
            let _ = writeln!(out, "{} RG", rgb(st.color));
            self.stroke = Some(st.color);
        }
    }
    fn fill_color(&mut self, out: &mut String, c: [u8; 3]) {
        if self.fill != Some(c) {
            let _ = writeln!(out, "{} rg", rgb(c));
            self.fill = Some(c);
        }
    }
}

fn p2(p: [f64; 2]) -> String {
    format!("{} {}", pt(p[0]), pt(p[1]))
}

/// One page's content stream.
fn content(scene: &Scene) -> Result<String> {
    let mut out = String::from("1 J 1 j\n");
    let mut pen = Pen::default();
    for item in &scene.items {
        match item {
            Item::Path { layer, segs, closed, .. } => {
                pen.stroke_style(&mut out, &layer.style());
                let mut last: Option<[f64; 2]> = None;
                for s in segs {
                    let start = s.start();
                    let joined = last.is_some_and(|l| (l[0] - start[0]).abs() < 1e-9 && (l[1] - start[1]).abs() < 1e-9);
                    if !joined {
                        let _ = writeln!(out, "{} m", p2(start));
                    }
                    match *s {
                        Seg::Line(_, b) => {
                            let _ = writeln!(out, "{} l", p2(b));
                        }
                        Seg::Arc { c, r, a0, a1 } => {
                            for [_, b, cc, d] in arc_cubics(c, r, a0, a1) {
                                let _ = writeln!(out, "{} {} {} c", p2(b), p2(cc), p2(d));
                            }
                        }
                        Seg::Cubic(_, b, c, d) => {
                            let _ = writeln!(out, "{} {} {} c", p2(b), p2(c), p2(d));
                        }
                    }
                    last = Some(s.end());
                }
                out.push_str(if *closed { "s\n" } else { "S\n" });
            }
            Item::Fill { layer, rings, .. } => {
                pen.fill_color(&mut out, layer.style().color);
                for ring in rings.iter().filter(|r| r.len() >= 3) {
                    let _ = writeln!(out, "{} m", p2(ring[0]));
                    for q in &ring[1..] {
                        let _ = writeln!(out, "{} l", p2(*q));
                    }
                    out.push_str("h\n");
                }
                out.push_str("f*\n");
            }
            Item::Text { layer, at, height, angle_deg, anchor, text, .. } => {
                let s = pdf_string(text)?;
                pen.fill_color(&mut out, layer.style().color);
                let (fx, fy) = anchor.fractions();
                let (dx, dy) = (-fx * text_width(text, *height), -fy * height * CAP_OF_EM);
                let (sn, cs) = angle_deg.to_radians().sin_cos();
                let o = [at[0] + dx * cs - dy * sn, at[1] + dx * sn + dy * cs];
                let _ = writeln!(out, "BT /F1 {} Tf {} {} {} {} {} Tm {s} Tj ET", pt(*height), num(cs), num(sn), num(-sn), num(cs), p2(o));
            }
        }
    }
    Ok(out)
}

/// A raster image placed on a page under the sheet's strokes: 8-bit RGB rows top to bottom,
/// fitted into `rect_mm` (`[x, y, width, height]` in paper millimetres, `x, y` its lower left).
#[derive(Clone, Debug, PartialEq)]
pub struct PdfImage {
    pub rgb: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub rect_mm: [f64; 4],
}

/// The PDF of `scenes`, one page each (named by the sheet, unused in the file so the bytes stay
/// the same when a sheet is renamed).
pub fn write_pdf(scenes: &[(String, Scene)]) -> Result<Vec<u8>> {
    let pages: Vec<(&Scene, &[PdfImage])> = scenes.iter().map(|(_, s)| (s, &[][..])).collect();
    write(&pages)
}

/// The PDF of `pages`, each a scene with raster images drawn under it. Image objects come after
/// every page and content object, so pages without images write exactly what [`write_pdf`] did
/// before images existed.
pub fn write_pdf_pages(pages: &[(String, Scene, Vec<PdfImage>)]) -> Result<Vec<u8>> {
    let pages: Vec<(&Scene, &[PdfImage])> = pages.iter().map(|(_, s, i)| (s, i.as_slice())).collect();
    write(&pages)
}

fn write(pages: &[(&Scene, &[PdfImage])]) -> Result<Vec<u8>> {
    if pages.is_empty() {
        return Err(DrawError::params("no sheet to export"));
    }
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let n = pages.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    let mut images: Vec<Vec<u8>> = Vec::new();
    for (i, (scene, imgs)) in pages.iter().enumerate() {
        let [w, h] = scene.size_mm;
        let mut xobjects = String::new();
        let mut draw = String::new();
        for (k, img) in imgs.iter().enumerate() {
            if img.width == 0 || img.height == 0 || img.rgb.len() != img.width as usize * img.height as usize * 3 {
                return Err(DrawError::params(format!("image {} of page {} is not {} x {} RGB", k + 1, i + 1, img.width, img.height)));
            }
            let id = 4 + 2 * n + images.len();
            let _ = write!(xobjects, " /Im{} {id} 0 R", k + 1);
            let [x, y, iw, ih] = img.rect_mm;
            let _ = writeln!(draw, "q {} 0 0 {} {} {} cm /Im{} Do Q", pt(iw), pt(ih), pt(x), pt(y), k + 1);
            let z = miniz_oxide::deflate::compress_to_vec_zlib(&img.rgb, 6);
            let mut obj = format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length {} /Filter /FlateDecode >>\nstream\n",
                img.width,
                img.height,
                z.len()
            )
            .into_bytes();
            obj.extend_from_slice(&z);
            obj.extend_from_slice(b"\nendstream");
            images.push(obj);
        }
        let resources = if xobjects.is_empty() {
            "<< /Font << /F1 3 0 R >> >>".to_string()
        } else {
            format!("<< /Font << /F1 3 0 R >> /XObject <<{xobjects} >> >>")
        };
        objects.push(
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources {resources} /Contents {} 0 R >>", pt(w), pt(h), 5 + 2 * i)
                .into_bytes(),
        );
        let raw = draw + &content(scene)?;
        let z = miniz_oxide::deflate::compress_to_vec_zlib(raw.as_bytes(), 6);
        let mut obj = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", z.len()).into_bytes();
        obj.extend_from_slice(&z);
        obj.extend_from_slice(b"\nendstream");
        objects.push(obj);
    }
    objects.extend(images);
    let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let mut x = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for o in &offsets {
        let _ = write!(x, "{o:010} 00000 n \n");
    }
    let _ = write!(x, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.extend_from_slice(x.as_bytes());
    Ok(out)
}
