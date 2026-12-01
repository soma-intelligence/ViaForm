//! Firmware behaviour against the emulated bus: tick bytes, grasp state machine, catch timing
//! with a clock offset, watchdog, e-stop latch.

use handkit_fw_core::emu::EmuHand;
use handkit_fw_core::feetech::{self, Series, instr};
use handkit_fw_core::host::{self, Deframer, Msg, flag};
use handkit_fw_core::*;

const T0: u64 = 10_000_000; // firmware clock at the start of each test
const HOST_OFFSET: u64 = 3_000_000; // host clock is 3 s behind firmware clock

fn frame(m: &Msg) -> Vec<u8> {
    let mut b = [0u8; host::MAX_FRAME];
    let n = host::encode(m, 0, &mut b);
    b[..n].to_vec()
}

struct Rig {
    fw: Firmware,
    bus: EmuHand,
    now: u64,
    out: Vec<Msg>,
    rx: Deframer,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let mut bus = EmuHand::new(&cfg);
        let mut fw = Firmware::new(cfg);
        fw.init(&mut bus.ports());
        Rig { fw, bus, now: T0, out: Vec::new(), rx: Deframer::new() }
    }
    fn host_us(&self) -> u32 {
        (self.now - HOST_OFFSET) as u32
    }
    /// Sends a frame that took `latency_us` to arrive.
    fn send(&mut self, m: Msg) {
        let f = frame(&m);
        self.fw.on_host_bytes(&f, self.now);
    }
    fn tick(&mut self) {
        let inp = Inputs { now_us: self.now, fsr_raw: [0; N_FSR], estop: false, supply_mv: 6000, current_ma: 0 };
        self.tick_with(inp);
    }
    fn tick_with(&mut self, inp: Inputs) {
        self.fw.tick(&mut self.bus.ports(), &inp);
        let mut b = [0u8; 4096];
        let n = self.fw.host_tx(&mut b);
        for &x in &b[..n] {
            if let Some(m) = self.rx.push(x) {
                self.out.push(m);
            }
        }
        self.now += 2000;
    }
    /// Ticks for `ms` milliseconds, pinging every 10 ms so the watchdog stays quiet.
    fn run_ms(&mut self, ms: u64) {
        for k in 0..ms / 2 {
            if k % 5 == 0 {
                let h = self.host_us();
                self.send(Msg::Ping { host_us: h });
            }
            self.tick();
        }
    }
    fn last_state(&self) -> Option<(GraspMode, u16)> {
        self.out.iter().rev().find_map(|m| match m {
            Msg::State { state, flags, .. } => Some((*state, *flags)),
            _ => None,
        })
    }
}

fn deg(d: f32) -> f32 {
    d.to_radians()
}

#[test]
fn init_pings_caps_and_enables() {
    let r = Rig::new();
    assert_eq!(r.fw.servos_present(), [true; N_SERVOS]);
    assert_eq!(r.bus.count(instr::PING), N_SERVOS);
    for (i, s) in r.bus.servos().enumerate() {
        assert!(s.torque_on(), "servo {i} torque");
        let cap = Config::default().torque_cap[i];
        assert_eq!(s.torque_limit(), cap, "servo {i} cap");
    }
    // SCS cap lands in address 16 big-endian (814 = 0x032E), STS in 48 little-endian (flexor
    // 509 = 110 N on the 7.5 mm spool of a 1.62 N m stall, wrist 600).
    assert_eq!(&r.bus.servo(1).regs[48..50], &509u16.to_le_bytes());
    assert_eq!(&r.bus.servo(0).regs[16..18], &[0x03, 0x2E]);
    assert_eq!(&r.bus.servo(16).regs[48..50], &600u16.to_le_bytes());
    assert_eq!(r.fw.mode(), GraspMode::Hold);
}

