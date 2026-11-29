//! The HandKit R5 contract in numbers (handkit/SPEC.md sections 2, 3, 4T and 6) and the
//! kinematic tree built from them. Units mm and degrees; hand frame at the wrist flexion axis
//! centre, +Z distal along the middle finger, +Y dorsal, +X radial (SPEC 6).
//!
//! R5 tree: elbow (fixed, the elbow cap and the ulna side) -> radius (forearm_pro: the whole
//! forearm with the muscle bank turns about the oblique pronation axis) -> carpus (wrist_flex)
//! -> palm (wrist_dev) -> fingers and thumb. Finger MCPs are a rocking pin (abduction passive,
//! about the same centre as flexion); DIP follows PIP through the oblique retinacular loop.

use std::collections::BTreeMap;

use crate::geom::*;

pub const HAND_LENGTH: f64 = 190.0;
pub const BREADTH: f64 = 86.0;
pub const PALM_THICKNESS: f64 = 28.0;
/// Elbow to wrist crease (R5), the wrist crease taken at z = 0.
pub const FOREARM_LENGTH: f64 = 317.0;
pub const ELBOW_Z: f64 = -FOREARM_LENGTH;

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

/// MCP centres (hand frame, home): middle fingertip at HAND_LENGTH, knuckle arc (little 14 mm
/// back), small transverse arch.
pub fn mcp_centre(f: usize) -> V3 {
    let middle_z = HAND_LENGTH - (FINGERS[1].pp + FINGERS[1].mp + FINGERS[1].dp);
    let x = [23.5, 0.0, -22.5, -42.5][f];
    let back = [3.0, 0.0, 4.0, 14.0][f];
    let y = [0.0, 0.5, -1.0, -3.0][f];
    [x, y, middle_z - back]
}
/// Natural splay at zero abduction, deg about +Y (radial positive).
pub const SPLAY: [f64; 4] = [4.0, 0.0, -4.0, -9.0];
/// Wrist deviation axis distal of the flexion axis.
pub const DEV_OFFSET: f64 = 6.0;

/// Pronation axis: from the centre of the elbow seam ring to the ulnar head at the wrist, as
/// the human axis runs from the radial head to the ulnar head; the hand turns about its ulnar
/// side.
pub const PRO_A: V3 = [0.0, 0.0, -274.0];
pub const PRO_B: V3 = [-12.0, 3.0, 0.0];
pub fn pro_axis() -> V3 {
    unit(sub(PRO_B, PRO_A))
}

/// Thumb CMC centre (trapezium, radial base of the palm, palmar of the mid-plane).
pub const THUMB_CMC: V3 = [13.4, -20.6, 29.3];
/// Thumb metacarpal rest direction and the CMC pin (flexion, driven by OPP) axis; tuned by
/// the opposition check (see checks.rs, opposition search). R5 catch pass: a placement that
/// keeps the thumb beside the palm at the reposition limit was searched and rejected (no
/// placement with one actuated CMC axis gave pad-to-pad facing for index and middle;
/// docs/handkit/review/mechanics-r5-catch.md), so the thumb stays where opposition passes.
pub const THUMB_REST_DIR: V3 = [0.235, -0.797, 0.556];
pub const THUMB_PIN_DIR: V3 = [-0.567, -0.801, -0.191];
pub const THUMB_IP_TILT_DEG: f64 = 7.0;

