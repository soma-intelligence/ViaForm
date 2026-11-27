//! Software in the loop: fw-core's `Firmware` runs at 500 Hz against the carrier board's three
//! emulated Feetech buses (fw-core `emu::EmuHand`, R3 bus map: fingers = the 8 STS3215 finger
//! flexors, thumb = ids 13, 15, 16 plus the 5 palm SC09, wrist = 17, 18,
//! byte-level packets, 1 Mbps wire time accounted per bus and per tick, the buses side by
//! side), whose 18 servo register files sit on top of the phys servos:
//!
//! - present position: the servo's spool angle from the simulated joints through the real
//!   tendon geometry (R3: abductions direct by pushrod; the PIP loop wraps the 7 mm MCP pulley:
//!   spool_pip = (6 q_pip + c 7 q_mcp) / 7.5),
//!   quantised to the servo's counts by fw-core's calibration map; present load from the phys
//!   servo effort (0.1 % of stall, sign bit 10);
//! - goal position, torque enable and torque limit written by the firmware become the phys
//!   servo goal one physics step after the tick (the SYNC_WRITE takes about 0.6 ms on the wire),
//!   with the PIP goal turned into the phys actuator through the same geometry using the
//!   simulated MCP angle;
//! - FSR inputs from the distal pads' contact forces through an FSR 400 + 10 k divider model;
//! - the host side (the catch controller) talks to the firmware only through framed bytes
//!   (fw_core::host), with 1 ms USB latency plus up to 1 ms jitter, a keepalive ping every
//!   10 ms, and a firmware clock offset of 3.217 s that the firmware estimates itself;
//! - the supply current from the phys servo efforts (current proportional to torque: SC09
//!   1.0 A at stall, STS3215 2.0 A at stall at 6 V, 10 mA per servo holding, 50 mA logic, as in
//!   electrical.md section 3), through the shunt amplifier and ADC2 quantisation, into the
//!   firmware's current limiter;
//! - servo temperatures (register 63) from the heating model `catch::ServoHeat`, so the
//!   firmware's derating and tendon peak budget run on simulated values.

use std::collections::VecDeque;

use handkit_fw_core::emu::EmuHand;
use handkit_fw_core::feetech;
use handkit_fw_core::host::{Deframer, Msg, encode};
use handkit_fw_core::{Config, Firmware, GraspMode, Inputs, N_BUSES, N_FSR, N_JOINTS, isense_ma, mapping};
use viaform_kin::math::Rng;

use crate::catch::{CTRL_DT, EngineDyn, HandCmd, HandCtx, HandLink, ServoHeat};
use crate::model::{NJ, NS, servo_class, servo_joint};

const FW_CLOCK_OFFSET: f64 = 3.217;

/// FSR 400 force (N) to the 12-bit reading through a 10 k pull-down at 3.3 V
/// (R_fsr about 10 k / F^0.9 above 0.05 N, open below).
pub fn fsr_counts(f: f64) -> u16 {
    if f < 0.05 {
        return 30;
    }
    let r = 10_000.0 / f.powf(0.9);
    let v = 10_000.0 / (10_000.0 + r);
    (v * 4095.0).round().clamp(0.0, 4095.0) as u16
}

pub struct SilHand {
    pub fw: Firmware,
    pub hand: EmuHand,
    cfg: Config,
    /// Host frames in flight: (arrival time at the firmware, bytes).
    usb: VecDeque<(f64, Vec<u8>)>,
    seq: u16,
    rng: Rng,
    last_ping: f64,
    started: bool,
    deframer: Deframer,
    /// Goals waiting for the end of their wire time: (apply at, phys goals, limit fractions).
    pending: Option<(f64, [f64; NS], [f64; NS])>,
    applied: Option<([f64; NS], [f64; NS])>,
    pub telemetry: usize,
    /// Longest per-bus wire time in one tick, microseconds, per bus.
    pub bus_us_max: [u64; N_BUSES],
    pub current_ma_max: u16,
    pub current_limited_ticks: usize,
    pub fired_fw_us: Option<u64>,
    poses: Option<([f64; NJ], [f64; NJ])>,
    wrist: (f64, f64),
    /// Servo heating model; its temperatures go to the emulated servos' register 63.
    pub heat: ServoHeat,
}

