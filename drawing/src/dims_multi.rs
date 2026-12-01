//! Ordinate and chain dimensions: one dimension, several values. Ordinates measure each point
//! from the origin (the first reference) with a 0 at the origin, texts staggered with leader
//! jogs so text boxes stay 1 mm apart; chains measure consecutive gaps along one dimension
//! line. An orphan reference turns only its own values red.

use crate::dims::{Dim, Measured, Orient, Part, TEXT_H, format_value, label, linear_items};
use crate::scene::{Anchor, CAP_OF_EM, Item, Layer, Owner, Seg};

const GAP: f64 = 1.0;

fn layer_of(m: &Measured, i: usize) -> Layer {
    if m.orphan_parts.get(i).copied().unwrap_or(false) { Layer::Orphan } else { Layer::Dim }
}

fn vertical(d: &Dim, pts: &[[f64; 2]]) -> bool {
    match d.orient {
        Some(Orient::Vertical) => true,
        Some(_) => false,
        None => {
            let (x0, x1) = (pts.iter().map(|p| p[0]).fold(f64::MAX, f64::min), pts.iter().map(|p| p[0]).fold(f64::MIN, f64::max));
            let (y0, y1) = (pts.iter().map(|p| p[1]).fold(f64::MAX, f64::min), pts.iter().map(|p| p[1]).fold(f64::MIN, f64::max));
            (y1 - y0) > (x1 - x0)
        }
    }
}

/// Text positions along the axis for the points `xs` (sorted copy kept in order), at least
/// `space` apart.
pub fn stagger(xs: &[f64], space: f64) -> Vec<f64> {
    let mut order: Vec<usize> = (0..xs.len()).collect();
    order.sort_by(|a, b| xs[*a].total_cmp(&xs[*b]));
    let mut out = xs.to_vec();
    let mut last = f64::MIN;
    for &i in &order {
        let p = xs[i].max(last + space);
        out[i] = p;
        last = p;
    }
    // Centre the shift on the points so the run does not drift one way.
    let drift = order.iter().map(|i| out[*i] - xs[*i]).sum::<f64>() / xs.len().max(1) as f64;
    let mut prev = f64::MIN;
    for &i in &order {
        let p = (out[i] - drift / 2.0).max(prev + space);
        out[i] = p;
        prev = p;
    }
    out
}

pub fn ordinate(d: &Dim, m: &Measured, pts: &[[f64; 2]], owner: &Owner, out: &mut Vec<Item>) {
    let vert = vertical(d, pts);
    // Axis coordinate along the measure, and the coordinate across where texts line up.
    let along = |p: [f64; 2]| if vert { p[1] } else { p[0] };
    let line = if vert { d.at[0] } else { d.at[1] };
    let space = TEXT_H * CAP_OF_EM + 1.0;
    let pos = stagger(&pts.iter().map(|p| along(*p)).collect::<Vec<_>>(), space);
    for (i, p) in pts.iter().enumerate() {
        // The origin is red only when it is the one gone (then every ordinate is red).
        let layer = if i == 0 {
            if !m.orphan_parts.is_empty() && m.orphan_parts.iter().all(|o| *o) { Layer::Orphan } else { Layer::Dim }
        } else {
            layer_of(m, i - 1)
        };
        let text = if i == 0 { "0".to_string() } else { format_value(m.values.get(i - 1).copied().unwrap_or(0.0), d.decimals) };
        let a = along(*p);
        let across = if vert { p[0] } else { p[1] };
        let dir = (line - across).signum();
        let q = |al: f64, ac: f64| if vert { [ac, al] } else { [al, ac] };
        let start = q(a, across + dir * GAP);
        let knee = q(a, line - dir * 4.0);
        let jog = q(pos[i], line - dir * 1.5);
        let end = q(pos[i], line);
        let mut segs = vec![Seg::Line(start, knee)];
        if (pos[i] - a).abs() > 1e-9 {
            segs.push(Seg::Line(knee, jog));
            segs.push(Seg::Line(jog, end));
        } else {
            segs.push(Seg::Line(knee, end));
        }
        out.push(Item::Path { layer, segs, closed: false, owner: owner.clone() });
        let angle = if vert { 0.0 } else { 90.0 };
        let anchor = if dir >= 0.0 { Anchor::MiddleLeft } else { Anchor::MiddleRight };
        let at = q(pos[i], line + dir * 0.5);
        out.extend(label(&[Part::Text(text)], at, TEXT_H, angle, anchor, layer, owner));
    }
}

pub fn chain(d: &Dim, m: &Measured, pts: &[[f64; 2]], owner: &Owner, out: &mut Vec<Item>) {
    let vert = vertical(d, pts);
    let on = |p: [f64; 2]| if vert { [d.at[0], p[1]] } else { [p[0], d.at[1]] };
    for i in 1..pts.len() {
        let layer = layer_of(m, i - 1);
        let v = m.values.get(i - 1).copied().unwrap_or(0.0);
        let parts = vec![Part::Text(format_value(v, d.decimals))];
        linear_items(pts[i - 1], pts[i], on(pts[i - 1]), on(pts[i]), &parts, &[], layer, owner, out);
    }
}
