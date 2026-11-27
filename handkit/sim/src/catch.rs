//! The ball catch with the hand on its stand (wrist and fingers only, no arm): policy
//! parameters, the controller (trajectory estimator, wrist aim from a precomputed table of the
//! cup point over the wrist's range, early pre-shape, closure at the planned time or at the
//! first contact, soft wrist, cradle), the engine abstraction (phys or MuJoCo), the hand link
//! (direct, or the firmware in the loop), the servo heating model and one episode with domain
//! randomization.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use viaform_kin::math::{Iso3, Rng, UnitQuat, Vec3};
use viaform_kin::Model as KinModel;
use viaform_phys::world::ExtForce;
use viaform_phys::{Settings, World};

use crate::model::{BallKind, BallSpec, BuildOpts, Built, Layout, NJ, NS, build, capstan_eff, servo_class, servo_joint};
use crate::net::Net;
use crate::spec::{DEG, HandSpec};
use crate::throw::{Camera, Ekf, Perception, Throw, sample_throw};

/// Control period (500 Hz).
pub const CTRL_DT: f64 = 0.002;
/// Nominal perception latency the controller assumes.
pub const NOMINAL_LATENCY: f64 = 0.030;

/// Tuned policy parameters (CEM): name, scripted value, lower and upper bound.
///
/// Catch v3 (R3, stand): the fingers pre-shape early and close only the last 30 to 40 deg
/// (SPEC 4S); the wrist turns the palm cup onto the predicted ball path (`face_ball` weighs
/// facing the ball against reaching it); the closure fires at `t* + close_offset_s` or at the
/// first contact (FSR, flexor or wrist load), whichever comes first; the wrist goes soft
/// (`wrist_soft` of its cap for `soft_time_s`) so the palm gives instead of bouncing the ball;
/// after the catch the wrist rolls to `cradle_flex_rad` so the ball settles in the cupped hand.
pub const PARAMS: [(&str, f64, f64, f64); 14] = [
    ("close_offset_s", -0.030, -0.150, 0.060),
    ("preshape", 0.55, 0.25, 0.85),
    ("cup_normal_m", 0.005, -0.020, 0.040),
    ("cup_along_m", 0.0, -0.035, 0.035),
    ("close_speed", 1.0, 0.3, 1.0),
    ("strength", 1.0, 0.5, 1.0),
    ("thumb_abd_rad", 0.9, 0.3, 1.2),
    ("thumb_flex_rad", 0.35, 0.0, 0.8),
    ("spread_rad", 0.05, -0.15, 0.2),
    ("face_ball", 0.4, 0.0, 1.0),
    ("wrist_soft", 0.4, 0.05, 1.0),
    ("soft_time_s", 0.15, 0.03, 0.50),
    ("cradle_flex_rad", 0.25, -0.30, 0.80),
    ("cradle_delay_s", 0.10, 0.02, 0.40),
];
pub const NP: usize = PARAMS.len();

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Policy {
    pub x: Vec<f64>,
}

impl Policy {
    pub fn scripted() -> Self {
        Policy { x: PARAMS.iter().map(|p| p.1).collect() }
    }
    pub fn clamp(&mut self) {
        for (i, p) in PARAMS.iter().enumerate() {
            self.x[i] = self.x[i].clamp(p.2, p.3);
        }
    }
    pub fn get(&self, name: &str) -> f64 {
        self.x[PARAMS.iter().position(|p| p.0 == name).unwrap_or_else(|| panic!("param {name}"))]
    }
    pub fn set(&mut self, name: &str, v: f64) {
        let i = PARAMS.iter().position(|p| p.0 == name).unwrap_or_else(|| panic!("param {name}"));
        self.x[i] = v;
    }
    pub fn named(&self) -> serde_json::Value {
        serde_json::Value::Object(PARAMS.iter().zip(&self.x).map(|(p, v)| (p.0.to_string(), serde_json::json!(v))).collect())
    }
}

/// Hand poses (rad, SPEC joint order): pre-shape (fingers curled `preshape` of the way) and
/// close. Wrist entries are set by the controller.
pub fn hand_poses(p: &Policy) -> ([f64; NJ], [f64; NJ]) {
    let mut open = [0.0; NJ];
    let mut close = [0.0; NJ];
    let spread = p.get("spread_rad");
    for f in 0..4 {
        let b = 2 + 4 * f;
        // Index and middle abduct radially (+), ring and little ulnarly (+): spread fans out.
        open[b] = spread;
        close[b] = 0.0;
        open[b + 1] = 10.0 * DEG;
        open[b + 2] = 10.0 * DEG;
        close[b + 1] = 75.0 * DEG;
        close[b + 2] = 90.0 * DEG;
    }
    let ta = p.get("thumb_abd_rad");
    let tf = p.get("thumb_flex_rad");
    open[18] = tf * 0.5;
    open[19] = ta;
    open[20] = 5.0 * DEG;
    open[21] = 5.0 * DEG;
    close[18] = (tf + 0.35).min(48.0 * DEG);
    close[19] = (ta + 0.1).min(68.0 * DEG);
    close[20] = 45.0 * DEG;
    close[21] = 55.0 * DEG;
    let s = p.get("preshape");
    let mut pre = [0.0; NJ];
    for j in 0..NJ {
        pre[j] = open[j] + (close[j] - open[j]) * s;
    }
    for f in 0..4 {
        let b = 2 + 4 * f;
        pre[b] = spread;
        pre[b + 3] = 0.75 * pre[b + 2];
        close[b + 3] = 0.75 * close[b + 2];
    }
    (pre, close)
}

/// Domain randomization of one episode.
#[derive(Clone, Debug, Serialize)]
pub struct Dr {
    pub ball: BallKind,
    pub mass_scale: f64,
    pub drag_scale: f64,
    pub friction_scale: f64,
    pub latency: f64,
    pub backlash_deg: f64,
    pub sigma: f64,
    pub dropout: f64,
    pub spread: f64,
    /// Sheath capstan coefficient.
    pub capstan_mu: f64,
    /// Servo temperature at the start of the episode, C (warm from earlier catches).
    pub servo_temp_c: f64,
    pub seed: u64,
}

