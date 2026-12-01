//! Smoothing: shorten a line after a shove or a walkaround without new collisions.
//!
//! Pass 1 replaces any run of points by a single 45 degree dogleg when that is shorter and
//! clear (this removes detours and cuts corners). Pass 2 mitres the right-angle corners that
//! are left with the largest clear 45 degree chamfer.

use crate::geom::{Pt, dogleg, polyline_length, simplify, Posture};
use crate::view::View;
use crate::walk::Track;

fn clear(v: &View, t: &Track, pts: &[Pt]) -> bool {
    v.polyline_clear(pts, t.width, t.layer, t.net)
}

fn shortcut_pass(v: &View, t: &Track, pts: &[Pt], locked_ends: bool) -> (Vec<Pt>, bool) {
    let n = pts.len();
    let mut out = vec![pts[0]];
    let mut changed = false;
    let mut i = 0;
    let (first, last) = if locked_ends { (1, n - 2) } else { (0, n - 1) };
    while i < n - 1 {
        let mut jumped = false;
        let top = if i >= first { last } else { i + 1 };
        for j in (i + 2..=top).rev() {
            let sub = polyline_length(&pts[i..=j]);
            for p in [Posture::DiagonalFirst, Posture::StraightFirst] {
                let cand = dogleg(pts[i], pts[j], p);
                let l = polyline_length(&cand);
                let better = l < sub - 1.0 || (l <= sub + 0.5 && cand.len() < j - i + 1);
                if better && clear(v, t, &cand) {
                    out.extend_from_slice(&cand[1..]);
                    i = j;
                    jumped = true;
                    changed = true;
                    break;
                }
            }
            if jumped {
                break;
            }
        }
        if !jumped {
            out.push(pts[i + 1]);
            i += 1;
        }
    }
    (simplify(&out), changed)
}

fn unit_step(a: Pt, b: Pt) -> Option<Pt> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    (dx == 0 || dy == 0 || dx.abs() == dy.abs()).then(|| Pt::new(dx.signum(), dy.signum()))
}

fn mitre_pass(v: &View, t: &Track, pts: &[Pt]) -> Vec<Pt> {
    let mut pts = pts.to_vec();
    let mut i = 1;
    while i + 1 < pts.len() {
        let (a, c, b) = (pts[i - 1], pts[i], pts[i + 1]);
        let (Some(u), Some(w)) = (unit_step(c, a), unit_step(c, b)) else {
            i += 1;
            continue;
        };
        // Right angle between the two legs.
        if u.x * w.x + u.y * w.y != 0 {
            i += 1;
            continue;
        }
        let steps_a = (c.x - a.x).abs().max((c.y - a.y).abs());
        let steps_b = (c.x - b.x).abs().max((c.y - b.y).abs());
        let mut k = steps_a.min(steps_b) / 2;
        let mut done = false;
        while k >= 50_000 / (u.x.abs() + u.y.abs()).max(1) && k > 0 {
            let c1 = Pt::new(c.x + u.x * k, c.y + u.y * k);
            let c2 = Pt::new(c.x + w.x * k, c.y + w.y * k);
            if clear(v, t, &[a, c1, c2, b]) {
                pts.splice(i..=i, [c1, c2]);
                done = true;
                break;
            }
            k /= 2;
        }
        i += if done { 2 } else { 1 };
    }
    simplify(&pts)
}

/// Smoothed copy of `pts` (endpoints kept).
pub fn smooth(v: &View, t: &Track, pts: &[Pt]) -> Vec<Pt> {
    smooth_with(v, t, pts, false)
}

/// With `locked_ends`, the first and last legs keep their course (no shortcut starts at the
/// first point or ends at the last one); their corners may still be mitred.
pub fn smooth_with(v: &View, t: &Track, pts: &[Pt], locked_ends: bool) -> Vec<Pt> {
    let mut cur = simplify(pts);
    if cur.len() < 3 {
        return cur;
    }
    for _ in 0..4 {
        if locked_ends && cur.len() < 4 {
            break;
        }
        let (next, changed) = shortcut_pass(v, t, &cur, locked_ends);
        cur = next;
        if !changed || cur.len() < 3 {
            break;
        }
    }
    mitre_pass(v, t, &cur)
}
