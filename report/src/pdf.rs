//! A minimal PDF 1.7 writer for `Canvas` pages.
//!
//! Every page keeps the canvas size (1 mm = 72 / 25.4 pt). Content streams are Flate
//! compressed and drawn in millimetres through a y-down page matrix. Text is written as filled
//! glyph outlines (no fonts embedded). Images become RGB XObjects with a soft mask when they
//! carry alpha, stored once even when drawn many times. No dates or random ids are written, so
//! the same pages give a byte-identical file.

use crate::canvas::{text_path, Canvas, Op, Path, Rgba, Seg, Stroke};
use crate::image::Image;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path as FsPath;
use std::sync::Arc;

/// A PDF document under construction.
#[derive(Clone, Debug, Default)]
pub struct Pdf {
    pages: Vec<Canvas>,
    /// Bookmark title per page (empty means no bookmark).
    page_titles: Vec<String>,
    title: String,
}

impl Pdf {
    /// New empty document; `title` goes in the document info.
    pub fn new(title: &str) -> Pdf {
        Pdf { pages: Vec::new(), page_titles: Vec::new(), title: title.to_string() }
    }
    /// Appends a page without a bookmark.
    pub fn add_page(&mut self, page: Canvas) {
        self.add_page_titled(page, "");
    }
    /// Appends a page with a bookmark (outline entry) titled `title`.
    pub fn add_page_titled(&mut self, page: Canvas, title: &str) {
        self.pages.push(page);
        self.page_titles.push(title.to_string());
    }
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }
    /// Writes the document to a file (parent folders are created).
    pub fn write(&self, path: &FsPath) -> Result<(), String> {
        let bytes = self.to_bytes()?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    }
    /// Serializes the document.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        // 1. Content streams, image table and per-page alpha states.
        let mut images: Vec<Arc<Image>> = Vec::new();
        let mut image_hash: Vec<u64> = Vec::new();
        let mut contents = Vec::new();
        let mut page_alphas: Vec<BTreeMap<u32, ()>> = Vec::new();
        let mut page_images: Vec<BTreeMap<usize, ()>> = Vec::new();
        for page in &self.pages {
            let mut alphas = BTreeMap::new();
            let mut used = BTreeMap::new();
            let content = page_content(page, &mut images, &mut image_hash, &mut alphas, &mut used)?;
            contents.push(deflate(content.as_bytes()));
            page_alphas.push(alphas);
            page_images.push(used);
        }

        // 2. Object numbering.
        let has_outline = self.page_titles.iter().any(|t| !t.is_empty());
        let mut next = 5u32; // 1 catalog, 2 pages, 3 info, 4 outlines
        let mut img_ids = Vec::new(); // (image id, smask id or 0)
        for img in &images {
            let id = next;
            next += 1;
            let sm = if has_alpha(img) {
                next += 1;
                next - 1
            } else {
                0
            };
            img_ids.push((id, sm));
        }
        let mut page_ids = Vec::new(); // (page id, content id)
        for _ in &self.pages {
            page_ids.push((next, next + 1));
            next += 2;
        }
        let outline_items: Vec<(usize, &String)> =
            self.page_titles.iter().enumerate().filter(|(_, t)| !t.is_empty()).collect();
        let first_item = next;
        next += outline_items.len() as u32;
        let count = next;

        // 3. Objects.
        let mut objs: Vec<Vec<u8>> = vec![Vec::new(); count as usize];
        let mut cat = String::from("<< /Type /Catalog /Pages 2 0 R");
        if has_outline {
            cat.push_str(" /Outlines 4 0 R /PageMode /UseOutlines");
        }
        cat.push_str(" >>");
        objs[1] = cat.into_bytes();
        let kids: Vec<String> = page_ids.iter().map(|(p, _)| format!("{p} 0 R")).collect();
        objs[2] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), self.pages.len()).into_bytes();
        objs[3] = format!("<< /Title {} /Producer {} >>", pdf_string(&self.title), pdf_string("viaform-report")).into_bytes();
        objs[4] = if has_outline {
            format!(
                "<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {} >>",
                first_item,
                first_item + outline_items.len() as u32 - 1,
                outline_items.len()
            )
            .into_bytes()
        } else {
            b"<< /Type /Outlines /Count 0 >>".to_vec()
        };
        for (i, img) in images.iter().enumerate() {
            let (id, sm) = img_ids[i];
            let rgb: Vec<u8> = img.rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
            let data = deflate(&rgb);
            let smask = if sm > 0 { format!(" /SMask {sm} 0 R") } else { String::new() };
            objs[id as usize] = stream(
                &format!(
                    "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Interpolate true /Filter /FlateDecode{} /Length {} >>",
                    img.w,
                    img.h,
                    smask,
                    data.len()
                ),
                &data,
            );
            if sm > 0 {
                let a: Vec<u8> = img.rgba.chunks_exact(4).map(|c| c[3]).collect();
                let data = deflate(&a);
                objs[sm as usize] = stream(
                    &format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Interpolate true /Filter /FlateDecode /Length {} >>",
                        img.w,
                        img.h,
                        data.len()
                    ),
                    &data,
                );
            }
        }
        for (pi, page) in self.pages.iter().enumerate() {
            let (pid, cid) = page_ids[pi];
            let (w, h) = (pt(page.w), pt(page.h));
            let mut res = String::from("<<");
            if !page_alphas[pi].is_empty() {
                res.push_str(" /ExtGState <<");
                for a in page_alphas[pi].keys() {
                    let v = *a as f64 / 1000.0;
                    let _ = write!(res, " /GA{a} << /CA {} /ca {} >>", num(v), num(v));
                }
                res.push_str(" >>");
            }
            if !page_images[pi].is_empty() {
                res.push_str(" /XObject <<");
                for i in page_images[pi].keys() {
                    let _ = write!(res, " /Im{i} {} 0 R", img_ids[*i].0);
                }
                res.push_str(" >>");
            }
            res.push_str(" >>");
            objs[pid as usize] = format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources {} /Contents {} 0 R >>",
                num(w),
                num(h),
                res,
                cid
            )
            .into_bytes();
            objs[cid as usize] = stream(&format!("<< /Filter /FlateDecode /Length {} >>", contents[pi].len()), &contents[pi]);
        }
        for (k, (pi, title)) in outline_items.iter().enumerate() {
            let id = first_item + k as u32;
            let mut s = format!("<< /Title {} /Parent 4 0 R /Dest [{} 0 R /Fit]", pdf_string(title), page_ids[*pi].0);
            if k > 0 {
                let _ = write!(s, " /Prev {} 0 R", id - 1);
            }
            if k + 1 < outline_items.len() {
                let _ = write!(s, " /Next {} 0 R", id + 1);
            }
            s.push_str(" >>");
            objs[id as usize] = s.into_bytes();
        }

        // 4. File.
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");
        let mut offsets = vec![0usize; count as usize];
        for id in 1..count as usize {
            offsets[id] = out.len();
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(&objs[id]);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut x = format!("xref\n0 {count}\n0000000000 65535 f \n");
        for off in offsets.iter().skip(1) {
            let _ = write!(x, "{off:010} 00000 n \n");
        }
        let _ = write!(x, "trailer\n<< /Size {count} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n");
        out.extend_from_slice(x.as_bytes());
        Ok(out)
    }
}