impl Dr {
    pub fn sample(ball: BallKind, seed: u64, randomize: bool) -> Self {
        let mut r = Rng::new(seed ^ 0x9e37_79b9_7f4a_7c15);
        if !randomize {
            return Dr { ball, mass_scale: 1.0, drag_scale: 1.0, friction_scale: 1.0, latency: 0.030, backlash_deg: 1.0, sigma: 0.004, dropout: 0.10, spread: 1.0, capstan_mu: crate::model::CAPSTAN_MU, servo_temp_c: 35.0, seed };
        }
        Dr {
            ball,
            mass_scale: r.range(0.9, 1.1),
            drag_scale: r.range(0.85, 1.15),
            // Pad friction 0.6 to 1.2 over the nominal 1.1 (design-rules H5).
            friction_scale: r.range(0.55, 1.1),
            latency: r.range(0.020, 0.045),
            backlash_deg: r.range(0.5, 2.0),
            sigma: r.range(0.002, 0.006),
            dropout: r.range(0.0, 0.25),
            spread: 1.0,
            capstan_mu: r.range(0.07, 0.13),
            servo_temp_c: r.range(25.0, 50.0),
            seed,
        }
    }
    pub fn ball_spec(&self) -> BallSpec {
        let mut b = BallSpec::of(self.ball);
        b.mass *= self.mass_scale;
        b.cd *= self.drag_scale;
        b.friction *= self.friction_scale;
        b
    }
}

/// One cell of the wrist table: wrist angles and the palm pose in the world.
#[derive(Clone, Debug)]
pub struct WristCell {
    pub flex: f64,
    pub dev: f64,
    pub palm: Iso3,
}

/// The hand's kinematics on the stand, prepared once: the palm pose over the wrist's range
/// (2 deg grid, the CAD wrist joints) for the controller's aim.
pub struct Kinematics {
    pub kin: KinModel,
    pub built_layout: Layout,
    pub spec: HandSpec,
    pub base: Iso3,
    /// Palm pad centre on its surface, palm link frame (`model::palm_point`).
    pub palm_point: Vec3,
    pub grid: Vec<WristCell>,
}

/// Wrist table resolution, rad.
pub const GRID_STEP: f64 = 2.0 * DEG;

impl Kinematics {
    pub fn new(spec: &HandSpec) -> Arc<Kinematics> {
        let b = build(spec, &BuildOpts::default());
        let lay = b.layout.clone();
        let flex_lim = b.kin.joints.iter().find(|j| j.name == "wrist_flex").unwrap().limits;
        let dev_lim = b.kin.joints.iter().find(|j| j.name == "wrist_dev").unwrap().limits;
        let mut grid = vec![];
        let mut q = b.kin.neutral();
        let mut f = flex_lim.lower + 2.0 * DEG;
        while f <= flex_lim.upper - 2.0 * DEG + 1e-9 {
            let mut d = dev_lim.lower + 2.0 * DEG;
            while d <= dev_lim.upper - 2.0 * DEG + 1e-9 {
                q[lay.hand_q[0]] = f;
                q[lay.hand_q[1]] = d;
                let poses = b.kin.fk(&q).expect("fk");
                grid.push(WristCell { flex: f, dev: d, palm: poses[lay.palm] });
                d += GRID_STEP;
            }
            f += GRID_STEP;
        }
        Arc::new(Kinematics { kin: b.kin.clone(), built_layout: lay, spec: spec.clone(), base: b.hand_base, palm_point: crate::model::palm_point(), grid })
    }

    /// Cup point in the palm frame: the ball centre resting on the palm pad, shifted by the
    /// policy's offsets.
    pub fn cup_local(&self, pol: &Policy, ball_r: f64) -> Vec3 {
        self.palm_point + Vec3::new(0.0, -(ball_r + pol.get("cup_normal_m")), pol.get("cup_along_m"))
    }

    /// The wrist cell nearest to (flex, dev).
    pub fn cell(&self, flex: f64, dev: f64) -> &WristCell {
        self.grid.iter().min_by(|a, b| ((a.flex - flex).powi(2) + (a.dev - dev).powi(2)).total_cmp(&((b.flex - flex).powi(2) + (b.dev - dev).powi(2)))).unwrap()
    }
}

/// What the controller tells the hand (host side intents; the hand link turns them into
/// servo goals directly, or into host frames for the firmware).
#[derive(Clone, Debug)]
pub enum HandCmd {
    Poses { pre: [f64; NJ], close: [f64; NJ] },
    Preshape,
    /// Close at controller time `t_fire`, or at the first contact sensed after
    /// `t_fire - CONTACT_WINDOW`; the wrist torque limit drops to `wrist_soft` of its cap for
    /// `soft_time` from the fire.
    Catch { t_fire: f64, speed: f64, strength: f64, wrist_soft: f64, soft_time: f64 },
    Wrist { flex: f64, dev: f64 },
}

/// The engine running the episode.
pub trait Engine {
    fn t(&self) -> f64;
    fn q(&self) -> Vec<f64>;
    fn v(&self) -> Vec<f64>;
    fn set_control(&mut self, a: usize, x: f64);
    fn set_ext(&mut self, e: Vec<ExtForce>);
    fn step(&mut self) -> Result<(), String>;
    /// Contacts of the last step: (link 1, link 2, normal force magnitude).
    fn contacts(&self) -> Vec<(usize, usize, f64)>;
    /// Servo effort of actuator `a`, N m at the actuator.
    fn effort(&self, a: usize) -> f64;
    fn poses(&mut self) -> Vec<Iso3>;
}

