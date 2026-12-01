//! Engineering-style charts drawn on a `Canvas` inside a `Rect`: line charts, histograms,
//! grouped bar charts, a colour-blind-safe palette, a stress colour map and a colour bar.
//!
//! Style: white background, thin grey grid, black axes box, one accent plus a qualitative
//! palette for multiple series, units in the axis labels.

use crate::canvas::{fit_text, text_width_w, Canvas, Path, Rect, Rgba, Stroke, TextStyle, Weight};

const TICK_SIZE: f64 = 2.1;
const LABEL_SIZE: f64 = 2.4;
const TITLE_SIZE: f64 = 3.0;

/// Twelve distinct colours, safe for common colour vision deficiencies (Okabe-Ito first, then
/// Paul Tol colours). Wraps around after 12.
pub fn palette(i: usize) -> Rgba {
    const P: [&str; 12] = [
        "#0072B2", "#E69F00", "#009E73", "#CC79A7", "#56B4E9", "#D55E00", "#332288", "#B8A200", "#882255", "#117733", "#44AA99", "#777777",
    ];
    Rgba::hex(P[i % P.len()])
}

/// Perceptual blue to red map for scalar fields (stress, error): t in 0..1, clamped.
/// Piecewise-linear through a dark blue, cyan, green, yellow, orange, dark red ramp.
pub fn colormap(t: f64) -> Rgba {
    const A: [(f64, &str); 10] = [
        (0.0, "#30123B"),
        (0.1, "#4662D7"),
        (0.2, "#36AAF9"),
        (0.35, "#1AE4B6"),
        (0.5, "#72FE5E"),
        (0.65, "#C8EF34"),
        (0.75, "#FABA39"),
        (0.85, "#F66B19"),
        (0.95, "#CB2A04"),
        (1.0, "#7A0403"),
    ];
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    for w in A.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 {
            return Rgba::hex(c0).mix(Rgba::hex(c1), (t - t0) / (t1 - t0));
        }
    }
    Rgba::hex(A[A.len() - 1].1)
}

/// Nice tick values (steps of 1, 2 or 5 times a power of ten) covering lo..hi with about
/// `target` intervals. Returns (step, ticks).
pub fn nice_ticks(lo: f64, hi: f64, target: usize) -> (f64, Vec<f64>) {
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    let span = (hi - lo).max(1e-12);
    let raw = span / target.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let step = mag * if f <= 1.0 { 1.0 } else if f <= 2.0 { 2.0 } else if f <= 5.0 { 5.0 } else { 10.0 };
    let k0 = (lo / step - 1e-9).ceil() as i64;
    let k1 = (hi / step + 1e-9).floor() as i64;
    let ticks = (k0..=k1).map(|k| clean(k as f64 * step)).collect();
    (step, ticks)
}

fn clean(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v }
}

/// Range widened to whole steps of the nice tick step.
fn nice_range(lo: f64, hi: f64, target: usize) -> (f64, f64, f64) {
    let (mut lo, mut hi) = (lo, hi);
    if !(lo.is_finite() && hi.is_finite()) {
        return (0.0, 1.0, 0.2);
    }
    if (hi - lo).abs() < 1e-12 {
        let d = if lo.abs() > 1e-12 { lo.abs() * 0.1 } else { 1.0 };
        lo -= d;
        hi += d;
    }
    let (step, _) = nice_ticks(lo, hi, target);
    ((lo / step + 1e-9).floor() * step, (hi / step - 1e-9).ceil() * step, step)
}

/// Formats a tick value with as many decimals as the step needs.
pub fn fmt_tick(v: f64, step: f64) -> String {
    let v = clean(v);
    let a = v.abs().max(step.abs());
    if a >= 1e6 || (step.abs() < 1e-4 && v != 0.0) {
        return format!("{v:.2e}");
    }
    let dec = if step >= 1.0 { 0 } else { (-step.log10()).ceil().max(0.0) as usize };
    let s = format!("{v:.dec$}");
    if s.starts_with('-') && s.trim_start_matches(['-', '0', '.']).is_empty() { s[1..].to_string() } else { s }
}

/// Axes: data ranges mapped into a plot rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Axes {
    pub plot: Rect,
    pub x: (f64, f64),
    pub y: (f64, f64),
    pub x_step: f64,
    pub y_step: f64,
}

