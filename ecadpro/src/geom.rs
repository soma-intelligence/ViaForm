//! Plane geometry on `f64` millimetres: points, polylines, distances, polygons.
//! Points serialise as `{"x": mm, "y": mm}`, as in the PCB engine's JSON.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

impl P {
    pub const fn new(x: f64, y: f64) -> Self {
        P { x, y }
    }
    pub fn plus(self, o: P) -> P {
        P::new(self.x + o.x, self.y + o.y)
    }
    pub fn minus(self, o: P) -> P {
        P::new(self.x - o.x, self.y - o.y)
    }
    pub fn scale(self, k: f64) -> P {
        P::new(self.x * k, self.y * k)
    }
    pub fn dot(self, o: P) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: P) -> f64 {
        self.x * o.y - self.y * o.x
    }
    pub fn norm(self) -> f64 {
        self.x.hypot(self.y)
    }
    pub fn dist(self, o: P) -> f64 {
        self.minus(o).norm()
    }
    pub fn unit(self) -> P {
        let n = self.norm();
        if n > 0.0 {
            self.scale(1.0 / n)
        } else {
            P::new(0.0, 0.0)
        }
    }
    /// Rotated +90 degrees (counterclockwise with y up).
    pub fn perp(self) -> P {
        P::new(-self.y, self.x)
    }
    /// Rounded to whole nanometres.
    pub fn snap(self) -> P {
        P::new(
            crate::consts::snap_nm(self.x),
            crate::consts::snap_nm(self.y),
        )
    }
}

/// Total length of a polyline.
pub fn length(pts: &[P]) -> f64 {
    pts.windows(2).map(|w| w[0].dist(w[1])).sum()
}

/// Closest point on segment `ab` to `p`: (distance, parameter in 0..1).
pub fn point_segment(p: P, a: P, b: P) -> (f64, f64) {
    let ab = b.minus(a);
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 {
        (p.minus(a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.dist(a.plus(ab.scale(t))), t)
}

fn orient(a: P, b: P, c: P) -> f64 {
    b.minus(a).cross(c.minus(a))
}

/// Whether segments `ab` and `cd` cross or touch.
pub fn segments_intersect(a: P, b: P, c: P, d: P) -> bool {
    let (d1, d2, d3, d4) = (
        orient(c, d, a),
        orient(c, d, b),
        orient(a, b, c),
        orient(a, b, d),
    );
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    let on = |p: P, q: P, r: P, o: f64| o == 0.0 && point_segment(r, p, q).0 == 0.0;
    on(c, d, a, d1) || on(c, d, b, d2) || on(a, b, c, d3) || on(a, b, d, d4)
}

/// Shortest distance between segments `ab` and `cd`.
pub fn segment_segment(a: P, b: P, c: P, d: P) -> f64 {
    if segments_intersect(a, b, c, d) {
        return 0.0;
    }
    point_segment(a, c, d)
        .0
        .min(point_segment(b, c, d).0)
        .min(point_segment(c, a, b).0)
        .min(point_segment(d, a, b).0)
}

/// Distance from `p` to a polyline, with the arc-length position of the closest point.
pub fn point_polyline(p: P, pts: &[P]) -> (f64, f64) {
    let mut best = (f64::INFINITY, 0.0);
    let mut s = 0.0;
    for w in pts.windows(2) {
        let (d, t) = point_segment(p, w[0], w[1]);
        let l = w[0].dist(w[1]);
        if d < best.0 {
            best = (d, s + t * l);
        }
        s += l;
    }
    best
}

/// Point at arc length `s` along the polyline (clamped), with the unit direction there.
pub fn at_arc(pts: &[P], s: f64) -> (P, P) {
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let l = w[0].dist(w[1]);
        if acc + l >= s && l > 0.0 {
            let t = ((s - acc) / l).clamp(0.0, 1.0);
            return (
                w[0].plus(w[1].minus(w[0]).scale(t)),
                w[1].minus(w[0]).unit(),
            );
        }
        acc += l;
    }
    let n = pts.len();
    if n >= 2 {
        (pts[n - 1], pts[n - 1].minus(pts[n - 2]).unit())
    } else {
        (pts.first().copied().unwrap_or_default(), P::new(1.0, 0.0))
    }
}

/// Even-odd point-in-polygon (polygon given by its vertices, closed implicitly).
pub fn in_polygon(p: P, poly: &[P]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Distance from `p` to the polygon boundary.
pub fn polygon_boundary_distance(p: P, poly: &[P]) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| point_segment(p, poly[i], poly[(i + 1) % n]).0)
        .fold(f64::INFINITY, f64::min)
}

/// Shortest distance from segment `ab` to the polygon boundary.
pub fn segment_polygon_distance(a: P, b: P, poly: &[P]) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| segment_segment(a, b, poly[i], poly[(i + 1) % n]))
        .fold(f64::INFINITY, f64::min)
}

/// Remove consecutive duplicate points and collinear middle points.
pub fn simplify(pts: &[P]) -> Vec<P> {
    let mut out: Vec<P> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_some_and(|q| q.dist(p) < 1e-9) {
            continue;
        }
        if out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let ab = b.minus(a);
            let bp = p.minus(b);
            if ab.cross(bp).abs() <= 1e-12 * ab.norm() * bp.norm().max(1e-12) && ab.dot(bp) > 0.0 {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}