impl Engine for World {
    fn t(&self) -> f64 {
        self.t
    }
    fn q(&self) -> Vec<f64> {
        self.q.clone()
    }
    fn v(&self) -> Vec<f64> {
        self.v.clone()
    }
    fn set_control(&mut self, a: usize, x: f64) {
        World::set_control(self, a, x)
    }
    fn set_ext(&mut self, e: Vec<ExtForce>) {
        self.ext = e;
    }
    fn step(&mut self) -> Result<(), String> {
        World::step(self).map_err(|e| e.to_string())
    }
    fn contacts(&self) -> Vec<(usize, usize, f64)> {
        self.contacts.iter().map(|c| (c.contact.b1, c.contact.b2, c.force.dot(&c.contact.n).abs())).collect()
    }
    fn effort(&self, a: usize) -> f64 {
        self.act[a].effort
    }
    fn poses(&mut self) -> Vec<Iso3> {
        World::poses(self).to_vec()
    }
}

/// The hand side of the loop.
pub trait HandLink {
    fn command(&mut self, t: f64, cmd: HandCmd);
    /// Called every control tick: writes the hand servo controls into the engine.
    fn tick(&mut self, t: f64, eng: &mut dyn EngineDyn, ctx: &HandCtx);
    fn name(&self) -> &'static str;
    /// Servo temperatures, C (servo order).
    fn temps(&self) -> [f64; NS];
}

/// Object-safe engine access for the hand link.
pub trait EngineDyn {
    fn q_dyn(&self) -> Vec<f64>;
    fn set_control_dyn(&mut self, a: usize, x: f64);
    fn effort_dyn(&self, a: usize) -> f64;
    fn contacts_dyn(&self) -> Vec<(usize, usize, f64)>;
}

impl<E: Engine> EngineDyn for E {
    fn q_dyn(&self) -> Vec<f64> {
        self.q()
    }
    fn set_control_dyn(&mut self, a: usize, x: f64) {
        self.set_control(a, x)
    }
    fn effort_dyn(&self, a: usize) -> f64 {
        self.effort(a)
    }
    fn contacts_dyn(&self) -> Vec<(usize, usize, f64)> {
        self.contacts()
    }
}

/// Model facts the hand link needs.
pub struct HandCtx {
    pub hand_q: Vec<usize>,
    pub hand_act: Vec<usize>,
    pub distal: [usize; 5],
    /// Servo stiffness at the spool, the model's torque caps and stall torques, N m, per servo
    /// class (`model::servo_class`: SC09, wrist STS3215, flexor STS3215).
    pub kp: [f64; 3],
    pub cap: [f64; 3],
    pub stall: [f64; 3],
    /// Firmware torque-limit caps (per mille of stall), servo order, as fractions.
    pub torque_cap: [f64; NS],
    /// Sheath capstan coefficient (the physical loss through the wrist sheaths).
    pub capstan_mu: f64,
}

impl HandCtx {
    pub fn new(b: &Built, capstan_mu: f64) -> Self {
        HandCtx {
            hand_q: b.layout.hand_q.clone(),
            hand_act: b.layout.hand_act.clone(),
            distal: b.layout.distal,
            kp: [b.servo.sc09.kp, b.servo.st3215.kp, b.servo.sts_flexor.kp],
            cap: [b.servo.sc09.max_torque, b.servo.st3215.max_torque, b.servo.sts_flexor.max_torque],
            stall: [b.servo.sc09.stall_torque, b.servo.st3215.stall_torque, b.servo.sts_flexor.stall_torque],
            torque_cap: std::array::from_fn(|s| handkit_fw_core::Config::default().torque_cap[s] as f64 / 1000.0),
            capstan_mu,
        }
    }
    /// Phys actuator value (joint / ratio) from present joint angles.
    pub fn present_spools(&self, q: &[f64]) -> [f64; NS] {
        std::array::from_fn(|s| {
            let (j, g) = servo_joint(s);
            q[self.hand_q[j]] / g
        })
    }
    /// Writes servo goals (phys actuator values) with a torque limit expressed as a fraction
    /// of the stall torque: the goal is pulled toward the present position so `kp e` never
    /// exceeds the limit (the servo's current limit as a position servo sees it). Flexor
    /// torques reach the joint through the wrist sheaths: the capstan efficiency at the present
    /// wrist angles scales them (design-rules H4, control-side loss).
    pub fn write(&self, eng: &mut dyn EngineDyn, goals: &[f64; NS], limit_frac: &[f64; NS]) {
        let q = eng.q_dyn();
        let pres = self.present_spools(&q);
        let eta = capstan_eff(self.capstan_mu, q[self.hand_q[0]], q[self.hand_q[1]]);
        for s in 0..NS {
            let k = servo_class(s);
            let mut tmax = (limit_frac[s] * self.stall[k]).min(self.cap[k]);
            if k == 2 {
                tmax *= eta;
            }
            let emax = tmax / self.kp[k];
            let g = pres[s] + (goals[s] - pres[s]).clamp(-emax.max(1e-4), emax.max(1e-4));
            // Within the limit, pass the goal through unchanged (keeps the PD's own dynamics).
            let g = if (goals[s] - pres[s]).abs() <= emax { goals[s] } else { g };
            eng.set_control_dyn(self.hand_act[s], g);
        }
    }
    /// Servo loads as the servos report them (per mille of stall, at the servo).
    pub fn loads(&self, eng: &dyn EngineDyn) -> [i16; NS] {
        std::array::from_fn(|s| (eng.effort_dyn(self.hand_act[s]) / self.stall[servo_class(s)] * 1000.0).round().clamp(-1023.0, 1023.0) as i16)
    }
}

/// Servo heating (first order per servo): copper loss `I^2 R` with the current proportional to
/// the torque (stall current at stall), into a thermal capacity through a resistance to the
/// air of the servo bay (fans on, SPEC 4S). Our estimates from the datasheets (winding
/// resistance = 6 V / stall current); the bring-up's endurance run (design-rules H7.6) fits
/// them.
#[derive(Clone, Debug, Serialize)]
pub struct ServoHeat {
    pub temp: [f64; NS],
    pub ambient: f64,
}

/// Thermal parameters per servo class: (winding resistance ohm, stall current A, heat capacity
/// J/K, thermal resistance K/W with the bay fans).
pub const HEAT: [(f64, f64, f64, f64); 3] = [(6.0, 1.0, 8.0, 10.0), (3.0, 2.0, 25.0, 4.0), (3.0, 2.0, 25.0, 4.0)];

