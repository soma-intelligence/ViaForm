//! The HandKit kin + phys model, revision R3 (SPEC 4S), built from the CAD (module [`cad`]):
//! the 22 CAD joints with their CAD origins, axes and limits, link masses, COMs and inertias
//! from the printed solids, and the convex decomposition of every printed part as collision
//! geometry (TPU pads soft and grippy, PETG hard). The forearm is fixed on a stand the owner can
//! build (a vertical 2020 aluminium extrusion post on a plate clamped to a table, the forearm
//! upright on a foot block and strapped to the post, palm facing the thrower), so the hand
//! catches with the wrist and fingers only.
//!
//! Actuation (R3): 13 STS3215 (7.4 V version at 6 V, datasheet numbers, design-rules H3) in the
//! forearm: 11 flexors on 7.5 mm spools over MCP 7 / PIP 6 mm joint pulleys (DIP = 0.75 PIP by
//! a coupling, the CAD's `coupled_to`), 2 wrist servos on direct horns; 5 SC09 in the palm on
//! the abductions by ball-link pushrods (ratio 1). The tendon loop is folded into each flexor
//! servo as a series stiffness (design-rules H1, the "fast" fidelity: an actuator on tendon
//! length with the tendon cap as its force limit); sheath capstan losses, the 2 s tendon peak
//! budget and thermal derating are applied control side by the hand link (H4), as the
//! firmware does.
//!
//! Frames: world Z up, the thrower stands on +X. The hand frame (SPEC 6, = CAD forearm frame)
//! sits on the stand at [`BuildOpts::hand_base`].

use std::sync::{Arc, OnceLock};

use serde::Serialize;
use viaform_kin::math::{Iso3, UnitQuat, Vec3};
use viaform_kin::model::{Actuator, Coupling, CouplingKind, Drive, Frame, Inertial, Joint, JointKind, Limits, Link};
use viaform_kin::nalgebra::{Matrix3, Rotation3, Translation3};
use viaform_kin::Model as KinModel;
use viaform_phys::actuator::{ActuatorKind, ServoParams};
use viaform_phys::model::{ContactParams, ModelBuilder, PhysModel, ShapeSpec};

use crate::cad::CadHand;
use crate::spec::{DEG, HandSpec};

/// Number of hand joints and hand servos.
pub const NJ: usize = 22;
pub const NS: usize = 18;

/// The CAD hand of this repository, loaded once.
pub fn cad() -> &'static CadHand {
    static CAD: OnceLock<CadHand> = OnceLock::new();
    CAD.get_or_init(|| CadHand::load(&crate::repo_root()))
}

/// Hand joint names in SPEC order (`fw_core::JOINT_NAMES`).
pub fn joint_names() -> [&'static str; NJ] {
    handkit_fw_core::JOINT_NAMES
}

/// Servo index (id - 1) to (joint index in SPEC order, ratio joint/servo). The PIP servos also
/// carry the DIP through the coupling. Ratios are the firmware's (`mapping::joint_per_spool`):
/// flexors r_spool / r_joint (MCP 7.5 / 7, PIP 7.5 / 6), abductions 1 (pushrod), wrist 1.
pub fn servo_joint(s: usize) -> (usize, f64) {
    let r = handkit_fw_core::mapping::joint_per_spool(s) as f64;
    match s {
        0..=11 => {
            let f = s / 3;
            let k = s % 3;
            (2 + 4 * f + k, r)
        }
        12..=15 => (18 + (s - 12), r),
        16 => (0, 1.0),
        _ => (1, 1.0),
    }
}

/// Servo class of a servo index: 0 SC09 (abductions, in the palm), 1 STS3215 on the wrist
/// (direct horn), 2 STS3215 flexor (spool, tendon).
pub fn servo_class(s: usize) -> usize {
    if s >= 16 {
        1
    } else if handkit_fw_core::is_sts(s) {
        2
    } else {
        0
    }
}