fn pt(mm: f64) -> f64 {
    mm * 72.0 / 25.4
}

/// Fixed-point number with up to 4 decimals, no trailing zeros, never "-0".
fn num(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let mut s = format!("{v:.4}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(dict.len() + data.len() + 32);
    v.extend_from_slice(dict.as_bytes());
    v.extend_from_slice(b"\nstream\n");
    v.extend_from_slice(data);
    v.extend_from_slice(b"\nendstream");
    v
}

/// PDF text string as UTF-16BE hex with a byte order mark.
fn pdf_string(s: &str) -> String {
    let mut o = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(o, "{u:04X}");
    }
    o.push('>');
    o
}

fn has_alpha(img: &Image) -> bool {
    img.rgba.chunks_exact(4).any(|c| c[3] != 255)
}

fn hash_image(img: &Image) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    };
    for b in img.w.to_le_bytes().iter().chain(img.h.to_le_bytes().iter()) {
        eat(*b);
    }
    for b in &img.rgba {
        eat(*b);
    }
    h
}

fn write_path(o: &mut String, p: &Path) {
    let mut cur = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    for s in &p.0 {
        match *s {
            Seg::M(x, y) => {
                let _ = write!(o, "{} {} m ", num(x), num(y));
                cur = (x, y);
                start = cur;
            }
            Seg::L(x, y) => {
                let _ = write!(o, "{} {} l ", num(x), num(y));
                cur = (x, y);
            }
            Seg::Q(qx, qy, x, y) => {
                let c1 = (cur.0 + 2.0 / 3.0 * (qx - cur.0), cur.1 + 2.0 / 3.0 * (qy - cur.1));
                let c2 = (x + 2.0 / 3.0 * (qx - x), y + 2.0 / 3.0 * (qy - y));
                let _ = write!(o, "{} {} {} {} {} {} c ", num(c1.0), num(c1.1), num(c2.0), num(c2.1), num(x), num(y));
                cur = (x, y);
            }
            Seg::C(a, b, c, d, x, y) => {
                let _ = write!(o, "{} {} {} {} {} {} c ", num(a), num(b), num(c), num(d), num(x), num(y));
                cur = (x, y);
            }
            Seg::Z => {
                o.push_str("h ");
                cur = start;
            }
        }
    }
}

