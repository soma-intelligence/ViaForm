//! PNG plots for the README, drawn in software with `solid::render::{text, encode}` (no
//! plotting library is installed): line plots, a spectrum bar plot and a blade view sheet.
//!
//! All three return a 1200 x 800 PNG. Labels are upper case because the built-in 5 x 7 font only
//! has upper case letters, digits and `. , - + : / = < > ( ) % _`; any other character prints as
//! a blank. Points that are NaN or infinite are skipped, and on a log axis so are points at or
//! below zero. Empty, single-point and constant series draw a valid (if boring) picture.

use super::blade::{section_point, Rotor};
use crate::solid::render::{encode, text};

/// Picture size in pixels.
const W: usize = 1200;
const H: usize = 800;

const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [20, 20, 20];
const GRID: [u8; 3] = [226, 226, 226];
const GRID_MINOR: [u8; 3] = [240, 240, 240];

/// One line of a line plot.
#[derive(Clone, Debug)]
pub struct Series {
    pub label: String,
    pub xy: Vec<(f64, f64)>,
    pub color: [u8; 3],
}

// ---------------------------------------------------------------------------------------------
// Canvas and primitives

struct Canvas {
    px: Vec<[u8; 3]>,
    /// Clip rectangle (x0, y0, x1, y1), inclusive, for data drawing.
    clip: (i32, i32, i32, i32),
}

impl Canvas {
    fn new() -> Canvas {
        Canvas { px: vec![WHITE; W * H], clip: (0, 0, W as i32 - 1, H as i32 - 1) }
    }

    fn put(&mut self, x: i32, y: i32, c: [u8; 3]) {
        let (x0, y0, x1, y1) = self.clip;
        if x >= x0 && x <= x1 && y >= y0 && y <= y1 && x >= 0 && y >= 0 && (x as usize) < W && (y as usize) < H {
            self.px[y as usize * W + x as usize] = c;
        }
    }

