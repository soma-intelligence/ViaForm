//! Copper shapes and the exact distances between them.
//!
//! Three primitives cover every item: a capsule (a segment swept by a disc: tracks, vias,
//! round and oval pads), an arc swept by a disc (arc tracks) and a filled polygon (rectangular
//! pads, keep-outs). Distances are edge to edge, negative when shapes overlap.

use crate::geom::{Bbox, Nm, Pt, V, in_polygon, octagon, point_seg, seg_seg, segments_intersect};
use std::f64::consts::{PI, TAU};

/// A circular arc through three points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcGeom {
    pub start: Pt,
    pub mid: Pt,
    pub end: Pt,
    pub c: V,
    pub rad: f64,
    pub a0: f64,
    /// Signed sweep (radians), positive counterclockwise.
    pub sweep: f64,
}

impl ArcGeom {
    /// `None` when the three points are collinear.
    pub fn new(start: Pt, mid: Pt, end: Pt) -> Option<ArcGeom> {
        let (a, b, c) = (start.v(), mid.v(), end.v());
        let d = 2.0 * (a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y));
        if d.abs() < 1e-6 {
            return None;
        }
        let (a2, b2, c2) = (a.dot(a), b.dot(b), c.dot(c));
        let ux = (a2 * (b.y - c.y) + b2 * (c.y - a.y) + c2 * (a.y - b.y)) / d;
        let uy = (a2 * (c.x - b.x) + b2 * (a.x - c.x) + c2 * (b.x - a.x)) / d;
        let ctr = V::new(ux, uy);
        let ang = |p: V| (p.y - ctr.y).atan2(p.x - ctr.x);
        let (t0, tm, t1) = (ang(a), ang(b), ang(c));
        let ccw = |from: f64, to: f64| (to - from).rem_euclid(TAU);
        let sweep = if ccw(t0, tm) <= ccw(t0, t1) { ccw(t0, t1) } else { -(TAU - ccw(t0, t1)) };
        Some(ArcGeom { start, mid, end, c: ctr, rad: a.dist(ctr), a0: t0, sweep })
    }

    pub fn contains_angle(&self, theta: f64) -> bool {
        if self.sweep >= 0.0 {
            (theta - self.a0).rem_euclid(TAU) <= self.sweep + 1e-12
        } else {
            (self.a0 - theta).rem_euclid(TAU) <= -self.sweep + 1e-12
        }
    }

    pub fn length(&self) -> f64 {
        self.rad * self.sweep.abs()
    }

    pub fn point_at(&self, t: f64) -> V {
        let a = self.a0 + self.sweep * t;
        V::new(self.c.x + self.rad * a.cos(), self.c.y + self.rad * a.sin())
    }

    /// Chord points and the largest sagitta of that polyline.
    pub fn samples(&self) -> (Vec<V>, f64) {
        let n = ((self.sweep.abs() / (PI / 8.0)).ceil() as usize).max(1);
        let pts = (0..=n).map(|k| self.point_at(k as f64 / n as f64)).collect();
        let half = self.sweep.abs() / n as f64 / 2.0;
        (pts, self.rad * (1.0 - half.cos()))
    }

    fn point_dist(&self, p: V) -> f64 {
        let theta = (p.y - self.c.y).atan2(p.x - self.c.x);
        if self.contains_angle(theta) {
            (p.dist(self.c) - self.rad).abs()
        } else {
            p.dist(self.start.v()).min(p.dist(self.end.v()))
        }
    }

    fn hits_segment(&self, a: V, b: V) -> bool {
        let d = b.sub(a);
        let f = a.sub(self.c);
        let (qa, qb, qc) = (d.dot(d), 2.0 * f.dot(d), f.dot(f) - self.rad * self.rad);
        if qa == 0.0 {
            return false;
        }
        let disc = qb * qb - 4.0 * qa * qc;
        if disc < 0.0 {
            return false;
        }
        let s = disc.sqrt();
        [(-qb - s) / (2.0 * qa), (-qb + s) / (2.0 * qa)].iter().any(|&t| {
            (0.0..=1.0).contains(&t) && {
                let p = a.add(d.scale(t));
                self.contains_angle((p.y - self.c.y).atan2(p.x - self.c.x))
            }
        })
    }

    fn seg_dist(&self, a: V, b: V) -> f64 {
        if self.hits_segment(a, b) {
            return 0.0;
        }
        let mut best = self
            .point_dist(a)
            .min(self.point_dist(b))
            .min(point_seg(self.start.v(), a, b).0)
            .min(point_seg(self.end.v(), a, b).0);
        let (dq, t) = point_seg(self.c, a, b);
        if dq >= self.rad {
            let q = a.add(b.sub(a).scale(t));
            if self.contains_angle((q.y - self.c.y).atan2(q.x - self.c.x)) {
                best = best.min(dq - self.rad);
            }
        }
        best
    }

    fn arc_dist(&self, o: &ArcGeom) -> f64 {
        // Intersection points of the two circles.
        let d = self.c.dist(o.c);
        if d > 0.0 && d <= self.rad + o.rad && d >= (self.rad - o.rad).abs() {
            let a = (self.rad * self.rad - o.rad * o.rad + d * d) / (2.0 * d);
            let h = (self.rad * self.rad - a * a).max(0.0).sqrt();
            let u = o.c.sub(self.c).unit();
            let base = self.c.add(u.scale(a));
            for s in [-1.0, 1.0] {
                let p = base.add(u.perp().scale(h * s));
                let ang = |g: &ArcGeom| (p.y - g.c.y).atan2(p.x - g.c.x);
                if self.contains_angle(ang(self)) && o.contains_angle(ang(o)) {
                    return 0.0;
                }
            }
        }
        let mut best = o
            .point_dist(self.start.v())
            .min(o.point_dist(self.end.v()))
            .min(self.point_dist(o.start.v()))
            .min(self.point_dist(o.end.v()));
        let u = o.c.sub(self.c).unit();
        for (g, other, dir) in [(self, o, u), (o, self, u.scale(-1.0))] {
            for s in [1.0, -1.0] {
                let p = g.c.add(dir.scale(g.rad * s));
                if g.contains_angle((p.y - g.c.y).atan2(p.x - g.c.x)) {
                    best = best.min(other.point_dist(p));
                }
            }
        }
        best
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Segment `a b` swept by a disc of radius `r` (nm).
    Cap { a: Pt, b: Pt, r: f64 },
    /// Arc swept by a disc of radius `r`.
    Arc { g: ArcGeom, r: f64 },
    /// Filled polygon.
    Poly { pts: Vec<Pt> },
}