#[test]
fn one_tick_bytes_and_budget() {
    let mut r = Rig::new();
    let h = r.host_us();
    r.send(Msg::Grasp { host_us: h, mode: GraspMode::Preshape, speed_q8: 255, strength_q8: 255 });
    r.tick(); // settle
    let mark = r.bus.log_lens();
    let us0 = r.bus.bus_us();
    r.tick();
    let cfg = Config::default();
    // R3 fingers bus: the 8 STS3215 flexors only (ids 2, 3, 5, 6, 8, 9, 11, 12): one goals
    // SYNC_WRITE, one SYNC_READ of all 8, 8 bytes from address 56 (temperature included).
    let f = r.bus.log_since(bus::FINGERS, mark);
    assert_eq!(f.len(), 2, "{f:?}");
    let w = &f[0].tx;
    assert_eq!(w[2], feetech::BROADCAST);
    assert_eq!(w[4], instr::SYNC_WRITE);
    assert_eq!(w[5], 42); // goal position
    assert_eq!(w[6], 2);
    assert_eq!(w.len(), 8 + 8 * 3);
    assert_eq!(w[3] as usize, 8 * 3 + 4);
    assert_eq!(*w.last().unwrap(), feetech::checksum(&w[2..w.len() - 1]));
    let ids: Vec<u8> = (0..8).map(|k| w[7 + 3 * k]).collect();
    assert_eq!(ids, vec![2, 3, 5, 6, 8, 9, 11, 12]);
    // Item for index_mcp (id 2, STS): preshape MCP 20 deg -> spool 20 * 7 / 7.5 deg -> STS
    // counts, little-endian.
    let spool = mapping::joint_to_spool(&cfg, &cfg.preshape);
    let c = mapping::spool_to_counts(&cfg, 1, spool[1]);
    assert_eq!(c, 2048 + ((deg(20.0) * 7.0 / 7.5) * 4096.0 / deg(360.0)).round() as u16);
    assert_eq!(&w[7..7 + 3], &[2, c as u8, (c >> 8) as u8]);
    let sr = &f[1];
    assert_eq!(sr.tx[4], instr::SYNC_READ);
    assert_eq!(&sr.tx[5..7], &[56, 8]);
    assert_eq!(sr.tx[3] as usize, 8 + 4);
    assert_eq!(&sr.tx[7..15], &[2, 3, 5, 6, 8, 9, 11, 12]);
    assert_eq!(sr.rx.len(), 8 * 14);
    // Thumb bus: goals to ids 1, 4, 7, 10 (palm SC09, big-endian), 13, 14, 15, 16; a SYNC_READ
    // of the 3 STS3215 (13, 15, 16), then 3 SC09 READs round robin.
    let t = r.bus.log_since(bus::THUMB, mark);
    assert_eq!(t.len(), 5, "{t:?}");
    assert_eq!(t[0].tx.len(), 8 + 8 * 3);
    let ids: Vec<u8> = (0..8).map(|k| t[0].tx[7 + 3 * k]).collect();
    assert_eq!(ids, vec![1, 4, 7, 10, 13, 14, 15, 16]);
    // index_abd (id 1, SC09): preshape abduction 0 -> centre 512, big-endian.
    assert_eq!(&t[0].tx[7..7 + 3], &[1, 0x02, 0x00]);
    assert_eq!(t[1].tx[4], instr::SYNC_READ);
    assert_eq!(&t[1].tx[7..10], &[13, 15, 16]);
    assert_eq!(t[1].rx.len(), 3 * 14);
    for x in &t[2..] {
        assert_eq!(x.tx[4], instr::READ);
        assert!([1, 4, 7, 10, 14].contains(&x.tx[2]), "READ of id {}", x.tx[2]);
        assert_eq!(&x.tx[5..7], &[56, 8]);
        assert_eq!(x.tx.len(), 8);
        assert_eq!(x.rx.len(), 14);
    }
    // Wrist bus (STS, little-endian, centre 2048): goals to ids 17-18, one SYNC_READ of both.
    let wr = r.bus.log_since(bus::WRIST, mark);
    assert_eq!(wr.len(), 2);
    assert_eq!(&wr[0].tx[7..10], &[17, 0x00, 0x08]);
    assert_eq!(wr[1].tx[4], instr::SYNC_READ);
    assert_eq!(&wr[1].tx[7..9], &[17, 18]);
    assert_eq!(wr[1].rx.len(), 2 * 14);
    // Wire time per bus at 1 Mbps (20 us return delay per reply), the board lead's numbers
    // (electrical.md section 6), all under 2 ms and equal to the firmware's own plan.
    let us1 = r.bus.bus_us();
    let used: Vec<u64> = (0..N_BUSES).map(|b| us1[b] - us0[b]).collect();
    // Fingers: goals 320, SYNC_READ of 8 at 160 + 8 x 140 + 8 x 20.
    // Thumb: goals 320, SYNC_READ of 3 at 110 + 3 x 140 + 3 x 20, 3 READs at 80 + 140 + 20.
    // Wrist: goals 140, SYNC_READ of 2 at 100 + 2 x 140 + 2 x 20.
    assert_eq!(used, vec![1760, 1630, 560]);
    assert_eq!(used, vec![320 + 160 + 8 * 160, 320 + 110 + 3 * 160 + 3 * 240, 140 + 100 + 2 * 160]);
    assert!(used.iter().all(|&u| u < 2000));
    assert_eq!(r.fw.bus_time_us().map(|x| x as u64).to_vec(), used);
    // Round robin of the palm SC09: 3 READs per tick over 5 servos, so over 5 ticks each one
    // is read 3 times (300 Hz); the STS3215 on every tick (500 Hz).
    let mut n = std::collections::BTreeMap::new();
    for _ in 0..5 {
        let m = r.bus.log_lens();
        r.tick();
        let t = r.bus.log_since(bus::THUMB, m);
        assert_eq!(t.len(), 5);
        for x in t.iter().filter(|x| x.tx[4] == instr::READ) {
            *n.entry(x.tx[2]).or_insert(0) += 1;
        }
        assert_eq!(r.bus.log_since(bus::FINGERS, m).len(), 2);
    }
    assert_eq!(n.into_iter().collect::<Vec<_>>(), vec![(1, 3), (4, 3), (7, 3), (10, 3), (14, 3)]);
}

