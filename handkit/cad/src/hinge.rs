//! Pin hinges between printed links, as shapes.
//!
//! A hinge frame has its x along the pin, z toward the child at angle 0 and y dorsal, so the
//! polar angle about the pin is `phi = atan2(-y, z)`: 0 straight ahead, +90 palmar (the
//! flexion side), -90 dorsal. The parent ends in a cap (a rounded cylinder of radius `r_cap`
//! about the pin), slotted in the middle where the child's tongue turns; the child's end is a
//! concave scoop of radius `r_cap + gap` round that cap, so the two keep the same gap at every
//! angle. Wedges cut off each side's corners so neither meets the other over the range.

use crate::geom::*;
use crate::sdf::*;


#[derive(Clone, Copy, Debug)]
pub struct Hinge {
    /// Hinge frame in the link frame of the part being built.
    pub frame: Pose,
    pub r_cap: f64,
    /// Full width of the cap along the pin (outer).
    pub width: f64,
    /// Half width of the slot in the parent (tongue half width plus clearance).
    pub slot_half: f64,
    /// Half width of the child's tongue.
    pub tongue_half: f64,
    /// Joint range, degrees (negative: the other way, hyperextension).
    pub range: [f64; 2],
    pub gap: f64,
    /// The child's drum radius round the pin (the pulley groove radius plus 0.9 mm).
    pub drum_r: f64,
}

/// The region of polar angles `a1 < phi < a2` (degrees, width under 180) about the frame's x,
/// at radius over `rmin`.
pub fn sector(frame: Pose, a1: f64, a2: f64, rmin: f64, half_len: f64) -> Shape {
    let (c1, s1) = (a1.to_radians().cos(), a1.to_radians().sin());
    let (c2, s2) = (a2.to_radians().cos(), a2.to_radians().sin());
    let big = 200.0;
    let local = Shape::new(Aabb::new([-half_len, -big, -big], [half_len, big, big]), move |p| {
        let (a, b) = (p[2], -p[1]);
        let d1 = -(c1 * b - s1 * a);
        let d2 = c2 * b - s2 * a;
        let dr = rmin - a.hypot(b);
        let dx = p[0].abs() - half_len;
        d1.max(d2).max(dr).max(dx)
    });
    local.at(frame)
}

impl Hinge {
    /// The cut on the parent's palmar and dorsal corners past the cap.
    pub fn palmar_share(&self) -> f64 {
        (self.range[1] + 6.0) * 0.5
    }
    /// Only a joint that hyperextends needs its dorsal corners cut (the dorsal faces sit at
    /// or under the cap radius, so turning the other way they part).
    pub fn dorsal_share(&self) -> f64 {
        if self.range[0] < 0.0 { ((-self.range[0]) + 4.0) * 0.5 } else { 0.0 }
    }
    /// The parent's cap: the link's section turned about the pin, so the knuckle is as round
    /// as the finger and the two meet without a crease.
    pub fn cap(&self) -> Shape {
        revolved(self.frame, 0.5 * self.width, self.r_cap)
    }
    /// What the parent loses: its corners past the cap over the range, and the slot.
    pub fn parent_cuts(&self) -> Shape {
        let w = 0.5 * self.width + 5.0;
        let b = self.palmar_share();
        let c = self.dorsal_share();
        let lo = self.range[0].min(0.0) - 9.0;
        let hi = self.range[1] + 19.0;
        let mut cuts = vec![sector(self.frame, 90.0, 90.0 + b, self.r_cap, w)];
        if c > 0.0 {
            cuts.push(sector(self.frame, -90.0 - c, -90.0, self.r_cap, w));
        }
        cuts.push(
            sector(self.frame, lo, hi.min(170.0), 0.0, self.slot_half).and(&cylinder(self.frame.point([-w, 0.0, 0.0]), self.frame.point([w, 0.0, 0.0]), self.r_cap + 1.0)),
        );
        // The child's drum turns a full disk round the pin.
        cuts.push(self.drum_clear());
        union(cuts)
    }
    /// The disk the child's drum sweeps, inside the slot.
    pub fn drum_clear(&self) -> Shape {
        cylinder(self.frame.point([-self.slot_half, 0.0, 0.0]), self.frame.point([self.slot_half, 0.0, 0.0]), self.clear_r())
    }
    /// Radius the parent keeps clear round the pin for the drum.
    pub fn clear_r(&self) -> f64 {
        self.drum_r + 0.55
    }
    /// What the child loses: the scoop round the parent's cap and its own corners.
    pub fn child_cuts(&self) -> Shape {
        let w = 0.5 * self.width + 5.0;
        let a = self.palmar_share();
        let c = self.dorsal_share();
        let mut cuts = vec![revolved(self.frame, 0.5 * self.width + self.gap, self.r_cap + self.gap), sector(self.frame, 90.0 - a, 179.0, 0.0, w)];
        if c > 0.0 {
            cuts.push(sector(self.frame, -179.0, -90.0 + c, 0.0, w));
        }
        union(cuts)
    }
    /// The child's tongue: a drum about the pin and a neck to the child's body.
    pub fn tongue(&self, drum_r: f64, neck_to: f64) -> Shape {
        let t = self.tongue_half;
        let drum = cylinder([-t, 0.0, 0.0], [t, 0.0, 0.0], drum_r);
        // The neck runs below the pin's plane, so the slot need not open the knuckle's top.
        let neck = rbox([0.0, -0.22 * drum_r, 0.5 * neck_to], [t, 0.40 * drum_r, 0.5 * neck_to], 0.8);
        drum.smooth_union(&neck, 1.2).at(self.frame)
    }
    /// Pin bore through everything at the hinge: `d` diameter.
    pub fn bore(&self, d: f64) -> Shape {
        let w = 0.5 * self.width + 6.0;
        cylinder(self.frame.point([-w, 0.0, 0.0]), self.frame.point([w, 0.0, 0.0]), 0.5 * d)
    }
    /// A tendon groove ring on the drum at `x` along the pin: bottom radius `r - tendon/2`.
    pub fn groove(&self, x: f64, r: f64, drum_r: f64) -> Shape {
        let bottom = r - 0.5 * crate::model::TENDON_D;
        let half = 0.45;
        let f = self.frame;
        tube(f.point([x - half, 0.0, 0.0]), f.point([x + half, 0.0, 0.0]), bottom, drum_r + 1.0)
    }
}

/// The section (superellipse, half width `hw` along the pin, half height `r`) turned about the
/// frame's x.
pub fn revolved(frame: Pose, hw: f64, r: f64) -> Shape {
    Shape::new(Aabb::new([-hw, -r, -r], [hw, r, r]), move |p| superellipse(p[0], p[1].hypot(p[2]), hw, r, SECTION_N)).at(frame)
}