impl ServoHeat {
    pub fn new(start_c: f64) -> Self {
        ServoHeat { temp: [start_c; NS], ambient: 25.0 }
    }
    /// Advances by `dt` with the servo efforts as fractions of stall.
    pub fn step(&mut self, dt: f64, load_frac: &[f64; NS]) {
        for s in 0..NS {
            let (r, istall, c, rth) = HEAT[servo_class(s)];
            let i = load_frac[s].abs().min(1.0) * istall + 0.01;
            let p = i * i * r;
            self.temp[s] += dt * (p - (self.temp[s] - self.ambient) / rth) / c;
        }
    }
    pub fn temps_u8(&self) -> [u8; NS] {
        std::array::from_fn(|s| self.temp[s].round().clamp(0.0, 255.0) as u8)
    }
}

/// Replan stickiness, m of cost per rad of wrist travel from the present plan (HK_STICK
/// overrides it for experiments).
pub fn plan_stick() -> f64 {
    static S: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("HK_STICK").ok().and_then(|v| v.parse().ok()).unwrap_or(PLAN_STICK))
}
pub const PLAN_STICK: f64 = 0.0;

/// Contact trigger of a pending catch (host twin of the firmware's, `Config` defaults): armed
/// from `CONTACT_WINDOW` before the planned fire.
pub const CONTACT_WINDOW: f64 = 0.080;

/// Sensor view the contact trigger uses, from the engine: FSR counts (distal pads) and servo
/// loads (per mille of stall, as the servos report them).
pub fn sense(eng: &dyn EngineDyn, ctx: &HandCtx) -> ([u16; 5], [i16; NS]) {
    let cs = eng.contacts_dyn();
    let fsr = std::array::from_fn(|k| {
        let l = ctx.distal[k];
        let f: f64 = cs.iter().filter(|c| c.0 == l || c.1 == l).map(|c| c.2).sum();
        crate::sil::fsr_counts(f)
    });
    (fsr, ctx.loads(eng))
}

/// The firmware's contact test (`handkit_fw_core::contact_trigger`) on host-side values.
pub fn contact_now(cfg: &handkit_fw_core::Config, fsr: &[u16; 5], load: &[i16; NS], wrist_limit: [u16; 2]) -> bool {
    handkit_fw_core::contact_trigger(cfg, fsr, load, wrist_limit)
}

/// The direct hand link: the firmware's grasp state machine, closure ramp, contact trigger,
/// soft wrist, tendon peak budget (110 N for 2 s, then 55 N) and thermal derating
/// reimplemented host side, servo goals straight into the engine.
pub struct DirectHand {
    pre: [f64; NJ],
    close: [f64; NJ],
    mode: u8,
    /// Pending or fired catch: (fire time, speed, strength, wrist soft, soft time).
    fire: Option<(f64, f64, f64, f64, f64)>,
    fired: bool,
    wrist: (f64, f64),
    cfg: handkit_fw_core::Config,
    over_hold: [f64; NS],
    hold_limited: [bool; NS],
    pub heat: ServoHeat,
    /// Time the closure fired (contact or timer).
    pub t_fired: Option<f64>,
    pub by_contact: bool,
    pub hold_clamped: bool,
}

impl DirectHand {
    pub fn new(start_c: f64) -> Self {
        DirectHand { pre: [0.0; NJ], close: [0.0; NJ], mode: 0, fire: None, fired: false, wrist: (0.0, 0.0), cfg: handkit_fw_core::Config::default(), over_hold: [0.0; NS], hold_limited: [false; NS], heat: ServoHeat::new(start_c), t_fired: None, by_contact: false, hold_clamped: false }
    }
}

/// Joint targets to phys actuator values (spool coordinates of the model: joint / ratio).
pub fn joint_to_act(q: &[f64; NJ]) -> [f64; NS] {
    std::array::from_fn(|s| {
        let (j, g) = servo_joint(s);
        q[j] / g
    })
}