#[test]
fn feedback_maps_to_joint_estimate() {
    let mut r = Rig::new();
    let cfg = Config::default();
    // Impose index MCP 30 deg and PIP 40 deg on the servos (with coupling), torque off motion.
    for s in r.bus.servos_mut() {
        s.follow_goal = false;
    }
    let mut q = [0.0f32; N_JOINTS];
    q[joint::finger(0, 1)] = deg(30.0);
    q[joint::finger(0, 2)] = deg(40.0);
    let sp = mapping::joint_to_spool(&cfg, &q);
    for i in 0..N_SERVOS {
        let c = mapping::spool_to_counts(&cfg, i, sp[i]);
        let load = if i == 2 { feetech::encode_signed(-300, 10) } else { 0 };
        r.bus.set_present((i + 1) as u8, c, load);
    }
    r.run_ms(10);
    let est = r.fw.joint_estimate();
    let tol = deg(1.0);
    assert!((est[joint::finger(0, 1)] - deg(30.0)).abs() < tol);
    assert!((est[joint::finger(0, 2)] - deg(40.0)).abs() < tol);
    assert!((est[joint::finger(0, 3)] - 0.75 * deg(40.0)).abs() < tol);
    assert_eq!(r.fw.loads()[2], -300);
    // The 8-byte feedback carries the temperature (emulated servos idle at 25 C).
    assert_eq!(r.fw.temperatures(), [25; N_SERVOS]);
    let _ = Series::Scs;
}

#[test]
fn grasp_cycle_with_catch_and_clock_offset() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(20);
    let h = r.host_us();
    r.send(Msg::Grasp { host_us: h, mode: GraspMode::Open, speed_q8: 0, strength_q8: 0 });
    r.tick();
    assert_eq!(r.fw.mode(), GraspMode::Open);
    assert!(r.fw.joint_targets()[joint::finger(0, 1)].abs() < 1e-6);

    // Catch scheduled 50 ms in host time, frame arrives with 3 ms latency.
    // Earlier pings arrived with zero latency, so the offset estimate is exact.
    let fire_host = r.host_us() + 50_000;
    let sent_host = r.host_us();
    r.now += 3_000; // latency
    let m = Msg::Catch { host_us: sent_host, fire_at_host_us: fire_host, speed_q8: 255, strength_q8: 128, wrist_q8: 255, soft_10ms: 0 };
    r.send(m);
    assert_eq!(r.fw.clock_offset_us(), Some(HOST_OFFSET as u32));
    let fire_fw = fire_host as u64 + HOST_OFFSET;
    r.tick();
    assert_eq!(r.fw.mode(), GraspMode::Preshape);
    assert_eq!(r.fw.catch_fire_fw_us(), Some(fire_fw));
    let cfg = Config::default();
    while r.now < fire_fw {
        r.tick();
        assert_ne!(r.fw.mode(), GraspMode::Close, "fired early at {}", r.now);
    }
    // First tick at or after the fire time closes with the exact ramp formula.
    let t = r.now;
    let (m0, us0) = (r.bus.log_lens(), r.bus.bus_us());
    r.tick();
    assert_eq!(r.fw.mode(), GraspMode::Close);
    // Each hand bus writes its new torque limits (SCS address 16, STS address 48) then goals;
    // with its reads the bus would pass the 1,900 us budget (fingers 320 + 320 + 1,440, thumb
    // 230 + 170 + 320 + 1,310), so it skips them on that tick.
    let codes = |b: usize| -> Vec<(u8, u8)> { r.bus.log_since(b, m0).iter().map(|t| (t.tx[4], t.tx[5])).collect() };
    assert_eq!(codes(bus::FINGERS), vec![(instr::SYNC_WRITE, 48), (instr::SYNC_WRITE, 42)]);
    assert_eq!(codes(bus::THUMB), vec![(instr::SYNC_WRITE, 16), (instr::SYNC_WRITE, 48), (instr::SYNC_WRITE, 42)]);
    // Grasp strength leaves the wrist alone (no soft window in this catch): goals, then a read.
    assert_eq!(codes(bus::WRIST), vec![(instr::SYNC_WRITE, 42), (instr::SYNC_READ, 56)]);
    for b in 0..N_BUSES {
        let used = r.bus.bus_us()[b] - us0[b];
        assert!(used <= BUS_BUDGET_US as u64, "fire tick bus {b} time {used}");
    }
    let a = (((t - fire_fw) as f32 * 1e-6) * 1.0 * 10.0).clamp(0.0, 1.0);
    let j = joint::finger(1, 2);
    let want = cfg.preshape[j] + (cfg.close[j] - cfg.preshape[j]) * a;
    assert!((r.fw.joint_targets()[j] - want).abs() < 1e-5);
    // Grip torque = strength * cap.
    let tl = r.fw.torque_limits();
    assert_eq!(tl[0], ((128.0 / 255.0) * 814.0 + 0.5) as u16);
    // speed 1.0 closes in 100 ms, then Hold with the same targets and torque.
    r.run_ms(110);
    assert_eq!(r.fw.mode(), GraspMode::Hold);
    assert!((r.fw.joint_targets()[j] - cfg.close[j]).abs() < 1e-5);
    assert_eq!(r.fw.torque_limits()[0], tl[0]);
    assert_eq!(r.bus.servo(0).torque_limit(), tl[0]);
    // Release: 0.3 s ramp to preshape, then Open.
    let h = r.host_us();
    r.send(Msg::Grasp { host_us: h, mode: GraspMode::Release, speed_q8: 0, strength_q8: 0 });
    r.run_ms(150);
    assert_eq!(r.fw.mode(), GraspMode::Release);
    let mid = r.fw.joint_targets()[j];
    assert!(mid < cfg.close[j] && mid > cfg.preshape[j]);
    r.run_ms(170);
    assert_eq!(r.fw.mode(), GraspMode::Open);
    // Open = zero pose clamped by the soft limits (PIP lower limit is +1 deg).
    let mut open = [0.0f32; N_JOINTS];
    mapping::clamp_joints(&mut open);
    mapping::derive_dips(&mut open);
    assert_eq!(r.fw.joint_targets(), open);
    assert!((open[j] - deg(1.0)).abs() < 1e-6);
    assert_eq!(r.fw.torque_limits()[0], 814);
}

