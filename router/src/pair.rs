//! Differential pairs: the two lines are built as offsets of one centreline at half the
//! pitch (gap plus width), so the gap holds by construction, and they push together as one
//! rank-0 head. The routed pair is checked with `viaform-ecadpro`'s pair check.

use crate::geom::{Nm, Posture, Pt, dogleg, offset, simplify, to_mm};
use viaform_ecadpro::diffpair::{self, Report, Route, Rule};
use viaform_ecadpro::geom::P;
use viaform_ecadpro::impedance::Method;

/// Both lines of a pair for a centreline from the start midpoint to `cursor`.
pub fn pair_heads(start_p: Pt, start_n: Pt, cursor: Pt, width: Nm, gap: Nm, posture: Posture) -> (Vec<Pt>, Vec<Pt>) {
    let mid = Pt::new((start_p.x + start_n.x).div_euclid(2), (start_p.y + start_n.y).div_euclid(2));
    let c = dogleg(mid, cursor, posture);
    if c.len() < 2 {
        return (vec![start_p], vec![start_n]);
    }
    let d = (gap + width) as f64 / 2.0;
    let (l, r) = (offset(&c, d), offset(&c, -d));
    let cost = |a: &[Pt], b: &[Pt]| start_p.dist(a[0]) + start_n.dist(b[0]);
    let (op, on) = if cost(&l, &r) <= cost(&r, &l) { (l, r) } else { (r, l) };
    let join = |s: Pt, o: &[Pt]| {
        let mut v = dogleg(s, o[0], Posture::DiagonalFirst);
        v.extend_from_slice(&o[1..]);
        simplify(&v)
    };
    (join(start_p, &op), join(start_n, &on))
}

pub fn to_p(pts: &[Pt]) -> Vec<P> {
    pts.iter().map(|p| P::new(to_mm(p.x), to_mm(p.y))).collect()
}

/// A rule with only the gap set (skew and uncoupled length unconstrained).
pub fn gap_rule(gap: Nm) -> Rule {
    Rule {
        z_diff: None,
        z_tolerance_pct: 10.0,
        gap: to_mm(gap),
        gap_tolerance: None,
        max_uncoupled: 1e9,
        max_skew: 1e9,
        max_phase_skew: None,
    }
}

/// `viaform-ecadpro` pair check of two centrelines.
pub fn check(p: &[Pt], n: &[Pt], width: Nm, rule: &Rule) -> Result<Report, String> {
    let route = Route { p: to_p(p), n: to_p(n), width: to_mm(width), width_n: None, layer: None };
    diffpair::check(&route, rule, None, Method::Formula, 1e9)
}
