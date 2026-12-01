//! Signed distance shapes: primitives, booleans (sharp and smooth), offsets and placements.
//!
//! Every shape carries a box that holds its inside, so unions and differences skip children
//! that cannot change the answer at a point (the box distance is a lower bound of the child's
//! distance). The fields are true distances for the primitives and bounds (Lipschitz at most
//! about 1.5) after smooth booleans and tapers; the mesher only needs the sign and a bound.

use std::sync::Arc;

use crate::geom::*;

pub type Field = Arc<dyn Fn(V3) -> f64 + Send + Sync>;

#[derive(Clone)]
pub struct Shape {
    pub f: Field,
    pub b: Aabb,
}

const HUGE: f64 = 1.0e5;

impl Shape {
    pub fn new(b: Aabb, f: impl Fn(V3) -> f64 + Send + Sync + 'static) -> Shape {
        Shape { f: Arc::new(f), b }
    }
    #[inline]
    pub fn d(&self, p: V3) -> f64 {
        (self.f)(p)
    }
    /// The whole of space (identity of intersection).
    pub fn everything() -> Shape {
        Shape::new(Aabb::new([-HUGE; 3], [HUGE; 3]), |_| -HUGE)
    }
    /// Nothing (identity of union).
    pub fn nothing() -> Shape {
        Shape::new(Aabb::new([0.0; 3], [0.0; 3]), |_| HUGE)
    }
    pub fn is_nothing(&self) -> bool {
        self.b.min == [0.0; 3] && self.b.max == [0.0; 3] && self.d([0.0; 3]) >= HUGE
    }

    /// This shape placed by `pose` (shape frame to parent frame).
    pub fn at(&self, pose: Pose) -> Shape {
        let inv = pose.inverse();
        let f = self.f.clone();
        Shape::new(self.b.transformed(&pose), move |p| f(inv.point(p)))
    }
    pub fn moved(&self, t: V3) -> Shape {
        self.at(Pose::trans(t))
    }
    pub fn offset(&self, r: f64) -> Shape {
        let f = self.f.clone();
        Shape::new(self.b.pad(r.max(0.0)), move |p| f(p) - r)
    }
    /// A wall of thickness `t` centred on the surface.
    pub fn shell(&self, t: f64) -> Shape {
        let f = self.f.clone();
        Shape::new(self.b.pad(t), move |p| f(p).abs() - 0.5 * t)
    }
    pub fn union(&self, o: &Shape) -> Shape {
        union(vec![self.clone(), o.clone()])
    }
    pub fn minus(&self, o: &Shape) -> Shape {
        if o.is_nothing() {
            return self.clone();
        }
        let (a, b) = (self.f.clone(), o.clone());
        Shape::new(self.b, move |p| {
            let da = a(p);
            if b.b.distance(p) > -da {
                return da;
            }
            da.max(-b.d(p))
        })
    }
    pub fn and(&self, o: &Shape) -> Shape {
        let (a, b) = (self.f.clone(), o.f.clone());
        let bb = Aabb::new([0, 1, 2].map(|i| self.b.min[i].max(o.b.min[i])), [0, 1, 2].map(|i| self.b.max[i].min(o.b.max[i])));
        let ob = o.b;
        Shape::new(bb, move |p| {
            let da = a(p);
            let lb = ob.distance(p);
            if lb > 0.0 && lb > da {
                return lb;
            }
            da.max(b(p))
        })
    }
    pub fn smooth_union(&self, o: &Shape, k: f64) -> Shape {
        let (a, b) = (self.clone(), o.clone());
        Shape::new(self.b.union(&o.b).pad(k), move |p| {
            let (ba, bb) = (a.b.distance(p), b.b.distance(p));
            if ba > bb + k {
                return b.d(p).min(ba);
            }
            if bb > ba + k {
                return a.d(p).min(bb);
            }
            smin(a.d(p), b.d(p), k)
        })
    }
    pub fn smooth_minus(&self, o: &Shape, k: f64) -> Shape {
        let (a, b) = (self.f.clone(), o.clone());
        Shape::new(self.b, move |p| {
            let da = a(p);
            if b.b.distance(p) > -da + k {
                return da;
            }
            -smin(-da, b.d(p), k)
        })
    }
    pub fn smooth_and(&self, o: &Shape, k: f64) -> Shape {
        let (a, b) = (self.f.clone(), o.f.clone());
        let bb = Aabb::new([0, 1, 2].map(|i| self.b.min[i].max(o.b.min[i])), [0, 1, 2].map(|i| self.b.max[i].min(o.b.max[i])));
        Shape::new(bb, move |p| -smin(-a(p), -b(p), k))
    }
    /// The box of the inside, overriding (for fields whose own box is loose).
    pub fn bounded(&self, b: Aabb) -> Shape {
        let f = self.f.clone();
        Shape::new(b, move |p| {
            let lb = b.distance(p);
            if lb > 0.0 { lb.max(f(p)) } else { f(p) }
        })
    }
}