#[test]
fn grasp_close_immediate_ramp() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    let h = r.host_us();
    r.send(Msg::Grasp { host_us: h, mode: GraspMode::Close, speed_q8: 51, strength_q8: 255 });
    // speed 0.2 -> 2 per second -> 0.5 s to close.
    let t_fire = r.now;
    r.run_ms(250);
    let j = joint::finger(0, 1);
    let cfg = Config::default();
    let t_last = r.now - 2000;
    let a = ((t_last - t_fire) as f32 * 1e-6 * (51.0 / 255.0) * 10.0).clamp(0.0, 1.0);
    let want = cfg.preshape[j] + (cfg.close[j] - cfg.preshape[j]) * a;
    assert!((r.fw.joint_targets()[j] - want).abs() < 1e-4, "{} vs {want}", r.fw.joint_targets()[j]);
    assert_eq!(r.fw.mode(), GraspMode::Close);
    r.run_ms(300);
    assert_eq!(r.fw.mode(), GraspMode::Hold);
}

#[test]
fn joints_command_masked_and_clamped() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    let mut q = [0i16; N_JOINTS];
    q[joint::finger(0, 2)] = 3000; // 172 deg, beyond PIP limit
    q[joint::finger(0, 3)] = 1000; // DIP ignored
    q[joint::WRIST_FLEX] = 500;
    let mask = (1 << joint::finger(0, 2)) | (1 << joint::finger(0, 3));
    let h = r.host_us();
    r.send(Msg::Joints { host_us: h, mask, q_mrad: q });
    r.tick();
    let t = r.fw.joint_targets();
    assert!((t[joint::finger(0, 2)] - deg(104.0)).abs() < 1e-5);
    assert!((t[joint::finger(0, 3)] - 0.75 * deg(104.0)).abs() < 1e-5);
    assert!(t[joint::WRIST_FLEX].abs() < 1e-3); // not in mask
    assert!(r.fw.flags() & flag::CLAMPED != 0);
}

#[test]
fn watchdog_hold_then_relax_and_no_auto_rearm() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(20);
    let h = r.host_us();
    r.send(Msg::Ping { host_us: h });
    let silent_from = r.now; // last frame time
    let mut hold_at = None;
    let mut relax_at = None;
    for _ in 0..400 {
        r.tick();
        let f = r.fw.flags();
        if hold_at.is_none() && f & flag::WATCHDOG_HOLD != 0 {
            hold_at = Some(r.now - 2000);
        }
        if relax_at.is_none() && r.fw.mode() == GraspMode::Relaxed {
            relax_at = Some(r.now - 2000);
            break;
        }
    }
    let hold_at = hold_at.unwrap();
    let relax_at = relax_at.unwrap();
    let d1 = hold_at - silent_from;
    assert!(d1 > 100_000 && d1 <= 102_000 + 10_000, "hold after {d1}");
    let d2 = relax_at - hold_at;
    assert!((500_000..=502_000).contains(&d2), "relax after {d2}");
    assert!(r.bus.servos().all(|s| !s.torque_on()));
    assert!(!r.fw.armed());
    assert!(r.fw.flags() & flag::WATCHDOG_RELAXED != 0);
    // Valid frames do not re-enable torque.
    r.run_ms(50);
    assert!(r.bus.servos().all(|s| !s.torque_on()));
    assert_eq!(r.fw.mode(), GraspMode::Relaxed);
    let h = r.host_us();
    r.send(Msg::Grasp { host_us: h, mode: GraspMode::Close, speed_q8: 255, strength_q8: 255 });
    r.tick();
    assert_eq!(r.fw.mode(), GraspMode::Relaxed);
    // Arm re-enables.
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    assert!(r.bus.servos().all(|s| s.torque_on()));
    assert_eq!(r.fw.mode(), GraspMode::Hold);
    assert!(r.fw.flags() & flag::WATCHDOG_RELAXED == 0);
}

#[test]
fn watchdog_hold_resumes_on_frame() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    for _ in 0..60 {
        r.tick();
    }
    assert!(r.fw.flags() & flag::WATCHDOG_HOLD != 0);
    r.run_ms(10);
    assert!(r.fw.flags() & flag::WATCHDOG_HOLD == 0);
    assert!(r.fw.armed());
}