impl SilHand {
    pub fn new(seed: u64, start_c: f64) -> Self {
        let mut cfg = Config::default();
        // Ablation: HK_SIL_NO_COUPLING=1 removes the MCP to PIP tendon coupling (firmware map
        // and simulated tendon alike), as the direct hand link does.
        if std::env::var_os("HK_SIL_NO_COUPLING").is_some() {
            cfg.cross_coupling = 0.0;
        }
        let mut hand = EmuHand::new(&cfg);
        for s in hand.servos_mut() {
            s.follow_goal = false;
        }
        SilHand { fw: Firmware::new(cfg.clone()), hand, cfg, usb: VecDeque::new(), seq: 0, rng: Rng::new(seed), last_ping: -1.0, started: false, deframer: Deframer::new(), pending: None, applied: None, telemetry: 0, bus_us_max: [0; N_BUSES], current_ma_max: 0, current_limited_ticks: 0, fired_fw_us: None, poses: None, wrist: (0.0, 0.0), heat: ServoHeat::new(start_c) }
    }

    fn send(&mut self, t: f64, m: &Msg) {
        let mut b = [0u8; 256];
        let n = encode(m, self.seq, &mut b);
        self.seq = self.seq.wrapping_add(1);
        let lat = 0.001 + self.rng.range(0.0, 0.001);
        // USB keeps frame order.
        let at = self.usb.back().map_or(t + lat, |(a, _)| a.max(t + lat));
        self.usb.push_back((at, b[..n].to_vec()));
    }

    fn send_poses(&mut self, t: f64) {
        if let Some((mut pre, mut close)) = self.poses {
            for q in [&mut pre, &mut close] {
                q[0] = self.wrist.0;
                q[1] = self.wrist.1;
            }
            let m = Msg::Poses { preshape_mrad: Self::mrad(&pre), close_mrad: Self::mrad(&close) };
            self.send(t, &m);
        }
    }

    fn host_us(t: f64) -> u32 {
        (t * 1e6).round() as u32
    }

    fn mrad(q: &[f64; NJ]) -> [i16; N_JOINTS] {
        std::array::from_fn(|j| (q[j] * 1000.0).round().clamp(-32768.0, 32767.0) as i16)
    }

    /// Spool angles (servo output, rad) of the 18 servos for the present simulated joints.
    fn spools(&self, ctx: &HandCtx, q: &[f64]) -> [f64; NS] {
        let c = self.cfg.cross_coupling as f64;
        let (rs, rm, rp) = (mapping::SPOOL_RADIUS_MM as f64, mapping::PULLEY_MCP_MM as f64, mapping::PULLEY_PIP_MM as f64);
        let hq = |j: usize| q[ctx.hand_q[j]];
        std::array::from_fn(|s| {
            let (j, g) = servo_joint(s);
            match s {
                2 | 5 | 8 | 11 => (rp * hq(j) + c * rm * hq(j - 1)) / rs,
                15 => (rp * hq(21) + c * rm * hq(20)) / rs,
                _ => hq(j) / g,
            }
        })
    }
}

impl HandLink for SilHand {
    fn command(&mut self, t: f64, cmd: HandCmd) {
        let hu = Self::host_us(t);
        match cmd {
            HandCmd::Poses { pre, close } => {
                self.poses = Some((pre, close));
                self.send_poses(t);
            }
            HandCmd::Preshape => self.send(t, &Msg::Grasp { host_us: hu, mode: GraspMode::Preshape, speed_q8: 255, strength_q8: 255 }),
            HandCmd::Catch { t_fire, speed, strength, wrist_soft, soft_time } => {
                let q8 = |x: f64| (x * 255.0).round().clamp(0.0, 255.0) as u8;
                let m = Msg::Catch { host_us: hu, fire_at_host_us: Self::host_us(t_fire), speed_q8: q8(speed), strength_q8: q8(strength), wrist_q8: q8(wrist_soft), soft_10ms: (soft_time * 100.0).round().clamp(0.0, 255.0) as u8 };
                self.send(t, &m)
            }
            HandCmd::Wrist { flex, dev } => {
                // The wrist rides in both poses (the firmware has no separate wrist target).
                self.wrist = (flex, dev);
                self.send_poses(t);
            }
        }
    }