fn alpha_key(a: f64) -> u32 {
    (a.clamp(0.0, 1.0) * 1000.0).round() as u32
}

/// Opens an alpha group if needed; returns true when a `Q` must close it.
fn begin_alpha(o: &mut String, a: f64, alphas: &mut BTreeMap<u32, ()>) -> bool {
    let k = alpha_key(a);
    if k >= 1000 {
        return false;
    }
    alphas.insert(k, ());
    let _ = write!(o, "q /GA{k} gs ");
    true
}

fn rgb(c: Rgba) -> String {
    format!("{} {} {}", num(c.0.clamp(0.0, 1.0)), num(c.1.clamp(0.0, 1.0)), num(c.2.clamp(0.0, 1.0)))
}

fn write_stroke_state(o: &mut String, s: &Stroke) {
    let _ = write!(o, "{} RG {} w ", rgb(s.color), num(s.width));
    if s.round {
        o.push_str("1 J 1 j ");
    } else {
        o.push_str("0 J 0 j 4 M ");
    }
    match &s.dash {
        Some(d) if !d.is_empty() => {
            let parts: Vec<String> = d.iter().map(|v| num(*v)).collect();
            let _ = write!(o, "[{}] 0 d ", parts.join(" "));
        }
        _ => o.push_str("[] 0 d "),
    }
}