#[test]
fn estop_latch_input_and_frame() {
    // Physical input.
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    let start = r.bus.log_lens();
    let inp = Inputs { now_us: r.now, fsr_raw: [0; N_FSR], estop: true, supply_mv: 6000, current_ma: 0 };
    r.tick_with(inp);
    // First transactions of that tick on every bus: torque-off broadcast WRITE addr 40
    // value 0, three times.
    let off = vec![0xFF, 0xFF, 0xFE, 0x04, 0x03, 40, 0, feetech::checksum(&[0xFE, 4, 3, 40, 0])];
    for b in 0..N_BUSES {
        let l = r.bus.log_since(b, start);
        assert!(l.len() >= 3);
        for t in &l[..3] {
            assert_eq!(t.tx, off);
        }
    }
    assert!(r.bus.servos().all(|s| !s.torque_on()));
    assert_eq!(r.fw.mode(), GraspMode::Estop);
    let (st, fl) = r.last_state().unwrap();
    assert_eq!(st, GraspMode::Estop);
    assert!(fl & flag::ESTOP_LATCHED != 0);
    // No more goal writes while latched.
    let start = r.bus.log_lens();
    r.run_ms(10);
    assert!((0..N_BUSES).all(|b| r.bus.log_since(b, start).iter().all(|t| t.tx[4] != instr::SYNC_WRITE)));
    // Arm refused while latched; Clear refused while input held.
    let inp = Inputs { now_us: r.now, fsr_raw: [0; N_FSR], estop: true, supply_mv: 6000, current_ma: 0 };
    r.send(Msg::Clear);
    r.send(Msg::Arm { enable: true });
    r.tick_with(inp);
    assert_eq!(r.fw.mode(), GraspMode::Estop);
    assert!(!r.fw.armed());
    // Released input (seen at the next tick), Clear then Arm.
    r.tick();
    r.send(Msg::Clear);
    r.tick();
    assert_eq!(r.fw.mode(), GraspMode::Relaxed);
    assert!(!r.fw.armed());
    r.send(Msg::Arm { enable: true });
    r.tick();
    assert!(r.fw.armed());
    assert!(r.bus.servos().all(|s| s.torque_on()));

    // Host ESTOP frame.
    r.send(Msg::Estop);
    r.tick();
    assert_eq!(r.fw.mode(), GraspMode::Estop);
    assert!(r.bus.servos().all(|s| !s.torque_on()));
    r.send(Msg::Arm { enable: true });
    r.tick();
    assert!(!r.fw.armed());
    assert!(r.out.iter().any(|m| matches!(m, Msg::Fault { code: host::fault::ESTOP, .. })));
}

#[test]
fn contacts_load_spike_and_missing_servo() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    r.bus.servo_mut(4).alive = false; // id 5
    r.bus.set_present(8, 512, feetech::encode_signed(950, 10));
    let mut fsr = [0u16; N_FSR];
    fsr[1] = 2000;
    for _ in 0..12 {
        let h = r.host_us();
        r.send(Msg::Ping { host_us: h });
        let inp = Inputs { now_us: r.now, fsr_raw: fsr, estop: false, supply_mv: 6000, current_ma: 0 };
        r.tick_with(inp);
    }
    assert_eq!(r.fw.contacts(), [false, true, false, false, false]);
    let f = r.fw.flags();
    assert!(f & flag::CONTACT != 0);
    assert!(f & flag::LOAD_SPIKE != 0);
    assert!(f & flag::NO_REPLY != 0);
    assert!(r.out.iter().any(|m| matches!(m, Msg::Fault { code: host::fault::NO_REPLY, servo: 5 })));
}

#[test]
fn hello_ping_replies_and_telemetry_rate() {
    let mut r = Rig::new();
    r.send(Msg::Hello { fw_version: 0, n_servos: 0 });
    r.send(Msg::Ping { host_us: 1234 });
    let before = r.out.len();
    for _ in 0..10 {
        r.tick();
    }
    let new = &r.out[before..];
    assert!(new.iter().any(|m| matches!(m, Msg::Hello { fw_version: FW_VERSION, n_servos: 18 })));
    assert!(new.iter().any(|m| matches!(m, Msg::Ping { host_us: 1234 })));
    // telemetry_every = 5 -> 2 STATE frames in 10 ticks.
    assert_eq!(new.iter().filter(|m| matches!(m, Msg::State { .. })).count(), 2);
}

#[test]
fn clock_offset_takes_min_latency() {
    let mut r = Rig::new();
    let h = r.host_us();
    r.now += 4000;
    r.send(Msg::Ping { host_us: h }); // 4 ms latency
    assert_eq!(r.fw.clock_offset_us(), Some((HOST_OFFSET + 4000) as u32));
    let h = r.host_us();
    r.now += 500;
    r.send(Msg::Ping { host_us: h }); // 0.5 ms latency
    assert_eq!(r.fw.clock_offset_us(), Some((HOST_OFFSET + 500) as u32));
    let h = r.host_us();
    r.now += 9000;
    r.send(Msg::Ping { host_us: h });
    assert_eq!(r.fw.clock_offset_us(), Some((HOST_OFFSET + 500) as u32));
}

#[test]
fn isense_scale() {
    // R2 board: 0.1 V/A into a 12-bit 3.3 V ADC: 124 counts above the offset = 1.0 A.
    assert_eq!(isense_ma(40 + 124, 40, 100), 999);
    assert_eq!(isense_ma(30, 40, 100), 0);
    assert_eq!(isense_ma(4095, 0, 100), 33000);
    // R1 scale kept as a parameter.
    assert_eq!(isense_ma(4095, 0, 200), 16500);
    assert_eq!(Config::default().isense_mv_per_a, 100);
}