    fn tick(&mut self, t: f64, eng: &mut dyn EngineDyn, ctx: &HandCtx) {
        let fw_now = ((t + FW_CLOCK_OFFSET) * 1e6).round() as u64;
        let q = eng.q_dyn();
        if !self.started {
            // Servo registers from the start pose, then the firmware's init sequence.
            self.write_present(ctx, &q, eng);
            self.fw.init(&mut self.hand.ports());
            self.started = true;
        }
        // Apply goals whose wire time has passed (one physics step after their tick).
        if let Some((at, g, f)) = self.pending {
            if t + 1e-9 >= at {
                self.applied = Some((g, f));
                self.pending = None;
            }
        }
        // Host keepalive.
        if t - self.last_ping >= 0.010 {
            self.last_ping = t;
            let m = Msg::Ping { host_us: Self::host_us(t) };
            self.send(t, &m);
        }
        // USB frames that arrived.
        while self.usb.front().is_some_and(|(a, _)| *a <= t + 1e-9) {
            let (_, b) = self.usb.pop_front().unwrap();
            self.fw.on_host_bytes(&b, fw_now);
        }
        // Servo registers from the simulated state (what a read during this tick returns),
        // temperatures from the heating model.
        let loads = ctx.loads(eng);
        self.heat.step(CTRL_DT, &std::array::from_fn(|s| loads[s] as f64 / 1000.0));
        let tc = self.heat.temps_u8();
        for s in 0..NS {
            self.hand.set_temperature((s + 1) as u8, tc[s]);
        }
        self.write_present(ctx, &q, eng);
        let mut fsr = [0u16; N_FSR];
        let cs = eng.contacts_dyn();
        for (k, &l) in ctx.distal.iter().enumerate() {
            let f: f64 = cs.iter().filter(|c| c.0 == l || c.1 == l).map(|c| c.2).sum();
            fsr[k] = fsr_counts(f);
        }
        let current_ma = self.current_ma(ctx, eng);
        self.current_ma_max = self.current_ma_max.max(current_ma);
        let bus0 = self.hand.bus_us();
        let was_close = self.fw.mode() == GraspMode::Close;
        self.fw.tick(&mut self.hand.ports(), &Inputs { now_us: fw_now, fsr_raw: fsr, estop: false, supply_mv: 6000, current_ma });
        if self.fw.flags() & handkit_fw_core::host::flag::CURRENT_LIMIT != 0 {
            self.current_limited_ticks += 1;
        }
        if !was_close && self.fw.mode() == GraspMode::Close && self.fired_fw_us.is_none() {
            self.fired_fw_us = Some(fw_now);
        }
        let bus1 = self.hand.bus_us();
        for b in 0..N_BUSES {
            self.bus_us_max[b] = self.bus_us_max[b].max(bus1[b] - bus0[b]);
        }
        // Drain telemetry (the host would read it).
        let mut out = [0u8; 2048];
        let n = self.fw.host_tx(&mut out);
        for &b in &out[..n] {
            if self.deframer.push(b).is_some() {
                self.telemetry += 1;
            }
        }
        // Goals from the servo registers to phys goals (through the tendon geometry).
        let c = self.cfg.cross_coupling as f64;
        let k_mcp = mapping::PULLEY_MCP_MM as f64 / mapping::SPOOL_RADIUS_MM as f64;
        let mut goal_spool = [0.0; NS];
        let mut frac = [1.0; NS];
        let mut on = [true; NS];
        for s in 0..NS {
            let sv = self.hand.servo(s);
            goal_spool[s] = mapping::counts_to_spool(&self.cfg, s, sv.goal()) as f64;
            frac[s] = sv.torque_limit() as f64 / 1000.0;
            on[s] = sv.torque_on();
        }
        let pres = ctx.present_spools(&q);
        let mut goals = [0.0; NS];
        for s in 0..NS {
            goals[s] = match s {
                2 | 5 | 8 | 11 => goal_spool[s] - c * k_mcp * q[ctx.hand_q[servo_joint(s - 1).0]],
                15 => goal_spool[s] - c * k_mcp * q[ctx.hand_q[20]],
                _ => goal_spool[s],
            };
            if !on[s] {
                goals[s] = pres[s];
            }
        }
        if std::env::var_os("HK_SIL_DBG").is_some() && ((t * 1000.0).round() as i64) % 20 == 0 {
            let tg = self.fw.joint_targets();
            let direct = self.poses.map(|(p, c)| (crate::catch::joint_to_act(&p), crate::catch::joint_to_act(&c)));
            eprintln!("SIL t {:.3} mode {:?} tgt {:?}", t, self.fw.mode(), tg.iter().map(|x| (x * 1000.0).round() as i32).collect::<Vec<_>>());
            eprintln!("    goals {:?}", goals.iter().map(|x| (x * 1000.0).round() as i32).collect::<Vec<_>>());
            if let Some((dp, dc)) = direct {
                eprintln!("    dpre  {:?}", dp.iter().map(|x| (x * 1000.0).round() as i32).collect::<Vec<_>>());
                eprintln!("    dcls  {:?}", dc.iter().map(|x| (x * 1000.0).round() as i32).collect::<Vec<_>>());
            }
            eprintln!("    frac  {:?}", frac.iter().map(|x| (x * 1000.0).round() as i32).collect::<Vec<_>>());
        }
        self.pending = Some((t + 0.001, goals, frac));
        if let Some((g, f)) = self.applied {
            ctx.write(eng, &g, &f);
        } else {
            ctx.write(eng, &pres, &[1.0; NS]);
        }
    }