impl Axes {
    pub fn px(&self, v: f64) -> f64 {
        self.plot.x + (v - self.x.0) / (self.x.1 - self.x.0) * self.plot.w
    }
    pub fn py(&self, v: f64) -> f64 {
        self.plot.bottom() - (v - self.y.0) / (self.y.1 - self.y.0) * self.plot.h
    }
}

fn ticks_in(r: (f64, f64), step: f64) -> Vec<f64> {
    let k0 = (r.0 / step - 1e-9).ceil() as i64;
    let k1 = (r.1 / step + 1e-9).floor() as i64;
    (k0..=k1).map(|k| clean(k as f64 * step)).collect()
}

/// Lays out title, axis labels and tick labels in `rect`, draws grid, box and labels, and
/// returns the axes. `x_ticks` false hides the numeric x ticks (bar charts).
fn draw_frame(c: &mut Canvas, rect: Rect, title: &str, x_label: &str, y_label: &str, x: (f64, f64, f64), y: (f64, f64, f64), x_ticks: bool) -> Axes {
    let yt = ticks_in((y.0, y.1), y.2);
    let yw = yt.iter().map(|v| text_width_w(TICK_SIZE, &fmt_tick(*v, y.2), Weight::Regular)).fold(0.0, f64::max);
    let top = if title.is_empty() { 2.0 } else { TITLE_SIZE * 2.4 };
    let left = yw + 2.5 + if y_label.is_empty() { 0.0 } else { LABEL_SIZE * 1.8 };
    let bottom = TICK_SIZE * 2.4 + if x_label.is_empty() { 0.0 } else { LABEL_SIZE * 2.0 };
    let plot = rect.inset4(left, top, 3.0, bottom);
    let ax = Axes { plot, x: (x.0, x.1), y: (y.0, y.1), x_step: x.2, y_step: y.2 };
    c.rect_r(plot, Some(Rgba::WHITE), None);
    let grid = Stroke::new(0.1, Rgba::grey(0.86));
    let tick = TextStyle::new(TICK_SIZE).color(Rgba::grey(0.2));
    for v in &yt {
        let yy = ax.py(*v);
        c.line((plot.x, yy), (plot.right(), yy), &grid);
        c.text(plot.x - 1.5, yy, &fmt_tick(*v, y.2), &tick.clone().right().middle());
    }
    if x_ticks {
        for v in ticks_in((x.0, x.1), x.2) {
            let xx = ax.px(v);
            c.line((xx, plot.y), (xx, plot.bottom()), &grid);
            c.text(xx, plot.bottom() + TICK_SIZE * 1.5, &fmt_tick(v, x.2), &tick.clone().centre());
        }
    }
    c.rect_r(plot, None, Some(&Stroke::new(0.25, Rgba::BLACK)));
    if !title.is_empty() {
        let t = fit_text(TITLE_SIZE, title, rect.w, Weight::Bold);
        c.text(rect.x, rect.y + TITLE_SIZE * 1.1, &t, &TextStyle::new(TITLE_SIZE).bold());
    }
    if !x_label.is_empty() {
        c.text(plot.x + plot.w / 2.0, rect.bottom() - 0.6, x_label, &TextStyle::new(LABEL_SIZE).centre().color(Rgba::grey(0.1)));
    }
    if !y_label.is_empty() {
        c.text(rect.x + LABEL_SIZE * 0.85, plot.y + plot.h / 2.0, y_label, &TextStyle::new(LABEL_SIZE).centre().color(Rgba::grey(0.1)).rot(90.0));
    }
    ax
}

/// Draws vertical marker lines with labels written upwards along them, inside the plot.
fn draw_vlines(c: &mut Canvas, ax: &Axes, vlines: &[(f64, String)]) {
    let st = Stroke::new(0.25, Rgba::grey(0.2)).dashed(&[1.5, 1.0]);
    for (v, label) in vlines {
        if *v < ax.x.0 || *v > ax.x.1 {
            continue;
        }
        let x = ax.px(*v);
        c.line((x, ax.plot.y), (x, ax.plot.bottom()), &st);
        if !label.is_empty() {
            let t = fit_text(TICK_SIZE, label, ax.plot.h - 3.0, Weight::Regular);
            c.text(x - 0.8, ax.plot.y + 1.5, &t, &TextStyle::new(TICK_SIZE).right().rot(90.0).color(Rgba::grey(0.2)));
        }
    }
}