/// Ranges of motion, deg (SPEC 3 and 4T).
pub const PRO: [f64; 2] = [-80.0, 80.0];
pub const WRIST_FLEX: [f64; 2] = [-60.0, 70.0];
pub const WRIST_DEV: [f64; 2] = [-20.0, 30.0];
/// Finger abduction limits, deg (positive away from the middle finger for index, ring and
/// little; radial for the middle). Toward a neighbour the limit stops at contact with the
/// neighbour at zero: spread comes from the fingers moving apart together, as in a hand.
pub const ABD_LIMITS: [[f64; 2]; 4] = [[-3.0, 20.0], [-5.0, 5.0], [-3.0, 6.0], [-3.0, 25.0]];
/// Rest spread of each finger (deg, positive away from the middle finger): where the MCP
/// ligament cord holds the finger when no muscle acts (sim bounce study 2026-11-28: ring 5,
/// little 18 cup the hand for large balls). The spread converges as the MCP flexes.
pub const ABD_REST_DEG: [f64; 4] = [0.0, 0.0, 5.0, 18.0];
pub fn abd_rest(fi: usize) -> f64 {
    ABD_REST_DEG[fi]
}
/// MCP ligament hooks (hand frame): the palmar base of each proximal phalanx at the rest
/// spread, 10.6 mm palmar of and 2 mm distal of the abduction axis.
pub fn ligament_hooks(m: &Model) -> [V3; 4] {
    let mut ra = zero();
    for (i, f) in FINGERS.iter().enumerate() {
        ra.insert(format!("{}_abd", f.name), abd_rest(i));
    }
    let rp = m.poses(&ra);
    let hook = |f: usize| -> V3 { rp[&format!("{}_knuckle", FINGERS[f].name)].point([0.0, -10.6, 2.0]) };
    [hook(0), hook(1), hook(2), hook(3)]
}
/// The palm's ulnar hook post for the little finger's outer loop (hand frame).
pub fn ulnar_ligament_post() -> V3 {
    [-45.0, -11.0, 54.0]
}
pub fn abd_limits(fi: usize) -> [f64; 2] {
    ABD_LIMITS[fi]
}
pub const MCP: [f64; 2] = [-10.0, 90.0];
pub const PIP: [f64; 2] = [0.0, 105.0];
pub const DIP: [f64; 2] = [0.0, 80.0];
/// DIP = 0.7 PIP through the oblique retinacular loop (R5).
pub const DIP_RATIO: f64 = 0.7;
/// CMC flexion: the lower limit is the reposition (open) limit, the catch pre-shape the ball
/// check uses; +60 is full opposition across the palm.
/// Upper stop 47 (sim item 17: the thumb closes to about 45 deg in use; was 60, whose
/// sweep cut the low band of the palm pad).
pub const CMC_FLEX: [f64; 2] = [-15.0, 47.0];
/// CMC abduction (R5 second thumb axis, unit TAB): -65 swings the thumb out beside the palm
/// (radial abduction, the catch pre-shape), +20 brings it across toward the little finger.
pub const CMC_ABD: [f64; 2] = [-65.0, 20.0];
/// The abduction pin sits CMC_ABD_OFFSET proximal of the flexion pin along the metacarpal
/// rest axis (two crossed pins in series, a printed trapezium between them).
pub const CMC_ABD_OFFSET: f64 = 16.0;
pub const THUMB_MCP: [f64; 2] = [-10.0, 60.0];
pub const THUMB_IP: [f64; 2] = [-10.0, 80.0];

/// Passive joint centring (TPU ligaments), estimates for the sim: N m per rad.
pub const ABD_STIFFNESS: f64 = 0.05;
pub const CMC_ABD_STIFFNESS: f64 = 0.08;

pub const PIN_D: f64 = 3.0;
/// Tendon (R5 catch pass): UHMWPE (Dyneema) 12-strand braid 0.7 mm, 200 lb class, line
/// break >= 890 N. The impact case (fw-core F_IMPACT_DESIGN 170 N, SF 4) asks >= 680 N at
/// the weakest point, so every termination is a spliced eye or three or more turns round a
/// 3 mm pin (about 85 % efficiency, 756 N), never a bare knot (about 55 %). The PTFE liners
/// (1 mm bore) take the 0.7 mm braid.
pub const TENDON_D: f64 = 0.7;
pub const TENDON_BREAK_N: f64 = 890.0;
pub const TENDON_TERMINATION_EFF: f64 = 0.85;
/// Impact peak the tendon path is designed for (fw-core r5::F_IMPACT_DESIGN, rigid-tendon
/// plant); with the series elastic in the chain the computed peak is lower (docs/handkit/review).
pub const TENDON_IMPACT_N: f64 = 170.0;
/// Peak and hold caps as R3 C2 (firmware current limits).
pub const TENDON_PEAK_N: f64 = 110.0;
pub const TENDON_HOLD_N: f64 = 55.0;