fn page_content(
    page: &Canvas,
    images: &mut Vec<Arc<Image>>,
    hashes: &mut Vec<u64>,
    alphas: &mut BTreeMap<u32, ()>,
    used: &mut BTreeMap<usize, ()>,
) -> Result<String, String> {
    let mut o = String::new();
    let k = 72.0 / 25.4;
    // Millimetres, origin top-left, y down.
    let _ = writeln!(o, "{:.6} 0 0 {:.6} 0 {:.6} cm", k, -k, pt(page.h));
    let mut depth = 0usize;
    for op in page.ops() {
        match op {
            Op::Fill { path, color, even_odd } => {
                let close = begin_alpha(&mut o, color.3, alphas);
                let _ = write!(o, "{} rg ", rgb(*color));
                write_path(&mut o, path);
                o.push_str(if *even_odd { "f*" } else { "f" });
                if close {
                    o.push_str(" Q");
                }
                o.push('\n');
            }
            Op::Stroke { path, stroke } => {
                let close = begin_alpha(&mut o, stroke.color.3, alphas);
                write_stroke_state(&mut o, stroke);
                write_path(&mut o, path);
                o.push('S');
                if close {
                    o.push_str(" Q");
                }
                o.push('\n');
            }
            Op::Text { x, y, text, style } => {
                let path = text_path(*x, *y, text, style)?;
                if path.is_empty() {
                    continue;
                }
                let close = begin_alpha(&mut o, style.color.3, alphas);
                let _ = write!(o, "{} rg ", rgb(style.color));
                write_path(&mut o, &path);
                o.push('f');
                if close {
                    o.push_str(" Q");
                }
                o.push('\n');
            }
            Op::Image { x, y, w, h, img } => {
                let hsh = hash_image(img);
                let idx = match (0..images.len()).find(|&i| {
                    Arc::ptr_eq(&images[i], img)
                        || (hashes[i] == hsh && images[i].w == img.w && images[i].h == img.h && images[i].rgba == img.rgba)
                }) {
                    Some(i) => i,
                    None => {
                        images.push(img.clone());
                        hashes.push(hsh);
                        images.len() - 1
                    }
                };
                used.insert(idx, ());
                let _ = writeln!(o, "q {} 0 0 {} {} {} cm /Im{} Do Q", num(*w), num(-h), num(*x), num(y + h), idx);
            }
            Op::Clip(path) => {
                o.push_str("q ");
                write_path(&mut o, path);
                o.push_str("W n\n");
                depth += 1;
            }
            Op::Unclip => {
                if depth > 0 {
                    o.push_str("Q\n");
                    depth -= 1;
                }
            }
        }
    }
    for _ in 0..depth {
        o.push_str("Q\n");
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Stroke, TextStyle};

    #[test]
    fn num_format() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(-0.00001), "0");
        assert_eq!(num(2.50), "2.5");
    }

    #[test]
    fn pdf_two_pages_deterministic() {
        let mut img = Image::new(8, 8, [30, 111, 235, 255]);
        img.put(2, 2, [0, 0, 0, 0]);
        let mut a = Canvas::new(210.0, 297.0);
        a.rect(10.0, 10.0, 190.0, 277.0, None, Some(&Stroke::new(0.35, Rgba::BLACK)));
        a.text(105.0, 30.0, "Page one", &TextStyle::new(6.0).centre().bold());
        a.image(20.0, 50.0, 40.0, 40.0, &img);
        a.image(70.0, 50.0, 40.0, 40.0, &img);
        a.push_clip_rect(20.0, 100.0, 30.0, 30.0);
        a.circle(20.0, 100.0, 20.0, Some(Rgba::hex("#d1242f").alpha(0.4)), None);
        a.pop_clip();
        let mut b = Canvas::new(297.0, 210.0);
        b.line((10.0, 10.0), (100.0, 100.0), &Stroke::thin().dashed(&[2.0, 1.0]));
        let mut p = Pdf::new("Test document");
        p.add_page_titled(a, "One");
        p.add_page_titled(b, "Two");
        let x = p.to_bytes().unwrap();
        let y = p.to_bytes().unwrap();
        assert!(x.starts_with(b"%PDF-1.7"));
        assert_eq!(x, y);
        // The image is stored once.
        let s = String::from_utf8_lossy(&x);
        assert_eq!(s.matches("/Subtype /Image /Width 8").count(), 2); // RGB + soft mask
        let dir = std::env::temp_dir().join("viaform_report_pdf_test");
        p.write(&dir.join("two.pdf")).unwrap();
        assert!(dir.join("two.pdf").exists());
    }
}