/// Legend box in the top-right corner of the plot. Items: (colour, dashed, label).
fn draw_legend(c: &mut Canvas, ax: &Axes, items: &[(Rgba, bool, String)], bars: bool) {
    if items.is_empty() {
        return;
    }
    let s = TICK_SIZE;
    let pitch = s * 1.55;
    let sw = 6.0;
    let maxw = ax.plot.w * 0.5;
    let tw = items.iter().map(|i| text_width_w(s, &i.2, Weight::Regular)).fold(0.0, f64::max).min(maxw);
    let w = sw + 1.5 + tw + 3.0;
    let h = pitch * items.len() as f64 + 1.5;
    let x = ax.plot.right() - w - 1.5;
    let y = ax.plot.y + 1.5;
    c.rect(x, y, w, h, Some(Rgba::WHITE.alpha(0.92)), Some(&Stroke::new(0.1, Rgba::grey(0.6))));
    for (i, (col, dashed, label)) in items.iter().enumerate() {
        let yy = y + 0.75 + pitch * (i as f64 + 0.5);
        if bars {
            c.rect(x + 1.5, yy - s * 0.35, sw - 1.5, s * 0.7, Some(*col), None);
        } else {
            let mut st = Stroke::new(0.45, *col);
            if *dashed {
                st = st.dashed(&[1.5, 0.8]);
            }
            c.line((x + 1.5, yy), (x + sw, yy), &st);
        }
        let t = fit_text(s, label, tw, Weight::Regular);
        c.text(x + sw + 1.5, yy, &t, &TextStyle::new(s).middle());
    }
}

/// One data series of a line chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    /// Non-finite values break the line.
    pub points: Vec<(f64, f64)>,
    /// None uses the palette colour of the series index.
    pub color: Option<Rgba>,
    pub dashed: bool,
    /// Line width in mm.
    pub width: f64,
    /// Small dots on the data points.
    pub marker: bool,
}

impl Series {
    pub fn new(name: &str, points: Vec<(f64, f64)>) -> Series {
        Series { name: name.to_string(), points, color: None, dashed: false, width: 0.35, marker: false }
    }
    pub fn color(mut self, c: Rgba) -> Self {
        self.color = Some(c);
        self
    }
    pub fn dashed(mut self) -> Self {
        self.dashed = true;
        self
    }
    pub fn markers(mut self) -> Self {
        self.marker = true;
        self
    }
}

/// Line chart with optional vertical markers, horizontal bands and legend.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineChart {
    pub title: String,
    /// Include the unit, for example "Time (s)".
    pub x_label: String,
    pub y_label: String,
    pub series: Vec<Series>,
    /// Vertical lines (x, label).
    pub vlines: Vec<(f64, String)>,
    /// Horizontal bands (y low, y high, label), for example an allowed range.
    pub hbands: Vec<(f64, f64, String)>,
    pub x_range: Option<(f64, f64)>,
    pub y_range: Option<(f64, f64)>,
    pub legend: bool,
}

fn data_range(vals: impl Iterator<Item = f64>) -> (f64, f64) {
    let mut r = (f64::INFINITY, f64::NEG_INFINITY);
    for v in vals.filter(|v| v.is_finite()) {
        r = (r.0.min(v), r.1.max(v));
    }
    if r.0 > r.1 { (0.0, 1.0) } else { r }
}

fn range_with(given: Option<(f64, f64)>, data: (f64, f64), target: usize) -> (f64, f64, f64) {
    match given {
        Some((a, b)) if b > a => (a, b, nice_ticks(a, b, target).0),
        _ => nice_range(data.0, data.1, target),
    }
}