/// STS3215 (7.4 V version) at 6 V, design-rules H3 [S57]: stall 16.5 kg cm, N m.
pub const STS_STALL: f64 = 1.62;
/// STS3215 no-load speed at 6 V, 42 rpm, rad/s.
pub const STS_NO_LOAD: f64 = 4.4;
/// STS3215 stall current at 6 V, A.
pub const STS_STALL_A: f64 = 2.0;
/// SC09 at 6 V: 2.3 kg cm stall, 0.1 s / 60 deg, 1.0 A stall.
pub const SC09_STALL: f64 = 2.3 * 9.80665 * 0.01;
pub const SC09_STALL_A: f64 = 1.0;
/// Axial stiffness of one 0.5 mm UHMWPE strand over the sheath run, N/m (GAPS SIM line,
/// design-rules H4: about 10 kN/m per strand).
pub const TENDON_K: f64 = 10_000.0;
/// Sheath capstan friction coefficient (SPEC 4S: about 0.1) and the bend of the sheath route
/// outside the wrist (forearm plate to palm plate, our estimate from the CAD route: two
/// 45 deg bends), rad.
pub const CAPSTAN_MU: f64 = 0.10;
pub const CAPSTAN_FIXED_BEND: f64 = 90.0 * DEG;

/// Capstan efficiency of a flexor through the wrist sheaths at wrist angles (flex, dev):
/// `exp(-mu theta)`, theta = fixed bends + |flex| + |dev| (the sheaths follow the wrist).
pub fn capstan_eff(mu: f64, flex: f64, dev: f64) -> f64 {
    (-mu * (CAPSTAN_FIXED_BEND + flex.abs() + dev.abs())).exp()
}

/// Servo parameters of the three classes.
#[derive(Clone, Debug, Serialize)]
pub struct ServoModel {
    pub sc09: ServoParams,
    pub st3215: ServoParams,
    /// STS3215 flexor on a spool: torque capped at the 110 N tendon cap.
    pub sts_flexor: ServoParams,
    /// Equivalent stiffness of the closed tendon loop at the spool, N m/rad.
    pub tendon_spool_stiffness: f64,
}

/// SC09 in the palm on a ball-link pushrod (ratio 1): servo loop at full stall over 5 deg of
/// error, gear friction as 90 % efficiency.
pub fn sc09(backlash_deg: f64) -> ServoParams {
    ServoParams {
        kp: SC09_STALL / (5.0 * DEG),
        // About 0.3 of critical on the abduction (knuckle + finger + reflected rotor): with
        // 0.004 the 1 deg backlash and the deadband kept a +-6 deg limit cycle going.
        kd: 0.02,
        stall_torque: SC09_STALL,
        no_load_speed: 60.0 * DEG / 0.1,
        max_torque: SC09_STALL,
        gear_ratio: 300.0,
        efficiency: 0.9,
        rotor_inertia: 3.0e-9,
        backlash: backlash_deg * DEG,
        deadband: 300.0 * DEG / 1024.0,
        encoder_counts: 1024.0 * 360.0 / 300.0,
        stall_current: SC09_STALL_A,
    }
}

/// STS3215 at 6 V on the wrist (direct horn): datasheet stall and no-load speed, velocity
/// droop through the torque-speed line, 4096-count encoder, 345:1, friction as 90 %
/// efficiency (H3: about 10 % of the maximum torque), rotor inertia 1e-8 kg m^2 (unknown on the
/// sheet; reflected 1.2e-3 kg m^2, fit it from a step response at bring-up).
pub fn st3215(backlash_deg: f64) -> ServoParams {
    ServoParams {
        kp: STS_STALL / (4.0 * DEG),
        // About 0.3 of critical on the wrist (hand about 0.5 kg at 80 mm plus the reflected
        // rotor).
        kd: 0.15,
        stall_torque: STS_STALL,
        no_load_speed: STS_NO_LOAD,
        max_torque: STS_STALL,
        gear_ratio: 345.0,
        efficiency: 0.9,
        rotor_inertia: 1.0e-8,
        backlash: backlash_deg * DEG,
        deadband: 360.0 * DEG / 4096.0,
        encoder_counts: 4096.0,
        stall_current: STS_STALL_A,
    }
}

/// STS3215 flexor at the spool: the servo loop (full stall at 5 deg of error) in series with
/// the closed tendon loop (two strands, `2 k r^2` at the spool); torque capped by the tendon
/// cap (`tendon_cap * spool_r`). The reflected rotor inertia is seen at the joint through the
/// spool ratio, which the coupling does.
pub fn sts_flexor(backlash_deg: f64, tendon_cap: f64, spool_r: f64) -> ServoParams {
    let k_servo = STS_STALL / (5.0 * DEG);
    let k_tendon = 2.0 * TENDON_K * spool_r * spool_r;
    ServoParams { kp: 1.0 / (1.0 / k_servo + 1.0 / k_tendon), kd: 0.01, max_torque: tendon_cap * spool_r, ..st3215(backlash_deg) }
}