/// Polynomial smooth minimum (blend width `k`).
#[inline]
pub fn smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

pub fn union(items: Vec<Shape>) -> Shape {
    let items: Vec<Shape> = items.into_iter().filter(|s| !s.is_nothing()).collect();
    if items.is_empty() {
        return Shape::nothing();
    }
    if items.len() == 1 {
        return items[0].clone();
    }
    let mut b = items[0].b;
    for s in &items[1..] {
        b = b.union(&s.b);
    }
    Shape::new(b, move |p| {
        let mut best = f64::INFINITY;
        for s in &items {
            let bd = s.b.distance(p);
            if bd <= 0.0 || bd < best {
                best = best.min(s.d(p));
            }
        }
        if best.is_finite() { best } else { items.iter().map(|s| s.b.distance(p)).fold(f64::INFINITY, f64::min) }
    })
}

/// Union with a smooth blend of width `k` between the two nearest items: fills the cusps that a
/// union of sampled poses (a sweep) leaves between neighbouring copies.
pub fn union_smooth(items: Vec<Shape>, k: f64) -> Shape {
    let items: Vec<Shape> = items.into_iter().filter(|s| !s.is_nothing()).collect();
    if items.len() < 2 {
        return union(items);
    }
    let mut b = items[0].b;
    for s in &items[1..] {
        b = b.union(&s.b);
    }
    Shape::new(b, move |p| {
        let (mut d1, mut d2) = (f64::INFINITY, f64::INFINITY);
        for s in &items {
            let bd = s.b.distance(p);
            if bd <= 0.0 || bd < d2 + k {
                let d = s.d(p);
                if d < d1 {
                    d2 = d1;
                    d1 = d;
                } else if d < d2 {
                    d2 = d;
                }
            }
        }
        if !d1.is_finite() {
            return items.iter().map(|s| s.b.distance(p)).fold(f64::INFINITY, f64::min);
        }
        if d2.is_finite() { smin(d1, d2, k) } else { d1 }
    })
}

pub fn sphere(c: V3, r: f64) -> Shape {
    Shape::new(Aabb::new(c.map(|v| v - r), c.map(|v| v + r)), move |p| norm(sub(p, c)) - r)
}

/// A segment from `a` to `b` with radius `ra` at `a` and `rb` at `b` (a round cone).
pub fn round_cone(a: V3, b: V3, ra: f64, rb: f64) -> Shape {
    let mut bb = Aabb::empty();
    bb.grow(a);
    bb.grow(b);
    let bb = bb.pad(ra.max(rb));
    let ba = sub(b, a);
    let l2 = dot(ba, ba);
    let rr = ra - rb;
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;
    Shape::new(bb, move |p| {
        let pa = sub(p, a);
        let y = dot(pa, ba);
        let z = y - l2;
        let xv = sub(scale(pa, l2), scale(ba, y));
        let x2 = dot(xv, xv);
        let y2 = y * y * l2;
        let z2 = z * z * l2;
        let k = rr.signum() * rr * rr * x2;
        if z.signum() * a2 * z2 > k {
            return (x2 + z2).sqrt() * il2 - rb;
        }
        if y.signum() * a2 * y2 < k {
            return (x2 + y2).sqrt() * il2 - ra;
        }
        ((x2 * a2 * il2).sqrt() + y * rr) * il2 - ra
    })
}

pub fn capsule(a: V3, b: V3, r: f64) -> Shape {
    let mut bb = Aabb::empty();
    bb.grow(a);
    bb.grow(b);
    let ab = sub(b, a);
    let l2 = dot(ab, ab).max(1e-12);
    Shape::new(bb.pad(r), move |p| {
        let t = (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0);
        norm(sub(p, add(a, scale(ab, t)))) - r
    })
}