impl LineChart {
    /// Draws the chart inside `rect`. Returns the axes for extra annotations.
    pub fn draw(&self, c: &mut Canvas, rect: Rect) -> Axes {
        let xs = data_range(self.series.iter().flat_map(|s| s.points.iter().map(|p| p.0)));
        let mut ys = data_range(self.series.iter().flat_map(|s| s.points.iter().map(|p| p.1)));
        for b in &self.hbands {
            ys = (ys.0.min(b.0.min(b.1)), ys.1.max(b.0.max(b.1)));
        }
        let xt = ((rect.w / 18.0).round() as usize).clamp(3, 10);
        let yt = ((rect.h / 14.0).round() as usize).clamp(3, 8);
        let x = match self.x_range {
            Some((a, b)) if b > a => (a, b, nice_ticks(a, b, xt).0),
            _ => {
                // Time-like axes look best tight to the data on the left.
                let (lo, hi, st) = nice_range(xs.0, xs.1, xt);
                (lo, hi, st)
            }
        };
        let y = range_with(self.y_range, ys, yt);
        let ax = draw_frame(c, rect, &self.title, &self.x_label, &self.y_label, x, y, true);
        let p = ax.plot;
        c.push_clip_rect(p.x, p.y, p.w, p.h);
        for (lo, hi, label) in &self.hbands {
            let (y0, y1) = (ax.py(lo.max(*hi)), ax.py(lo.min(*hi)));
            c.rect(p.x, y0, p.w, y1 - y0, Some(Rgba::hex("#2da44e").alpha(0.10)), None);
            let edge = Stroke::new(0.12, Rgba::hex("#2da44e").alpha(0.6));
            c.line((p.x, y0), (p.right(), y0), &edge);
            c.line((p.x, y1), (p.right(), y1), &edge);
            if !label.is_empty() {
                c.text(p.x + 1.5, y0 + TICK_SIZE * 1.2, label, &TextStyle::new(TICK_SIZE).color(Rgba::hex("#1a7f37")));
            }
        }
        for (i, s) in self.series.iter().enumerate() {
            let col = s.color.unwrap_or_else(|| palette(i));
            let mut st = Stroke::new(s.width, col).rounded();
            if s.dashed {
                st = st.dashed(&[2.0, 1.2]);
            }
            let mut path = Path::new();
            let mut pen = false;
            for &(xv, yv) in &s.points {
                if !(xv.is_finite() && yv.is_finite()) {
                    pen = false;
                    continue;
                }
                let (px, py) = (ax.px(xv), ax.py(yv));
                if pen {
                    path.line_to(px, py);
                } else {
                    path.move_to(px, py);
                    pen = true;
                }
            }
            c.stroke_path(path, &st);
            if s.marker {
                for &(xv, yv) in s.points.iter().filter(|p| p.0.is_finite() && p.1.is_finite()) {
                    c.circle(ax.px(xv), ax.py(yv), (s.width * 1.6).max(0.45), Some(col), None);
                }
            }
        }
        c.pop_clip();
        draw_vlines(c, &ax, &self.vlines);
        if self.legend {
            let items: Vec<(Rgba, bool, String)> = self
                .series
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.name.is_empty())
                .map(|(i, s)| (s.color.unwrap_or_else(|| palette(i)), s.dashed, s.name.clone()))
                .collect();
            draw_legend(c, &ax, &items, false);
        }
        ax
    }
}

/// Histogram of pre-binned counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    pub title: String,
    pub x_label: String,
    /// (low edge, high edge, count).
    pub bins: Vec<(f64, f64, f64)>,
    pub color: Rgba,
    pub vlines: Vec<(f64, String)>,
}

impl Default for Histogram {
    fn default() -> Self {
        Histogram { title: String::new(), x_label: String::new(), bins: Vec::new(), color: palette(0), vlines: Vec::new() }
    }
}

impl Histogram {
    /// Bins raw values into `n` equal bins between their min and max.
    pub fn from_values(values: &[f64], n: usize) -> Vec<(f64, f64, f64)> {
        let (lo, hi) = data_range(values.iter().copied());
        let n = n.max(1);
        let w = ((hi - lo) / n as f64).max(1e-12);
        let mut counts = vec![0.0; n];
        for v in values.iter().filter(|v| v.is_finite()) {
            let k = (((v - lo) / w).floor() as usize).min(n - 1);
            counts[k] += 1.0;
        }
        (0..n).map(|i| (lo + w * i as f64, lo + w * (i + 1) as f64, counts[i])).collect()
    }