impl HandLink for DirectHand {
    fn command(&mut self, _t: f64, cmd: HandCmd) {
        match cmd {
            HandCmd::Poses { pre, close } => {
                self.pre = pre;
                self.close = close;
            }
            HandCmd::Preshape => self.mode = 1,
            HandCmd::Catch { t_fire, speed, strength, wrist_soft, soft_time } => {
                if !self.fired {
                    self.fire = Some((t_fire, speed, strength, wrist_soft, soft_time));
                }
            }
            HandCmd::Wrist { flex, dev } => self.wrist = (flex, dev),
        }
    }
    fn tick(&mut self, t: f64, eng: &mut dyn EngineDyn, ctx: &HandCtx) {
        let loads = ctx.loads(eng);
        self.heat.step(CTRL_DT, &std::array::from_fn(|s| loads[s] as f64 / 1000.0));
        let mut q = if self.mode == 0 { [0.0; NJ] } else { self.pre };
        let mut frac: [f64; NS] = ctx.torque_cap;
        if let Some((tf, speed, strength, soft, soft_t)) = self.fire {
            if !self.fired {
                if t >= tf {
                    self.fired = true;
                    self.t_fired = Some(tf);
                } else if t >= tf - CONTACT_WINDOW {
                    let (fsr, load) = sense(eng, ctx);
                    // As fw-core: the wrist load test only on a wrist axis at its goal.
                    let qd = eng.q_dyn();
                    let wl: [u16; 2] = std::array::from_fn(|k| {
                        let goal = if k == 0 { self.wrist.0 } else { self.wrist.1 };
                        if (qd[ctx.hand_q[k]] - goal).abs() <= handkit_fw_core::WRIST_SETTLED_RAD as f64 { (frac[16 + k] * 1000.0) as u16 } else { u16::MAX }
                    });
                    if contact_now(&self.cfg, &fsr, &load, wl) {
                        if std::env::var("HK_TRACE2").is_ok() {
                            eprintln!("FIRE t {:.3} tf {:.3} fsr {:?} load {:?} wl {:?}", t, tf, fsr, load, wl);
                        }
                        self.fired = true;
                        self.t_fired = Some(t);
                        self.by_contact = true;
                    }
                }
            }
            if self.fired {
                let t0 = self.t_fired.unwrap();
                // Same ramp as fw-core: s = clamp((t - t_fire) * 10 * speed, 0, 1).
                let s = ((t - t0) * 10.0 * speed).clamp(0.0, 1.0);
                for j in 0..NJ {
                    q[j] = self.pre[j] + (self.close[j] - self.pre[j]) * s;
                }
                for (k, f) in frac.iter_mut().take(16).enumerate() {
                    *f = strength * ctx.torque_cap[k];
                }
                if t - t0 < soft_t {
                    frac[16] = soft * ctx.torque_cap[16];
                    frac[17] = soft * ctx.torque_cap[17];
                }
            }
        }
        // Tendon peak budget and thermal derating (fw-core section 6c), on the servo loads.
        let peak = self.cfg.peak_us as f64 * 1e-6;
        for s in 0..NS {
            let h = self.cfg.hold_cap[s] as f64;
            if h > 0.0 {
                let thr = if self.hold_limited[s] { h * self.cfg.hold_release_pm as f64 / 1000.0 } else { h };
                if (loads[s].unsigned_abs() as f64) > thr {
                    self.over_hold[s] = (self.over_hold[s] + CTRL_DT).min(peak);
                } else {
                    self.over_hold[s] = (self.over_hold[s] - CTRL_DT).max(0.0);
                }
                if !self.hold_limited[s] && self.over_hold[s] >= peak {
                    self.hold_limited[s] = true;
                    self.hold_clamped = true;
                } else if self.hold_limited[s] && self.over_hold[s] <= 0.0 {
                    self.hold_limited[s] = false;
                }
                if self.hold_limited[s] {
                    frac[s] = frac[s].min(h / 1000.0);
                }
            }
            let d = handkit_fw_core::thermal::derate_pm(&self.cfg, self.heat.temps_u8()[s]) as f64 / 1000.0;
            frac[s] *= d;
        }
        q[0] = self.wrist.0;
        q[1] = self.wrist.1;
        if std::env::var("HK_TRACE2").is_ok() && ((t * 1000.0).round() as i64) % 40 == 0 {
            let qd = eng.q_dyn();
            eprintln!("W t {:.3} goal {:.3} {:.3} frac {:.3} {:.3} pres {:.3} {:.3} temp {:.1}", t, q[0], q[1], frac[16], frac[17], qd[ctx.hand_q[0]], qd[ctx.hand_q[1]], self.heat.temp[16]);
        }
        ctx.write(eng, &joint_to_act(&q), &frac);
    }
    fn name(&self) -> &'static str {
        "direct"
    }
    fn temps(&self) -> [f64; NS] {
        self.heat.temp
    }
}

/// The catch plan: closest approach of the predicted ball path to the cup.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Plan {
    pub t_star: f64,
    pub flex: f64,
    pub dev: f64,
    /// Predicted closest distance of the ball centre to the cup, m.
    pub miss: f64,
    pub p: [f64; 3],
    pub v: [f64; 3],
}

/// The catch controller.
pub struct Controller {
    pub kin: Arc<Kinematics>,
    pub pol: Policy,
    pub ekf: Ekf,
    pub plan: Option<Plan>,
    pub ball: BallKind,
    ball_r: f64,
    cup_local: Vec3,
    sent_poses: bool,
    last_plan_t: f64,
    last_fire_sent: f64,
    pub fired_at: Option<f64>,
    cradled: bool,
}

impl Controller {
    pub fn new(kin: Arc<Kinematics>, pol: Policy, ball: BallKind, sigma_assumed: f64) -> Self {
        let bs = BallSpec::of(ball);
        let cup_local = kin.cup_local(&pol, bs.radius);
        Controller { ekf: Ekf::new(bs.drag_k(), sigma_assumed), kin, pol, plan: None, ball, ball_r: bs.radius, cup_local, sent_poses: false, last_plan_t: -1.0, last_fire_sent: f64::NAN, fired_at: None, cradled: false }
    }