/// Capped cylinder from `a` to `b`.
pub fn cylinder(a: V3, b: V3, r: f64) -> Shape {
    let mut bb = Aabb::empty();
    bb.grow(a);
    bb.grow(b);
    let ba = sub(b, a);
    let l = norm(ba);
    let u = scale(ba, 1.0 / l);
    Shape::new(bb.pad(r), move |p| {
        let pa = sub(p, a);
        let y = dot(pa, u);
        let x = norm(sub(pa, scale(u, y)));
        let dx = x - r;
        let dy = (y - 0.5 * l).abs() - 0.5 * l;
        let ox = dx.max(0.0);
        let oy = dy.max(0.0);
        dx.max(dy).min(0.0) + (ox * ox + oy * oy).sqrt()
    })
}

/// Hexagonal prism (a nut pocket) from `a` to `b`, `apothem` = half the across-flats size.
pub fn hex_prism(a: V3, b: V3, apothem: f64) -> Shape {
    let mut bb = Aabb::empty();
    bb.grow(a);
    bb.grow(b);
    let ba = sub(b, a);
    let l = norm(ba);
    let u = scale(ba, 1.0 / l);
    let e1 = crate::geom::perpendicular(u);
    let e2 = cross(u, e1);
    Shape::new(bb.pad(apothem * 1.16), move |p| {
        let pa = sub(p, a);
        let y = dot(pa, u);
        let (px, py) = (dot(pa, e1), dot(pa, e2));
        let mut dx: f64 = f64::MIN;
        for k in 0..3 {
            let t = k as f64 * std::f64::consts::PI / 3.0;
            dx = dx.max((px * t.cos() + py * t.sin()).abs() - apothem);
        }
        let dy = (y - 0.5 * l).abs() - 0.5 * l;
        dx.max(dy).min(0.0) + (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt()
    })
}

/// A tube (between radii) from `a` to `b`.
pub fn tube(a: V3, b: V3, inner: f64, outer: f64) -> Shape {
    cylinder(a, b, outer).minus(&cylinder(sub(a, scale(unit(sub(b, a)), 1.0)), add(b, scale(unit(sub(b, a)), 1.0)), inner))
}

/// Box centred at `c` with half sizes `h`, edges rounded by `r` (inside the half sizes).
pub fn rbox(c: V3, h: V3, r: f64) -> Shape {
    let r = r.min(h[0]).min(h[1]).min(h[2]).max(0.0);
    Shape::new(Aabb::new(sub(c, h), add(c, h)), move |p| {
        let q = [0, 1, 2].map(|i| (p[i] - c[i]).abs() - h[i] + r);
        let o = norm(q.map(|v| v.max(0.0)));
        o + q[0].max(q[1]).max(q[2]).min(0.0) - r
    })
}

pub fn bx(min: V3, max: V3) -> Shape {
    rbox(scale(add(min, max), 0.5), scale(sub(max, min), 0.5), 0.0)
}

/// The half space on the side of the plane through `p0` opposite to the normal `n`.
pub fn half_space(p0: V3, n: V3) -> Shape {
    let n = unit(n);
    Shape::new(Aabb::new([-HUGE; 3], [HUGE; 3]), move |p| dot(sub(p, p0), n))
}

/// An ellipsoid (approximate distance, exact sign).
pub fn ellipsoid(c: V3, r: V3) -> Shape {
    Shape::new(Aabb::new(sub(c, r), add(c, r)), move |p| {
        let q = sub(p, c);
        let k0 = norm([q[0] / r[0], q[1] / r[1], q[2] / r[2]]);
        let k1 = norm([q[0] / (r[0] * r[0]), q[1] / (r[1] * r[1]), q[2] / (r[2] * r[2])]);
        if k1 < 1e-12 { -r[0].min(r[1]).min(r[2]) } else { k0 * (k0 - 1.0) / k1 }
    })
}

/// 2D rounded rectangle distance (half sizes `hx`, `hy`, corner radius `r`).
#[inline]
pub fn rrect2(x: f64, y: f64, hx: f64, hy: f64, r: f64) -> f64 {
    let r = r.min(hx).min(hy);
    let qx = x.abs() - hx + r;
    let qy = y.abs() - hy + r;
    (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - r
}

/// Section exponent: 2 an ellipse, higher squarer. 2.6 reads as a finger, not a box.
pub const SECTION_N: f64 = 2.6;

/// Approximate distance to a superellipse of half sizes `a`, `b` and exponent `n`.
pub fn superellipse(x: f64, y: f64, a: f64, b: f64, n: f64) -> f64 {
    let u = (x.abs() / a).powf(n) + (y.abs() / b).powf(n);
    let r = u.powf(1.0 / n);
    // Scaled by the local size so it reads as a distance near the surface.
    (r - 1.0) * a.min(b) * (0.6 + 0.4 * r.min(1.5))
}
