//! Plots for the demo and the front ends: SVG with axes and labels, and a PNG raster of the
//! same plot (no text) with alpha blending, so an eye diagram shows trace density.

use crate::eye::Eye;

/// One polyline.
#[derive(Clone, Debug)]
pub struct Series {
    pub points: Vec<(f64, f64)>,
    /// `#rrggbb`.
    pub color: String,
    pub width: f64,
    pub opacity: f64,
}

/// A 2D line plot.
#[derive(Clone, Debug)]
pub struct Plot {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    pub series: Vec<Series>,
    pub x_range: (f64, f64),
    pub y_range: (f64, f64),
    /// Horizontal reference lines `(y, label)`.
    pub hlines: Vec<(f64, String)>,
    /// Lines of text `(text, colour)` in the top-left corner (SVG only).
    pub notes: Vec<(String, String)>,
}

const MARGIN_L: f64 = 64.0;
const MARGIN_R: f64 = 16.0;
const MARGIN_T: f64 = 36.0;
const MARGIN_B: f64 = 44.0;

fn nice_step(span: f64, target: usize) -> f64 {
    if span <= 0.0 || !span.is_finite() {
        return 1.0;
    }
    let raw = span / target as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let r = raw / mag;
    let k = if r < 1.5 { 1.0 } else if r < 3.0 { 2.0 } else if r < 7.0 { 5.0 } else { 10.0 };
    k * mag
}

fn ticks(lo: f64, hi: f64, target: usize) -> Vec<f64> {
    let st = nice_step(hi - lo, target);
    let mut v = Vec::new();
    let mut t = (lo / st).ceil() * st;
    while t <= hi + st * 1e-9 && v.len() < 100 {
        v.push(if t.abs() < st * 1e-9 { 0.0 } else { t });
        t += st;
    }
    v
}

