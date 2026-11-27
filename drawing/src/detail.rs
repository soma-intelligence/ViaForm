//! Detail and partial views: a view's lines clipped to a circle (magnified details) or to a
//! polygon (partial views). Lines are cut exactly at the boundary (line pieces by their closed
//! form, arcs and cubics by bisection to 1e-6 mm).

use crate::scene::{Seg, cubic_at, polar};
use crate::views::Line2;

/// A detail view: the circle on the parent (sheet paper mm) and its letter.
pub use crate::model::DetailDef;

/// The point of `s` at parameter `t` in [0, 1].
fn at(s: &Seg, t: f64) -> [f64; 2] {
    match *s {
        Seg::Line(a, b) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t],
        Seg::Arc { c, r, a0, a1 } => polar(c, r, a0 + (a1 - a0) * t),
        Seg::Cubic(a, b, c, d) => cubic_at([a, b, c, d], t),
    }
}

/// The piece of `s` between parameters `t0` and `t1`.
fn sub(s: &Seg, t0: f64, t1: f64) -> Seg {
    match *s {
        Seg::Line(..) => Seg::Line(at(s, t0), at(s, t1)),
        Seg::Arc { c, r, a0, a1 } => Seg::Arc { c, r, a0: a0 + (a1 - a0) * t0, a1: a0 + (a1 - a0) * t1 },
        Seg::Cubic(p0, p1, p2, p3) => {
            // De Casteljau: the piece [t0, t1] of the cubic.
            let split = |p: [[f64; 2]; 4], t: f64| -> ([[f64; 2]; 4], [[f64; 2]; 4]) {
                let l = |a: [f64; 2], b: [f64; 2]| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                let (a, b, c) = (l(p[0], p[1]), l(p[1], p[2]), l(p[2], p[3]));
                let (d, e) = (l(a, b), l(b, c));
                let f = l(d, e);
                ([p[0], a, d, f], [f, e, c, p[3]])
            };
            let (_, right) = split([p0, p1, p2, p3], t0);
            let u = if t0 < 1.0 { (t1 - t0) / (1.0 - t0) } else { 1.0 };
            let (mid, _) = split(right, u.clamp(0.0, 1.0));
            Seg::Cubic(mid[0], mid[1], mid[2], mid[3])
        }
    }
}

/// Parameters where `s` crosses the boundary given by `inside`: line pieces get `exact` roots
/// when given; the others are sampled and bisected until the points differ by under 1e-6 mm.
fn crossings(s: &Seg, inside: &dyn Fn([f64; 2]) -> bool, exact: Option<Vec<f64>>) -> Vec<f64> {
    if let (Seg::Line(..), Some(ts)) = (s, exact) {
        let mut ts: Vec<f64> = ts.into_iter().filter(|t| *t > 1e-12 && *t < 1.0 - 1e-12).collect();
        ts.sort_by(f64::total_cmp);
        return ts;
    }
    let n = 512;
    let mut out = Vec::new();
    let mut prev = inside(at(s, 0.0));
    for i in 1..=n {
        let t = i as f64 / n as f64;
        let cur = inside(at(s, t));
        if cur != prev {
            let (mut lo, mut hi) = ((i - 1) as f64 / n as f64, t);
            for _ in 0..80 {
                let (a, b) = (at(s, lo), at(s, hi));
                if (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-7 {
                    break;
                }
                let m = (lo + hi) / 2.0;
                if inside(at(s, m)) == prev {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            out.push((lo + hi) / 2.0);
        }
        prev = cur;
    }
    out
}

/// The inside pieces of `s` cut at `ts`.
fn keep_inside(s: &Seg, ts: &[f64], inside: &dyn Fn([f64; 2]) -> bool, out: &mut Vec<Seg>) {
    let mut cuts = vec![0.0];
    cuts.extend_from_slice(ts);
    cuts.push(1.0);
    for w in cuts.windows(2) {
        if w[1] - w[0] < 1e-12 {
            continue;
        }
        if inside(at(s, (w[0] + w[1]) / 2.0)) {
            out.push(if w[0] == 0.0 && w[1] == 1.0 { *s } else { sub(s, w[0], w[1]) });
        }
    }
}

fn clip_with(lines: &[Line2], inside: &dyn Fn([f64; 2]) -> bool, exact: &dyn Fn([f64; 2], [f64; 2]) -> Vec<f64>) -> Vec<Line2> {
    let mut out = Vec::new();
    for l in lines {
        let mut segs = Vec::new();
        for s in &l.segs {
            let ex = if let Seg::Line(a, b) = s { Some(exact(*a, *b)) } else { None };
            let ts = crossings(s, inside, ex);
            keep_inside(s, &ts, inside, &mut segs);
        }
        if !segs.is_empty() {
            out.push(Line2 { segs, ..l.clone() });
        }
    }
    out
}

/// The parts of `lines` inside the circle at `c` of radius `r`.
pub fn clip_to_circle(lines: &[Line2], c: [f64; 2], r: f64) -> Vec<Line2> {
    let inside = |p: [f64; 2]| (p[0] - c[0]).hypot(p[1] - c[1]) <= r;
    let exact = |a: [f64; 2], b: [f64; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let f = [a[0] - c[0], a[1] - c[1]];
        let (qa, qb, qc) = (d[0] * d[0] + d[1] * d[1], 2.0 * (f[0] * d[0] + f[1] * d[1]), f[0] * f[0] + f[1] * f[1] - r * r);
        let disc = qb * qb - 4.0 * qa * qc;
        if qa < 1e-24 || disc <= 0.0 {
            return Vec::new();
        }
        let sq = disc.sqrt();
        vec![(-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa)]
    };
    clip_with(lines, &inside, &exact)
}

/// Even-odd point in polygon.
pub fn in_polygon(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            inside = !inside;
        }
    }
    inside
}

/// The parts of `lines` inside polygon `poly` (even-odd).
pub fn clip_to_polygon(lines: &[Line2], poly: &[[f64; 2]]) -> Vec<Line2> {
    let inside = |p: [f64; 2]| in_polygon(p, poly);
    let exact = |a: [f64; 2], b: [f64; 2]| {
        let mut ts = Vec::new();
        let n = poly.len();
        for i in 0..n {
            let (c, d) = (poly[i], poly[(i + 1) % n]);
            let r = [b[0] - a[0], b[1] - a[1]];
            let s = [d[0] - c[0], d[1] - c[1]];
            let den = r[0] * s[1] - r[1] * s[0];
            if den.abs() < 1e-18 {
                continue;
            }
            let q = [c[0] - a[0], c[1] - a[1]];
            let t = (q[0] * s[1] - q[1] * s[0]) / den;
            let u = (q[0] * r[1] - q[1] * r[0]) / den;
            if (0.0..=1.0).contains(&u) {
                ts.push(t);
            }
        }
        ts
    };
    clip_with(lines, &inside, &exact)
}