    fn unclip(&mut self) {
        self.clip = (0, 0, W as i32 - 1, H as i32 - 1);
    }

    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 3]) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.put(x, y, c);
            }
        }
    }

    fn frame(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 3]) {
        self.rect(x0, y0, x1, y0, c);
        self.rect(x0, y1, x1, y1, c);
        self.rect(x0, y0, x0, y1, c);
        self.rect(x1, y0, x1, y1, c);
    }

    fn disc(&mut self, cx: f64, cy: f64, r: f64, c: [u8; 3]) {
        if !(cx.is_finite() && cy.is_finite()) {
            return;
        }
        let (x0, x1) = ((cx - r).floor() as i32, (cx + r).ceil() as i32);
        let (y0, y1) = ((cy - r).floor() as i32, (cy + r).ceil() as i32);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (dx, dy) = (x as f64 - cx, y as f64 - cy);
                if dx * dx + dy * dy <= r * r {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// Line of the given thickness in px, drawn by stamping discs along it.
    fn line(&mut self, a: (f64, f64), b: (f64, f64), thick: f64, c: [u8; 3]) {
        if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
            return;
        }
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let n = (len / 0.7).ceil().max(1.0) as usize;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            self.disc(a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1), thick / 2.0, c);
        }
    }

    fn polyline(&mut self, p: &[(f64, f64)], thick: f64, c: [u8; 3]) {
        for w in p.windows(2) {
            self.line(w[0], w[1], thick, c);
        }
    }

    /// Even-odd scanline fill of a polygon.
    fn fill_poly(&mut self, p: &[(f64, f64)], c: [u8; 3]) {
        if p.len() < 3 {
            return;
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for q in p {
            lo = lo.min(q.1);
            hi = hi.max(q.1);
        }
        if !(lo.is_finite() && hi.is_finite()) {
            return;
        }
        let (lo, hi) = (lo.floor().max(0.0) as i32, hi.ceil().min(H as f64 - 1.0) as i32);
        for y in lo..=hi {
            let yc = y as f64 + 0.5;
            let mut xs: Vec<f64> = Vec::new();
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                if (a.1 <= yc && b.1 > yc) || (b.1 <= yc && a.1 > yc) {
                    xs.push(a.0 + (yc - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.chunks(2) {
                if let [x0, x1] = pair {
                    self.rect(x0.round() as i32, y, x1.round() as i32, y, c);
                }
            }
        }
    }

    /// Text at integer scale `k`, top-left at (x, y). Mask is taken from the built-in font.
    fn text(&mut self, x: i32, y: i32, s: &str, c: [u8; 3], k: i32) {
        let m = mask(s);
        for (mx, my) in m.on {
            self.rect(x + mx * k, y + my * k, x + mx * k + k - 1, y + my * k + k - 1, c);
        }
    }

    /// Text rotated a quarter turn counter-clockwise (reads bottom to top), its bottom-left
    /// corner at (x, y).
    fn text_up(&mut self, x: i32, y: i32, s: &str, c: [u8; 3], k: i32) {
        let m = mask(s);
        for (mx, my) in m.on {
            let (dx, dy) = (my * k, -(mx * k));
            self.rect(x + dx, y + dy - k + 1, x + dx + k - 1, y + dy, c);
        }
    }

    fn text_centered(&mut self, cx: i32, y: i32, s: &str, c: [u8; 3], k: i32) {
        self.text(cx - text_w(s, k) / 2, y, s, c, k);
    }
}

struct Mask {
    on: Vec<(i32, i32)>,
}

/// Lit pixels of `s` in the built-in font (one 5 x 7 cell per character, 6 px advance).
fn mask(s: &str) -> Mask {
    let n = s.chars().count().max(1);
    let (w, h) = (6 * n + 1, 8);
    let mut img = vec![WHITE; w * h];
    text(&mut img, w, h, 0, 0, s, [0, 0, 0]);
    let mut on = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if img[y * w + x][0] < 128 {
                on.push((x as i32, y as i32));
            }
        }
    }
    Mask { on }
}

fn text_w(s: &str, k: i32) -> i32 {
    (6 * s.chars().count() as i32 - 1).max(0) * k
}

// ---------------------------------------------------------------------------------------------
// Ticks and ranges

/// A 1, 2 or 5 times a power of ten near `raw`.
fn nice_step(raw: f64) -> f64 {
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let e = 10f64.powf(raw.log10().floor());
    let f = raw / e;
    e * if f < 1.5 {
        1.0
    } else if f < 3.5 {
        2.0
    } else if f < 7.5 {
        5.0
    } else {
        10.0
    }
}

/// Range (lo, hi, step) that covers [lo, hi] with whole steps, about `target` of them. A
/// degenerate or non-finite input gives a unit range around it.
fn nice_range(lo: f64, hi: f64, target: f64) -> (f64, f64, f64) {
    let (mut lo, mut hi) = if lo.is_finite() && hi.is_finite() { (lo.min(hi), lo.max(hi)) } else { (0.0, 1.0) };
    if hi - lo < 1e-12 * lo.abs().max(hi.abs()).max(1e-300) || hi - lo <= 0.0 {
        let pad = (0.1 * lo.abs()).max(0.5);
        lo -= pad;
        hi += pad;
    }
    let step = nice_step((hi - lo) / target);
    let (a, b) = ((lo / step + 1e-9).floor() * step, (hi / step - 1e-9).ceil() * step);
    (a, if b > a { b } else { a + step }, step)
}

fn decimals(step: f64) -> usize {
    ((-step.log10().floor()).max(0.0) as usize).min(8)
}

fn fmt_tick(v: f64, step: f64) -> String {
    let v = if v.abs() < step * 1e-6 { 0.0 } else { v };
    format!("{:.*}", decimals(step), v)
}

/// Multiples of `step` inside [lo, hi].
fn ticks(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let (k0, k1) = ((lo / step - 1e-6).ceil() as i64, (hi / step + 1e-6).floor() as i64);
    (k0..=k1).take(200).map(|k| k as f64 * step).collect()
}

#[derive(Clone, Copy)]
struct Axis {
    lo: f64,
    hi: f64,
    step: f64,
    log: bool,
}

impl Axis {
    fn linear(lo: f64, hi: f64, step: f64) -> Axis {
        Axis { lo, hi, step, log: false }
    }

    /// Log axis covering whole decades around [lo, hi] (both positive).
    fn log(lo: f64, hi: f64) -> Axis {
        let (a, b) = (lo.log10().floor(), hi.log10().ceil());
        Axis { lo: 10f64.powf(a), hi: 10f64.powf(if b > a { b } else { a + 1.0 }), step: 1.0, log: true }
    }

    /// Position 0..1 of `v` along the axis.
    fn frac(&self, v: f64) -> f64 {
        if self.log {
            (v.max(1e-300).log10() - self.lo.log10()) / (self.hi.log10() - self.lo.log10())
        } else {
            (v - self.lo) / (self.hi - self.lo)
        }
    }
}

/// Plot rectangle in pixels, inclusive.
#[derive(Clone, Copy)]
struct Rect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

struct Axes {
    r: Rect,
    x: Axis,
    y: Axis,
}

impl Axes {
    fn px(&self, x: f64, y: f64) -> (f64, f64) {
        let (w, h) = ((self.r.x1 - self.r.x0) as f64, (self.r.y1 - self.r.y0) as f64);
        (self.r.x0 as f64 + self.x.frac(x) * w, self.r.y1 as f64 - self.y.frac(y) * h)
    }

    /// Draws grid, frame, tick labels, axis labels and title; leaves the clip on the plot area.
    fn draw(&self, c: &mut Canvas, title: &str, xlabel: &str, ylabel: &str, k: i32, title_k: i32) {
        c.unclip();
        let r = self.r;
        // Grid and x ticks.
        if self.x.log {
            let (a, b) = (self.x.lo.log10().round() as i32, self.x.hi.log10().round() as i32);
            for d in a..b {
                if b - a <= 8 {
                    for m in [2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0] {
                        if m == 2.0 || m == 5.0 {
                            let (px, _) = self.px(m * 10f64.powi(d), self.y.lo);
                            c.rect(px.round() as i32, r.y0, px.round() as i32, r.y1, GRID_MINOR);
                            c.rect(px.round() as i32, r.y1, px.round() as i32, r.y1 + 4, BLACK);
                        }
                    }
                }
            }
            for d in a..=b {
                let (px, _) = self.px(10f64.powi(d), self.y.lo);
                let px = px.round() as i32;
                c.rect(px, r.y0, px, r.y1, GRID);
                c.rect(px, r.y1, px, r.y1 + 8, BLACK);
                let lab = if d >= 0 { format!("{}", 10f64.powi(d) as u64) } else { format!("{:.*}", (-d) as usize, 10f64.powi(d)) };
                c.text_centered(px, r.y1 + 14, &lab, BLACK, k);
            }
        } else {
            for v in ticks(self.x.lo, self.x.hi, self.x.step) {
                let (px, _) = self.px(v, self.y.lo);
                let px = px.round() as i32;
                c.rect(px, r.y0, px, r.y1, GRID);
                c.rect(px, r.y1, px, r.y1 + 8, BLACK);
                c.text_centered(px, r.y1 + 14, &fmt_tick(v, self.x.step), BLACK, k);
            }
        }
        let mut ylab_w = 0;
        for v in ticks(self.y.lo, self.y.hi, self.y.step) {
            let (_, py) = self.px(self.x.lo, v);
            let py = py.round() as i32;
            c.rect(r.x0, py, r.x1, py, GRID);
            c.rect(r.x0 - 8, py, r.x0, py, BLACK);
            let lab = fmt_tick(v, self.y.step);
            ylab_w = ylab_w.max(text_w(&lab, k));
            c.text(r.x0 - 14 - text_w(&lab, k), py - 7 * k / 2, &lab, BLACK, k);
        }
        c.frame(r.x0, r.y0, r.x1, r.y1, BLACK);
        c.frame(r.x0 - 1, r.y0 - 1, r.x1 + 1, r.y1 + 1, BLACK);
        c.text_centered((r.x0 + r.x1) / 2, r.y1 + 14 + 7 * k + 14, xlabel, BLACK, k);
        let mid = (r.y0 + r.y1) / 2 + text_w(ylabel, k) / 2;
        c.text_up(r.x0 - 14 - ylab_w - 12 - 7 * k, mid, ylabel, BLACK, k);
        c.text_centered((r.x0 + r.x1) / 2, r.y0 - 14 - 7 * title_k - 8, title, BLACK, title_k);
        c.clip = (r.x0 + 1, r.y0 + 1, r.x1 - 1, r.y1 - 1);
    }
}

/// Legend box with a swatch per entry, upper right inside `r`.
fn legend(c: &mut Canvas, r: Rect, entries: &[(&str, [u8; 3], Option<bool>)], k: i32) {
    if entries.is_empty() {
        return;
    }
    c.unclip();
    let tw = entries.iter().map(|e| text_w(e.0, k)).max().unwrap_or(0);
    let row = 7 * k + 12;
    let (bw, bh) = (14 + 36 + 10 + tw + 14, 10 + row * entries.len() as i32 + 4);
    let (x1, y0) = (r.x1 - 12, r.y0 + 12);
    let x0 = (x1 - bw).max(r.x0 + 4);
    c.rect(x0, y0, x1, y0 + bh, WHITE);
    c.frame(x0, y0, x1, y0 + bh, [120, 120, 120]);
    for (i, (label, col, stem)) in entries.iter().enumerate() {
        let cy = y0 + 10 + row * i as i32 + 7 * k / 2;
        if *stem == Some(false) {
            c.rect(x0 + 14, cy - 8, x0 + 14 + 36, cy + 8, *col);
        } else if *stem == Some(true) {
            c.rect(x0 + 14 + 16, cy - 8, x0 + 14 + 18, cy + 8, *col);
            c.disc((x0 + 14 + 17) as f64, (cy - 8) as f64, 5.0, *col);
        } else {
            c.line(((x0 + 14) as f64, cy as f64), ((x0 + 14 + 36) as f64, cy as f64), 4.0, *col);
        }
        c.text(x0 + 14 + 36 + 10, cy - 7 * k / 2, label, BLACK, k);
    }
}

fn plot_rect() -> Rect {
    Rect { x0: 170, y0: 100, x1: W as i32 - 50, y1: H as i32 - 130 }
}

fn finite_pts(xy: &[(f64, f64)], log_x: bool) -> Vec<(f64, f64)> {
    xy.iter().copied().filter(|p| p.0.is_finite() && p.1.is_finite() && (!log_x || p.0 > 0.0)).collect()
}

fn bounds(it: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    it.fold(None, |a, v| Some(a.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v)))))
}