#[test]
fn current_limiter_peak_then_cap() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    let cap = Config::default().torque_cap[0];
    let tick_at = |r: &mut Rig, ma: u16| {
        let h = r.host_us();
        r.send(Msg::Ping { host_us: h });
        let inp = Inputs { now_us: r.now, fsr_raw: [0; N_FSR], estop: false, supply_mv: 6000, current_ma: ma };
        r.tick_with(inp);
    };
    // 17 A is above the 16 A cap but inside the 18 A peak: allowed for 1 s.
    for _ in 0..450 {
        tick_at(&mut r, 17000);
    }
    assert_eq!(r.fw.torque_limits()[0], cap);
    assert!(r.fw.flags() & flag::CURRENT_LIMIT == 0);
    // Past 1 s the 16 A cap applies. Current follows the torque limits (18 A at full scale):
    // the limiter settles near 16/18, fault once, flag set while limiting.
    let mut low = 1.0f32;
    for _ in 0..60 {
        let ma = (18000.0 * r.fw.torque_limits()[0] as f32 / cap as f32) as u16;
        tick_at(&mut r, ma);
        low = low.min(r.fw.current_limit().0);
    }
    let (scale, ma) = r.fw.current_limit();
    assert!(ma <= 18000);
    assert!(low < 0.9 && low > 0.8, "lowest scale {low}");
    assert!(scale <= 0.92, "scale {scale}");
    assert!(r.fw.torque_limits()[0] < cap);
    assert_eq!(r.bus.servo(0).torque_limit(), r.fw.torque_limits()[0]);
    assert!(r.fw.flags() & flag::CURRENT_LIMIT != 0);
    assert_eq!(r.out.iter().filter(|m| matches!(m, Msg::Fault { code: host::fault::OVERCURRENT, .. })).count(), 1);
    // Back under the cap: recovers within a few ticks.
    for _ in 0..20 {
        tick_at(&mut r, 8000);
    }
    assert_eq!(r.fw.torque_limits()[0], cap);
    assert!(r.fw.flags() & flag::CURRENT_LIMIT == 0);
    // 27 A at once is above the 18 A peak: scaled at the first tick.
    tick_at(&mut r, 27000);
    let (scale, _) = r.fw.current_limit();
    assert!(scale <= 18.0 / 27.0 + 1.0 / 64.0 && scale > 0.5, "scale {scale}");
}

#[test]
fn catch_fires_on_contact_and_softens_wrist() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(20);
    // Catch 400 ms ahead (outside the 80 ms contact window), wrist at 25 % for 150 ms.
    let fire_host = r.host_us() + 400_000;
    let h = r.host_us();
    r.send(Msg::Catch { host_us: h, fire_at_host_us: fire_host, speed_q8: 255, strength_q8: 255, wrist_q8: 64, soft_10ms: 15 });
    let mut fsr = [0u16; N_FSR];
    fsr[2] = 2000;
    let tick_fsr = |r: &mut Rig, fsr: [u16; N_FSR]| {
        let h = r.host_us();
        r.send(Msg::Ping { host_us: h });
        let inp = Inputs { now_us: r.now, fsr_raw: fsr, estop: false, supply_mv: 6000, current_ma: 0 };
        r.tick_with(inp);
    };
    // A contact before the window opens does not fire.
    for _ in 0..10 {
        tick_fsr(&mut r, fsr);
    }
    assert_eq!(r.fw.mode(), GraspMode::Preshape);
    for _ in 0..155 {
        tick_fsr(&mut r, [0; N_FSR]);
    }
    assert_eq!(r.fw.mode(), GraspMode::Preshape);
    // Inside the window (about 70 ms to go): contact on the middle pad fires on the next tick.
    tick_fsr(&mut r, fsr);
    tick_fsr(&mut r, fsr);
    assert_eq!(r.fw.mode(), GraspMode::Close);
    assert!(r.fw.flags() & flag::FIRED_BY_CONTACT != 0);
    // A late refinement of the same catch (fire time 12 ms later) does not reopen the hand.
    let h = r.host_us();
    r.send(Msg::Catch { host_us: h, fire_at_host_us: fire_host + 12_000, speed_q8: 255, strength_q8: 255, wrist_q8: 64, soft_10ms: 15 });
    tick_fsr(&mut r, [0; N_FSR]);
    assert_eq!(r.fw.mode(), GraspMode::Close);
    assert!(r.fw.flags() & flag::FIRED_BY_CONTACT != 0);
    let cap = Config::default().torque_cap[16];
    assert_eq!(r.fw.torque_limits()[16], ((64.0 / 255.0) * cap as f32 + 0.5) as u16);
    assert_eq!(r.bus.servo(17).torque_limit(), r.fw.torque_limits()[17]);
    // After 150 ms the wrist is back at its cap; the hand keeps the grip strength.
    for _ in 0..80 {
        tick_fsr(&mut r, [0; N_FSR]);
    }
    assert_eq!(r.fw.torque_limits()[16], cap);
    assert_eq!(r.fw.torque_limits()[1], Config::default().torque_cap[1]);
    // A flexor load above the trigger fires a pending catch too.
    let fire_host = r.host_us() + 60_000;
    let h = r.host_us();
    r.send(Msg::Catch { host_us: h, fire_at_host_us: fire_host, speed_q8: 255, strength_q8: 255, wrist_q8: 255, soft_10ms: 0 });
    tick_fsr(&mut r, [0; N_FSR]);
    assert_eq!(r.fw.mode(), GraspMode::Preshape);
    assert!(r.fw.flags() & flag::FIRED_BY_CONTACT == 0);
    r.bus.set_present(5, 2048, feetech::encode_signed(400, 10)); // middle_mcp, STS
    for _ in 0..4 {
        tick_fsr(&mut r, [0; N_FSR]);
    }
    assert_eq!(r.fw.mode(), GraspMode::Close);
}