/// A ball.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub enum BallKind {
    Tennis,
    Foam,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct BallSpec {
    pub kind: BallKind,
    pub radius: f64,
    pub mass: f64,
    pub friction: f64,
    /// Drag coefficient (smooth-ish sphere, subcritical).
    pub cd: f64,
    /// Contact stiffness ball + TPU pad in series, N/m, and dissipation time, s.
    pub contact_k: f64,
    pub contact_tau: f64,
}

impl BallSpec {
    pub fn tennis() -> Self {
        // 67 mm, 58 g, felt on TPU about 1.0; ball about 15 kN/m in series with the pad.
        BallSpec { kind: BallKind::Tennis, radius: 0.0335, mass: 0.058, friction: 1.0, cd: 0.55, contact_k: 1.3e4, contact_tau: 0.0005 }
    }
    pub fn foam() -> Self {
        // 70 mm, 20 g soft foam, grips the TPU (1.2), very soft and dead.
        BallSpec { kind: BallKind::Foam, radius: 0.035, mass: 0.020, friction: 1.2, cd: 0.50, contact_k: 2.5e3, contact_tau: 0.003 }
    }
    pub fn of(kind: BallKind) -> Self {
        match kind {
            BallKind::Tennis => Self::tennis(),
            BallKind::Foam => Self::foam(),
        }
    }
    /// Quadratic drag factor over mass: a = -k |v| v, 1/m (air 1.2 kg/m^3).
    pub fn drag_k(&self) -> f64 {
        0.5 * 1.2 * self.cd * std::f64::consts::PI * self.radius * self.radius / self.mass
    }
}

/// A static box of the stand scene (world frame).
#[derive(Clone, Debug, Serialize)]
pub struct StandBox {
    pub name: String,
    pub size: [f64; 3],
    #[serde(skip)]
    pub pose: Iso3,
    pub material: &'static str,
    /// Has collision (the clamp straps are drawn only).
    pub collide: bool,
}

/// Height of the table top, m (a desk).
pub const TABLE_TOP: f64 = 0.75;
/// Stand parts, m: aluminium base plate thickness, printed foot block under the elbow end,
/// forearm length from the wrist pin to the elbow end face (CAD forearm hulls, z -0.332).
pub const PLATE_T: f64 = 0.008;
pub const FOOT_H: f64 = 0.040;
pub const FOREARM_BELOW_WRIST: f64 = 0.332;
/// Wrist pin height above the floor on the stand, m: table, plate, foot block, forearm.
pub const WRIST_HEIGHT: f64 = TABLE_TOP + PLATE_T + FOOT_H + FOREARM_BELOW_WRIST;

/// Stand layout (experiment switch HK_STAND, default upright).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StandKind {
    /// Forearm vertical, palm facing the thrower.
    Upright,
    /// Forearm horizontal pointing at the thrower, palm up, fingers away from the thrower.
    PalmUpAway,
    /// Forearm horizontal pointing away from the thrower, palm up, fingers toward the thrower.
    PalmUpToward,
}

pub fn stand_kind() -> StandKind {
    static K: OnceLock<StandKind> = OnceLock::new();
    *K.get_or_init(|| match std::env::var("HK_STAND").as_deref() {
        Ok("away") => StandKind::PalmUpAway,
        Ok("toward") => StandKind::PalmUpToward,
        _ => StandKind::Upright,
    })
}

/// Wrist pin height of the palm-up layouts, m.
pub const WRIST_HEIGHT_FLAT: f64 = 1.05;

/// The hand frame on the stand. Upright: forearm vertical (distal up), palm facing the thrower
/// (palm normal, hand -Y, = world +X), wrist pin at (0, 0, WRIST_HEIGHT), like a hand raised
/// to take a catch; hand axes in the world x_h = +Y_w, y_h = -X_w (dorsal, away from the
/// thrower), z_h = +Z_w (distal). Wrist extension (negative wrist_flex) tilts the palm up to
/// face a descending ball, ulnar/radial deviation moves the palm sideways.
pub fn stand_hand_base() -> Iso3 {
    let (cols, h) = match stand_kind() {
        StandKind::Upright => ([Vec3::y(), -Vec3::x(), Vec3::z()], WRIST_HEIGHT),
        StandKind::PalmUpAway => ([Vec3::y(), -Vec3::z(), -Vec3::x()], WRIST_HEIGHT_FLAT),
        StandKind::PalmUpToward => ([-Vec3::y(), -Vec3::z(), Vec3::x()], WRIST_HEIGHT_FLAT),
    };
    let r = Rotation3::from_matrix_unchecked(Matrix3::from_columns(&cols));
    Iso3::from_parts(Translation3::new(0.0, 0.0, h), UnitQuat::from_rotation_matrix(&r))
}