fn x_axis(xs: &[f64], log_x: bool) -> Axis {
    let b = bounds(xs.iter().copied());
    if log_x {
        let (lo, hi) = b.unwrap_or((1.0, 10.0));
        Axis::log(lo, hi)
    } else {
        let (lo, hi) = b.unwrap_or((0.0, 1.0));
        let (a, b, s) = nice_range(lo, hi, 8.0);
        Axis::linear(a, b, s)
    }
}

// ---------------------------------------------------------------------------------------------
// Public plots

/// Line plot of `series` (PNG, 1200 x 800), optionally with a log x axis.
pub fn lines(title: &str, xlabel: &str, ylabel: &str, series: &[Series], log_x: bool) -> Vec<u8> {
    let pts: Vec<Vec<(f64, f64)>> = series.iter().map(|s| finite_pts(&s.xy, log_x)).collect();
    let xs: Vec<f64> = pts.iter().flatten().map(|p| p.0).collect();
    let yb = bounds(pts.iter().flatten().map(|p| p.1)).unwrap_or((0.0, 1.0));
    let xa = x_axis(&xs, log_x);
    let (ylo, yhi, ystep) = nice_range(yb.0, yb.1, 7.0);
    let ax = Axes { r: plot_rect(), x: xa, y: Axis::linear(ylo, yhi, ystep) };
    let mut c = Canvas::new();
    ax.draw(&mut c, title, xlabel, ylabel, 2, 3);
    for (s, p) in series.iter().zip(&pts) {
        let q: Vec<(f64, f64)> = p.iter().map(|&(x, y)| ax.px(x, y)).collect();
        if q.len() == 1 {
            c.disc(q[0].0, q[0].1, 5.0, s.color);
        } else {
            c.polyline(&q, 3.0, s.color);
        }
    }
    let entries: Vec<(&str, [u8; 3], Option<bool>)> = series.iter().map(|s| (s.label.as_str(), s.color, None)).collect();
    legend(&mut c, ax.r, &entries, 2);
    encode(&c.px, W, H)
}

