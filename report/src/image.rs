//! RGBA8 images (straight alpha, sRGB) with PNG reading and writing.

use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    /// Row-major RGBA8, straight (not premultiplied) alpha.
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn new(w: u32, h: u32, fill: [u8; 4]) -> Image {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            rgba.extend_from_slice(&fill);
        }
        Image { w, h, rgba }
    }
    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
    pub fn put(&mut self, x: u32, y: u32, c: [u8; 4]) {
        let i = ((y * self.w + x) * 4) as usize;
        self.rgba[i..i + 4].copy_from_slice(&c);
    }
    /// Source-over blend of colour c (straight alpha) at x, y.
    pub fn blend(&mut self, x: u32, y: u32, c: [u8; 4]) {
        if x >= self.w || y >= self.h {
            return;
        }
        let d = self.get(x, y);
        let a = c[3] as f32 / 255.0;
        let da = d[3] as f32 / 255.0;
        let oa = a + da * (1.0 - a);
        if oa <= 0.0 {
            return;
        }
        let mut o = [0u8; 4];
        for k in 0..3 {
            o[k] = ((c[k] as f32 * a + d[k] as f32 * da * (1.0 - a)) / oa).round().clamp(0.0, 255.0) as u8;
        }
        o[3] = (oa * 255.0).round() as u8;
        self.put(x, y, o);
    }
    /// Draws `src` over self at (ox, oy) with an extra opacity.
    pub fn over(&mut self, src: &Image, ox: i64, oy: i64, opacity: f32) {
        for y in 0..src.h {
            for x in 0..src.w {
                let (tx, ty) = (ox + x as i64, oy + y as i64);
                if tx < 0 || ty < 0 || tx >= self.w as i64 || ty >= self.h as i64 {
                    continue;
                }
                let mut c = src.get(x, y);
                c[3] = (c[3] as f32 * opacity).round() as u8;
                if c[3] > 0 {
                    self.blend(tx as u32, ty as u32, c);
                }
            }
        }
    }
    /// Box downsample by an integer factor (supersampling resolve).
    pub fn downsample(&self, k: u32) -> Image {
        if k <= 1 {
            return self.clone();
        }
        let (w, h) = (self.w / k, self.h / k);
        let mut out = Image::new(w, h, [0, 0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 4];
                let mut wa = 0u32;
                for dy in 0..k {
                    for dx in 0..k {
                        let c = self.get(x * k + dx, y * k + dy);
                        let a = c[3] as u32;
                        for i in 0..3 {
                            acc[i] += c[i] as u32 * a;
                        }
                        acc[3] += a;
                        wa += a;
                    }
                }
                let n = k * k;
                let c = if wa > 0 {
                    [(acc[0] / wa) as u8, (acc[1] / wa) as u8, (acc[2] / wa) as u8, (acc[3] / n) as u8]
                } else {
                    [0, 0, 0, 0]
                };
                out.put(x, y, c);
            }
        }
        out
    }
    /// Crops to the bounding box of pixels whose alpha is above zero, plus a margin.
    pub fn content_bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..self.h {
            for x in 0..self.w {
                if self.get(x, y)[3] > 0 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x0 == u32::MAX { None } else { Some((x0, y0, x1, y1)) }
    }
    pub fn crop(&self, x0: u32, y0: u32, w: u32, h: u32) -> Image {
        let mut out = Image::new(w, h, [0, 0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                if x0 + x < self.w && y0 + y < self.h {
                    out.put(x, y, self.get(x0 + x, y0 + y));
                }
            }
        }
        out
    }
    /// Fills transparent pixels with an opaque background.
    pub fn flatten(&self, bg: [u8; 3]) -> Image {
        let mut out = Image::new(self.w, self.h, [bg[0], bg[1], bg[2], 255]);
        out.over(self, 0, 0, 1.0);
        out
    }
    pub fn write_png(&self, path: &Path) -> Result<(), String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), self.w, self.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&self.rgba).map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn read_png(path: &Path) -> Result<Image, String> {
        let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut dec = png::Decoder::new(std::io::BufReader::new(f));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut rd = dec.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; rd.output_buffer_size().unwrap_or(0)];
        let info = rd.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let (w, h) = (info.width, info.height);
        let data = &buf[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgba => data.to_vec(),
            png::ColorType::Rgb => data.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => data.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            png::ColorType::Grayscale => data.iter().flat_map(|&c| [c, c, c, 255]).collect(),
            png::ColorType::Indexed => return Err("indexed PNG not expanded".into()),
        };
        Ok(Image { w, h, rgba })
    }
}