    /// Plans from the estimate: for each wrist cell, the closest approach of the predicted path
    /// to that cell's cup point; cost = miss distance + facing term (palm normal against the
    /// ball's velocity, weighted by `face_ball`), with a small preference for the neutral wrist.
    fn replan(&mut self, t: f64) {
        let roll = self.ekf.rollout(t, 0.005, 300);
        let wf = self.pol.get("face_ball");
        let mut best: Option<(f64, Plan)> = None;
        for c in &self.kin.grid {
            let cup = (c.palm * viaform_kin::nalgebra::Point3::from(self.cup_local)).coords;
            let n = c.palm.rotation * -Vec3::y();
            // Closest approach on the sampled path (refined by the segment projection).
            let mut dmin = f64::INFINITY;
            let mut at = 0usize;
            for (k, (_, p, _)) in roll.iter().enumerate() {
                let d = (p - cup).norm_squared();
                if d < dmin {
                    dmin = d;
                    at = k;
                }
            }
            let (tc, p, v) = roll[at];
            if tc <= t {
                continue;
            }
            let dmin = dmin.sqrt();
            let face = 1.0 + n.dot(&v.normalize());
            // Stickiness: a new plan must beat the present one by more than the wrist travel
            // it asks for (m per rad), so estimator noise does not flip the wrist between
            // near-equal poses every replan.
            let travel = self.plan.map_or(0.0, |p| (c.flex - p.flex).abs() + (c.dev - p.dev).abs());
            let cost = dmin + wf * 0.15 * face + 0.002 * (c.flex.abs() + c.dev.abs()) + plan_stick() * travel;
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, Plan { t_star: tc, flex: c.flex, dev: c.dev, miss: dmin, p: p.into(), v: v.into() }));
            }
        }
        if let Some((_, pl)) = best {
            self.plan = Some(pl);
        }
    }

    pub fn tick(&mut self, t: f64, meas: &[crate::throw::Meas], hand: &mut dyn HandLink) {
        if !self.sent_poses {
            let (pre, close) = hand_poses(&self.pol);
            hand.command(t, HandCmd::Poses { pre, close });
            hand.command(t, HandCmd::Preshape);
            hand.command(t, HandCmd::Wrist { flex: 0.0, dev: 0.0 });
            self.sent_poses = true;
        }
        let mut new = false;
        for m in meas {
            self.ekf.update(m);
            new = true;
        }
        let fire_offset = self.pol.get("close_offset_s");
        let committed = self.plan.is_some_and(|p| t >= p.t_star + fire_offset - 0.010);
        if self.ekf.ready() && new && !committed && t - self.last_plan_t >= 0.008 {
            self.last_plan_t = t;
            self.replan(t);
            if let Some(pl) = self.plan {
                hand.command(t, HandCmd::Wrist { flex: pl.flex, dev: pl.dev });
                let tf = pl.t_star + fire_offset;
                if !(self.last_fire_sent - tf).abs().lt(&0.002) {
                    self.last_fire_sent = tf;
                    hand.command(t, HandCmd::Catch { t_fire: tf, speed: self.pol.get("close_speed"), strength: self.pol.get("strength"), wrist_soft: self.pol.get("wrist_soft"), soft_time: self.pol.get("soft_time_s") });
                }
            }
        }
        // Cradle: after the catch, roll the palm to the cradle angle so the ball settles.
        if let Some(pl) = self.plan {
            if !self.cradled && t >= pl.t_star + fire_offset.max(0.0) + self.pol.get("cradle_delay_s") {
                self.cradled = true;
                hand.command(t, HandCmd::Wrist { flex: self.pol.get("cradle_flex_rad"), dev: 0.0 });
            }
        }
        let _ = self.ball_r;
    }

    /// Cup point in the world for the present palm pose.
    pub fn cup_world(&self, palm: &Iso3) -> Vec3 {
        (palm * viaform_kin::nalgebra::Point3::from(self.cup_local)).coords
    }
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Outcome {
    pub success: bool,
    pub reason: String,
    pub t_contact: Option<f64>,
    pub t_star: Option<f64>,
    pub fire_offset: Option<f64>,
    pub floor: bool,
    /// Ball centre to cup distance at the end, m.
    pub final_dist: f64,
    /// Shaping score in [0, 1] (1 = success).
    pub score: f64,
    pub net_inputs: Option<Vec<f64>>,
    pub throw: Option<Throw>,
    pub diag: Diag,
}

/// Failure-mode diagnostics of one episode.
#[derive(Clone, Debug, Serialize, Default)]
pub struct Diag {
    /// The controller found a plan.
    pub planned: bool,
    /// Planned closest distance of the ball to the cup, m (what the wrist could not fix).
    pub plan_miss: f64,
    /// Planned wrist angles, deg.
    pub plan_wrist_deg: [f64; 2],
    /// Closest ball-centre to cup distance before the first contact, m.
    pub min_cup_dist: f64,
    /// Total time with a ball-hand contact, s; time of the last contact.
    pub contact_time: f64,
    pub t_last_contact: Option<f64>,
    /// First hand link touched: "palm", "finger", "thumb", "forearm".
    pub first_link: String,
    /// Ball speed relative to the palm at first contact, m/s, and its component into the palm.
    pub rel_speed: f64,
    pub rel_normal: f64,
    /// Ball position in the palm frame at first contact, m.
    pub first_local: [f64; 3],
    /// Closure fired by contact (else by the timer), and when relative to the first contact.
    pub fired_by_contact: bool,
    pub fire_minus_contact: Option<f64>,
    /// A flexor hit its 2 s peak budget and was clamped to the 55 N hold cap.
    pub hold_clamped: bool,
    /// Hottest servo at the end, C.
    pub max_temp_c: f64,
}

impl Outcome {
    /// Failure category: "held", "no_plan", "out_of_window" (the predicted path passes more
    /// than 60 mm from every cup the wrist can reach), "miss" (planned, never touched),
    /// "bounce" (touched for under 60 ms, then lost), "drop" (held at least 60 ms, then lost),
    /// "diverged".
    pub fn category(&self) -> &'static str {
        if self.success {
            "held"
        } else if self.reason.starts_with("diverged") {
            "diverged"
        } else if self.t_contact.is_none() {
            if !self.diag.planned {
                "no_plan"
            } else if self.diag.plan_miss > 0.060 {
                "out_of_window"
            } else {
                "miss"
            }
        } else if self.diag.contact_time < 0.060 {
            "bounce"
        } else {
            "drop"
        }
    }
}

/// Episode settings.
#[derive(Clone, Debug)]
pub struct EpisodeCfg {
    pub dr: Dr,
    pub throw_seed: u64,
    /// Record poses at this rate (Hz) when set.
    pub record_hz: Option<f64>,
}

/// One recorded frame.
#[derive(Clone, Debug, Serialize)]
pub struct Frame {
    pub t: f64,
    /// World pose of every link in `link_names`, `[x, y, z, qw, qx, qy, qz]`.
    pub links: Vec<[f64; 7]>,
    pub hand_q_deg: Vec<f64>,
    pub ball: [f64; 7],
    pub contact: bool,
}

#[derive(Default)]
pub struct Recorded {
    pub frames: Vec<Frame>,
    /// CAD link names (the render tools load `cad_model/visual` by link).
    pub link_names: Vec<String>,
    /// Kin link index of each name.
    pub link_index: Vec<usize>,
}