/// Spectrum plot: `bars` are third-octave bands `(centre Hz, level dB)` drawn as bars one band
/// wide, `tones` are `(Hz, level dB)` drawn as stems with a dot. Log x axis.
pub fn bars(title: &str, xlabel: &str, ylabel: &str, bars: &[(f64, f64)], tones: &[(f64, f64)]) -> Vec<u8> {
    let b = finite_pts(bars, true);
    let t = finite_pts(tones, true);
    let xs: Vec<f64> = b.iter().chain(&t).map(|p| p.0).collect();
    let xa = x_axis(&xs, true);
    let (mn, mx) = bounds(b.iter().chain(&t).map(|p| p.1)).unwrap_or((0.0, 1.0));
    let span = (mx - mn).max(1.0);
    let (ylo, yhi, ystep) = nice_range(mn - 0.1 * span, mx + 0.3 * span, 7.0);
    let ax = Axes { r: plot_rect(), x: xa, y: Axis::linear(ylo, yhi, ystep) };
    let mut c = Canvas::new();
    ax.draw(&mut c, title, xlabel, ylabel, 2, 3);
    let (bar_col, tone_col) = ([84, 130, 190], [205, 70, 55]);
    let half = 2f64.powf(1.0 / 6.0);
    for &(f, l) in &b {
        let ((xa_, ytop), (xb_, ybase)) = (ax.px(f / half, l), ax.px(f * half, ylo));
        c.rect(xa_.round() as i32 + 1, ytop.round() as i32, xb_.round() as i32 - 1, ybase.round() as i32, bar_col);
    }
    for &(f, l) in &t {
        let ((x, ytop), (_, ybase)) = (ax.px(f, l), ax.px(f, ylo));
        c.line((x, ybase), (x, ytop), 3.0, tone_col);
        c.disc(x, ytop, 6.0, tone_col);
    }
    legend(&mut c, ax.r, &[("THIRD-OCTAVE BAND", bar_col, Some(false)), ("TONE", tone_col, Some(true))], 2);
    encode(&c.px, W, H)
}