/// Series elastic on each flexor (R5, re-sized 2026-11-27 for fatigue): a compression
/// spring on the tendon, shot-peened music wire 1.4 mm (ASTM A228, Sut = 2211 d^-0.145 =
/// 2.10 GPa), 8.0 mm OD (D 6.6, C 4.7, Wahl 1.33), 10.9 active coils, squared and ground,
/// solid 18.1 mm, free 25 mm. k = G d^4 / (8 D^3 n) = 81,700 * 3.84 / (8 * 287.5 * 10.9) =
/// 12.5 N/mm; preload 5 N. A stop on the PTFE sleeve (a shoulder that meets the spring seat)
/// ends the travel at 5.5 mm, 1 mm before coil bind: 74 N, shear 8 F D Kw / (pi d^3) =
/// 600 MPa there (0.29 Sut, under the 0.45 Sut static limit without preset). Fatigue,
/// 5 N to 74 N every catch: Goodman with the Zimmerli peened values (Ssa 398, Ssm 534 MPa,
/// Ssu 0.67 Sut) gives a safety factor of 1.5 for infinite life. Past the stop the line is
/// the only compliance. The first R5 spring (1.1 mm, 7.8 OD, 5.7 N/mm) reached 1.1 to 1.2 GPa
/// at coil bind and had no fatigue margin.
pub const SEA_K_N_PER_MM: f64 = 12.5;
pub const SEA_PRELOAD_N: f64 = 5.0;
/// Spring travel from preload to the stop, mm (the stop takes any force past SEA_STOP_N).
pub const SEA_TRAVEL_MM: f64 = 5.5;
pub const SEA_STOP_N: f64 = SEA_PRELOAD_N + SEA_K_N_PER_MM * SEA_TRAVEL_MM;

/// The muscle unit (R5 placeholder until handkit/actuator.json): brushless motor + 6:1 stage +
/// spool + 14-bit encoder.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Actuator {
    pub source: String,
    pub motor_d: f64,
    pub motor_l: f64,
    pub stage_l: f64,
    pub spool_w: f64,
    pub enc_l: f64,
    pub ratio: f64,
    pub spool_r: f64,
    /// Spool radius of the wrist and pronation units (WFX, WDV, PRO).
    pub spool_r_wrist: f64,
    pub motor_mass_g: f64,
    pub unit_mass_g: f64,
    pub cont_nm: f64,
    pub peak_nm: f64,
    pub no_load_rpm: f64,
}