/// Builds the episode's model and initial world (phys).
pub fn setup(spec: &HandSpec, _kin: &Kinematics, cfg: &EpisodeCfg) -> (Built, World, Throw, BallSpec) {
    let ball = cfg.dr.ball_spec();
    let b = build(spec, &BuildOpts { ball: Some(ball), pad_friction: 1.1 * cfg.dr.friction_scale, sc09_backlash_deg: cfg.dr.backlash_deg, st3215_backlash_deg: 0.25 + 0.25 * cfg.dr.backlash_deg, ..Default::default() });
    let mut w = World::new(b.phys.clone(), Settings::default());
    let mut q = b.phys.kin.neutral();
    // Hand starts in the pre-shape (it waits like that between throws).
    let mut r = Rng::new(cfg.throw_seed);
    let nominal_k = BallSpec::of(cfg.dr.ball).drag_k();
    let th = sample_throw(&mut r, cfg.dr.spread, nominal_k, &nominal_cup(&b));
    let bl = b.layout.ball.unwrap();
    let o = b.layout.ball_q;
    let j = &b.phys.joints[bl - 1];
    let origin = j.origin.translation.vector;
    q[o] = th.p0[0] - origin.x;
    q[o + 1] = th.p0[1] - origin.y;
    q[o + 2] = th.p0[2] - origin.z;
    q[o + 3] = 1.0;
    q[o + 4] = 0.0;
    q[o + 5] = 0.0;
    q[o + 6] = 0.0;
    w.set_q(&q).unwrap();
    let mut v = vec![0.0; w.v.len()];
    let vo = b.layout.ball_v;
    v[vo..vo + 3].copy_from_slice(&th.v0);
    w.set_v(&v).unwrap();
    (b, w, th, ball)
}

/// The nominal cup (ball centre on the palm pad, neutral wrist) in the world: what the thrower
/// aims at.
pub fn nominal_cup(b: &Built) -> Vec3 {
    let poses = b.kin.fk(&b.kin.neutral()).expect("fk");
    let pp = crate::model::palm_point();
    (poses[b.layout.palm] * viaform_kin::nalgebra::Point3::from(pp + Vec3::new(0.0, -0.034, 0.0))).coords
}