/// Scatter plot of `series` (PNG, 1200 x 800), linear axes: every finite point a dot, one
/// colour per series, a legend swatch per series. The ranges are padded by 5 % so dots on the
/// extremes are not cut by the frame, and the top by 35 % more so the legend covers no dot.
pub fn scatter(title: &str, xlabel: &str, ylabel: &str, series: &[Series]) -> Vec<u8> {
    let pts: Vec<Vec<(f64, f64)>> = series.iter().map(|s| finite_pts(&s.xy, false)).collect();
    let pad = |b: Option<(f64, f64)>| {
        let (lo, hi) = b.unwrap_or((0.0, 1.0));
        let p = 0.05 * (hi - lo).max(1e-9 * lo.abs().max(1.0));
        (lo - p, hi + p)
    };
    let xb = pad(bounds(pts.iter().flatten().map(|p| p.0)));
    let yb = pad(bounds(pts.iter().flatten().map(|p| p.1)));
    // Headroom for the legend box in the upper right, so no dot hides under it.
    let yb = (yb.0, yb.1 + 0.35 * (yb.1 - yb.0));
    let (xlo, xhi, xstep) = nice_range(xb.0, xb.1, 8.0);
    let (ylo, yhi, ystep) = nice_range(yb.0, yb.1, 7.0);
    let ax = Axes { r: plot_rect(), x: Axis::linear(xlo, xhi, xstep), y: Axis::linear(ylo, yhi, ystep) };
    let mut c = Canvas::new();
    ax.draw(&mut c, title, xlabel, ylabel, 2, 3);
    for (s, p) in series.iter().zip(&pts) {
        for &(x, y) in p {
            let (px, py) = ax.px(x, y);
            c.disc(px, py, 7.0, s.color);
        }
    }
    let entries: Vec<(&str, [u8; 3], Option<bool>)> = series.iter().map(|s| (s.label.as_str(), s.color, Some(false))).collect();
    legend(&mut c, ax.r, &entries, 2);
    encode(&c.px, W, H)
}

/// Column chart (PNG, 1200 x 800): `cols` are `(x, value, colour)` with x whole numbers (one
/// column per x, tick labels are the x values), the y axis starts at 0 (or ends at 0 for
/// negative values) so column heights compare honestly, and each value is printed above its
/// column with `decimals` decimals. `entries` is the legend (label, colour).
pub fn columns(title: &str, xlabel: &str, ylabel: &str, cols: &[(f64, f64, [u8; 3])], decimals: usize, entries: &[(&str, [u8; 3])]) -> Vec<u8> {
    let ok: Vec<(f64, f64, [u8; 3])> = cols.iter().copied().filter(|c| c.0.is_finite() && c.1.is_finite()).collect();
    let xb = bounds(ok.iter().map(|c| c.0)).unwrap_or((0.0, 1.0));
    let (vmin, vmax) = bounds(ok.iter().map(|c| c.1)).unwrap_or((0.0, 1.0));
    let (lo, hi) = (vmin.min(0.0), vmax.max(0.0));
    let span = (hi - lo).max(1e-9);
    let (ylo, yhi, ystep) = nice_range(lo, hi + 0.3 * span, 7.0);
    let ax = Axes { r: plot_rect(), x: Axis::linear(xb.0 - 0.6, xb.1 + 0.6, 1.0), y: Axis::linear(ylo, yhi, ystep) };
    let mut c = Canvas::new();
    ax.draw(&mut c, title, xlabel, ylabel, 2, 3);
    for &(x, v, col) in &ok {
        let ((x0, ytop), (x1, ybase)) = (ax.px(x - 0.3, v.max(0.0)), ax.px(x + 0.3, v.min(0.0)));
        c.rect(x0.round() as i32, ytop.round() as i32, x1.round() as i32, ybase.round() as i32, col);
        c.unclip();
        let (cx, cy) = ax.px(x, v.max(0.0));
        c.text_centered(cx.round() as i32, cy.round() as i32 - 7 * 2 - 8, &format!("{v:.decimals$}"), BLACK, 2);
    }
    let e: Vec<(&str, [u8; 3], Option<bool>)> = entries.iter().map(|&(l, col)| (l, col, Some(false))).collect();
    legend(&mut c, ax.r, &e, 2);
    encode(&c.px, W, H)
}

/// Outline of the section at a station in the rotor frame, mm: `(t, z)` points around the
/// closed section (symmetric NACA thickness shape scaled to the station t/c), pitch axis at the
/// quarter chord moved by the sweep and rake offsets.
fn outline_mm(s: &super::blade::Station) -> Vec<(f64, f64)> {
    let n = 24;
    let half = |x: f64| 5.0 * s.tc * (0.2969 * x.sqrt() - 0.1260 * x - 0.3516 * x * x + 0.2843 * x.powi(3) - 0.1036 * x.powi(4));
    let xs: Vec<f64> = (0..=n).map(|i| 0.5 * (1.0 - (std::f64::consts::PI * i as f64 / n as f64).cos())).collect();
    let mut pts = Vec::new();
    for &x in &xs {
        pts.push((x, half(x)));
    }
    for &x in xs.iter().rev().skip(1) {
        pts.push((x, -half(x)));
    }
    pts.into_iter()
        .map(|(x, y)| {
            let (t, z) = section_point(s.chord, s.twist, x - 0.25, y);
            ((t - s.x_qc) * 1e3, (z + s.z) * 1e3)
        })
        .collect()
}