    pub fn draw(&self, c: &mut Canvas, rect: Rect) -> Axes {
        let xs = data_range(self.bins.iter().flat_map(|b| [b.0, b.1]).chain(self.vlines.iter().map(|v| v.0)));
        let ymax = self.bins.iter().map(|b| b.2).fold(0.0, f64::max).max(1.0);
        let xt = ((rect.w / 18.0).round() as usize).clamp(3, 10);
        let yt = ((rect.h / 14.0).round() as usize).clamp(3, 8);
        let x = nice_range(xs.0, xs.1, xt);
        let (_, yhi, ystep) = nice_range(0.0, ymax * 1.06, yt);
        let ystep = if ymax <= 10.0 { ystep.max(1.0) } else { ystep };
        let ax = draw_frame(c, rect, &self.title, &self.x_label, "Count", x, (0.0, yhi.max(ystep), ystep), true);
        let fill = self.color.tint(0.45);
        let edge = Stroke::new(0.15, self.color.mix(Rgba::BLACK, 0.3));
        for &(lo, hi, n) in &self.bins {
            if n <= 0.0 {
                continue;
            }
            let (x0, x1) = (ax.px(lo), ax.px(hi));
            let y0 = ax.py(n);
            c.rect(x0, y0, x1 - x0, ax.plot.bottom() - y0, Some(fill), Some(&edge));
        }
        c.line((ax.plot.x, ax.plot.bottom()), (ax.plot.right(), ax.plot.bottom()), &Stroke::new(0.25, Rgba::BLACK));
        draw_vlines(c, &ax, &self.vlines);
        ax
    }
}

/// Grouped bar chart: one group per label, one bar per series in each group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarChart {
    pub title: String,
    /// Category labels (one group each).
    pub labels: Vec<String>,
    /// values[series][category].
    pub values: Vec<Vec<f64>>,
    /// Series names (legend shown when more than one).
    pub series: Vec<String>,
    pub y_label: String,
    /// Horizontal reference line (y, label), for example a limit.
    pub ref_line: Option<(f64, String)>,
}

impl BarChart {
    pub fn draw(&self, c: &mut Canvas, rect: Rect) -> Axes {
        let ncat = self.labels.len().max(self.values.iter().map(|v| v.len()).max().unwrap_or(0)).max(1);
        let nser = self.values.len().max(1);
        let mut ys = data_range(self.values.iter().flatten().copied().chain(self.ref_line.iter().map(|r| r.0)));
        ys = (ys.0.min(0.0) * 1.06, ys.1.max(0.0) * 1.06);
        let yt = ((rect.h / 14.0).round() as usize).clamp(3, 8);
        let y = nice_range(ys.0, ys.1, yt);
        let ax = draw_frame(c, rect, &self.title, "", &self.y_label, (0.0, ncat as f64, 1.0), y, false);
        let gw = ax.plot.w / ncat as f64;
        let bw = gw * 0.75 / nser as f64;
        let zero = ax.py(0.0);
        for (si, vals) in self.values.iter().enumerate() {
            let col = if nser == 1 { palette(0) } else { palette(si) };
            for (ci, v) in vals.iter().enumerate().take(ncat) {
                if !v.is_finite() {
                    continue;
                }
                let x = ax.plot.x + gw * ci as f64 + gw * 0.125 + bw * si as f64;
                let yv = ax.py(*v);
                let (y0, y1) = (yv.min(zero), yv.max(zero));
                c.rect(x, y0, bw * 0.92, (y1 - y0).max(0.05), Some(col), None);
            }
        }
        c.line((ax.plot.x, zero), (ax.plot.right(), zero), &Stroke::new(0.25, Rgba::BLACK));
        let ts = TextStyle::new(TICK_SIZE).centre().color(Rgba::grey(0.2));
        for (ci, l) in self.labels.iter().enumerate().take(ncat) {
            let t = fit_text(TICK_SIZE, l, gw - 1.0, Weight::Regular);
            c.text(ax.plot.x + gw * (ci as f64 + 0.5), ax.plot.bottom() + TICK_SIZE * 1.5, &t, &ts);
        }
        if let Some((v, label)) = &self.ref_line {
            let yy = ax.py(*v);
            let red = Rgba::hex("#d1242f");
            c.line((ax.plot.x, yy), (ax.plot.right(), yy), &Stroke::new(0.3, red).dashed(&[2.0, 1.0]));
            if !label.is_empty() {
                c.text(ax.plot.x + 1.5, yy - 0.8, label, &TextStyle::new(TICK_SIZE).color(red));
            }
        }
        if self.series.len() > 1 {
            let items: Vec<(Rgba, bool, String)> = self.series.iter().enumerate().map(|(i, s)| (palette(i), false, s.clone())).collect();
            draw_legend(c, &ax, &items, true);
        }
        ax
    }
}