/// One tick after a ping (keeps the watchdog quiet).
fn tick_ping(r: &mut Rig) {
    let h = r.host_us();
    r.send(Msg::Ping { host_us: h });
    r.tick();
}

#[test]
fn tendon_peak_2_s_then_hold_cap() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    let i = 1; // index_mcp, id 2
    assert_eq!(r.fw.torque_limits()[i], FLEXOR_TORQUE_CAP);
    // 86 N on the tendon (400 per mille of stall), above the 55 N hold cap.
    r.bus.set_present(2, 2048, feetech::encode_signed(400, 10));
    let mut limited_at = None;
    for k in 0..1100 {
        tick_ping(&mut r);
        if limited_at.is_none() && r.fw.hold_limited()[i] {
            limited_at = Some(k);
        }
    }
    // 2 s = 1000 ticks of the budget, plus the tick that reads the load.
    let k = limited_at.expect("clamped to the hold cap");
    assert!((999..=1002).contains(&k), "clamped after {k} ticks");
    assert_eq!(r.fw.torque_limits()[i], FLEXOR_HOLD_CAP);
    assert_eq!(r.bus.servo(i).torque_limit(), FLEXOR_HOLD_CAP);
    assert!(r.fw.flags() & flag::THERMAL != 0);
    // Other flexors keep their peak cap.
    assert_eq!(r.fw.torque_limits()[2], FLEXOR_TORQUE_CAP);
    let th = r.fw.thermal_msg();
    match th {
        Msg::Thermal { hold_mask, flags, .. } => {
            assert_eq!(hold_mask, 1 << i);
            assert!(flags & host::tflag::HOLD_LIMIT != 0);
        }
        _ => unreachable!(),
    }
    // Squeezing at the hold cap (240 per mille, above 90 % of 255) keeps the clamp.
    r.bus.set_present(2, 2048, feetech::encode_signed(240, 10));
    for _ in 0..1500 {
        tick_ping(&mut r);
    }
    assert!(r.fw.hold_limited()[i]);
    // Eased grasp: the budget recovers at the rate it was spent, 2 s, then the peak cap is
    // back.
    r.bus.set_present(2, 2048, feetech::encode_signed(100, 10));
    for _ in 0..990 {
        tick_ping(&mut r);
    }
    assert!(r.fw.hold_limited()[i]);
    for _ in 0..20 {
        tick_ping(&mut r);
    }
    assert!(!r.fw.hold_limited()[i]);
    assert_eq!(r.fw.torque_limits()[i], FLEXOR_TORQUE_CAP);
    assert_eq!(r.bus.servo(i).torque_limit(), FLEXOR_TORQUE_CAP);
    // A limit-change tick with one servo keeps every bus under 2 ms and still reads.
    assert!(r.fw.bus_time_us().iter().all(|&u| u <= BUS_BUDGET_US));
}

#[test]
fn thermal_derate_and_cutoff() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    let i = 2; // index_pip, id 3
    let cap = FLEXOR_TORQUE_CAP as u32;
    for (t, want) in [(55u8, cap), (58, (cap * 700 + 500) / 1000), (60, FLEXOR_HOLD_CAP as u32), (62, (cap * 400 + 500) / 1000), (65, FLEXOR_HOLD_CAP as u32 / 2), (69, FLEXOR_HOLD_CAP as u32 / 2)] {
        r.bus.set_temperature(3, t);
        r.run_ms(6);
        assert_eq!(r.fw.torque_limits()[i] as u32, want, "{t} C");
        assert_eq!(r.bus.servo(i).torque_limit() as u32, want, "{t} C register");
    }
    assert!(r.fw.flags() & flag::THERMAL != 0);
    // An SC09 derates on the same curve (60 C: half of 814).
    r.bus.set_temperature(1, 60);
    r.run_ms(6);
    assert_eq!(r.fw.torque_limits()[0], 407);
    // 70 C: torque off for that servo only, FAULT overheat once.
    r.bus.set_temperature(3, 71);
    r.run_ms(10);
    assert!(!r.bus.servo(i).torque_on());
    assert!(r.bus.servo(1).torque_on() && r.bus.servo(3).torque_on());
    assert_eq!(r.fw.torque_limits()[i], 0);
    assert_eq!(r.fw.derate_pm()[i], 0);
    assert_eq!(r.out.iter().filter(|m| matches!(m, Msg::Fault { code: host::fault::OVERHEAT, servo: 3 })).count(), 1);
    match r.fw.thermal_msg() {
        Msg::Thermal { temp_c, derate_q8, flags, .. } => {
            assert_eq!(temp_c[i], 71);
            assert_eq!(derate_q8[i], 0);
            assert_eq!(derate_q8[0], 128);
            assert_eq!(derate_q8[4], 255);
            assert!(flags & host::tflag::THERMAL_OFF != 0 && flags & host::tflag::DERATING != 0);
        }
        _ => unreachable!(),
    }
    // Re-arm while still hot (66 C): stays off.
    r.bus.set_temperature(3, 66);
    r.run_ms(4);
    r.send(Msg::Arm { enable: false });
    r.run_ms(4);
    r.send(Msg::Arm { enable: true });
    r.run_ms(6);
    assert!(r.fw.armed());
    assert!(!r.bus.servo(i).torque_on());
    assert!(r.bus.servo(1).torque_on());
    // Cooled under 65 C: the next arm brings it back.
    r.bus.set_temperature(3, 50);
    r.run_ms(4);
    r.send(Msg::Arm { enable: false });
    r.run_ms(4);
    r.send(Msg::Arm { enable: true });
    r.run_ms(6);
    assert!(r.bus.servo(i).torque_on());
    assert_eq!(r.fw.torque_limits()[i], FLEXOR_TORQUE_CAP);
}