/// Rect of one panel of the blade sheet: `col` and `row` in the 3 x 2 grid, `span` columns wide.
fn cell(col: i32, row: i32, span: i32) -> Rect {
    let (cw, ch) = (W as i32 / 3, H as i32 / 2);
    Rect { x0: col * cw + 92, y0: row * ch + 52, x1: (col + span) * cw - 22, y1: (row + 1) * ch - 78 }
}

/// Panel with equal scale on both axes: shrinks the rect around its centre to the data aspect.
fn equal_rect(r: Rect, xr: (f64, f64), yr: (f64, f64)) -> Rect {
    let (w, h) = ((r.x1 - r.x0) as f64, (r.y1 - r.y0) as f64);
    let k = (w / (xr.1 - xr.0)).min(h / (yr.1 - yr.0));
    let (nw, nh) = (((xr.1 - xr.0) * k).round() as i32, ((yr.1 - yr.0) * k).round() as i32);
    let (cx, cy) = ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2);
    Rect { x0: cx - nw / 2, y0: cy - nh / 2, x1: cx - nw / 2 + nw, y1: cy - nh / 2 + nh }
}

fn lerp3(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    std::array::from_fn(|i| (a[i] as f64 + (b[i] as f64 - a[i] as f64) * t.clamp(0.0, 1.0)).round() as u8)
}