impl Actuator {
    pub fn placeholder() -> Actuator {
        Actuator {
            source: "SPEC 4T placeholder (handkit/actuator.json absent)".into(),
            motor_d: 28.0,
            motor_l: 18.0,
            stage_l: 8.0,
            spool_w: 6.0,
            enc_l: 2.0,
            ratio: 6.0,
            spool_r: 5.0,
            spool_r_wrist: 5.0,
            motor_mass_g: 32.0,
            // Motor 32 g + printed stage 7 g + encoder board 3 g + spool 2 g + screws 1 g.
            unit_mass_g: 45.0,
            cont_nm: 0.06,
            peak_nm: 0.12,
            no_load_rpm: 2800.0,
        }
    }
    /// handkit/actuator.json (electronics workstream) when present. Keys are read
    /// defensively: any missing number keeps the placeholder.
    pub fn load() -> Actuator {
        let mut a = Actuator::placeholder();
        let p = crate::root().join("handkit/actuator.json");
        let Ok(bytes) = std::fs::read(&p) else { return a };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return a };
        let num = |keys: &[&str]| -> Option<f64> {
            for k in keys {
                let mut cur = &v;
                let mut ok = true;
                for part in k.split('.') {
                    match cur.get(part) {
                        Some(n) => cur = n,
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    if let Some(x) = cur.as_f64() {
                        return Some(x);
                    }
                }
            }
            None
        };
        // handkit-actuator/1 (electronics, 2026-11-27): the envelope stack and the spool radii.
        if let Some(x) = num(&["envelope.diameter_mm"]) {
            a.motor_d = x;
        }
        // Stack: motor body, the cycloid stage (with any gap), the spool; the rest of the
        // envelope length is the base end (encoder board, magnet, air gap, any driver).
        if let Some(st) = v.get("envelope").and_then(|e| e.get("stack_mm")).and_then(|x| x.as_object()) {
            let mut stage = 0.0;
            let mut other = 0.0;
            for (k, x) in st {
                let x = x.as_f64().unwrap_or(0.0);
                if k == "motor_body" {
                    a.motor_l = x;
                } else if k.starts_with("spool") {
                    a.spool_w = x;
                } else if k.starts_with("cycloid") || k == "gap" {
                    stage += x;
                } else {
                    other += x;
                }
            }
            if stage > 0.0 {
                a.stage_l = stage;
            }
            a.enc_l = other;
        }
        // The envelope length wins over the stack sum: any remainder goes to the driver end.
        if let Some(l) = num(&["envelope.length_mm"]) {
            let d = l - a.length();
            if d.abs() > 0.05 {
                a.enc_l = (a.enc_l + d).max(0.0);
            }
        }
        if let Some(x) = num(&["spool.radius_mm_fingers_thumb"]) {
            a.spool_r = x;
        }
        if let Some(x) = num(&["spool.radius_mm_wrist_pronation"]) {
            a.spool_r_wrist = x;
        }
        if let Some(x) = num(&["mass_per_unit_g.total_estimate"]) {
            a.unit_mass_g = x;
        }
        if let Some(x) = num(&["motor.mass_g_with_wire"]) {
            a.motor_mass_g = x;
        }
        let eff = num(&["stage.efficiency_model"]).unwrap_or(0.85);
        if let Some(x) = num(&["performance_fingers.spool_torque_peak_n_m"]) {
            a.peak_nm = x / a.ratio / eff;
        }
        if let Some(x) = num(&["performance_fingers.spool_torque_continuous_n_m"]) {
            a.cont_nm = x / a.ratio / eff;
        }
        if let Some(v) = num(&["performance_fingers.no_load_tendon_speed_m_s"]) {
            a.no_load_rpm = v * 1000.0 / (std::f64::consts::TAU * a.spool_r) * 60.0 * a.ratio;
        }
        if let Some(x) = num(&["motor.diameter_mm", "motor.dia_mm", "motor_diameter_mm", "motor.d_mm"]) {
            a.motor_d = x;
        }
        if let Some(x) = num(&["motor.length_mm", "motor.height_mm", "motor_length_mm", "motor.l_mm"]) {
            a.motor_l = x;
        }
        if num(&["envelope.stack_mm.cycloid_stage"]).is_none() {
            if let Some(x) = num(&["stage.length_mm", "stage.height_mm", "stage_length_mm", "gear.length_mm"]) {
                a.stage_l = x;
            }
        }
        if let Some(x) = num(&["stage.ratio", "stage_ratio", "ratio", "gear.ratio"]) {
            a.ratio = x;
        }
        if let Some(x) = num(&["spool.radius_mm", "spool_radius_mm", "spool_r_mm"]) {
            a.spool_r = x;
        }
        if let Some(x) = num(&["motor.mass_g", "motor_mass_g"]) {
            a.motor_mass_g = x;
        }
        if let Some(x) = num(&["unit.mass_g", "unit_mass_g"]) {
            a.unit_mass_g = x;
        }
        if let Some(x) = num(&["motor.continuous_nm", "motor.cont_nm", "continuous_torque_nm"]) {
            a.cont_nm = x;
        }
        if let Some(x) = num(&["motor.peak_nm", "peak_torque_nm"]) {
            a.peak_nm = x;
        }
        if let Some(x) = num(&["motor.no_load_rpm", "no_load_rpm", "motor.rpm"]) {
            a.no_load_rpm = x;
        }
        a.source = format!("handkit/actuator.json (sha256 {})", &crate::io::sha256_hex(&bytes)[..12]);
        // What-if (debug): HK_UNIT_LENGTH overrides the unit length (the driver end takes it).
        if let Some(l) = std::env::var("HK_UNIT_LENGTH").ok().and_then(|s| s.parse::<f64>().ok()) {
            a.enc_l = (a.enc_l + l - a.length()).max(0.0);
            a.source = format!("{} with HK_UNIT_LENGTH {l}", a.source);
        }
        a
    }
    pub fn envelope_r(&self) -> f64 {
        0.5 * self.motor_d + 0.5
    }
    pub fn body_l(&self) -> f64 {
        self.enc_l + self.motor_l + self.stage_l
    }
    pub fn length(&self) -> f64 {
        self.body_l() + self.spool_w
    }
    /// Tendon pull at the spool (N) for a motor torque, stage efficiency 0.85.
    pub fn pull_n(&self, motor_nm: f64) -> f64 {
        motor_nm * self.ratio * 0.85 / (self.spool_r * 1e-3)
    }
    /// Tendon speed at the spool, no load (mm/s).
    pub fn speed_mm_s(&self) -> f64 {
        self.no_load_rpm / self.ratio / 60.0 * std::f64::consts::TAU * self.spool_r
    }
}

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: String,
    pub child: String,
    pub origin: Pose,
    pub axis: V3,
    pub limits: [f64; 2],
    pub coupled: Option<(String, f64)>,
    /// Passive (no muscle): centring stiffness N m / rad.
    pub passive: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub links: Vec<String>,
    pub joints: Vec<Joint>,
}

/// Thumb rest frame at the CMC centre: z along the metacarpal, x along the CMC pin.
/// Thumb placement override (CMC centre, rest direction, CMC pin direction) for the
/// opposition search (`HK_THUMB_SEARCH`); None uses the constants.
pub static THUMB_OVERRIDE: std::sync::RwLock<Option<(V3, V3, V3)>> = std::sync::RwLock::new(None);

