//! The HandKit contract in numbers (handkit/SPEC.md sections 2 to 6) and the kinematic tree
//! built from them: links, joints, axes and origins in mm and degrees, hand frame at the wrist
//! joint centre, +Z distal along the middle finger, +Y dorsal, +X radial (right hand).

use std::collections::BTreeMap;

use crate::geom::*;

pub const HAND_LENGTH: f64 = 190.0;
pub const BREADTH: f64 = 86.0;
pub const PALM_THICKNESS: f64 = 28.0;

/// Joint-centre segment lengths, mm (SPEC section 2), and the width at the PIP.
#[derive(Clone, Copy, Debug)]
pub struct Digit {
    pub name: &'static str,
    pub mc: f64,
    pub pp: f64,
    pub mp: f64,
    pub dp: f64,
    pub w_pip: f64,
}

pub const THUMB: Digit = Digit { name: "thumb", mc: 47.7, pp: 37.2, mp: 0.0, dp: 30.0, w_pip: 22.0 };
pub const FINGERS: [Digit; 4] = [
    Digit { name: "index", mc: 71.1, pp: 50.4, mp: 27.2, dp: 22.4, w_pip: 20.0 },
    Digit { name: "middle", mc: 70.9, pp: 52.6, mp: 32.3, dp: 24.5, w_pip: 20.0 },
    Digit { name: "ring", mc: 63.8, pp: 49.2, mp: 31.4, dp: 23.3, w_pip: 19.0 },
    Digit { name: "little", mc: 56.1, pp: 39.1, mp: 22.2, dp: 20.7, w_pip: 17.0 },
];

/// The MCP flexion centres in the hand frame at the home pose: middle on the +Z axis, its
/// fingertip at HAND_LENGTH; the knuckle line an arc (little 14 mm back from middle), a small
/// transverse arch (ring and little a little palmar).
pub fn mcp_centre(f: usize) -> V3 {
    let middle_z = HAND_LENGTH - (FINGERS[1].pp + FINGERS[1].mp + FINGERS[1].dp);
    // Centre spacing 23.5, 22.5 and 20 mm: about 2 mm between neighbours at the knuckles,
    // 85 mm across them (SPEC breadth 86 with the skin).
    let x = [23.5, 0.0, -22.5, -42.5][f];
    let back = [3.0, 0.0, 4.0, 14.0][f];
    let y = [0.0, 0.5, -1.0, -3.0][f];
    [x, y, middle_z - back]
}

/// Natural splay of each finger at zero abduction, degrees about +Y (radial positive).
pub const SPLAY: [f64; 4] = [4.0, 0.0, -4.0, -9.0];
/// The abduction axis sits this far proximal of the MCP flexion axis: the knuckle's
/// abduction drum (5.9 mm) and the proximal phalanx's flexion drum (7.9 mm, round the 7 mm
/// MCP pulley; the knuckle clears it to 8.45) turn in crossing planes, so their centres must
/// be at least 14.95 mm apart.
pub const ABD_OFFSET: f64 = 15.0;
/// The wrist deviation axis sits this far distal of the flexion axis (two pins, SPEC 4).
pub const DEV_OFFSET: f64 = 6.0;
/// Thumb CMC centre (radial base of the palm, 25 mm palmar of the mid-plane, SPEC 2).
pub const THUMB_CMC: V3 = [24.0, -25.0, 18.0];
/// The thumb CMC abduction axis sits this far along the metacarpal from the flexion axis
/// (R3, A6: two skewed axes 5 to 9 mm apart). Both CMC pulleys are 3.3 mm (D/d 13, C4) so the
/// two drums (4.2 mm) clear each other's pins in 9 mm.
pub const CMC_ABD_OFFSET: f64 = 9.0;
pub const CMC_PULLEY_R: f64 = 3.3;
/// Angle between the CMC flexion and abduction axes (R3, A6: 60 to 80 deg, not 90).
pub const CMC_SKEW_DEG: f64 = 70.0;
/// Thumb IP pin tilted from square to the phalanx (R3, A7), so the pad rolls in flexion.
pub const THUMB_IP_TILT_DEG: f64 = 7.0;
pub fn thumb_ip_axis() -> V3 {
    let a = THUMB_IP_TILT_DEG.to_radians();
    [a.cos(), 0.0, -a.sin()]
}
/// Thumb metacarpal at rest: 40 deg out of the palm plane, 30 deg radial of the Z axis.
pub const THUMB_OUT_DEG: f64 = 40.0;
pub const THUMB_RADIAL_DEG: f64 = 30.0;
/// Roll of the thumb about its own axis at rest: its nail faces away from the palm.
pub const THUMB_ROLL_DEG: f64 = 0.0;

