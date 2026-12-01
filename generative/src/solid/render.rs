//! Stress-map pictures without a GPU: a mesh coloured by a per-vertex field
//! (viridis), shaded, seen from two opposite corners side by side, with a scale bar, its values
//! and a title, rasterised in software and written as PNG (zlib deflate). The report
//! tool and the CLI use it for every part.

use super::Mesh;

/// Viridis at `t` in 0..1.
pub fn viridis(t: f64) -> [f64; 3] {
    const S: [[f64; 3]; 5] = [[0.267, 0.005, 0.329], [0.231, 0.322, 0.545], [0.129, 0.569, 0.549], [0.369, 0.788, 0.384], [0.992, 0.906, 0.145]];
    let x = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 } * 4.0;
    let i = (x as usize).min(3);
    let f = x - i as f64;
    std::array::from_fn(|c| S[i][c] + f * (S[i + 1][c] - S[i][c]))
}

/// What to draw.
pub struct Picture<'a> {
    pub mesh: &'a Mesh,
    /// One value per vertex.
    pub values: &'a [f32],
    /// Value at the top of the scale (the bottom is 0).
    pub max: f64,
    /// Scale label, e.g. "VON MISES MPA".
    pub label: &'a str,
    /// Title lines (upper case reads best in the built-in font).
    pub title: &'a [String],
    /// A spot to ring (the critical point), mesh frame.
    pub mark: Option<[f64; 3]>,
    pub width: usize,
    pub height: usize,
}

/// Renders the picture as PNG bytes.
pub fn png(p: &Picture) -> Vec<u8> {
    let (w, h) = (p.width.max(200), p.height.max(150));
    let mut img = vec![[246u8, 246, 244]; w * h];
    let head = 14 * p.title.len().max(1) + 8;
    let legend = 90;
    let panel_w = (w - legend) / 2;
    let views = [([1.0, -1.0, 0.8], [0.0, 0.0, 1.0]), ([-1.0, 1.0, -0.6], [0.0, 0.0, 1.0])];
    for (k, (dir, up)) in views.iter().enumerate() {
        draw_view(&mut img, w, p, *dir, *up, k * panel_w, head, panel_w, h - head - 6);
    }
    // Scale bar.
    let (bx, by, bw, bh) = (w - legend + 12, head + 10, 16, h - head - 40);
    for y in 0..bh {
        let t = 1.0 - y as f64 / (bh - 1).max(1) as f64;
        let c = viridis(t).map(|v| (v * 255.0) as u8);
        for x in 0..bw {
            img[(by + y) * w + bx + x] = c;
        }
    }
    for i in 0..=4 {
        let t = i as f64 / 4.0;
        let y = by + ((1.0 - t) * (bh - 1) as f64) as usize;
        for x in bx + bw..bx + bw + 4 {
            img[y * w + x] = [40, 40, 40];
        }
        text(&mut img, w, h, bx + bw + 6, y.saturating_sub(3), &short(p.max * t), [40, 40, 40]);
    }
    text(&mut img, w, h, bx - 6, by + bh + 8, p.label, [40, 40, 40]);
    for (i, line) in p.title.iter().enumerate() {
        text(&mut img, w, h, 8, 6 + 14 * i, line, [20, 20, 20]);
    }
    encode(&img, w, h)
}