pub fn thumb_params() -> (V3, V3, V3) {
    THUMB_OVERRIDE.read().unwrap().unwrap_or((THUMB_CMC, THUMB_REST_DIR, THUMB_PIN_DIR))
}

pub fn thumb_rest_frame() -> Pose {
    let (c, rest, pin) = thumb_params();
    let z = unit(rest);
    let x = unit(sub(pin, scale(z, dot(pin, z))));
    let y = cross(z, x);
    Pose::from_axes(x, y, z, c)
}

pub fn thumb_ip_axis() -> V3 {
    let a = THUMB_IP_TILT_DEG.to_radians();
    [a.cos(), 0.0, -a.sin()]
}

pub fn palm_origin() -> V3 {
    [0.0, 0.0, DEV_OFFSET]
}

pub fn model() -> Model {
    let mut links: Vec<String> = ["elbow", "radius", "carpus", "palm"].iter().map(|s| s.to_string()).collect();
    let mut joints = vec![
        Joint { name: "forearm_pro".into(), parent: "elbow".into(), child: "radius".into(), origin: Pose::trans(PRO_A), axis: pro_axis(), limits: PRO, coupled: None, passive: None },
        Joint { name: "wrist_flex".into(), parent: "radius".into(), child: "carpus".into(), origin: Pose::trans(scale(PRO_A, -1.0)), axis: [1.0, 0.0, 0.0], limits: WRIST_FLEX, coupled: None, passive: None },
        // Ulnar positive: +Z turns toward -X.
        Joint { name: "wrist_dev".into(), parent: "carpus".into(), child: "palm".into(), origin: Pose::trans(palm_origin()), axis: [0.0, -1.0, 0.0], limits: WRIST_DEV, coupled: None, passive: None },
    ];
    let po = palm_origin();
    for (fi, d) in FINGERS.iter().enumerate() {
        let n = d.name;
        let splay = Pose::rot([0.0, 1.0, 0.0], SPLAY[fi].to_radians());
        let c = sub(mcp_centre(fi), po);
        let abd_axis = if fi <= 1 { [0.0, 1.0, 0.0] } else { [0.0, -1.0, 0.0] };
        let lim = abd_limits(fi);
        for l in ["knuckle", "proximal", "middle", "distal"] {
            links.push(format!("{n}_{l}"));
        }
        joints.push(Joint { name: format!("{n}_abd"), parent: "palm".into(), child: format!("{n}_knuckle"), origin: Pose { t: c, ..splay }, axis: abd_axis, limits: lim, coupled: None, passive: Some(ABD_STIFFNESS) });
        joints.push(Joint { name: format!("{n}_mcp"), parent: format!("{n}_knuckle"), child: format!("{n}_proximal"), origin: Pose::ID, axis: [1.0, 0.0, 0.0], limits: MCP, coupled: None, passive: None });
        joints.push(Joint { name: format!("{n}_pip"), parent: format!("{n}_proximal"), child: format!("{n}_middle"), origin: Pose::trans([0.0, 0.0, d.pp]), axis: [1.0, 0.0, 0.0], limits: PIP, coupled: None, passive: None });
        joints.push(Joint { name: format!("{n}_dip"), parent: format!("{n}_middle"), child: format!("{n}_distal"), origin: Pose::trans([0.0, 0.0, d.mp]), axis: [1.0, 0.0, 0.0], limits: DIP, coupled: Some((format!("{n}_pip"), DIP_RATIO)), passive: None });
    }
    let t0 = thumb_rest_frame();
    for l in ["thumb_cmc", "thumb_metacarpal", "thumb_proximal", "thumb_distal"] {
        links.push(l.into());
    }
    let abd_c = sub(t0.t, scale(t0.vector([0.0, 0.0, 1.0]), CMC_ABD_OFFSET));
    joints.push(Joint { name: "thumb_cmc_abd".into(), parent: "palm".into(), child: "thumb_cmc".into(), origin: Pose { t: sub(abd_c, po), ..t0 }, axis: [0.0, 1.0, 0.0], limits: CMC_ABD, coupled: None, passive: None });
    joints.push(Joint { name: "thumb_cmc_flex".into(), parent: "thumb_cmc".into(), child: "thumb_metacarpal".into(), origin: Pose::trans([0.0, 0.0, CMC_ABD_OFFSET]), axis: [1.0, 0.0, 0.0], limits: CMC_FLEX, coupled: None, passive: None });
    joints.push(Joint { name: "thumb_mcp".into(), parent: "thumb_metacarpal".into(), child: "thumb_proximal".into(), origin: Pose::trans([0.0, 0.0, THUMB.mc]), axis: [1.0, 0.0, 0.0], limits: THUMB_MCP, coupled: None, passive: None });
    joints.push(Joint { name: "thumb_ip".into(), parent: "thumb_proximal".into(), child: "thumb_distal".into(), origin: Pose::trans([0.0, 0.0, THUMB.pp]), axis: thumb_ip_axis(), limits: THUMB_IP, coupled: None, passive: None });
    Model { links, joints }
}