/// Ranges of motion, degrees (SPEC section 3).
pub const WRIST_FLEX: [f64; 2] = [-60.0, 70.0];
pub const WRIST_DEV: [f64; 2] = [-20.0, 30.0];
pub const ABD: [f64; 2] = [-15.0, 15.0];
pub const ABD_MIDDLE: [f64; 2] = [-10.0, 10.0];
pub const MCP: [f64; 2] = [-10.0, 90.0];
pub const PIP: [f64; 2] = [0.0, 105.0];
pub const DIP: [f64; 2] = [0.0, 80.0];
pub const DIP_RATIO: f64 = 0.75;
pub const CMC_FLEX: [f64; 2] = [-15.0, 50.0];
pub const CMC_ABD: [f64; 2] = [0.0, 70.0];
pub const THUMB_MCP: [f64; 2] = [-10.0, 60.0];
pub const THUMB_IP: [f64; 2] = [-10.0, 80.0];

/// Actuators (SPEC section 4).
pub struct Servo {
    pub name: &'static str,
    pub body: V3,
    pub mass_g: f64,
    pub stall_kgcm: f64,
}
pub const SC09: Servo = Servo { name: "Feetech SCS0009 (Waveshare SC09)", body: [23.2, 12.0, 25.5], mass_g: 13.2, stall_kgcm: 2.3 };
pub const ST3215: Servo = Servo { name: "Feetech STS3215 (Waveshare ST3215)", body: [45.2, 24.7, 35.0], mass_g: 55.0, stall_kgcm: 30.0 };
pub const SPOOL_R: f64 = 7.5;
/// Joint pulley radii (SPEC 4R): abduction and thumb CMC 5, MCP 7, PIP and thumb IP 6, the
/// DIP coupling 4.5 on the distal drum with 3.375 on the PIP drum (DIP = 0.75 PIP).
pub const PULLEY_R: f64 = 5.0;
pub const MCP_PULLEY_R: f64 = 7.0;
pub const PIP_PULLEY_R: f64 = 6.0;
/// DIP crossed loop (R3, C14): 6 mm on the distal phalanx's drum, 4.5 mm at the PIP, so
/// q_dip = 4.5 / 6 q_pip = 0.75 q_pip.
pub const DIP_PULLEY_R: f64 = 6.0;
pub const DIP_COUPLING_PIP_R: f64 = DIP_PULLEY_R * DIP_RATIO;
/// Equal idler grooves on the MCP drum for the PIP pair (R3, C12): the PIP loop crosses the
/// MCP at 3.5 mm on both sides, so its coupling is linear and cancelled in firmware.
pub const MCP_IDLER_R: f64 = 3.5;
pub const TENDON_D: f64 = 0.5;
pub const SHEATH_OD: f64 = 2.0;
pub const SHEATH_ID: f64 = 1.0;
pub const TENDON_PULL_N: f64 = 110.0;
pub const TENDON_PRE_N: f64 = 10.0;
pub const PIN_D: f64 = 3.0;
/// FDM pin fits (design-rules B1): modelled hole minus pin, pressed and running. Defaults when
/// handkit/cad/fits.json is missing.
pub const PRESS_CLEAR: f64 = 0.0;
pub const SLIP_CLEAR: f64 = 0.3;

/// One joint of the tree. The child's frame at angle q is `parent * origin * rot(axis, q)`;
/// `axis` is in the origin frame.
#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: String,
    pub child: String,
    pub origin: Pose,
    pub axis: V3,
    pub limits: [f64; 2],
    /// Coupled: (master joint, ratio) instead of a servo.
    pub coupled: Option<(String, f64)>,
    pub servo: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub links: Vec<String>,
    pub joints: Vec<Joint>,
}