impl Shape {
    pub fn bbox(&self) -> Bbox {
        match self {
            Shape::Cap { a, b, r } => Bbox::of_points(&[*a, *b]).grow(r.ceil() as Nm),
            Shape::Arc { g, r } => {
                let (pts, sag) = g.samples();
                let ip: Vec<Pt> = pts.iter().map(|p| p.round()).collect();
                Bbox::of_points(&ip).grow((r + sag).ceil() as Nm + 1)
            }
            Shape::Poly { pts } => Bbox::of_points(pts),
        }
    }

    /// Octagons whose convex hull contains the shape grown by `grow` nm.
    pub fn inflated_points(&self, grow: f64) -> Vec<Pt> {
        match self {
            Shape::Cap { a, b, r } => {
                let mut v = octagon(a.v(), r + grow).to_vec();
                if a != b {
                    v.extend(octagon(b.v(), r + grow));
                }
                v
            }
            Shape::Arc { g, r } => {
                let (pts, sag) = g.samples();
                pts.iter().flat_map(|p| octagon(*p, r + sag + grow)).collect()
            }
            Shape::Poly { pts } => pts.iter().flat_map(|p| octagon(p.v(), grow)).collect(),
        }
    }

    /// The skeleton point closest to `p` (for push directions).
    pub fn nearest_skeleton(&self, p: V) -> V {
        match self {
            Shape::Cap { a, b, .. } => {
                let (_, t) = point_seg(p, a.v(), b.v());
                a.v().add(b.v().sub(a.v()).scale(t))
            }
            Shape::Arc { g, .. } => {
                let theta = (p.y - g.c.y).atan2(p.x - g.c.x);
                if g.contains_angle(theta) {
                    V::new(g.c.x + g.rad * theta.cos(), g.c.y + g.rad * theta.sin())
                } else if p.dist(g.start.v()) <= p.dist(g.end.v()) {
                    g.start.v()
                } else {
                    g.end.v()
                }
            }
            Shape::Poly { pts } => {
                let mut best = (f64::INFINITY, pts[0].v());
                for i in 0..pts.len() {
                    let (a, b) = (pts[i].v(), pts[(i + 1) % pts.len()].v());
                    let (d, t) = point_seg(p, a, b);
                    if d < best.0 {
                        best = (d, a.add(b.sub(a).scale(t)));
                    }
                }
                best.1
            }
        }
    }
}

