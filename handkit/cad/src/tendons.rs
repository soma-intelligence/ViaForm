//! Tendon paths as MuJoCo-style spatial tendons: sites fixed in links, wrapping cylinders
//! (pulleys, idlers, steel rods, joint pulleys) with a side that picks which way the path goes
//! round, and branches with a divisor (the EDC whiffletree, as MuJoCo's tendon pulleys).
//!
//! Positions are authored in the hand frame at home and stored link-local, so the path at any
//! pose follows its links. Length, polyline and moment arms (dL/dq) come from the same path.

use serde_json::{Value, json};

use crate::geom::*;
use crate::model::*;

#[derive(Clone, Debug)]
pub enum Elem {
    /// A point the tendon passes through (eyelet, PTFE mouth, insertion, spool exit).
    Site { name: String, link: String, p: V3 },
    /// A cylinder (centre `c`, unit `axis`, radius `r`) the tendon wraps when the straight
    /// path would cut it on the `side` (a direction from the axis, link-local).
    Wrap { name: String, link: String, c: V3, axis: V3, r: f64, side: V3 },
}

impl Elem {
    pub fn link(&self) -> &str {
        match self {
            Elem::Site { link, .. } | Elem::Wrap { link, .. } => link,
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Elem::Site { name, .. } | Elem::Wrap { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Branch {
    pub elems: Vec<Elem>,
    /// Length of the branch counts 1 / divisor (MuJoCo pulley divisor).
    pub divisor: f64,
}

#[derive(Clone, Debug)]
pub struct Tendon {
    pub name: String,
    /// The muscle unit that pulls it (None: a passive loop such as the ORL).
    pub unit: Option<String>,
    pub role: String,
    pub branches: Vec<Branch>,
    /// Series elastic stiffness (N/mm) when the tendon carries one.
    pub sea_k: Option<f64>,
    pub note: String,
}

/// Builder: positions in the hand frame at home, converted to link-local.
pub struct Route<'a> {
    pub homes: &'a std::collections::BTreeMap<String, Pose>,
    pub elems: Vec<Elem>,
}

impl<'a> Route<'a> {
    pub fn new(homes: &'a std::collections::BTreeMap<String, Pose>) -> Route<'a> {
        Route { homes, elems: Vec::new() }
    }
    pub fn site(mut self, name: &str, link: &str, p_hand: V3) -> Self {
        let inv = self.homes[link].inverse();
        self.elems.push(Elem::Site { name: name.into(), link: link.into(), p: inv.point(p_hand) });
        self
    }
    /// A site given in the link's own frame.
    pub fn site_local(mut self, name: &str, link: &str, p: V3) -> Self {
        self.elems.push(Elem::Site { name: name.into(), link: link.into(), p });
        self
    }
    pub fn wrap(mut self, name: &str, link: &str, c_hand: V3, axis_hand: V3, r: f64, side_hand: V3) -> Self {
        let inv = self.homes[link].inverse();
        self.elems.push(Elem::Wrap { name: name.into(), link: link.into(), c: inv.point(c_hand), axis: unit(inv.vector(axis_hand)), r, side: unit(inv.vector(side_hand)) });
        self
    }
    pub fn wrap_local(mut self, name: &str, link: &str, c: V3, axis: V3, r: f64, side: V3) -> Self {
        self.elems.push(Elem::Wrap { name: name.into(), link: link.into(), c, axis: unit(axis), r, side: unit(side) });
        self
    }
    pub fn done(self) -> Vec<Elem> {
        self.elems
    }
}

/// The path of one branch at link poses: polyline points (hand frame) and length.
pub fn branch_path(b: &Branch, poses: &std::collections::BTreeMap<String, Pose>) -> (Vec<V3>, f64, Vec<(String, f64)>) {
    // Resolve every element in the hand frame.
    enum R {
        S(V3),
        W(V3, V3, f64, V3),
    }
    let rs: Vec<R> = b
        .elems
        .iter()
        .map(|e| match e {
            Elem::Site { link, p, .. } => R::S(poses[link].point(*p)),
            Elem::Wrap { link, c, axis, r, side, .. } => {
                let pz = poses[link];
                R::W(pz.point(*c), unit(pz.vector(*axis)), *r, unit(pz.vector(*side)))
            }
        })
        .collect();
    let mut pts: Vec<V3> = Vec::new();
    let mut wraps: Vec<(String, f64)> = Vec::new();
    let mut i = 0;
    while i < rs.len() {
        match &rs[i] {
            R::S(p) => {
                pts.push(*p);
                i += 1;
            }
            R::W(c, ax, r, side) => {
                // Between the previous point and the next site.
                let prev = *pts.last().expect("a wrap needs a site before it");
                let next = rs[i + 1..].iter().find_map(|x| if let R::S(p) = x { Some(*p) } else { None }).expect("a wrap needs a site after it");
                let (seg, ang) = wrap_segment(prev, next, *c, *ax, *r, *side);
                wraps.push((b.elems[i].name().to_string(), ang));
                // seg starts after prev, ends before next.
                pts.extend(seg);
                i += 1;
            }
        }
    }
    let mut len = 0.0;
    for w in pts.windows(2) {
        len += norm(sub(w[1], w[0]));
    }
    (pts, len, wraps)
}

/// Points of the path from `p` to `q` round the cylinder (exclusive of p and q), and the
/// wrap angle (rad, 0 when the straight line clears it).
fn wrap_segment(p: V3, q: V3, c: V3, ax: V3, r: f64, side: V3) -> (Vec<V3>, f64) {
    // Plane square to the axis through c: basis e1 (toward side), e2.
    let s = unit(sub(side, scale(ax, dot(side, ax))));
    let e1 = s;
    let e2 = cross(ax, e1);
    let to2 = |x: V3| -> (f64, f64, f64) {
        let d = sub(x, c);
        (dot(d, e1), dot(d, e2), dot(d, ax))
    };
    let (px, py, ph) = to2(p);
    let (qx, qy, qh) = to2(q);
    let dp = (px * px + py * py).sqrt();
    let dq = (qx * qx + qy * qy).sqrt();
    if dp <= r + 1e-6 || dq <= r + 1e-6 {
        return (vec![], 0.0);
    }
    // Does the chord need the wrap? Closest approach of the chord to the centre, on the side.
    let (dx, dy) = (qx - px, qy - py);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-12 { (-(px * dx + py * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (px + t * dx, py + t * dy);
    // Signed offset of the chord's closest point along the side direction (e1).
    let need = (t > 0.0 && t < 1.0) && (cx < r || (cx * cx + cy * cy).sqrt() < r);
    if !need {
        return (vec![], 0.0);
    }
    // Tangent points on the side (+e1 half).
    let tang = |x: f64, y: f64, d: f64| -> [(f64, f64); 2] {
        let a0 = y.atan2(x);
        let al = (r / d).acos();
        [((a0 + al).cos() * r, (a0 + al).sin() * r), ((a0 - al).cos() * r, (a0 - al).sin() * r)]
    };
    let pick = |c2: [(f64, f64); 2]| if c2[0].0 >= c2[1].0 { c2[0] } else { c2[1] };
    let t1 = pick(tang(px, py, dp));
    let t2 = pick(tang(qx, qy, dq));
    let a1 = t1.1.atan2(t1.0);
    let a2 = t2.1.atan2(t2.0);
    // The arc through angle 0 (the side).
    let mut da = a2 - a1;
    while da > std::f64::consts::PI {
        da -= std::f64::consts::TAU;
    }
    while da < -std::f64::consts::PI {
        da += std::f64::consts::TAU;
    }
    // Check the short arc passes the side (angle 0); if not, take the long way.
    let mid = a1 + 0.5 * da;
    if mid.cos() < 0.0 {
        da = if da > 0.0 { da - std::f64::consts::TAU } else { da + std::f64::consts::TAU };
    }
    // p to q runs round the centre through the side (angle 0) one way. When the two side
    // tangent points come in the other order the chord already clears the cylinder on the
    // side (a grazing chord): no wrap. Without this the path doubled back over a tiny arc
    // and its length fell as the joint opened the wrap (EDC at the MCP: -8 mm/rad, sim
    // item 20).
    let (ap, aq) = (py.atan2(px), qy.atan2(qx));
    let sense = if ap > 0.0 && aq < 0.0 { -1.0 } else if ap < 0.0 && aq > 0.0 { 1.0 } else { 0.0 };
    if sense * da < 0.0 {
        return (vec![], 0.0);
    }
    let l_in = ((t1.0 - px).powi(2) + (t1.1 - py).powi(2)).sqrt();
    let l_arc = da.abs() * r;
    let l_out = ((qx - t2.0).powi(2) + (qy - t2.1).powi(2)).sqrt();
    let total = l_in + l_arc + l_out;
    let h_at = |l: f64| ph + (qh - ph) * (l / total.max(1e-9));
    let back = |x: f64, y: f64, h: f64| add(c, add(add(scale(e1, x), scale(e2, y)), scale(ax, h)));
    let n = ((da.abs() / 0.15).ceil() as usize).max(1);
    let mut out = vec![back(t1.0, t1.1, h_at(l_in))];
    for k in 1..n {
        let a = a1 + da * k as f64 / n as f64;
        out.push(back(r * a.cos(), r * a.sin(), h_at(l_in + l_arc * k as f64 / n as f64)));
    }
    out.push(back(t2.0, t2.1, h_at(l_in + l_arc)));
    (out, da.abs())
}

impl Tendon {
    /// Effective length (branches over their divisors), mm.
    pub fn length(&self, m: &Model, a: &Angles) -> f64 {
        let poses = m.poses(a);
        self.branches.iter().map(|b| branch_path(b, &poses).1 / b.divisor).sum()
    }
    /// Length with every joint angle as given (coupled joints not re-derived).
    pub fn length_raw(&self, m: &Model, a: &Angles) -> f64 {
        let poses = m.poses_raw(a);
        self.branches.iter().map(|b| branch_path(b, &poses).1 / b.divisor).sum()
    }
    /// Per-joint arms (mm per rad, dL/dq) at `a`, each joint moved alone with every other
    /// joint held, coupled ones included (what a simulator's tendon Jacobian gives per dof).
    /// Returns (joint, central +-0.5 deg, minus side over 1 deg, plus side over 1 deg).
    pub fn joint_arms(&self, m: &Model, a: &Angles) -> Vec<(String, f64, f64, f64)> {
        let base = m.resolve(a);
        let l0 = self.length_raw(m, &base);
        let mut out = Vec::new();
        for j in &m.joints {
            let q = base.get(&j.name).copied().unwrap_or(0.0);
            let at = |d: f64| {
                let mut b = base.clone();
                b.insert(j.name.clone(), q + d);
                self.length_raw(m, &b)
            };
            let c = (at(0.5) - at(-0.5)) / 1f64.to_radians();
            let lo = (l0 - at(-1.0)) / 1f64.to_radians();
            let hi = (at(1.0) - l0) / 1f64.to_radians();
            if c.abs() > 0.05 || lo.abs() > 0.05 || hi.abs() > 0.05 {
                out.push((j.name.clone(), c, lo, hi));
            }
        }
        out
    }
    /// dL/dq of each branch alone (not over its divisor) about `joint`, others held: the arm
    /// of one slip of a whiffletree tendon.
    pub fn branch_arms(&self, m: &Model, a: &Angles, joint: &str) -> Vec<f64> {
        let base = m.resolve(a);
        let q = base.get(joint).copied().unwrap_or(0.0);
        let at = |d: f64| {
            let mut b = base.clone();
            b.insert(joint.to_string(), q + d);
            let poses = m.poses_raw(&b);
            self.branches.iter().map(|br| branch_path(br, &poses).1).collect::<Vec<f64>>()
        };
        let (p, n) = (at(0.5), at(-0.5));
        p.iter().zip(&n).map(|(x, y)| (x - y) / 1f64.to_radians()).collect()
    }
    pub fn polylines(&self, m: &Model, a: &Angles) -> Vec<Vec<V3>> {
        let poses = m.poses(a);
        self.branches.iter().map(|b| branch_path(b, &poses).0).collect()
    }
    /// The links the tendon touches.
    pub fn links(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for b in &self.branches {
            for e in &b.elems {
                if !v.iter().any(|x| x == e.link()) {
                    v.push(e.link().to_string());
                }
            }
        }
        v
    }
    /// Moment arm about each joint at `a` (mm per rad, dL/dq; negative: pulling flexes it).
    pub fn moment_arms(&self, m: &Model, a: &Angles) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        for j in &m.joints {
            if j.coupled.is_some() {
                continue;
            }
            let h = 0.5;
            let mut ap = a.clone();
            let mut am = a.clone();
            let base = a.get(&j.name).copied().unwrap_or(0.0);
            ap.insert(j.name.clone(), base + h);
            am.insert(j.name.clone(), base - h);
            let d = (self.length(m, &ap) - self.length(m, &am)) / (2.0 * h.to_radians());
            if d.abs() > 0.05 {
                out.push((j.name.clone(), d));
            }
        }
        out
    }
    pub fn to_json(&self, m: &Model, poses_named: &[(&str, Angles)]) -> Value {
        let branches: Vec<Value> = self
            .branches
            .iter()
            .map(|b| {
                let elems: Vec<Value> = b
                    .elems
                    .iter()
                    .map(|e| match e {
                        Elem::Site { name, link, p } => json!({"type": "site", "name": name, "link": link, "pos_link_mm": p}),
                        Elem::Wrap { name, link, c, axis, r, side } => json!({"type": "cylinder", "name": name, "link": link, "centre_link_mm": c, "axis_link": axis, "radius_mm": r, "side_link": side, "sidesite_link_mm": add(*c, scale(*side, r + 2.0))}),
                    })
                    .collect();
                json!({"divisor": b.divisor, "elements": elems})
            })
            .collect();
        let mut poses = serde_json::Map::new();
        for (n, a) in poses_named {
            let pl: Vec<Value> = self.polylines(m, a).iter().map(|p| json!(p.iter().map(|v| v.map(|x| (x * 1000.0).round() / 1000.0)).collect::<Vec<_>>())).collect();
            poses.insert(n.to_string(), json!({"length_mm": self.length(m, a), "polylines_hand_mm": pl}));
        }
        let crossing: Vec<Value> = self.moment_arms(m, &zero()).iter().map(|(j, d)| json!({"joint": j, "moment_arm_mm": d.abs(), "dL_dq_mm_per_rad": d})).collect();
        json!({
            "name": self.name,
            "unit": self.unit,
            "role": self.role,
            "series_elastic_n_per_mm": self.sea_k,
            "note": self.note,
            "crosses_at_home": crossing,
            "joint_arms_at_home": self.joint_arms(m, &zero()).iter().map(|(j, c, lo, hi)| {
                let mut v = json!({"joint": j, "dL_dq_mm_per_rad": c, "minus_side_mm_per_rad": lo, "plus_side_mm_per_rad": hi, "kink": (hi - lo).abs() > 2.0});
                if self.branches.len() > 1 {
                    v["per_branch_dL_dq_mm_per_rad"] = json!(self.branch_arms(m, &zero(), j));
                }
                v
            }).collect::<Vec<_>>(),
            "branches": branches,
            "poses": Value::Object(poses),
        })
    }
}

/// One plain site of a tendon in `link` with its legs at a pose, as viaform-fea reads the
/// assembly: the neighbours are the next elements (a site's point, a cylinder's side site at
/// r + 2 mm), all in `link`'s frame. `p` is the site (link frame), `legs` unit vectors.
pub struct SiteLegs {
    pub tendon: String,
    pub site: String,
    pub p: V3,
    pub legs: Vec<V3>,
}

pub fn site_legs(tendons: &[Tendon], poses: &std::collections::BTreeMap<String, Pose>, link: &str) -> Vec<SiteLegs> {
    let to_link = poses[link].inverse();
    let mut out = Vec::new();
    for t in tendons {
        for b in &t.branches {
            let pts: Vec<V3> = b
                .elems
                .iter()
                .map(|e| match e {
                    Elem::Site { link: l, p, .. } => to_link.point(poses[l].point(*p)),
                    Elem::Wrap { link: l, c, r, side, .. } => to_link.point(poses[l].point(add(*c, scale(*side, r + 2.0)))),
                })
                .collect();
            for (i, e) in b.elems.iter().enumerate() {
                let Elem::Site { link: l, name, p } = e else { continue };
                if l != link {
                    continue;
                }
                let mut legs = Vec::new();
                for k in [i.wrapping_sub(1), i + 1] {
                    if let Some(q) = pts.get(k) {
                        let u = sub(*q, *p);
                        if norm(u) > 1e-6 {
                            legs.push(unit(u));
                        }
                    }
                }
                out.push(SiteLegs { tendon: t.name.clone(), site: name.clone(), p: *p, legs });
            }
        }
    }
    out
}