/// Bench frame for the static checks (rebound, close time): forearm horizontal, palm up
/// (hand -Y = world +Z), wrist pin at the origin.
pub fn bench_palm_up() -> Iso3 {
    let r = Rotation3::from_matrix_unchecked(Matrix3::from_columns(&[-Vec3::y(), -Vec3::z(), Vec3::x()]));
    Iso3::from_parts(Translation3::new(0.0, 0.0, 0.0), UnitQuat::from_rotation_matrix(&r))
}

/// The stand the owner builds (world frame): a table, a 200 x 150 x 8 mm aluminium base plate
/// clamped to its front edge, a printed foot block 110 x 110 x 40 mm the elbow end of the
/// forearm stands on, one vertical 2020 extrusion post 300 mm bolted to the plate along the
/// dorsal face of the forearm (away from the thrower), and two steel hose clamps holding the
/// forearm against the post. Nothing of the stand is in front of the palm.
pub fn stand_boxes() -> Vec<StandBox> {
    if stand_kind() != StandKind::Upright {
        return stand_boxes_flat(if stand_kind() == StandKind::PalmUpAway { 1.0 } else { -1.0 });
    }
    let at = |x: f64, y: f64, z: f64| Iso3::from_parts(Translation3::new(x, y, z), UnitQuat::identity());
    let plate_top = TABLE_TOP + PLATE_T;
    let forearm_bottom = plate_top + FOOT_H;
    // Dorsal face of the forearm: hand y max 0.040 = world x -0.040; post centre 10 mm behind.
    let post_x = -0.050;
    let post_len = 0.300;
    vec![
        StandBox { name: "table".into(), size: [0.60, 0.80, 0.025], pose: at(-0.22, 0.0, TABLE_TOP - 0.0125), material: "wood", collide: true },
        StandBox { name: "base_plate".into(), size: [0.20, 0.15, PLATE_T], pose: at(-0.02, 0.0, TABLE_TOP + PLATE_T / 2.0), material: "aluminium", collide: true },
        StandBox { name: "foot_block".into(), size: [0.090, 0.110, FOOT_H], pose: at(0.0, 0.0, plate_top + FOOT_H / 2.0), material: "black", collide: true },
        StandBox { name: "post_2020".into(), size: [0.020, 0.020, post_len], pose: at(post_x, 0.0, plate_top + post_len / 2.0), material: "aluminium", collide: true },
        StandBox { name: "strap_a".into(), size: [0.110, 0.125, 0.010], pose: at(-0.005, 0.0, forearm_bottom + 0.060), material: "steel", collide: false },
        StandBox { name: "strap_b".into(), size: [0.110, 0.125, 0.010], pose: at(-0.005, 0.0, forearm_bottom + 0.230), material: "steel", collide: false },
    ]
}

/// Palm-up layouts: the forearm horizontal on a 2020 post and a saddle under its elbow end
/// (`side` +1: elbow toward the thrower).
fn stand_boxes_flat(side: f64) -> Vec<StandBox> {
    let at = |x: f64, y: f64, z: f64| Iso3::from_parts(Translation3::new(x, y, z), UnitQuat::identity());
    let forearm_bottom = WRIST_HEIGHT_FLAT - 0.0355;
    let saddle_h = 0.015;
    let post_bottom = TABLE_TOP + PLATE_T;
    let post_top = forearm_bottom - saddle_h;
    let xc = 0.300 * side;
    vec![
        StandBox { name: "table".into(), size: [0.60, 0.80, 0.025], pose: at(xc - 0.10 * side, 0.0, TABLE_TOP - 0.0125), material: "wood", collide: true },
        StandBox { name: "base_plate".into(), size: [0.20, 0.15, PLATE_T], pose: at(xc, 0.0, TABLE_TOP + PLATE_T / 2.0), material: "aluminium", collide: true },
        StandBox { name: "post_2020".into(), size: [0.020, 0.020, post_top - post_bottom], pose: at(xc, 0.0, (post_top + post_bottom) / 2.0), material: "aluminium", collide: true },
        StandBox { name: "saddle".into(), size: [0.060, 0.110, saddle_h], pose: at(xc, 0.0, post_top + saddle_h / 2.0), material: "black", collide: true },
    ]
}