pub type Angles = BTreeMap<String, f64>;

impl Model {
    pub fn joint(&self, name: &str) -> &Joint {
        self.joints.iter().find(|j| j.name == name).unwrap_or_else(|| panic!("no joint {name}"))
    }
    pub fn parent_joint(&self, link: &str) -> Option<&Joint> {
        self.joints.iter().find(|j| j.child == link)
    }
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
    pub fn poses(&self, a: &Angles) -> BTreeMap<String, Pose> {
        self.poses_raw(&self.resolve(a))
    }
    /// Link poses from every joint angle as given: coupled joints are not re-derived from
    /// their master (missing joints at 0). For per-joint arms with the others held.
    pub fn poses_raw(&self, a: &Angles) -> BTreeMap<String, Pose> {
        let mut out = BTreeMap::new();
        out.insert("elbow".to_string(), Pose::ID);
        for j in &self.joints {
            let p = out[&j.parent];
            let q = a.get(&j.name).copied().unwrap_or(0.0).to_radians();
            out.insert(j.child.clone(), p.then(&j.origin).then(&Pose::rot(j.axis, q)));
        }
        out
    }
    pub fn joint_world(&self, a: &Angles, name: &str) -> (V3, V3) {
        let poses = self.poses(a);
        let j = self.joint(name);
        let f = poses[&j.parent].then(&j.origin);
        (f.t, unit(f.vector(j.axis)))
    }
    /// The link chain from the root to `link`.
    pub fn chain(&self, link: &str) -> Vec<String> {
        let mut v = vec![link.to_string()];
        let mut cur = link.to_string();
        while let Some(j) = self.parent_joint(&cur) {
            cur = j.parent.clone();
            v.push(cur.clone());
        }
        v.reverse();
        v
    }
}

pub fn zero() -> Angles {
    Angles::new()
}

pub fn angles(v: &[(&str, f64)]) -> Angles {
    v.iter().map(|(k, x)| (k.to_string(), *x)).collect()
}

/// A power grasp round a 40 mm bar.
pub fn power_grasp() -> Angles {
    let mut a = Angles::new();
    for (i, f) in ["index", "middle", "ring", "little"].iter().enumerate() {
        a.insert(format!("{f}_mcp"), [62.0, 66.0, 70.0, 70.0][i]);
        a.insert(format!("{f}_pip"), [88.0, 90.0, 92.0, 85.0][i]);
        a.insert(format!("{f}_abd"), [-2.0, 0.0, 3.0, 6.0][i]);
    }
    // Thumb closed along the radial side of the index (HK_GRASP_SEARCH: the most closed
    // thumb with no penetration of the curled fingers).
    a.insert("thumb_cmc_abd".into(), 8.0);
    a.insert("thumb_cmc_flex".into(), 0.0);
    a.insert("thumb_mcp".into(), 30.0);
    a.insert("thumb_ip".into(), 60.0);
    a.insert("wrist_flex".into(), 10.0);
    a
}

/// The forearm outer section (half width a, half depth b, centre x0 y0) at z, hand frame.
/// Human 50th percentile male forearm, elbow at z = -317 (the forearm carries a fourth unit station, row D, by the elbow since 2026-11-27): a round elbow (the seam ring), the
/// muscle belly at one third from the elbow, a flattened oval tapering to the wrist.
pub struct Section {
    pub a: f64,
    pub b: f64,
    pub x0: f64,
    pub y0: f64,
    /// Superellipse exponent (2 = ellipse; a little above reads as a forearm, flat sides).
    pub n: f64,
}