pub fn thumb_rest_frame() -> Pose {
    let (o, r) = (THUMB_OUT_DEG.to_radians(), THUMB_RADIAL_DEG.to_radians());
    let z = unit([o.cos() * r.sin(), -o.sin(), o.cos() * r.cos()]);
    // Nail away from the palm (palmar, -Y) and radial.
    let w = [0.6, -0.8, 0.0];
    let y0 = unit(sub(w, scale(z, dot(w, z))));
    let y = Pose::rot(z, THUMB_ROLL_DEG.to_radians()).vector(y0);
    let x = cross(y, z);
    Pose::from_axes(x, y, z, THUMB_CMC)
}

pub fn model() -> Model {
    let mut links = vec!["forearm".to_string(), "wrist_cross".into(), "palm".into()];
    let mut joints = vec![
        Joint { name: "wrist_flex".into(), parent: "forearm".into(), child: "wrist_cross".into(), origin: Pose::ID, axis: [1.0, 0.0, 0.0], limits: WRIST_FLEX, coupled: None, servo: Some(17) },
        // Ulnar positive: +Z turns toward -X.
        Joint { name: "wrist_dev".into(), parent: "wrist_cross".into(), child: "palm".into(), origin: Pose::trans([0.0, 0.0, DEV_OFFSET]), axis: [0.0, -1.0, 0.0], limits: WRIST_DEV, coupled: None, servo: Some(18) },
    ];
    let palm_origin = [0.0, 0.0, DEV_OFFSET];
    for (fi, d) in FINGERS.iter().enumerate() {
        let n = d.name;
        let m = mcp_centre(fi);
        let splay = Pose::rot([0.0, 1.0, 0.0], SPLAY[fi].to_radians());
        let dir = splay.vector([0.0, 0.0, 1.0]);
        let abd_c = sub(sub(m, scale(dir, ABD_OFFSET)), palm_origin);
        let abd_axis = if fi <= 1 { [0.0, 1.0, 0.0] } else { [0.0, -1.0, 0.0] };
        let lim = if fi == 1 { ABD_MIDDLE } else { ABD };
        let base = (fi as u32) * 3 + 1;
        for l in ["knuckle", "proximal", "middle", "distal"] {
            links.push(format!("{n}_{l}"));
        }
        joints.push(Joint { name: format!("{n}_abd"), parent: "palm".into(), child: format!("{n}_knuckle"), origin: Pose { t: abd_c, ..splay }, axis: abd_axis, limits: lim, coupled: None, servo: Some(base) });
        joints.push(Joint { name: format!("{n}_mcp"), parent: format!("{n}_knuckle"), child: format!("{n}_proximal"), origin: Pose::trans([0.0, 0.0, ABD_OFFSET]), axis: [1.0, 0.0, 0.0], limits: MCP, coupled: None, servo: Some(base + 1) });
        joints.push(Joint { name: format!("{n}_pip"), parent: format!("{n}_proximal"), child: format!("{n}_middle"), origin: Pose::trans([0.0, 0.0, d.pp]), axis: [1.0, 0.0, 0.0], limits: PIP, coupled: None, servo: Some(base + 2) });
        joints.push(Joint { name: format!("{n}_dip"), parent: format!("{n}_middle"), child: format!("{n}_distal"), origin: Pose::trans([0.0, 0.0, d.mp]), axis: [1.0, 0.0, 0.0], limits: DIP, coupled: Some((format!("{n}_pip"), DIP_RATIO)), servo: None });
    }
    // Thumb: CMC flexion (across the palm, ulnar), then abduction (away from the palm plane),
    // both about axes square to the metacarpal at rest.
    let t0 = thumb_rest_frame();
    let z = t0.axis(2);
    let flex_world = unit(cross(z, [-1.0, 0.0, 0.0]));
    let abd_square = unit(cross(z, [0.0, -1.0, 0.0]));
    // Skew: the abduction axis turned about the metacarpal toward the flexion axis.
    let sk = (90.0 - CMC_SKEW_DEG).to_radians();
    let abd_world = unit(add(scale(abd_square, sk.cos()), scale(flex_world, sk.sin())));
    let inv = t0.inverse();
    let flex_local = inv.vector(flex_world);
    let abd_local = inv.vector(abd_world);
    for l in ["thumb_cmc", "thumb_metacarpal", "thumb_proximal", "thumb_distal"] {
        links.push(l.into());
    }
    let origin = Pose { t: sub(t0.t, palm_origin), ..t0 };
    joints.push(Joint { name: "thumb_cmc_flex".into(), parent: "palm".into(), child: "thumb_cmc".into(), origin, axis: flex_local, limits: CMC_FLEX, coupled: None, servo: Some(13) });
    joints.push(Joint { name: "thumb_cmc_abd".into(), parent: "thumb_cmc".into(), child: "thumb_metacarpal".into(), origin: Pose::trans([0.0, 0.0, CMC_ABD_OFFSET]), axis: abd_local, limits: CMC_ABD, coupled: None, servo: Some(14) });
    joints.push(Joint { name: "thumb_mcp".into(), parent: "thumb_metacarpal".into(), child: "thumb_proximal".into(), origin: Pose::trans([0.0, 0.0, THUMB.mc - CMC_ABD_OFFSET]), axis: [1.0, 0.0, 0.0], limits: THUMB_MCP, coupled: None, servo: Some(15) });
    joints.push(Joint { name: "thumb_ip".into(), parent: "thumb_proximal".into(), child: "thumb_distal".into(), origin: Pose::trans([0.0, 0.0, THUMB.pp]), axis: thumb_ip_axis(), limits: THUMB_IP, coupled: None, servo: Some(16) });
    Model { links, joints }
}