/// Options for one built model (domain randomization lives here).
#[derive(Clone, Debug)]
pub struct BuildOpts {
    pub ball: Option<BallSpec>,
    /// Friction of the TPU pads and of the PETG structure.
    pub pad_friction: f64,
    pub petg_friction: f64,
    pub sc09_backlash_deg: f64,
    pub st3215_backlash_deg: f64,
    /// Floor and the stand scene (table, plate, post, saddle).
    pub stand: bool,
    /// Extra fixed box (validation: a load cell under a fingertip), (pose in world, size).
    pub fixture: Option<(Iso3, [f64; 3])>,
    /// Hand frame (CAD forearm frame) in the world.
    pub hand_base: Iso3,
    /// Finger to finger and finger to palm contacts.
    pub self_collision: bool,
}

impl Default for BuildOpts {
    fn default() -> Self {
        BuildOpts { ball: None, pad_friction: 1.1, petg_friction: 0.45, sc09_backlash_deg: 1.0, st3215_backlash_deg: 0.5, stand: true, fixture: None, hand_base: stand_hand_base(), self_collision: false }
    }
}

/// Indices into the built model.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Layout {
    /// q index of each hand joint, SPEC order.
    pub hand_q: Vec<usize>,
    pub hand_v: Vec<usize>,
    /// Actuator index of each hand servo (id - 1 order).
    pub hand_act: Vec<usize>,
    /// Links.
    pub forearm: usize,
    pub palm: usize,
    /// Distal links: thumb, index, middle, ring, little (FSR order).
    pub distal: [usize; 5],
    /// Every moving hand link (wrist cross, palm and digits, not the forearm).
    pub hand_links: Vec<usize>,
    pub ball: Option<usize>,
    pub ball_q: usize,
    pub ball_v: usize,
    /// Frames: fingertip pad points (FSR order) and the palm pad centre.
    pub tips: [usize; 5],
    pub palm_frame: usize,
    /// Kin link index of each CAD link (CAD order).
    pub cad_links: Vec<usize>,
}

fn lim(lo: f64, hi: f64, vel: f64, eff: f64) -> Limits {
    Limits { lower: lo, upper: hi, velocity: vel, effort: eff }
}

fn at(x: f64, y: f64, z: f64) -> Iso3 {
    Iso3::from_parts(Translation3::new(x, y, z), UnitQuat::identity())
}

/// The built scene: kin model, phys model and indices.
pub struct Built {
    pub kin: KinModel,
    pub phys: Arc<PhysModel>,
    pub layout: Layout,
    pub spec: HandSpec,
    pub servo: ServoModel,
    pub stand: Vec<StandBox>,
    pub hand_base: Iso3,
}

/// Fingertip pad point of a distal link (link frame): the centroid of the pad hull vertices in
/// the distal 40 % of the pad, moved onto the pad's palmar surface.
pub fn tip_point(link: &str) -> Vec3 {
    let pts = cad().pad_points(link);
    assert!(!pts.is_empty(), "no pad hulls on {link}");
    let (zmin, zmax) = pts.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.z), a.1.max(p.z)));
    let sel: Vec<&Vec3> = pts.iter().filter(|p| p.z >= zmin + 0.6 * (zmax - zmin)).collect();
    let c = sel.iter().fold(Vec3::zeros(), |a, p| a + **p) / sel.len() as f64;
    let ymin = sel.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    Vec3::new(c.x, ymin, c.z)
}

/// Palm pad centre on its palmar surface (palm link frame).
pub fn palm_point() -> Vec3 {
    let pts = cad().pad_points("palm");
    let c = pts.iter().fold(Vec3::zeros(), |a, p| a + p) / pts.len() as f64;
    let ymin = pts.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    Vec3::new(c.x, ymin, c.z)
}