/// Runs one episode on an engine prepared by [`setup`] (phys `World`, or its MuJoCo twin).
#[allow(clippy::too_many_arguments)]
pub fn run_on<E: Engine>(eng: &mut E, b: &Built, th: &Throw, ball: &BallSpec, kin: &Arc<Kinematics>, pol: &Policy, _net: Option<Arc<Net>>, hand: &mut dyn HandLink, cfg: &EpisodeCfg, rec: Option<&mut Recorded>) -> Outcome {
    let lay = &b.layout;
    let bl = lay.ball.unwrap();
    let (bq, bv) = (lay.ball_q, lay.ball_v);
    let ctx = HandCtx::new(b, cfg.dr.capstan_mu);
    let mut cam = Camera::new(Perception { rate_hz: 60.0, latency: cfg.dr.latency, sigma: cfg.dr.sigma, dropout: cfg.dr.dropout }, NOMINAL_LATENCY, cfg.throw_seed ^ 0xabcdef);
    let mut ctl = Controller::new(kin.clone(), pol.clone(), cfg.dr.ball, 0.004);
    let k_true = ball.drag_k();
    let mut out = Outcome { throw: Some(*th), ..Default::default() };
    let hand_set: Vec<bool> = (0..b.phys.nlinks()).map(|l| lay.hand_links.contains(&l)).collect();
    let kind_of: Vec<u8> = (0..b.phys.nlinks())
        .map(|l| {
            if l == lay.palm {
                1
            } else if l == lay.forearm {
                4
            } else if lay.hand_links.contains(&l) {
                if b.phys.kin.links[l].name.starts_with("thumb") { 3 } else { 2 }
            } else {
                0
            }
        })
        .collect();
    let mut t_contact: Option<f64> = None;
    let mut rec = rec;
    let mut next_rec = 0.0;
    let max_t = 2.4;
    let mut step = 0usize;
    let mut diag = Diag { min_cup_dist: f64::INFINITY, ..Default::default() };
    let mut prev_palm = (0.0, Vec3::zeros());
    let mut cup_world = Vec3::zeros();
    let mut touched_forearm = false;
    let trace = std::env::var("HK_TRACE").is_ok();
    loop {
        let t = eng.t();
        let q = eng.q();
        let v = eng.v();
        let origin = b.phys.joints[bl - 1].origin.translation.vector;
        let bp = Vec3::new(q[bq], q[bq + 1], q[bq + 2]) + origin;
        let brot = UnitQuat::new_normalize(viaform_kin::nalgebra::Quaternion::new(q[bq + 3], q[bq + 4], q[bq + 5], q[bq + 6]));
        let bvel = brot * Vec3::new(v[bv], v[bv + 1], v[bv + 2]);
        let f = -bvel * (k_true * bvel.norm() * ball.mass);
        eng.set_ext(vec![ExtForce { link: bl, force: f.into(), point: bp.into(), torque: [0.0; 3], until: f64::INFINITY }]);
        cam.observe(t, &bp);
        if step % 2 == 0 {
            let poses = eng.poses();
            cup_world = ctl.cup_world(&poses[lay.palm]);
            let meas = cam.take(t);
            ctl.tick(t, &meas, hand);
            hand.tick(t, eng, &ctx);
        }
        if let Some(r) = rec.as_deref_mut() {
            if t + 1e-9 >= next_rec {
                next_rec += 1.0 / cfg.record_hz.unwrap_or(100.0);
                let poses = eng.poses();
                r.frames.push(Frame {
                    t,
                    links: r.link_index.iter().map(|&l| viaform_kin::math::pose_to7(&poses[l])).collect(),
                    hand_q_deg: lay.hand_q.iter().map(|&i| q[i] / DEG).collect(),
                    ball: viaform_kin::math::pose_to7(&poses[bl]),
                    contact: t_contact.is_some(),
                });
            }
        }
        if t_contact.is_none() {
            prev_palm = (t, eng.poses()[lay.palm].translation.vector);
        }
        if let Err(e) = eng.step() {
            out.reason = format!("diverged: {e}");
            break;
        }
        step += 1;
        let mut touching = false;
        let mut first_kind = 0u8;
        for (l1, l2, _) in eng.contacts() {
            let other = if l1 == bl { l2 } else if l2 == bl { l1 } else { continue };
            if other == 0 {
                out.floor = true;
            } else if other == lay.forearm {
                touched_forearm = true;
                if first_kind == 0 {
                    first_kind = 4;
                }
            } else if hand_set[other] {
                touching = true;
                if first_kind == 0 || first_kind == 4 || kind_of[other] == 1 {
                    first_kind = kind_of[other];
                }
            }
        }
        if trace && step % 40 == 0 {
            let qq = eng.q();
            eprintln!("T {:.3} wrist q {:.1} {:.1} plan {:?}", eng.t(), qq[lay.hand_q[0]] / DEG, qq[lay.hand_q[1]] / DEG, ctl.plan.map(|p| (p.flex / DEG, p.dev / DEG, p.t_star)));
        }
        if trace && step % 5 == 0 && t_contact.map_or(ctl.plan.is_some_and(|p| eng.t() > p.t_star - 0.06), |tc| eng.t() < tc + 0.15) {
            let poses = eng.poses();
            let pp = poses[lay.palm];
            let l = pp.inverse() * viaform_kin::nalgebra::Point3::from(bp);
            let vl = pp.rotation.inverse() * bvel;
            let names: Vec<String> = eng.contacts().into_iter().filter_map(|(a, c, _)| if a == bl { Some(c) } else if c == bl { Some(a) } else { None }).map(|o| b.phys.kin.links[o].name.clone()).collect();
            let qq = eng.q();
            eprintln!("t {:.3} ball_palm [{:.0} {:.0} {:.0}] mm v_palm [{:.1} {:.1} {:.1}] idx q mcp/pip {:.0}/{:.0} wrist {:.0} {:.0} contacts {:?}", eng.t(), l.x * 1e3, l.y * 1e3, l.z * 1e3, vl.x, vl.y, vl.z, qq[lay.hand_q[2]] / DEG, qq[lay.hand_q[3]] / DEG, qq[lay.hand_q[0]] / DEG, qq[lay.hand_q[1]] / DEG, names);
        }
        if t_contact.is_none() {
            diag.min_cup_dist = diag.min_cup_dist.min((bp - cup_world).norm());
        }
        if touching {
            diag.contact_time += eng.t() - t;
            diag.t_last_contact = Some(eng.t());
        }
        if (touching || touched_forearm) && t_contact.is_none() {
            t_contact = Some(eng.t());
            diag.first_link = ["", "palm", "finger", "thumb", "forearm"][first_kind as usize].into();
            let poses = eng.poses();
            let pp = poses[lay.palm];
            let local = pp.inverse() * viaform_kin::nalgebra::Point3::from(bp);
            diag.first_local = [local.x, local.y, local.z];
            let vpalm = (pp.translation.vector - prev_palm.1) / (eng.t() - prev_palm.0).max(1e-6);
            let vl = pp.rotation.inverse() * (bvel - vpalm);
            diag.rel_speed = vl.norm();
            diag.rel_normal = vl.y;
        }
        if bp.z < ball.radius + 0.004 {
            out.floor = true;
        }
        let t = eng.t();
        if out.floor {
            out.reason = "floor".into();
            break;
        }
        if let Some(tc) = t_contact {
            if t >= tc + 1.0 {
                break;
            }
        } else if t > max_t || bp.x < -0.8 || ctl.plan.is_some_and(|p| t > p.t_star + 0.4) {
            out.reason = "missed".into();
            break;
        }
    }
    out.t_contact = t_contact;
    diag.planned = ctl.plan.is_some();
    diag.plan_miss = ctl.plan.map_or(f64::NAN, |p| p.miss);
    diag.plan_wrist_deg = ctl.plan.map_or([f64::NAN; 2], |p| [p.flex / DEG, p.dev / DEG]);
    diag.max_temp_c = hand.temps().iter().copied().fold(0.0, f64::max);
    out.t_star = ctl.plan.map(|p| p.t_star);
    out.fire_offset = Some(pol.get("close_offset_s"));
    // Final check: ball near the cup, off the floor, the hand touching it.
    let q = eng.q();
    let origin = b.phys.joints[bl - 1].origin.translation.vector;
    let bp = Vec3::new(q[bq], q[bq + 1], q[bq + 2]) + origin;
    let poses = eng.poses();
    let palm_c = (poses[lay.palm] * viaform_kin::nalgebra::Point3::from(kin.palm_point + Vec3::new(0.0, -ball.radius, 0.0))).coords;
    out.final_dist = (bp - palm_c).norm();
    let held = t_contact.is_some() && !out.floor && out.final_dist < 0.080 && out.reason.is_empty() && diag.t_last_contact.is_some_and(|tl| eng.t() - tl < 0.05);
    out.success = held;
    out.diag = diag;
    if held {
        out.reason = "held".into();
        out.score = 1.0;
    } else {
        if out.reason.is_empty() {
            out.reason = "dropped".into();
        }
        let stay = t_contact.map(|tc| ((out.diag.t_last_contact.unwrap_or(tc) - tc) / 1.0).clamp(0.0, 1.0)).unwrap_or(0.0);
        let near = (1.0 - out.diag.min_cup_dist / 0.15).clamp(0.0, 1.0);
        out.score = 0.1 * near + 0.1 * t_contact.is_some() as u8 as f64 + 0.5 * stay;
    }
    out
}

/// Runs one phys episode with the direct hand link (the training path).
pub fn run_episode(spec: &HandSpec, kin: &Arc<Kinematics>, pol: &Policy, net: Option<Arc<Net>>, cfg: &EpisodeCfg, rec: Option<&mut Recorded>) -> Outcome {
    let (b, mut w, th, ball) = setup(spec, kin, cfg);
    let mut rec = rec;
    if let Some(r) = rec.as_deref_mut() {
        fill_link_names(&b, r);
    }
    let mut hand = DirectHand::new(cfg.dr.servo_temp_c);
    let mut o = run_on(&mut w, &b, &th, &ball, kin, pol, net, &mut hand, cfg, rec);
    o.diag.fired_by_contact = hand.by_contact;
    o.diag.fire_minus_contact = match (hand.t_fired, o.t_contact) {
        (Some(f), Some(c)) => Some(f - c),
        _ => None,
    };
    o.diag.hold_clamped = hand.hold_clamped;
    o
}

/// Recorded link names: the CAD links (forearm first), for the render tools.
pub fn fill_link_names(b: &Built, r: &mut Recorded) {
    let cad = crate::model::cad();
    r.link_names = cad.links.iter().map(|l| l.name.clone()).collect();
    r.link_index = b.layout.cad_links.clone();
}