/// Colour bar for `colormap`: vertical when the rect is taller than wide (max at the top),
/// otherwise horizontal (min on the left). Ticks and the label go to the right or below, so
/// leave about 14 mm on that side.
pub fn color_bar(c: &mut Canvas, rect: Rect, min: f64, max: f64, label: &str) {
    let n = 96;
    let vertical = rect.h > rect.w;
    for i in 0..n {
        let t = (i as f64 + 0.5) / n as f64;
        let col = colormap(t);
        if vertical {
            let h = rect.h / n as f64;
            let y = rect.bottom() - h * (i + 1) as f64;
            c.rect(rect.x, y - 0.02, rect.w, h + 0.04, Some(col), None);
        } else {
            let w = rect.w / n as f64;
            c.rect(rect.x + w * i as f64 - 0.02, rect.y, w + 0.04, rect.h, Some(col), None);
        }
    }
    c.rect_r(rect, None, Some(&Stroke::new(0.18, Rgba::BLACK)));
    let (lo, hi) = if max > min { (min, max) } else { (min, min + 1.0) };
    let len = if vertical { rect.h } else { rect.w };
    let (step, ticks) = nice_ticks(lo, hi, ((len / 12.0).round() as usize).clamp(2, 8));
    let ts = TextStyle::new(TICK_SIZE).color(Rgba::grey(0.15));
    let tk = Stroke::new(0.18, Rgba::BLACK);
    let mut wmax: f64 = 0.0;
    for v in ticks {
        let f = (v - lo) / (hi - lo);
        let s = fmt_tick(v, step);
        if vertical {
            let y = rect.bottom() - f * rect.h;
            c.line((rect.right(), y), (rect.right() + 1.0, y), &tk);
            c.text(rect.right() + 1.6, y, &s, &ts.clone().middle());
            wmax = wmax.max(text_width_w(TICK_SIZE, &s, Weight::Regular));
        } else {
            let x = rect.x + f * rect.w;
            c.line((x, rect.bottom()), (x, rect.bottom() + 1.0), &tk);
            c.text(x, rect.bottom() + 1.4 + TICK_SIZE, &s, &ts.clone().centre());
        }
    }
    if !label.is_empty() {
        if vertical {
            c.text(rect.right() + 3.0 + wmax + LABEL_SIZE, rect.y + rect.h / 2.0, label, &TextStyle::new(LABEL_SIZE).centre().rot(90.0));
        } else {
            c.text(rect.x + rect.w / 2.0, rect.bottom() + 2.0 + TICK_SIZE * 2.0 + LABEL_SIZE, label, &TextStyle::new(LABEL_SIZE).centre());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::{sheet, table, Format, TitleBlock, DimStyle, dim_linear};

    fn demo() -> Canvas {
        let accent = Rgba::hex("#1f6feb");
        let tb = TitleBlock { title: "Simulation results".into(), drawing_no: "VF-0001-SIM".into(), sheet: (2, 3), ..Default::default() };
        let (mut c, free) = sheet(Format::A3, &tb, accent);
        let (top, bottom) = free.split_y(0.5, 8.0);
        let (a, b) = top.split_x(0.5, 10.0);
        let t: Vec<f64> = (0..=200).map(|i| i as f64 * 0.05).collect();
        LineChart {
            title: "Joint angle".into(),
            x_label: "Time (s)".into(),
            y_label: "Angle (deg)".into(),
            series: (0..4)
                .map(|k| Series::new(&format!("Joint {}", k + 1), t.iter().map(|&x| (x, 40.0 * (x + k as f64).sin() + 5.0 * k as f64)).collect()))
                .chain([Series::new("Target", vec![(0.0, 30.0), (10.0, 30.0)]).dashed().color(Rgba::BLACK)])
                .collect(),
            vlines: vec![(2.5, "contact".into()), (7.0, "release".into())],
            hbands: vec![(-20.0, 20.0, "safe range".into())],
            legend: true,
            ..Default::default()
        }
        .draw(&mut c, a);
        let vals: Vec<f64> = (0..500).map(|i| ((i * 7919) % 1000) as f64 / 1000.0 * 3.0 + ((i * 31) % 17) as f64 * 0.1).collect();
        Histogram { title: "Clearance".into(), x_label: "Gap (mm)".into(), bins: Histogram::from_values(&vals, 24), vlines: vec![(0.5, "min".into())], ..Default::default() }.draw(&mut c, b);
        let (d, e) = bottom.split_x(0.6, 10.0);
        BarChart {
            title: "Tendon forces".into(),
            labels: (1..=6).map(|i| format!("T{i}")).collect(),
            values: vec![vec![12.0, 30.0, 22.0, 8.0, 41.0, 17.0], vec![10.0, 28.0, 25.0, 9.0, 37.0, -4.0]],
            series: vec!["Grip".into(), "Pinch".into()],
            y_label: "Force (N)".into(),
            ref_line: Some((35.0, "limit 35 N".into())),
        }
        .draw(&mut c, d);
        color_bar(&mut c, Rect::new(e.x + 5.0, e.y + 5.0, 6.0, e.h - 10.0), 0.0, 48.0, "Von Mises stress (MPa)");
        color_bar(&mut c, Rect::new(e.x + 40.0, e.y + 10.0, e.w - 50.0, 5.0), -1.0, 1.0, "Strain (%)");
        table(&mut c, e.x + 40.0, e.y + 35.0, e.w - 50.0, &["Check", "Value"], &[vec!["Max stress".into(), "48.0".into()]], &[2.0, 1.0], 2.4, accent);
        dim_linear(&mut c, (e.x + 40.0, e.y + 60.0), (e.right() - 10.0, e.y + 60.0), 4.0, "width", &DimStyle::default());
        c
    }

    #[test]
    fn ticks() {
        let (s, t) = nice_ticks(0.0, 10.0, 5);
        assert_eq!(s, 2.0);
        assert_eq!(t, vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
        assert_eq!(fmt_tick(0.25, 0.05), "0.25");
        assert_eq!(fmt_tick(-0.0, 1.0), "0");
        assert_eq!(fmt_tick(1500.0, 500.0), "1500");
    }

    #[test]
    fn colours() {
        assert_ne!(palette(0), palette(1));
        assert_eq!(palette(12), palette(0));
        let a = colormap(0.0).to_u8();
        let b = colormap(1.0).to_u8();
        assert!(a[2] > a[0] && b[0] > b[2]);
    }

    #[test]
    fn charts_png_pdf_deterministic() {
        let dir = std::env::temp_dir().join("viaform_report_chart_test");
        let c = demo();
        c.to_png(&dir.join("charts.png"), 110.0).unwrap();
        c.to_pdf(&dir.join("a.pdf"), "Charts").unwrap();
        demo().to_pdf(&dir.join("b.pdf"), "Charts").unwrap();
        let (a, b) = (std::fs::read(dir.join("a.pdf")).unwrap(), std::fs::read(dir.join("b.pdf")).unwrap());
        assert!(dir.join("charts.png").exists());
        assert!(a.starts_with(b"%PDF"));
        assert_eq!(a, b);
    }

    #[test]
    #[ignore]
    fn write_chart_demo() {
        let out = std::env::var("VIAFORM_DEMO_OUT").unwrap_or_else(|_| std::env::temp_dir().join("chart_demo").display().to_string());
        let c = demo();
        c.to_png(std::path::Path::new(&format!("{out}.png")), 150.0).unwrap();
        let mut p = crate::pdf::Pdf::new("Chart demo");
        p.add_page_titled(crate::sheet::tests_demo(), "Drawing");
        p.add_page_titled(c, "Charts");
        p.write(std::path::Path::new(&format!("{out}.pdf"))).unwrap();
    }
}