pub type Angles = BTreeMap<String, f64>;

impl Model {
    pub fn joint(&self, name: &str) -> &Joint {
        self.joints.iter().find(|j| j.name == name).unwrap_or_else(|| panic!("no joint {name}"))
    }
    /// The joint whose child is `link`.
    pub fn parent_joint(&self, link: &str) -> Option<&Joint> {
        self.joints.iter().find(|j| j.child == link)
    }
    /// Angle (deg) of every joint, coupled ones from their master.
    pub fn resolve(&self, a: &Angles) -> Angles {
        let mut out = Angles::new();
        for j in &self.joints {
            let v = match &j.coupled {
                Some((m, r)) => a.get(m).copied().unwrap_or(0.0) * r,
                None => a.get(&j.name).copied().unwrap_or(0.0),
            };
            out.insert(j.name.clone(), v);
        }
        out
    }
    /// Pose of every link in the hand frame (forearm fixed).
    pub fn poses(&self, a: &Angles) -> BTreeMap<String, Pose> {
        let a = self.resolve(a);
        let mut out = BTreeMap::new();
        out.insert("forearm".to_string(), Pose::ID);
        // Joints are listed parent first.
        for j in &self.joints {
            let p = out[&j.parent];
            let q = a[&j.name].to_radians();
            out.insert(j.child.clone(), p.then(&j.origin).then(&Pose::rot(j.axis, q)));
        }
        out
    }
    /// Joint origin and axis in the hand frame at angles `a`.
    pub fn joint_world(&self, a: &Angles, name: &str) -> (V3, V3) {
        let poses = self.poses(a);
        let j = self.joint(name);
        let f = poses[&j.parent].then(&j.origin);
        (f.t, unit(f.vector(j.axis)))
    }
    pub fn servo_order(&self) -> Vec<&Joint> {
        let mut v: Vec<&Joint> = self.joints.iter().filter(|j| j.servo.is_some()).collect();
        v.sort_by_key(|j| j.servo);
        v
    }
}

pub fn zero() -> Angles {
    Angles::new()
}

/// A power grasp: fingers wrapped round a 40 mm bar, thumb closed over them.
pub fn power_grasp() -> Angles {
    let mut a = Angles::new();
    for (i, f) in ["index", "middle", "ring", "little"].iter().enumerate() {
        a.insert(format!("{f}_mcp"), [62.0, 66.0, 70.0, 74.0][i]);
        a.insert(format!("{f}_pip"), [88.0, 90.0, 92.0, 92.0][i]);
        a.insert(format!("{f}_abd"), [-4.0, 0.0, 3.0, 6.0][i]);
    }
    a.insert("thumb_cmc_flex".into(), 35.0);
    a.insert("thumb_cmc_abd".into(), 30.0);
    a.insert("thumb_mcp".into(), 25.0);
    a.insert("thumb_ip".into(), 30.0);
    a.insert("wrist_flex".into(), 10.0);
    a
}