fn poly_edges(pts: &[Pt]) -> impl Iterator<Item = (Pt, Pt)> + '_ {
    (0..pts.len()).map(move |i| (pts[i], pts[(i + 1) % pts.len()]))
}

fn cap_poly(a: Pt, b: Pt, r: f64, pts: &[Pt]) -> f64 {
    if in_polygon(a, pts) || poly_edges(pts).any(|(c, d)| segments_intersect(a, b, c, d)) {
        return -1.0 - r;
    }
    poly_edges(pts).map(|(c, d)| seg_seg(a, b, c, d)).fold(f64::INFINITY, f64::min) - r
}

fn arc_poly(g: &ArcGeom, r: f64, pts: &[Pt]) -> f64 {
    if in_polygon(g.start, pts) {
        return -1.0 - r;
    }
    poly_edges(pts).map(|(c, d)| g.seg_dist(c.v(), d.v())).fold(f64::INFINITY, f64::min) - r
}

/// Edge-to-edge distance in nm (negative or zero when the shapes touch or overlap).
pub fn distance(s: &Shape, t: &Shape) -> f64 {
    use Shape::*;
    match (s, t) {
        (Cap { a, b, r }, Cap { a: c, b: d, r: r2 }) => seg_seg(*a, *b, *c, *d) - r - r2,
        (Cap { a, b, r }, Arc { g, r: r2 }) | (Arc { g, r: r2 }, Cap { a, b, r }) => {
            g.seg_dist(a.v(), b.v()) - r - r2
        }
        (Cap { a, b, r }, Poly { pts }) | (Poly { pts }, Cap { a, b, r }) => cap_poly(*a, *b, *r, pts),
        (Arc { g, r }, Arc { g: h, r: r2 }) => g.arc_dist(h) - r - r2,
        (Arc { g, r }, Poly { pts }) | (Poly { pts }, Arc { g, r }) => arc_poly(g, *r, pts),
        (Poly { pts }, Poly { pts: q }) => {
            if in_polygon(pts[0], q)
                || in_polygon(q[0], pts)
                || poly_edges(pts).any(|(a, b)| poly_edges(q).any(|(c, d)| segments_intersect(a, b, c, d)))
            {
                return -1.0;
            }
            poly_edges(pts)
                .flat_map(|(a, b)| poly_edges(q).map(move |(c, d)| seg_seg(a, b, c, d)))
                .fold(f64::INFINITY, f64::min)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_from_three_points() {
        let g = ArcGeom::new(Pt::new(1000, 0), Pt::new(0, 1000), Pt::new(-1000, 0)).unwrap();
        assert!((g.rad - 1000.0).abs() < 1e-6);
        assert!((g.sweep - PI).abs() < 1e-9);
        assert!((g.point_dist(V::new(0.0, 2000.0)) - 1000.0).abs() < 1e-6);
        // Below the arc the closest points are the endpoints.
        assert!((g.point_dist(V::new(0.0, -1000.0)) - 2f64.sqrt() * 1000.0).abs() < 1e-6);
        let s = Shape::Arc { g, r: 10.0 };
        let c = Shape::Cap { a: Pt::new(-3000, 1500), b: Pt::new(3000, 1500), r: 10.0 };
        assert!((distance(&s, &c) - 480.0).abs() < 1e-6);
    }

    #[test]
    fn cap_and_poly() {
        let sq = Shape::Poly { pts: vec![Pt::new(0, 0), Pt::new(100, 0), Pt::new(100, 100), Pt::new(0, 100)] };
        let c = Shape::Cap { a: Pt::new(150, 50), b: Pt::new(300, 50), r: 10.0 };
        assert!((distance(&sq, &c) - 40.0).abs() < 1e-9);
        let inside = Shape::Cap { a: Pt::new(50, 50), b: Pt::new(60, 50), r: 1.0 };
        assert!(distance(&sq, &inside) < 0.0);
    }
}