#[test]
fn fan_duty_stall_and_thermal_frame() {
    let mut r = Rig::new();
    r.send(Msg::Arm { enable: true });
    // No temperature read yet: fans at 100 %.
    assert_eq!(r.fw.fan_duty_pct(), 100);
    r.run_ms(10);
    assert_eq!(r.fw.fan_duty_pct(), 30);
    r.bus.set_temperature(17, 50); // wrist_flex
    r.run_ms(6);
    assert_eq!(r.fw.fan_duty_pct(), 76);
    // Fan 2 reads 0 rpm at 76 %: stall after 2 s, FAULT fan 2 once, flag FAN_STALL.
    let before = r.out.len();
    for k in 0..1100 {
        if k % 250 == 0 {
            r.fw.set_fan_rpm([3900, 0]);
        }
        tick_ping(&mut r);
    }
    assert_eq!(r.fw.fans_stalled(), [false, true]);
    assert!(r.fw.flags() & flag::FAN_STALL != 0);
    let faults: Vec<_> = r.out[before..].iter().filter(|m| matches!(m, Msg::Fault { code: host::fault::FAN, .. })).collect();
    assert_eq!(faults, vec![&Msg::Fault { code: host::fault::FAN, servo: 2 }]);
    // THERMAL frames at 10 Hz: 1,100 ticks = 22 frames, the last with the fan state.
    let th: Vec<_> = r.out[before..].iter().filter(|m| matches!(m, Msg::Thermal { .. })).collect();
    assert_eq!(th.len(), 22);
    match th.last().unwrap() {
        Msg::Thermal { temp_c, fan_rpm, fan_duty, flags, .. } => {
            assert_eq!(temp_c[16], 50);
            assert_eq!(temp_c[0], 25);
            assert_eq!(*fan_rpm, [3900, 0]);
            assert_eq!(*fan_duty, 76);
            assert!(flags & host::tflag::FAN2_STALL != 0 && flags & host::tflag::FAN_RPM_VALID != 0);
            assert!(flags & host::tflag::FAN1_STALL == 0);
        }
        _ => unreachable!(),
    }
    // The fan spins again: cleared.
    r.fw.set_fan_rpm([3900, 3800]);
    tick_ping(&mut r);
    assert_eq!(r.fw.fans_stalled(), [false, false]);
    assert!(r.fw.flags() & flag::FAN_STALL == 0);
}

#[test]
fn close_speed_guidance() {
    let cfg = Config::default();
    // Default poses: MCP 20 to 75 deg = 55 deg in 0.1 s at speed 1.0, so 270 deg/s allows 0.49.
    let s = max_close_speed(&cfg.preshape, &cfg.close);
    assert!((s - 270.0 / 550.0).abs() < 1e-4, "{s}");
    // SPEC 4S catch: preshape early, close the last 35 deg.
    let mut pre = cfg.preshape;
    for f in 0..4 {
        pre[joint::finger(f, 1)] = cfg.close[joint::finger(f, 1)] - deg(35.0);
    }
    pre[joint::THUMB_MCP] = cfg.close[joint::THUMB_MCP] - deg(20.0);
    let s = max_close_speed(&pre, &cfg.close);
    assert!((s - 270.0 / 350.0).abs() < 1e-4, "{s}");
    assert_eq!(max_close_speed(&cfg.close, &cfg.close), 1.0);
}

#[test]
fn pip_goal_takes_up_measured_mcp_lag() {
    let mut r = Rig::new();
    for s in r.bus.servos_mut() {
        s.follow_goal = false;
    }
    r.send(Msg::Arm { enable: true });
    r.run_ms(10);
    let cfg = Config::default();
    let mut q = [0i16; N_JOINTS];
    q[joint::finger(0, 1)] = 700; // MCP 40 deg
    q[joint::finger(0, 2)] = 520; // PIP 30 deg
    let mask = (1 << joint::finger(0, 1)) | (1 << joint::finger(0, 2));
    let h = r.host_us();
    r.send(Msg::Joints { host_us: h, mask, q_mrad: q });
    r.run_ms(6);
    // The MCP servo still reads 0: the PIP goal carries the PIP term only.
    let t = r.fw.joint_targets();
    let mut pip_only = t;
    pip_only[joint::finger(0, 1)] = 0.0;
    let want = mapping::spool_to_counts(&cfg, 2, mapping::joint_to_spool(&cfg, &pip_only)[2]);
    assert!((r.bus.servo(2).goal() as i32 - want as i32).abs() <= 1);
    // MCP at its target: the PIP goal is the plain coupled map again.
    let full = mapping::joint_to_spool(&cfg, &t);
    r.bus.set_present(2, mapping::spool_to_counts(&cfg, 1, full[1]), 0);
    r.run_ms(6);
    let want = mapping::spool_to_counts(&cfg, 2, full[2]);
    assert!((r.bus.servo(2).goal() as i32 - want as i32).abs() <= 1);
}