fn short(v: f64) -> String {
    if v >= 100.0 {
        format!("{v:.0}")
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_view(img: &mut [[u8; 3]], w: usize, p: &Picture, dir: [f64; 3], up: [f64; 3], x0: usize, y0: usize, pw: usize, ph: usize) {
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // Camera looks along -dir.
    let fwd = norm([-dir[0], -dir[1], -dir[2]]);
    let right = norm(cross(fwd, up));
    let upv = cross(right, fwd);
    let pos = &p.mesh.positions;
    let nv = pos.len() / 3;
    if nv == 0 {
        return;
    }
    let proj: Vec<[f64; 3]> = (0..nv)
        .map(|i| {
            let v = [pos[3 * i] as f64, pos[3 * i + 1] as f64, pos[3 * i + 2] as f64];
            [dot(v, right), dot(v, upv), dot(v, fwd)]
        })
        .collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in &proj {
        for a in 0..2 {
            lo[a] = lo[a].min(q[a]);
            hi[a] = hi[a].max(q[a]);
        }
    }
    let margin = 12.0;
    let s = ((pw as f64 - 2.0 * margin) / (hi[0] - lo[0]).max(1e-9)).min((ph as f64 - 2.0 * margin) / (hi[1] - lo[1]).max(1e-9));
    let cx = x0 as f64 + pw as f64 / 2.0 - s * (lo[0] + hi[0]) / 2.0;
    let cy = y0 as f64 + ph as f64 / 2.0 + s * (lo[1] + hi[1]) / 2.0;
    let scr: Vec<[f64; 3]> = proj.iter().map(|q| [cx + s * q[0], cy - s * q[1], q[2]]).collect();
    let mut zbuf = vec![f64::INFINITY; pw * ph];
    let light = norm([0.3, 0.5, 0.8]);
    let light = [dot(light, right), dot(light, upv), -dot(light, fwd)];
    for t in p.mesh.indices.chunks_exact(3) {
        let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
        if a >= nv || b >= nv || c >= nv {
            continue;
        }
        let (pa, pb, pc) = (scr[a], scr[b], scr[c]);
        // Face normal in view space (screen y down).
        let u = [proj[b][0] - proj[a][0], proj[b][1] - proj[a][1], proj[b][2] - proj[a][2]];
        let v = [proj[c][0] - proj[a][0], proj[c][1] - proj[a][1], proj[c][2] - proj[a][2]];
        let n = cross(u, v);
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l <= 0.0 {
            continue;
        }
        let shade = 0.38 + 0.62 * ((n[0] * light[0] + n[1] * light[1] - n[2] * light[2]) / l).abs();
        let area = (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pc[0] - pa[0]) * (pb[1] - pa[1]);
        if area.abs() < 1e-12 {
            continue;
        }
        let xmin = pa[0].min(pb[0]).min(pc[0]).floor().max(x0 as f64) as usize;
        let xmax = pa[0].max(pb[0]).max(pc[0]).ceil().min((x0 + pw - 1) as f64) as usize;
        let ymin = pa[1].min(pb[1]).min(pc[1]).floor().max(y0 as f64) as usize;
        let ymax = pa[1].max(pb[1]).max(pc[1]).ceil().min((y0 + ph - 1) as f64) as usize;
        let val = |i: usize| p.values.get(i).copied().unwrap_or(0.0) as f64 / p.max.max(1e-12);
        let (va, vb, vc) = (val(a), val(b), val(c));
        for y in ymin..=ymax {
            for x in xmin..=xmax {
                let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
                let w1 = ((pb[0] - fx) * (pc[1] - fy) - (pc[0] - fx) * (pb[1] - fy)) / area;
                let w2 = ((pc[0] - fx) * (pa[1] - fy) - (pa[0] - fx) * (pc[1] - fy)) / area;
                let w3 = 1.0 - w1 - w2;
                if w1 < 0.0 || w2 < 0.0 || w3 < 0.0 {
                    continue;
                }
                let z = w1 * pa[2] + w2 * pb[2] + w3 * pc[2];
                let zi = (y - y0) * pw + (x - x0);
                if z < zbuf[zi] {
                    zbuf[zi] = z;
                    let col = viridis(w1 * va + w2 * vb + w3 * vc);
                    img[y * w + x] = col.map(|c| (c * shade * 255.0).clamp(0.0, 255.0) as u8);
                }
            }
        }
    }
    if let Some(m) = p.mark {
        let q = [dot(m, right), dot(m, upv)];
        let (mx, my) = (cx + s * q[0], cy - s * q[1]);
        for k in 0..72 {
            let a = k as f64 * std::f64::consts::PI / 36.0;
            for r in [7.0, 8.0] {
                let (x, y) = ((mx + r * a.cos()) as isize, (my + r * a.sin()) as isize);
                if x >= x0 as isize && y >= y0 as isize && (x as usize) < x0 + pw && (y as usize) < y0 + ph {
                    img[y as usize * w + x as usize] = [220, 30, 40];
                }
            }
        }
    }
}

/// 5 x 7 glyphs, one byte per row (low five bits, left to right from bit 4).
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [28, 18, 17, 17, 17, 18, 28],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 17, 10, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ',' => [0, 0, 0, 0, 12, 4, 8],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '/' => [1, 1, 2, 4, 8, 16, 16],
        '=' => [0, 0, 31, 0, 31, 0, 0],
        '<' => [2, 4, 8, 16, 8, 4, 2],
        '>' => [8, 4, 2, 1, 2, 4, 8],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '%' => [24, 25, 2, 4, 8, 19, 3],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        _ => [0; 7],
    }
}

/// Draws `s` with its top-left corner at (x, y).
pub fn text(img: &mut [[u8; 3]], w: usize, h: usize, x: usize, y: usize, s: &str, color: [u8; 3]) {
    for (k, c) in s.chars().enumerate() {
        let g = glyph(c);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits >> (4 - col) & 1 == 1 {
                    let (px, py) = (x + 6 * k + col, y + row);
                    if px < w && py < h {
                        img[py * w + px] = color;
                    }
                }
            }
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// RGB pixels to PNG (8-bit RGB, zlib deflate level 6).
pub fn encode(img: &[[u8; 3]], w: usize, h: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (3 * w + 1));
    for y in 0..h {
        raw.push(0);
        for px in &img[y * w..(y + 1) * w] {
            raw.extend_from_slice(px);
        }
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_has_its_header_and_size() {
        let m = crate::solid::voxelize::box_mesh([0.0; 3], [10.0, 4.0, 2.0]);
        let vals: Vec<f32> = (0..m.positions.len() / 3).map(|i| i as f32).collect();
        let bytes = png(&Picture { mesh: &m, values: &vals, max: 8.0, label: "MPA", title: &["TEST".into()], mark: Some([0.0; 3]), width: 400, height: 240 });
        assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]), 400);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
