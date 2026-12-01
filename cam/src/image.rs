//! Previews: the simulated heightmap as a shaded PNG and the toolpaths as SVG.

use crate::geom::{Loop, P2};
use crate::path::{MoveKind, Program};
use crate::sim::HeightMap;
use std::fmt::Write;

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (n, e) in t.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *e = c;
    }
    t
}

fn crc32(table: &[u32; 256], data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

fn chunk(out: &mut Vec<u8>, table: &[u32; 256], kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(table, &body).to_be_bytes());
}

/// Encodes an RGB image (rows top to bottom) as PNG, with stored (uncompressed) deflate blocks.
pub fn png_rgb(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    assert_eq!(rgb.len(), width * height * 3, "rgb buffer size");
    let table = crc_table();
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in rgb.chunks_exact(width * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (k, b) in blocks.iter().enumerate() {
        z.push(u8::from(k + 1 == blocks.len()));
        let len = b.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, &table, b"IHDR", &ihdr);
    chunk(&mut out, &table, b"IDAT", &z);
    chunk(&mut out, &table, b"IEND", &[]);
    out
}

/// Shaded top view of the heightmap (light from the top left, colour by height), +Y up.
pub fn heightmap_png(hm: &HeightMap) -> Vec<u8> {
    let (lo, hi) = hm.range();
    let span = (hi - lo).max(1e-9);
    let (w, h) = (hm.nx, hm.ny);
    let mut rgb = vec![0u8; w * h * 3];
    let light = {
        let (x, y, z) = (-0.5f64, 0.6f64, 1.0f64);
        let l = (x * x + y * y + z * z).sqrt();
        (x / l, y / l, z / l)
    };
    for j in 0..h {
        for i in 0..w {
            let z = hm.at(i, j);
            let zx = hm.at((i + 1).min(w - 1), j) - hm.at(i.saturating_sub(1), j);
            let zy = hm.at(i, (j + 1).min(h - 1)) - hm.at(i, j.saturating_sub(1));
            let (nx, ny, nz) = (-zx / (2.0 * hm.cell), -zy / (2.0 * hm.cell), 1.0);
            let nl = (nx * nx + ny * ny + nz * nz).sqrt();
            let shade = ((nx * light.0 + ny * light.1 + nz * light.2) / nl).max(0.0);
            let t = (z - lo) / span;
            let base = [0.35 + 0.55 * t, 0.42 + 0.48 * t, 0.55 + 0.35 * t];
            let row = h - 1 - j;
            for (c, b) in base.iter().enumerate() {
                rgb[(row * w + i) * 3 + c] =
                    ((b * (0.25 + 0.75 * shade)).clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    }
    png_rgb(w, h, &rgb)
}

/// Top view of the program as SVG: feeds in blue, rapids dashed red, profiles in grey.
pub fn toolpath_svg(program: &Program, profiles: &[Loop], width_px: f64) -> String {
    let mut lo = P2::new(f64::INFINITY, f64::INFINITY);
    let mut hi = P2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut grow = |p: P2| {
        lo = P2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = P2::new(hi.x.max(p.x), hi.y.max(p.y));
    };
    for tp in &program.toolpaths {
        for m in &tp.moves {
            grow(m.to.xy());
        }
    }
    for p in profiles.iter().flatten() {
        grow(*p);
    }
    if !lo.x.is_finite() {
        lo = P2::new(0.0, 0.0);
        hi = P2::new(1.0, 1.0);
    }
    let pad = ((hi.x - lo.x).max(hi.y - lo.y) * 0.03).max(1.0);
    let (w, h) = (hi.x - lo.x + 2.0 * pad, hi.y - lo.y + 2.0 * pad);
    let height_px = width_px * h / w;
    let stroke = w / width_px;
    let mut s = String::new();
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width_px:.0}" height="{height_px:.0}" viewBox="{:.3} {:.3} {w:.3} {h:.3}">"#,
        lo.x - pad,
        -(hi.y + pad)
    );
    let _ = writeln!(
        s,
        r##"<rect x="{:.3}" y="{:.3}" width="{w:.3}" height="{h:.3}" fill="#ffffff"/>"##,
        lo.x - pad,
        -(hi.y + pad)
    );
    let _ = writeln!(
        s,
        r#"<g transform="scale(1,-1)" fill="none" stroke-linejoin="round">"#
    );
    for l in profiles {
        let pts: Vec<String> = l.iter().map(|p| format!("{:.3},{:.3}", p.x, p.y)).collect();
        let _ = writeln!(
            s,
            r##"<polygon points="{}" stroke="#9a9a9a" stroke-width="{:.4}"/>"##,
            pts.join(" "),
            stroke * 2.0
        );
    }
    let mut pos = program.start_point();
    for tp in &program.toolpaths {
        let mut run: Vec<P2> = vec![pos.xy()];
        let mut kind = None;
        let flush = |s: &mut String, run: &mut Vec<P2>, kind: Option<MoveKind>| {
            if run.len() >= 2 {
                let pts: Vec<String> = run
                    .iter()
                    .map(|p| format!("{:.3},{:.3}", p.x, p.y))
                    .collect();
                let style = match kind {
                    Some(MoveKind::Rapid) => format!(
                        r##"stroke="#d0453a" stroke-width="{:.4}" stroke-dasharray="{:.3} {:.3}""##,
                        stroke,
                        stroke * 4.0,
                        stroke * 3.0
                    ),
                    _ => format!(r##"stroke="#2563c9" stroke-width="{:.4}""##, stroke),
                };
                let _ = writeln!(s, r#"<polyline points="{}" {style}/>"#, pts.join(" "));
            }
            let last = *run.last().unwrap();
            run.clear();
            run.push(last);
        };
        for m in &tp.moves {
            if kind.is_some() && kind != Some(m.kind) {
                flush(&mut s, &mut run, kind);
            }
            kind = Some(m.kind);
            run.push(m.to.xy());
            pos = m.to;
        }
        flush(&mut s, &mut run, kind);
    }
    let _ = writeln!(s, "</g>\n</svg>");
    s
}