    fn name(&self) -> &'static str {
        "sil"
    }
    fn temps(&self) -> [f64; NS] {
        self.heat.temp
    }
}

impl SilHand {
    /// Supply current the shunt amplifier sees, after ADC2 quantisation (offset 40 counts).
    fn current_ma(&self, ctx: &HandCtx, eng: &dyn EngineDyn) -> u16 {
        // Ablation: HK_SIL_NO_ISENSE=1 reports "not measured", so the limiter stays off.
        if std::env::var_os("HK_SIL_NO_ISENSE").is_some() {
            return 0;
        }
        const I_STALL: [f64; 3] = [crate::model::SC09_STALL_A, crate::model::STS_STALL_A, crate::model::STS_STALL_A];
        let mut amps = 0.05;
        for s in 0..NS {
            let k = servo_class(s);
            amps += 0.01 + (eng.effort_dyn(ctx.hand_act[s]).abs() / ctx.stall[k]).min(1.0) * I_STALL[k];
        }
        let offset = 40u16;
        let mv = self.cfg.isense_mv_per_a;
        let raw = offset as f64 + amps * mv as f64 / 1000.0 / 3.3 * 4095.0;
        isense_ma(raw.round().min(4095.0) as u16, offset, mv).max(1)
    }

    fn write_present(&mut self, ctx: &HandCtx, q: &[f64], eng: &dyn EngineDyn) {
        let sp = self.spools(ctx, q);
        for s in 0..NS {
            let counts = mapping::spool_to_counts(&self.cfg, s, sp[s] as f32);
            let k = servo_class(s);
            let load = (eng.effort_dyn(ctx.hand_act[s]) / ctx.stall[k] * 1000.0).round().clamp(-1023.0, 1023.0) as i16;
            let raw = feetech::encode_signed(load, 10);
            self.hand.set_present((s + 1) as u8, counts, raw);
        }
    }
}

/// One catch episode with the hand driven through the firmware (SIL).
pub fn run_episode_sil(spec: &crate::spec::HandSpec, kin: &std::sync::Arc<crate::catch::Kinematics>, pol: &crate::catch::Policy, net: Option<std::sync::Arc<crate::net::Net>>, cfg: &crate::catch::EpisodeCfg) -> (crate::catch::Outcome, SilStats) {
    let (b, mut w, th, ball) = crate::catch::setup(spec, kin, cfg);
    let mut hand = SilHand::new(cfg.throw_seed ^ 0x5117_u64, cfg.dr.servo_temp_c);
    let o = crate::catch::run_on(&mut w, &b, &th, &ball, kin, pol, net, &mut hand, cfg, None);
    let st = SilStats { telemetry_frames: hand.telemetry, bus_us_max: hand.bus_us_max, fired: hand.fired_fw_us.is_some(), current_ma_max: hand.current_ma_max, current_limited_ticks: hand.current_limited_ticks };
    (o, st)
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct SilStats {
    pub telemetry_frames: usize,
    /// Longest wire time used by one firmware tick on each bus (fingers, thumb, wrist),
    /// microseconds (budget 2000 at 500 Hz).
    pub bus_us_max: [u64; N_BUSES],
    pub fired: bool,
    /// Highest supply current seen by the firmware, mA, and ticks spent current-limited.
    pub current_ma_max: u16,
    pub current_limited_ticks: usize,
}