/// Control stations (s = mm from the wrist crease): full width, full depth, centre x, y.
pub const PROFILE: [(f64, f64, f64, f64, f64); 12] = [
    (-4.0, 59.5, 40.0, -2.0, 0.0),
    // VF-4 look review (2026-11-29, "bottle"): the width now rises almost linearly from the
    // wrist (0.23 to 0.30 mm per mm up to s 107), so there is no narrow neck and no shoulder
    // where row C starts; the depth keeps the old values over row C (lanes and strands).
    (20.0, 65.0, 43.0, -2.0, 0.0),
    (60.0, 76.0, 58.0, -1.5, 1.0),
    (100.0, 88.0, 70.0, -1.0, 0.5),
    // Mid forearm over row B (its tighter diamond, layout::SLOT_B): 94 x 75 at s 130.
    (125.0, 93.5, 74.3, 0.0, 1.0),
    (160.0, 96.5, 77.0, 0.0, 1.0),
    // Muscle belly in the proximal third, 100 x 80 at s 205 to 211 (95 x 75 target within the
    // check's 6 % and 8 %): the forearm swells past row B and narrows again to the elbow.
    (205.0, 100.0, 80.0, 0.0, 1.5),
    (240.0, 98.0, 82.5, 0.0, 1.0),
    // Row D (s 219 to 263, TAB on the dorsal slot) and the elbow: the section rounds off
    // (human forearm near the epicondyles) and meets the elbow cap lip as one circle, 92 mm.
    (257.0, 95.0, 86.0, 0.0, 0.3),
    (266.0, 92.2, 91.2, 0.0, 0.0),
    (274.0, 92.0, 92.0, 0.0, 0.0),
    (317.0, 88.0, 88.0, 0.0, 0.0),
];

/// Human target for the section report (50th percentile adult male; belly and wrist from SPEC
/// 4T; mid-forearm from a 25.5 cm mid-forearm circumference, flattened 0.78).
pub const HUMAN_TARGET: [(f64, f64, f64, &str); 3] = [
    (211.0, 95.0, 75.0, "muscle belly, one third from the elbow (SPEC 4T)"),
    (130.0, 90.0, 70.0, "mid-forearm (circumference about 25.5 cm, depth / width 0.78)"),
    (0.0, 60.0, 40.0, "wrist crease (SPEC 4T)"),
];

/// The frame's liner section (the muscle bank's outer wall, inside the sleeve): the sleeve's
/// own section up to s 125, then the pre VF-4 forearm (LINER_PROFILE) past s 160, so the
/// belly the sleeve gained (2026-11-29) is air between sleeve and frame, not a bigger frame
/// (the frame stays where its unit cradles, idler ties and flange were sized).
pub const LINER_PROFILE: [(f64, f64, f64, f64, f64); 11] = [
    (-4.0, 60.0, 40.0, -2.0, 0.0),
    (20.0, 62.0, 43.0, -2.0, 0.0),
    (60.0, 72.0, 58.0, -1.5, 1.0),
    (100.0, 86.0, 70.0, -1.0, 0.0),
    (125.0, 93.0, 74.0, 0.0, 1.0),
    (177.0, 96.0, 76.0, 0.0, 1.0),
    (211.0, 96.0, 77.0, 0.0, 1.5),
    (257.0, 95.0, 85.0, 0.0, 0.3),
    (266.0, 92.2, 91.2, 0.0, 0.0),
    (274.0, 92.0, 92.0, 0.0, 0.0),
    (317.0, 88.0, 88.0, 0.0, 0.0),
];

pub fn section(z: f64) -> Section {
    section_of(&PROFILE, z)
}

pub fn liner_section(z: f64) -> Section {
    let (n, o) = (section(z), section_of(&LINER_PROFILE, z));
    let t = smoothstep(125.0, 160.0, -z);
    Section { a: lerp(n.a, o.a, t), b: lerp(n.b, o.b, t), x0: lerp(n.x0, o.x0, t), y0: lerp(n.y0, o.y0, t), n: n.n }
}

fn section_of(p: &[(f64, f64, f64, f64, f64)], z: f64) -> Section {
    let s = -z;
    let k = p.iter().position(|c| c.0 > s).unwrap_or(p.len() - 1).max(1);
    let (c0, c1) = (p[k - 1], p[k]);
    let t = clamp01((s - c0.0) / (c1.0 - c0.0));
    // Catmull-Rom style smoothing: cubic Hermite with finite-difference slopes.
    let slope = |i: usize, f: &dyn Fn(&(f64, f64, f64, f64, f64)) -> f64| -> f64 {
        let (a, b) = (i.saturating_sub(1), (i + 1).min(p.len() - 1));
        (f(&p[b]) - f(&p[a])) / (p[b].0 - p[a].0)
    };
    let herm = |f: &dyn Fn(&(f64, f64, f64, f64, f64)) -> f64| -> f64 {
        let h = c1.0 - c0.0;
        let (m0, m1) = (slope(k - 1, f) * h, slope(k, f) * h);
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * f(&c0) + (t3 - 2.0 * t2 + t) * m0 + (-2.0 * t3 + 3.0 * t2) * f(&c1) + (t3 - t2) * m1
    };
    let w = herm(&|c| c.1);
    let d = herm(&|c| c.2);
    // Superellipse 2.25 along the forearm, a true circle at the cap lip (the sleeve turns in
    // the cap with pronation, so only a round section meets the lip flush at every angle).
    let n = 2.25 - 0.25 * smoothstep(260.0, 270.0, s);
    Section { a: 0.5 * w, b: 0.5 * d, x0: herm(&|c| c.3), y0: herm(&|c| c.4), n }
}