fn fmt_tick(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Plot {
    fn map(&self, w: f64, h: f64) -> impl Fn(f64, f64) -> (f64, f64) + '_ {
        let (x0, x1) = self.x_range;
        let (y0, y1) = self.y_range;
        let pw = w - MARGIN_L - MARGIN_R;
        let ph = h - MARGIN_T - MARGIN_B;
        move |x, y| {
            (
                MARGIN_L + (x - x0) / (x1 - x0) * pw,
                MARGIN_T + (1.0 - (y - y0) / (y1 - y0)) * ph,
            )
        }
    }

    /// SVG text of the plot.
    pub fn svg(&self, w: u32, h: u32) -> String {
        let (wf, hf) = (f64::from(w), f64::from(h));
        let m = self.map(wf, hf);
        let mut s = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"Helvetica, Arial, sans-serif\" font-size=\"11\">\n<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n"
        );
        let (x0, x1) = self.x_range;
        let (y0, y1) = self.y_range;
        let (px0, py0) = m(x0, y0);
        let (px1, py1) = m(x1, y1);
        s.push_str(&format!("<defs><clipPath id=\"plot\"><rect x=\"{px0:.1}\" y=\"{py1:.1}\" width=\"{:.1}\" height=\"{:.1}\"/></clipPath></defs>\n", px1 - px0, py0 - py1));
        for t in ticks(x0, x1, 8) {
            let (x, _) = m(t, y0);
            s.push_str(&format!("<line x1=\"{x:.1}\" y1=\"{py1:.1}\" x2=\"{x:.1}\" y2=\"{py0:.1}\" stroke=\"#e6e6e6\"/>\n<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"#555\">{}</text>\n", py0 + 14.0, fmt_tick(t)));
        }
        for t in ticks(y0, y1, 6) {
            let (_, y) = m(x0, t);
            s.push_str(&format!("<line x1=\"{px0:.1}\" y1=\"{y:.1}\" x2=\"{px1:.1}\" y2=\"{y:.1}\" stroke=\"#e6e6e6\"/>\n<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"#555\">{}</text>\n", px0 - 6.0, y + 4.0, fmt_tick(t)));
        }
        s.push_str(&format!("<rect x=\"{px0:.1}\" y=\"{py1:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"none\" stroke=\"#333\"/>\n", px1 - px0, py0 - py1));
        s.push_str("<g clip-path=\"url(#plot)\">\n");
        for (y, label) in &self.hlines {
            let (_, py) = m(x0, *y);
            s.push_str(&format!("<line x1=\"{px0:.1}\" y1=\"{py:.1}\" x2=\"{px1:.1}\" y2=\"{py:.1}\" stroke=\"#d33\" stroke-dasharray=\"5 4\"/>\n<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"#d33\">{}</text>\n", px1 - 4.0, py - 4.0, esc(label)));
        }
        for se in &self.series {
            if se.points.is_empty() {
                continue;
            }
            let pts: Vec<String> = se.points.iter().map(|(x, y)| { let (a, b) = m(*x, *y); format!("{a:.2},{b:.2}") }).collect();
            s.push_str(&format!(
                "<polyline fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-opacity=\"{}\" points=\"{}\"/>\n",
                se.color, se.width, se.opacity, pts.join(" ")
            ));
        }
        s.push_str("</g>\n");
        s.push_str(&format!("<text x=\"{:.1}\" y=\"22\" font-size=\"14\" font-weight=\"bold\" fill=\"#222\">{}</text>\n", px0, esc(&self.title)));
        s.push_str(&format!("<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"#333\">{}</text>\n", (px0 + px1) / 2.0, hf - 8.0, esc(&self.x_label)));
        s.push_str(&format!("<text transform=\"translate(14 {:.1}) rotate(-90)\" text-anchor=\"middle\" fill=\"#333\">{}</text>\n", (py0 + py1) / 2.0, esc(&self.y_label)));
        for (i, (n, color)) in self.notes.iter().enumerate() {
            s.push_str(&format!("<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{}\">{}</text>\n", px0 + 8.0, py1 + 16.0 + 14.0 * i as f64, color, esc(n)));
        }
        s.push_str("</svg>\n");
        s
    }

    /// PNG bytes of the plot (grid, frame and series, no text).
    pub fn png(&self, w: u32, h: u32) -> Result<Vec<u8>, String> {
        let (wf, hf) = (f64::from(w), f64::from(h));
        let mut c = Canvas::new(w as usize, h as usize);
        let m = self.map(wf, hf);
        let (x0, x1) = self.x_range;
        let (y0, y1) = self.y_range;
        let (px0, py0) = m(x0, y0);
        let (px1, py1) = m(x1, y1);
        c.clip = (px0, py1, px1, py0);
        for t in ticks(x0, x1, 8) {
            let (x, _) = m(t, y0);
            c.line((x, py1), (x, py0), [230, 230, 230], 1.0, 1.0);
        }
        for t in ticks(y0, y1, 6) {
            let (_, y) = m(x0, t);
            c.line((px0, y), (px1, y), [230, 230, 230], 1.0, 1.0);
        }
        for (y, _) in &self.hlines {
            let (_, py) = m(x0, *y);
            c.line((px0, py), (px1, py), [221, 51, 51], 1.0, 1.0);
        }
        for se in &self.series {
            let rgb = parse_color(&se.color);
            for w2 in se.points.windows(2) {
                let (a, b) = m(w2[0].0, w2[0].1);
                let (cx, d) = m(w2[1].0, w2[1].1);
                c.line((a, b), (cx, d), rgb, se.width, se.opacity);
            }
        }
        c.clip = (0.0, 0.0, wf, hf);
        for (a, b, cx, d) in [(px0, py0, px1, py0), (px0, py1, px1, py1), (px0, py0, px0, py1), (px1, py0, px1, py1)] {
            c.line((a, b), (cx, d), [51, 51, 51], 1.0, 1.0);
        }
        c.encode()
    }
}

fn parse_color(s: &str) -> [u8; 3] {
    let h = s.trim_start_matches('#');
    if h.len() != 6 {
        return [0, 0, 0];
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    [p(0), p(2), p(4)]
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f64; 3]>,
    clip: (f64, f64, f64, f64),
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Canvas { w, h, px: vec![[1.0; 3]; w * h], clip: (0.0, 0.0, w as f64, h as f64) }
    }

    fn blend(&mut self, x: i64, y: i64, rgb: [u8; 3], a: f64) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let (fx, fy) = (x as f64, y as f64);
        if fx < self.clip.0 - 0.5 || fx > self.clip.2 + 0.5 || fy < self.clip.1 - 0.5 || fy > self.clip.3 + 0.5 {
            return;
        }
        let p = &mut self.px[y as usize * self.w + x as usize];
        for (k, ch) in p.iter_mut().enumerate() {
            *ch = *ch * (1.0 - a) + f64::from(rgb[k]) / 255.0 * a;
        }
    }

    /// Line by sampling along its length with a soft round brush.
    fn line(&mut self, (x0, y0): (f64, f64), (x1, y1): (f64, f64), rgb: [u8; 3], width: f64, opacity: f64) {
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return;
        }
        let len = (x1 - x0).hypot(y1 - y0);
        let n = (len.ceil() as usize).clamp(1, 20_000);
        let r = (width / 2.0).max(0.5);
        let mut last = (i64::MIN, i64::MIN);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            let key = (x.round() as i64, y.round() as i64);
            if key == last && r <= 0.5 {
                continue;
            }
            last = key;
            let ri = r.ceil() as i64;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    let (px, py) = (key.0 + dx, key.1 + dy);
                    let d = (px as f64 - x).hypot(py as f64 - y);
                    let cover = (r + 0.5 - d).clamp(0.0, 1.0);
                    if cover > 0.0 {
                        self.blend(px, py, rgb, cover * opacity);
                    }
                }
            }
        }
    }

    fn encode(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.w as u32, self.h as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().map_err(|e| e.to_string())?;
            let data: Vec<u8> = self.px.iter().flat_map(|p| p.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
            wr.write_image_data(&data).map_err(|e| e.to_string())?;
        }
        Ok(out)
    }
}

/// Eye diagram plot, time in picoseconds.
pub fn eye_plot(eye: &Eye, title: &str) -> Plot {
    let step = eye.ui / eye.phases as f64;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let n = eye.traces.len().max(1) as f64;
    let opacity = (24.0 / n).clamp(0.08, 0.6);
    let series = eye
        .traces
        .iter()
        .map(|tr| {
            for v in tr {
                lo = lo.min(*v);
                hi = hi.max(*v);
            }
            Series {
                points: tr.iter().enumerate().map(|(i, v)| (i as f64 * step * 1e12, *v)).collect(),
                color: "#1f5fbf".into(),
                width: 1.0,
                opacity,
            }
        })
        .collect();
    let pad = 0.08 * (hi - lo).max(1e-6);
    Plot {
        title: title.into(),
        x_label: "Time (ps)".into(),
        y_label: "Voltage (V)".into(),
        series,
        x_range: (0.0, 2.0 * eye.ui * 1e12),
        y_range: (lo - pad, hi + pad),
        hlines: vec![(eye.threshold, "threshold".into())],
        notes: vec![
            (format!("height {:.1} mV", eye.height * 1e3), "#111111".into()),
            (format!("width {:.1} ps ({:.2} UI)", eye.width * 1e12, eye.width_ui), "#111111".into()),
            (format!("DJ {:.1} ps pp", eye.dj_pp * 1e12), "#111111".into()),
        ],
    }
}

/// Waveform plot of `(label, colour, samples)` at `dt`, time in nanoseconds.
pub fn wave_plot(title: &str, y_label: &str, dt: f64, waves: &[(&str, &str, &[f64])]) -> Plot {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut tmax: f64 = 0.0;
    let series = waves
        .iter()
        .map(|(_, color, v)| {
            for x in v.iter() {
                lo = lo.min(*x);
                hi = hi.max(*x);
            }
            tmax = tmax.max((v.len().max(1) - 1) as f64 * dt);
            Series {
                points: v.iter().enumerate().map(|(i, x)| (i as f64 * dt * 1e9, *x)).collect(),
                color: (*color).into(),
                width: 1.6,
                opacity: 1.0,
            }
        })
        .collect();
    let pad = 0.08 * (hi - lo).max(1e-6);
    Plot {
        title: title.into(),
        x_label: "Time (ns)".into(),
        y_label: y_label.into(),
        series,
        x_range: (0.0, (tmax * 1e9).max(1e-6)),
        y_range: (lo - pad, hi + pad),
        hlines: vec![],
        notes: waves.iter().map(|(l, c, _)| ((*l).to_string(), (*c).to_string())).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_and_png_render() {
        let v: Vec<f64> = (0..100).map(|i| (i as f64 / 10.0).sin()).collect();
        let p = wave_plot("t", "V", 1e-10, &[("a", "#ff0000", &v)]);
        let s = p.svg(400, 300);
        assert!(s.starts_with("<svg") && s.contains("polyline"));
        let png = p.png(400, 300).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }
}