/// Builds the model.
pub fn build(spec: &HandSpec, o: &BuildOpts) -> Built {
    let cad = cad();
    let mut links: Vec<Link> = vec![];
    let mut joints: Vec<Joint> = vec![];
    let mut actuators: Vec<Actuator> = vec![];
    let mut couplings: Vec<Coupling> = vec![];
    let mut frames: Vec<Frame> = vec![];
    let mut lay = Layout::default();
    let inert = |l: &crate::cad::CadLink| Some(Inertial { mass: l.mass, com: Vec3::new(l.com[0], l.com[1], l.com[2]), inertia: l.inertia });
    // World (stand) and the forearm fixed on it.
    links.push(Link { name: "world".into(), inertial: Some(Inertial { mass: 1.0, com: Vec3::zeros(), inertia: [0.01, 0.01, 0.01, 0.0, 0.0, 0.0] }) });
    let mut kin_of = vec![usize::MAX; cad.links.len()];
    let fi = cad.link_index("forearm");
    links.push(Link { name: "forearm".into(), inertial: inert(&cad.links[fi]) });
    joints.push(Joint { name: "stand_mount".into(), kind: JointKind::Fixed, parent: 0, origin: o.hand_base, axis: Vec3::z(), limits: Limits::default() });
    kin_of[fi] = 1;
    let mut hand_joints = vec![];
    for j in &cad.joints {
        let ci = cad.link_index(&j.child);
        let pi = cad.link_index(&j.parent);
        let l = &cad.links[ci];
        links.push(Link { name: l.name.clone(), inertial: inert(l) });
        kin_of[ci] = links.len() - 1;
        let fast = j.name.starts_with("wrist");
        joints.push(Joint {
            name: j.name.clone(),
            kind: JointKind::Revolute,
            parent: kin_of[pi],
            origin: j.origin,
            axis: Vec3::new(j.axis[0], j.axis[1], j.axis[2]),
            limits: lim(j.limits.0, j.limits.1, if fast { 8.0 } else { 15.0 }, if fast { STS_STALL } else { 1.0 }),
        });
        hand_joints.push(joints.len() - 1);
    }
    lay.cad_links = kin_of.clone();
    let kl = |name: &str| kin_of[cad.link_index(name)];
    lay.forearm = 1;
    lay.palm = kl("palm");
    lay.distal = [kl("thumb_distal"), kl("index_distal"), kl("middle_distal"), kl("ring_distal"), kl("little_distal")];
    for (k, name) in ["thumb_distal", "index_distal", "middle_distal", "ring_distal", "little_distal"].iter().enumerate() {
        let p = tip_point(name);
        frames.push(Frame { name: format!("{}_tip", &name[..name.len() - 7]), link: lay.distal[k], offset: at(p.x, p.y, p.z) });
        lay.tips[k] = frames.len() - 1;
    }
    let pp = palm_point();
    frames.push(Frame { name: "palm_centre".into(), link: lay.palm, offset: at(pp.x, pp.y, pp.z) });
    lay.palm_frame = frames.len() - 1;
    // Actuators in servo id order, couplings (DIP from the CAD coupling).
    let mut hand_act = vec![];
    for s in 0..NS {
        let (ji, r) = servo_joint(s);
        let j = hand_joints[ji];
        let jl = joints[j].limits;
        let name = handkit_fw_core::SERVO_NAMES[s];
        let (vel, eff) = match servo_class(s) {
            0 => (60.0 * DEG / 0.1, SC09_STALL),
            1 => (STS_NO_LOAD, STS_STALL),
            _ => (STS_NO_LOAD, spec.spool_torque_cap()),
        };
        actuators.push(Actuator { name: name.into(), drive: Drive::Motor, limits: lim(jl.lower / r, jl.upper / r, vel, eff) });
        let a = actuators.len() - 1;
        let dip = cad.joints.iter().position(|cj| cj.coupled_to.as_ref().is_some_and(|c| c.0 == cad.joints[ji].name));
        if let Some(d) = dip {
            let ratio = cad.joints[d].coupled_to.as_ref().unwrap().1;
            couplings.push(Coupling { name: name.into(), kind: CouplingKind::Linear, actuators: vec![a], joints: vec![j, hand_joints[d]], matrix: vec![r, r * ratio], offset: vec![0.0; 2] });
        } else {
            couplings.push(Coupling { name: name.into(), kind: CouplingKind::Linear, actuators: vec![a], joints: vec![j], matrix: vec![r], offset: vec![0.0] });
        }
        hand_act.push(a);
    }
    let mut kin = KinModel { name: "HandKit".into(), links, joints, actuators, couplings, end_effectors: frames };
    kin.normalize().expect("HandKit kin model");
    let qo = kin.q_offsets();
    let vo = kin.v_offsets();
    lay.hand_q = hand_joints.iter().map(|&j| qo[j]).collect();
    lay.hand_v = hand_joints.iter().map(|&j| vo[j]).collect();
    lay.hand_act = hand_act;
    lay.hand_links = (2..kin.links.len()).collect();
    // Phys.
    let mut b = ModelBuilder::new(kin.clone());
    b.self_collision = o.self_collision;
    for (ci, l) in cad.links.iter().enumerate() {
        for (k, h) in l.hulls.iter().enumerate() {
            // The forearm is fixed to the world, so phys collides it with the hand links even
            // with self collision off. Its hulls that reach the wrist (the TPU bellows, which
            // folds with the wrist, and the spine's clevis, whose convex hull fills the slot the
            // wrist cross turns in) would lock the wrist: forearm hulls above 12 mm below the
            // wrist pin get no collision. The wrist's range is the CAD joint limits (the stop
            // bars), as a joint limit.
            if ci == 0 && h.points.iter().any(|p| p[2] > -0.012) {
                continue;
            }
            let mu = if h.pad { o.pad_friction } else { o.petg_friction };
            b.geom(kin_of[ci], &format!("{}_{}{}", h.part, if h.pad { "padhull" } else { "hull" }, k), ShapeSpec::ConvexHull { points: h.points.clone() }, Iso3::identity(), mu);
        }
    }
    let stand = if o.stand { stand_boxes() } else { vec![] };
    if o.stand {
        b.ground(0.6);
        for s in stand.iter().filter(|s| s.collide) {
            b.geom(0, &s.name, ShapeSpec::Box { size: s.size }, s.pose, 0.6);
        }
    }
    if let Some((pose, size)) = o.fixture {
        b.geom(0, "fixture", ShapeSpec::Box { size }, pose, o.pad_friction);
    }
    let mut contact = ContactParams::default();
    if let Some(ball) = o.ball {
        contact.stiffness = ball.contact_k;
        contact.dissipation = ball.contact_tau;
        let link = b.free_shape("ball", ShapeSpec::Sphere { radius: ball.radius }, ball.mass, at(3.0, 0.0, 1.5), ball.friction).expect("ball");
        lay.ball = Some(link);
    } else {
        // Pads and fixtures: TPU 95A pad, about 30 kN/m per point.
        contact.stiffness = 3.0e4;
        contact.dissipation = 0.002;
    }
    b.contact = contact;
    // Joint damping and friction: bushings and the no-load sheath drag (about 0.5 N of tendon
    // drag on the joint pulley, design-rules H4), wrist bearings.
    for (k, &j) in hand_joints.iter().enumerate() {
        let p = b.joint_params(j);
        p.damping = if k < 2 { 0.02 } else { 0.0015 };
        p.friction = if k < 2 { 0.01 } else { 0.0035 };
    }
    let servo = ServoModel {
        sc09: sc09(o.sc09_backlash_deg),
        st3215: st3215(o.st3215_backlash_deg),
        sts_flexor: sts_flexor(o.st3215_backlash_deg, spec.tendon_cap, spec.spool_radius),
        tendon_spool_stiffness: 2.0 * TENDON_K * spec.spool_radius * spec.spool_radius,
    };
    for (s, &a) in lay.hand_act.iter().enumerate() {
        let p = match servo_class(s) {
            0 => servo.sc09.clone(),
            1 => servo.st3215.clone(),
            _ => servo.sts_flexor.clone(),
        };
        b.actuator(a, ActuatorKind::Servo(p));
    }
    let phys = b.build().expect("HandKit phys model");
    if let Some(bl) = lay.ball {
        let j = bl - 1;
        lay.ball_q = phys.joints[j].qo;
        lay.ball_v = phys.joints[j].vo;
    }
    Built { kin, phys, layout: lay, spec: spec.clone(), servo, stand, hand_base: o.hand_base }
}

/// The hand alone (no stand, no floor), hand frame at the world origin: kin validation, the CAD
/// comparison and the MJCF export.
pub fn hand_only(spec: &HandSpec) -> Built {
    build(spec, &BuildOpts { stand: false, hand_base: Iso3::identity(), ..Default::default() })
}