/// Blade sheet (PNG, 1200 x 800): planform (top view), front view (the sections seen from the
/// tip along the span), twist, chord and side view. Lengths in mm, angles in degrees.
pub fn blade_views(rotor: &Rotor) -> Vec<u8> {
    let st = rotor.stations(60);
    let mut c = Canvas::new();
    let (rad, rh) = (rotor.blade.radius * 1e3, rotor.blade.hub_radius * 1e3);
    let r_mm: Vec<f64> = st.iter().map(|s| s.r * 1e3).collect();
    let outl: Vec<Vec<(f64, f64)>> = st.iter().map(outline_mm).collect();
    let fill = [214, 225, 240];
    let line_col = [40, 80, 150];
    let pad = |lo: f64, hi: f64| {
        let p = 0.06 * (hi - lo).max(1.0);
        (lo - p, hi + p)
    };

    // Planform: LE and TE of every section, r on x, t on y.
    {
        let le: Vec<(f64, f64)> = st.iter().zip(&outl).map(|(s, o)| (s.r * 1e3, o[0].0)).collect();
        let te: Vec<(f64, f64)> = st.iter().zip(&outl).map(|(s, o)| (s.r * 1e3, o[24].0)).collect();
        let (tlo, thi) = bounds(le.iter().chain(&te).map(|p| p.1)).unwrap_or((-1.0, 1.0));
        let (xr, yr) = ((0.0, 1.04 * rad), pad(tlo, thi));
        let ys = nice_step((yr.1 - yr.0) / 4.0);
        let (xa, ya) = (Axis::linear(xr.0, xr.1, nice_step((xr.1 - xr.0) / 8.0)), Axis::linear(yr.0, yr.1, ys));
        let ax = Axes { r: equal_rect(cell(0, 0, 2), xr, yr), x: xa, y: ya };
        ax.draw(&mut c, "PLANFORM (TOP VIEW)", "RADIUS (MM)", "TANGENTIAL (MM)", 2, 2);
        let mut poly: Vec<(f64, f64)> = le.iter().map(|p| ax.px(p.0, p.1)).collect();
        poly.extend(te.iter().rev().map(|p| ax.px(p.0, p.1)));
        c.fill_poly(&poly, fill);
        c.polyline(&le.iter().map(|p| ax.px(p.0, p.1)).collect::<Vec<_>>(), 2.5, line_col);
        c.polyline(&te.iter().map(|p| ax.px(p.0, p.1)).collect::<Vec<_>>(), 2.5, line_col);
        let (a, b) = (ax.px(le[0].0, le[0].1), ax.px(te[0].0, te[0].1));
        c.line(a, b, 2.5, line_col);
        let (a, b) = (ax.px(le[le.len() - 1].0, le[le.len() - 1].1), ax.px(te[te.len() - 1].0, te[te.len() - 1].1));
        c.line(a, b, 2.5, line_col);
        let hub = ax.px(rh, ax.y.lo);
        c.line(hub, ax.px(rh, ax.y.hi), 1.5, [150, 150, 150]);
    }

    // Front view: sections in (t, z), hub blue to tip red.
    {
        let all = || outl.iter().flatten();
        let (tl, th) = bounds(all().map(|p| p.0)).unwrap_or((-1.0, 1.0));
        let (zl, zh) = bounds(all().map(|p| p.1)).unwrap_or((-1.0, 1.0));
        let (xr, yr) = (pad(tl, th), pad(zl, zh));
        let xa = Axis::linear(xr.0, xr.1, nice_step((xr.1 - xr.0) / 4.0));
        let ya = Axis::linear(yr.0, yr.1, nice_step((yr.1 - yr.0) / 4.0));
        let ax = Axes { r: equal_rect(cell(2, 0, 1), xr, yr), x: xa, y: ya };
        ax.draw(&mut c, "FRONT VIEW (SECTIONS)", "TANGENTIAL (MM)", "AXIAL (MM)", 2, 2);
        let n = st.len();
        for (i, o) in outl.iter().enumerate().step_by(4) {
            let col = lerp3([60, 90, 200], [210, 60, 50], i as f64 / (n - 1).max(1) as f64);
            let mut q: Vec<(f64, f64)> = o.iter().map(|p| ax.px(p.0, p.1)).collect();
            q.push(q[0]);
            c.polyline(&q, 2.0, col);
        }
    }

    // Twist and chord against radius.
    let curve = |c: &mut Canvas, col: i32, title: &str, ylabel: &str, ys: Vec<f64>| {
        let (lo, hi) = bounds(ys.iter().copied().filter(|v| v.is_finite())).unwrap_or((0.0, 1.0));
        let (ylo, yhi, ystep) = nice_range(lo, hi, 5.0);
        let (xlo, xhi, xstep) = nice_range(0.0, rad, 5.0);
        let ax = Axes { r: cell(col, 1, 1), x: Axis::linear(xlo, xhi, xstep), y: Axis::linear(ylo, yhi, ystep) };
        ax.draw(c, title, "RADIUS (MM)", ylabel, 2, 2);
        let q: Vec<(f64, f64)> = r_mm.iter().zip(&ys).filter(|p| p.1.is_finite()).map(|(&x, &y)| ax.px(x, y)).collect();
        c.polyline(&q, 3.0, line_col);
    };
    curve(&mut c, 0, "TWIST", "DEGREES", st.iter().map(|s| s.twist.to_degrees()).collect());
    curve(&mut c, 1, "CHORD", "MM", st.iter().map(|s| s.chord * 1e3).collect());

    // Side view: z envelope against radius.
    {
        let env: Vec<(f64, f64)> = outl
            .iter()
            .map(|o| bounds(o.iter().map(|p| p.1)).unwrap_or((0.0, 0.0)))
            .collect();
        let (lo, hi) = bounds(env.iter().flat_map(|e| [e.0, e.1])).unwrap_or((0.0, 1.0));
        let (ylo, yhi, ystep) = nice_range(lo - 0.05 * (hi - lo).max(1.0), hi + 0.05 * (hi - lo).max(1.0), 5.0);
        let (xlo, xhi, xstep) = nice_range(0.0, rad, 5.0);
        let ax = Axes { r: cell(2, 1, 1), x: Axis::linear(xlo, xhi, xstep), y: Axis::linear(ylo, yhi, ystep) };
        ax.draw(&mut c, "SIDE VIEW", "RADIUS (MM)", "AXIAL (MM)", 2, 2);
        let up: Vec<(f64, f64)> = r_mm.iter().zip(&env).map(|(&x, e)| ax.px(x, e.1)).collect();
        let dn: Vec<(f64, f64)> = r_mm.iter().zip(&env).map(|(&x, e)| ax.px(x, e.0)).collect();
        let mut poly = up.clone();
        poly.extend(dn.iter().rev());
        c.fill_poly(&poly, fill);
        c.polyline(&up, 2.5, line_col);
        c.polyline(&dn, 2.5, line_col);
    }
    c.unclip();
    encode(&c.px, W, H)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::blade::gemfan_51466;
    use crate::prop::polar::PolarSet;
    use std::path::PathBuf;

    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

    fn check(png: &[u8]) {
        assert_eq!(&png[..8], &SIG);
        // IHDR: length 13, "IHDR", width, height.
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 1200);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 800);
    }

    fn rotor() -> Rotor {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5/polars.json");
        gemfan_51466(&PolarSet::load(&p).expect("polars.json loads")).expect("gemfan")
    }

    fn series(label: &str, color: [u8; 3], f: impl Fn(f64) -> f64) -> Series {
        Series { label: label.into(), xy: (0..40).map(|i| 100.0 * 10f64.powf(i as f64 / 13.0)).map(|x| (x, f(x))).collect(), color }
    }

    #[test]
    fn png_signature_and_size() {
        let s = vec![series("RE 20K", [30, 90, 200], |x| x.log10()), series("RE 100K", [210, 60, 40], |x| 1.5 * x.log10())];
        check(&lines("T", "X", "Y", &s, true));
        check(&lines("T", "X", "Y", &s, false));
        let bands: Vec<(f64, f64)> = (0..20).map(|i| (100.0 * 2f64.powf(i as f64 / 3.0), 40.0 + i as f64)).collect();
        check(&bars("T", "HZ", "DB", &bands, &[(190.0, 62.0), (380.0, 55.0)]));
        check(&blade_views(&rotor()));
        check(&scatter("T", "X", "Y", &s));
        let cols: Vec<(f64, f64, [u8; 3])> = (2..=6).map(|b| (b as f64, 40.0 + b as f64, [84, 130, 190])).collect();
        check(&columns("T", "B", "W", &cols, 1, &[("FEASIBLE", [84, 130, 190])]));
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let nan = Series { label: "N".into(), xy: vec![(f64::NAN, 1.0), (1.0, f64::INFINITY), (-3.0, 2.0)], color: [0; 3] };
        let one = Series { label: "ONE".into(), xy: vec![(5.0, 5.0)], color: [255, 0, 0] };
        let flat = Series { label: "FLAT".into(), xy: vec![(1.0, 7.0), (2.0, 7.0), (3.0, 7.0)], color: [0, 0, 255] };
        let zero = Series { label: "ZERO".into(), xy: vec![(1.0, 0.0), (10.0, 0.0)], color: [0, 120, 0] };
        let empty = Series { label: "E".into(), xy: vec![], color: [0; 3] };
        for log in [false, true] {
            check(&lines("", "", "", &[], log));
            check(&lines("T", "X", "Y", &[empty.clone()], log));
            check(&lines("T", "X", "Y", &[nan.clone(), one.clone()], log));
            check(&lines("T", "X", "Y", &[flat.clone(), zero.clone()], log));
            check(&lines("T", "X", "Y", &[one.clone()], log));
        }
        check(&bars("", "", "", &[], &[]));
        check(&bars("T", "X", "Y", &[(f64::NAN, 1.0), (100.0, f64::NAN), (0.0, 3.0)], &[]));
        check(&bars("T", "X", "Y", &[(100.0, 50.0)], &[(100.0, 50.0)]));
        check(&bars("T", "X", "Y", &[(100.0, 50.0), (125.0, 50.0)], &[(1e9, 50.0)]));
        check(&scatter("", "", "", &[]));
        check(&scatter("T", "X", "Y", &[nan.clone(), one.clone(), empty.clone()]));
        check(&columns("", "", "", &[], 0, &[]));
        check(&columns("T", "X", "Y", &[(f64::NAN, 1.0, [0; 3]), (2.0, f64::NAN, [0; 3]), (3.0, -2.0, [0; 3]), (4.0, 0.0, [0; 3])], 2, &[]));
    }

    #[test]
    fn ticks_are_nice() {
        assert_eq!(nice_step(0.23), 0.2);
        assert_eq!(nice_step(4.0), 5.0);
        let (lo, hi, s) = nice_range(0.13, 0.87, 6.0);
        assert!(lo <= 0.13 && hi >= 0.87 && s > 0.0);
        assert_eq!(fmt_tick(0.30000000000000004, 0.1), "0.3");
        let (lo, hi, _) = nice_range(7.0, 7.0, 6.0);
        assert!(hi > lo);
    }

    /// Renders the three kinds and checks each is a non-empty PNG. Writes them to the temp dir
    /// for a visual check only when `PROP5_WRITE_SAMPLES` is set.
    #[test]
    fn write_samples() {
        let d = std::env::temp_dir();
        let write = std::env::var_os("PROP5_WRITE_SAMPLES").is_some();
        let check = |name: &str, png: Vec<u8>| {
            assert!(png.len() > 8 && png[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A], "{name} is not a PNG");
            if write {
                std::fs::write(d.join(name), &png).unwrap();
            }
        };
        let s = vec![
            series("RE 20K", [30, 90, 200], |x| 0.3 * x.log10() - 0.4),
            series("RE 100K", [210, 60, 40], |x| 0.5 * x.log10() - 0.9),
            series("RE 500K", [30, 150, 70], |x| 0.2 * x.log10() + 0.1),
        ];
        check("prop5_plot_lines.png", lines("LIFT COEFFICIENT VS REYNOLDS", "REYNOLDS NUMBER", "CL (-)", &s, true));
        let bands: Vec<(f64, f64)> = (0..24).map(|i| (50.0 * 2f64.powf(i as f64 / 3.0), 30.0 + 25.0 * (-((i as f64 - 9.0) / 5.0).powi(2)).exp())).collect();
        check("prop5_plot_bars.png", bars("HOVER SPECTRUM AT 1 M", "FREQUENCY (HZ)", "SPL (DBA)", &bands, &[(293.0, 52.0), (586.0, 47.0), (879.0, 40.0)]));
        check("prop5_plot_blade.png", blade_views(&rotor()));
    }
}