/// Densities g/mm3 (PETG Basic 1.27, TPU 95A 1.21 g/cm3).
pub const PETG_DENSITY: f64 = 1.27e-3;
pub const TPU_DENSITY: f64 = 1.21e-3;

/// The elbow cap's electronics envelope (handkit/actuator.json "elbow_cap", written by the
/// electronics workstream). Defaults are the lead's reserve (about 50 mm, 75 mm round)
/// when the key is absent.
#[derive(Clone, Debug)]
pub struct CapSpec {
    pub from_json: bool,
    pub inner_len: f64,
    pub driver_len: f64,
    pub bank_len: f64,
    pub end_len: f64,
    pub outer: [f64; 2],
    pub wall: f64,
    pub stack_d: f64,
    pub stack_h: f64,
    pub pitch: f64,
    pub layers: usize,
    pub centres: Vec<[f64; 2]>,
    pub stacks: usize,
    pub stack_mass_g: f64,
    pub bank_mass_g: f64,
    pub heat_w: f64,
    pub cable_od: f64,
    /// actuator.json `odd_layers_mirrored_in_x`: layers 1, 3 (zero based) mirror the stack
    /// centres in x, so the open crescent alternates side and the air zigzags.
    pub mirror_odd: bool,
}

impl CapSpec {
    pub fn load() -> CapSpec {
        let mut c = CapSpec { from_json: false, inner_len: 50.0, driver_len: 42.0, bank_len: 0.0, end_len: 8.0, outer: [80.0, 80.0], wall: 2.5, stack_d: 30.0, stack_h: 12.5, pitch: 15.0, layers: 0, centres: vec![], stacks: 0, stack_mass_g: 0.0, bank_mass_g: 0.0, heat_w: 12.0, cable_od: 10.0, mirror_odd: false };
        let p = crate::root().join("handkit/actuator.json");
        let Ok(bytes) = std::fs::read(&p) else { return c };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return c };
        let e = &v["elbow_cap"];
        if !e.is_object() {
            return c;
        }
        c.from_json = true;
        let f = |x: &serde_json::Value, d: f64| x.as_f64().unwrap_or(d);
        let env = &e["envelope"];
        c.inner_len = f(&env["inner_length_mm"], c.inner_len);
        c.wall = f(&env["wall_mm"], c.wall);
        c.outer = [f(&env["outer_section_mm"][0], 95.0), f(&env["outer_section_mm"][1], 75.0)];
        let lay = &env["layers_from_forearm_side_mm"];
        c.driver_len = f(&lay["drivers"], c.driver_len);
        c.bank_len = f(&lay["bank_hub_fuses"], c.bank_len);
        c.end_len = f(&lay["end_plate_and_gland"], c.end_len);
        let dl = &e["driver_layout"];
        c.stack_d = f(&dl["stack"]["diameter_mm"], c.stack_d);
        c.stack_h = f(&dl["stack"]["height_mm"], c.stack_h);
        c.stack_mass_g = f(&dl["stack"]["mass_g"], 6.0);
        c.pitch = f(&dl["layer_pitch_mm"], c.pitch);
        c.layers = f(&dl["layers"], 3.0) as usize;
        c.centres = dl["centres_in_layer_xy_mm"].as_array().map(|a| a.iter().map(|p| [f(&p[0], 0.0), f(&p[1], 0.0)]).collect()).unwrap_or_default();
        c.stacks = f(&dl["stacks"], 12.0) as usize;
        c.mirror_odd = dl["odd_layers_mirrored_in_x"].as_bool().unwrap_or(false);
        let m = &e["mass_g_estimate"];
        c.bank_mass_g = ["bank", "chopper", "hub_and_fuses", "bus_board_and_wiring"].iter().map(|k| f(&m[*k], 0.0)).sum();
        c.heat_w = f(&e["heat_to_reject_w"]["continuous"], c.heat_w);
        c.cable_od = f(&e["connectors_through_the_gland"]["bundle_od_mm"], c.cable_od);
        c
    }
}
