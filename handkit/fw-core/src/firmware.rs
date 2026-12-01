//! The control loop: host commands in, one cycle on each of the three servo buses per 500 Hz
//! tick (the buses run side by side), telemetry out.
//! Behaviour is specified in `docs/handkit/firmware/protocol.md` (sections 5 to 8).

use crate::feetech::{self, BROADCAST, Series};
use crate::host::{self, Msg, fault, flag, tflag};
use crate::thermal::{self, FanMonitor};
use crate::{Config, FW_VERSION, GraspMode, Inputs, N_BUSES, N_FSR, N_JOINTS, N_SERVOS, Port, bus, servo, transact_blocking};
use crate::mapping;

/// Control period, microseconds (500 Hz).
pub const TICK_US: u32 = 2000;
/// Most servos read in one tick on one bus (the largest bus, 8 servos).
pub const MAX_READ_GROUP: usize = bus::MAX_SERVOS;
/// Planned wire time allowed per bus and tick, microseconds: a bus whose writes leave no room
/// for its reads under this skips its reads on that tick (100 us of the 2 ms kept for the
/// loop itself).
pub const BUS_BUDGET_US: u32 = 1_900;
/// Fixed servo return delay plus bus turnaround assumed per reply, microseconds.
pub const REPLY_TURNAROUND_US: u32 = 20;
/// Feedback block read per servo (R3): present position 56, speed 58, load 60, voltage 62,
/// temperature 63 (8 bytes from 56, the same addresses on both series).
pub const FEEDBACK_ADDR: u8 = 56;
pub const FEEDBACK_LEN: u8 = 8;
/// Fan tach readings are expected every this many microseconds (the board counts tach edges
/// over 500 ms windows).
pub const FAN_RPM_PERIOD_US: u32 = 500_000;
/// Reply slack added to the pure wire time of an expected reply, microseconds.
pub const REPLY_MARGIN_US: u32 = 200;
/// Bus baud rate.
pub const BAUD: u32 = 1_000_000;
/// Closure rate per unit speed: rate = speed * CLOSE_RATE_PER_S per second.
pub const CLOSE_RATE_PER_S: f32 = 10.0;
/// Times the torque-off broadcast is sent on an e-stop (robot-protocol.md section 5).
pub const ESTOP_REPEAT: usize = 3;

const TX_QUEUE: usize = 1024;
const JOB_TX: usize = 64;
const MAX_JOBS: usize = 16;
const RX_MAX: usize = MAX_READ_GROUP * (feetech::OVERHEAD + FEEDBACK_LEN as usize) + 8;

#[derive(Clone, Copy, Debug)]
enum JobKind {
    /// No reply expected (broadcast, SYNC_WRITE).
    Send,
    /// Feedback of the servos whose index bit is set in `mask` (one READ or one SYNC_READ).
    Feedback { mask: u32 },
}

#[derive(Clone, Copy)]
struct Job {
    tx: [u8; JOB_TX],
    len: usize,
    expect: usize,
    timeout_us: u32,
    kind: JobKind,
}

/// Transactions queued on one bus for the current tick, run in order.
#[derive(Clone, Copy)]
struct Jobs {
    j: [Job; MAX_JOBS],
    n: usize,
}

impl Jobs {
    const fn new() -> Self {
        Self { j: [Job { tx: [0; JOB_TX], len: 0, expect: 0, timeout_us: 0, kind: JobKind::Send }; MAX_JOBS], n: 0 }
    }
    fn push(&mut self, tx: &[u8], expect: usize, timeout_us: u32, kind: JobKind) {
        if self.n == MAX_JOBS || tx.len() > JOB_TX {
            return;
        }
        let j = &mut self.j[self.n];
        j.tx[..tx.len()].copy_from_slice(tx);
        j.len = tx.len();
        j.expect = expect;
        j.timeout_us = timeout_us;
        j.kind = kind;
        self.n += 1;
    }
    fn truncate(&mut self, n: usize) {
        self.n = self.n.min(n);
    }
    /// Wire time of the queued transactions at 1 Mbps, replies included, microseconds.
    fn wire_us(&self) -> u32 {
        let mut t = 0;
        for j in &self.j[..self.n] {
            t += feetech::wire_us(j.len, BAUD) + feetech::wire_us(j.expect, BAUD);
            if let JobKind::Feedback { mask, .. } = j.kind {
                t += mask.count_ones() * REPLY_TURNAROUND_US;
            }
        }
        t
    }
}

/// Byte FIFO of outgoing host frames.
struct TxQueue {
    buf: [u8; TX_QUEUE],
    head: usize,
    len: usize,
}

impl TxQueue {
    const fn new() -> Self {
        Self { buf: [0; TX_QUEUE], head: 0, len: 0 }
    }
    fn push(&mut self, bytes: &[u8]) -> bool {
        if TX_QUEUE - self.len < bytes.len() {
            return false;
        }
        for &b in bytes {
            let i = (self.head + self.len) % TX_QUEUE;
            self.buf[i] = b;
            self.len += 1;
        }
        true
    }
    fn pop_into(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.len);
        for o in out.iter_mut().take(n) {
            *o = self.buf[self.head];
            self.head = (self.head + 1) % TX_QUEUE;
        }
        self.len -= n;
        n
    }
}

/// Wrap-aware "a earlier than b" on a u32 microsecond clock.
fn before(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

/// Host clock offset estimator: offset = fw_us - host_us (mod 2^32), the minimum over the
/// current and the previous window, i.e. the frame with the least latency wins and clock
/// drift is forgotten after two windows.
#[derive(Clone, Copy, Debug)]
struct ClockSync {
    cur: Option<u32>,
    prev: Option<u32>,
    window_start: u64,
}

impl ClockSync {
    fn observe(&mut self, now: u64, host_us: u32, window_us: u32) {
        if now.saturating_sub(self.window_start) >= window_us as u64 {
            self.prev = self.cur;
            self.cur = None;
            self.window_start = now;
        }
        let cand = (now as u32).wrapping_sub(host_us);
        self.cur = Some(match self.cur {
            Some(c) if before(c, cand) => c,
            _ => cand,
        });
    }
    fn offset(&self) -> Option<u32> {
        match (self.cur, self.prev) {
            (Some(a), Some(b)) => Some(if before(a, b) { a } else { b }),
            (a, b) => a.or(b),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingCatch {
    fire_at_host_us: u32,
    speed: f32,
    strength: f32,
    wrist: f32,
    soft_us: u32,
}

/// All firmware state, inline, no allocation.
pub struct Firmware {
    cfg: Config,
    deframer: host::Deframer,
    tx: TxQueue,
    tx_seq: u16,
    /// Frames dropped because the outgoing queue was full.
    pub tx_dropped: u32,

    mode: GraspMode,
    /// Torque is on (as far as the firmware commanded).
    armed: bool,
    arm_pending: bool,
    disarm_pending: bool,
    estop_latched: bool,
    estop_pending: bool,
    estop_input: bool,

    targets: [f32; N_JOINTS],
    clamped: bool,
    ramp_from: [f32; N_JOINTS],
    t_mode: u64,
    speed: f32,
    strength: f32,
    /// Grip torque (strength * cap) is active: set by Close, kept by the following Hold.
    grip: bool,
    catch: Option<PendingCatch>,
    /// Host fire time of the Catch that fired last (cleared when the grip ends).
    fired_catch_host_us: Option<u32>,
    clock: ClockSync,

    last_frame_us: Option<u64>,
    wd_since: Option<u64>,
    wd_relaxed: bool,
    first_tick: bool,
    tick_n: u64,
    now_us: u64,

    spool_meas: [f32; N_SERVOS],
    seen: [bool; N_SERVOS],
    load: [i16; N_SERVOS],
    misses: [u8; N_SERVOS],
    no_reply: [bool; N_SERVOS],
    last_err: [u8; N_SERVOS],
    torque_written: [Option<u16>; N_SERVOS],
    present: [bool; N_SERVOS],

    fsr: [u16; N_FSR],
    contacts: [bool; N_FSR],
    load_spike: bool,
    /// Catch soft wrist: torque fraction and the firmware time the window ends.
    wrist_soft: f32,
    soft_until: u64,
    fired_by_contact: bool,
    supply_low: bool,
    estop_event: bool,

    jobs: [Jobs; N_BUSES],
    /// Planned wire time on each bus in the last tick, microseconds.
    bus_us: [u32; N_BUSES],
    /// Supply current limiter: torque-limit scale, time spent above the continuous cap,
    /// limiting now, last measured current.
    current_scale: f32,
    over_us: u32,
    current_limiting: bool,
    current_ma: u16,
    last_tick_us: Option<u64>,

    /// Round-robin cursor of the single READs on each bus.
    rr: [usize; N_BUSES],
    /// Present temperature per servo, C (0 = not read yet).
    temp: [u8; N_SERVOS],
    /// Thermal cap multiplier per servo, per mille.
    derate_pm: [u16; N_SERVOS],
    /// Time spent above the hold cap (the 2 s peak budget), per servo, microseconds.
    over_hold_us: [u32; N_SERVOS],
    /// Torque limit clamped to the hold cap (peak budget spent).
    hold_limited: [bool; N_SERVOS],
    /// Cut at the temperature cutoff: torque off for that servo until re-armed cool.
    therm_off: [bool; N_SERVOS],
    /// A per-servo torque-off write is due.
    off_pending: [bool; N_SERVOS],
    /// Last fan tach readings (rpm) from the board, `None` before the first.
    fan_rpm: Option<[u16; 2]>,
    fan_duty: u8,
    fans: FanMonitor,
}

impl Firmware {
    pub fn new(cfg: Config) -> Self {
        let mut targets = [0.0; N_JOINTS];
        mapping::clamp_joints(&mut targets);
        mapping::derive_dips(&mut targets);
        Self {
            cfg,
            deframer: host::Deframer::new(),
            tx: TxQueue::new(),
            tx_seq: 0,
            tx_dropped: 0,
            mode: GraspMode::Relaxed,
            armed: false,
            arm_pending: false,
            disarm_pending: false,
            estop_latched: false,
            estop_pending: false,
            estop_input: false,
            targets,
            clamped: false,
            ramp_from: targets,
            t_mode: 0,
            speed: 1.0,
            strength: 1.0,
            grip: false,
            catch: None,
            fired_catch_host_us: None,
            clock: ClockSync { cur: None, prev: None, window_start: 0 },
            last_frame_us: None,
            wd_since: None,
            wd_relaxed: false,
            first_tick: true,
            tick_n: 0,
            now_us: 0,
            spool_meas: [0.0; N_SERVOS],
            seen: [false; N_SERVOS],
            load: [0; N_SERVOS],
            misses: [0; N_SERVOS],
            no_reply: [false; N_SERVOS],
            last_err: [0; N_SERVOS],
            torque_written: [None; N_SERVOS],
            present: [false; N_SERVOS],
            fsr: [0; N_FSR],
            contacts: [false; N_FSR],
            load_spike: false,
            wrist_soft: 1.0,
            soft_until: 0,
            fired_by_contact: false,
            supply_low: false,
            estop_event: false,
            jobs: [Jobs::new(); N_BUSES],
            bus_us: [0; N_BUSES],
            current_scale: 1.0,
            over_us: 0,
            current_limiting: false,
            current_ma: 0,
            last_tick_us: None,
            rr: [0; N_BUSES],
            temp: [0; N_SERVOS],
            derate_pm: [1000; N_SERVOS],
            over_hold_us: [0; N_SERVOS],
            hold_limited: [false; N_SERVOS],
            therm_off: [false; N_SERVOS],
            off_pending: [false; N_SERVOS],
            fan_rpm: None,
            fan_duty: 100,
            fans: FanMonitor::new(),
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    // ------------------------------------------------------------------ bus helpers

    fn reply_timeout(expect: usize) -> u32 {
        feetech::wire_us(expect, BAUD) + REPLY_MARGIN_US
    }

    /// Unicast instruction with a status reply on one port, run to completion (init only).
    fn ask(port: &mut dyn Port, tx: &[u8], rx: &mut [u8], reply_params: usize) -> usize {
        let expect = feetech::OVERHEAD + reply_params;
        transact_blocking(port, tx, rx, expect, Self::reply_timeout(expect))
    }

    fn queue_send(&mut self, b: usize, tx: &[u8]) {
        self.jobs[b].push(tx, 0, 0, JobKind::Send);
    }

    /// Torque enable is address 40 on both series, one byte, so one broadcast per bus.
    fn queue_torque_enable(&mut self, on: bool) {
        let mut p = [0u8; 16];
        let n = feetech::encode_write(BROADCAST, feetech::sts::TORQUE_ENABLE, &[on as u8], &mut p);
        for b in 0..N_BUSES {
            self.queue_send(b, &p[..n]);
        }
    }

    /// Contact test on the last sensor values (FSR of the previous tick, latest loads).
    /// The wrist load test is armed only on a wrist axis that has reached its goal (within
    /// `WRIST_SETTLED_RAD`): a wrist still moving to the catch pose loads its servo near the
    /// limit by itself and would fire the closure early.
    fn seen_contact(&self) -> bool {
        let spool = mapping::joint_to_spool(&self.cfg, &self.targets);
        let wl: [u16; 2] = core::array::from_fn(|k| {
            let i = servo::WRIST_FLEX + k;
            if (spool[i] - self.spool_meas[i]).abs() <= crate::WRIST_SETTLED_RAD {
                self.desired_torque(i)
            } else {
                u16::MAX
            }
        });
        crate::contact_trigger(&self.cfg, &self.fsr, &self.load, wl)
    }

    /// The cap of servo `i` now: its configured cap, clamped to its hold cap once the 2 s peak
    /// budget is spent, times the thermal multiplier; 0 when cut at the temperature cutoff.
    fn effective_cap(&self, i: usize) -> u16 {
        if self.therm_off[i] {
            return 0;
        }
        let mut cap = self.cfg.torque_cap[i].min(1000) as u32;
        if self.hold_limited[i] && self.cfg.hold_cap[i] > 0 {
            cap = cap.min(self.cfg.hold_cap[i] as u32);
        }
        ((cap * self.derate_pm[i].min(1000) as u32 + 500) / 1000) as u16
    }

    fn desired_torque(&self, i: usize) -> u16 {
        let cap = self.effective_cap(i);
        let wrist = i >= servo::WRIST_FLEX;
        let base = if wrist {
            // Grasp strength scales the hand only; the catch's soft window scales the wrist.
            if self.grip && self.now_us < self.soft_until { self.wrist_soft * cap as f32 } else { cap as f32 }
        } else if self.grip {
            self.strength * cap as f32
        } else {
            cap as f32
        };
        ((base * self.current_scale + 0.5) as u16).min(cap)
    }

    /// Queues a torque-limit SYNC_WRITE on every bus with a servo whose desired value changed
    /// (one per series on the bus; SCS: address 16 big-endian, STS: address 48 little-endian).
    /// Returns, per bus, whether something was queued.
    fn queue_torque_limits(&mut self) -> [bool; N_BUSES] {
        let mut wrote = [false; N_BUSES];
        for (b, members) in bus::SERVOS.iter().enumerate() {
            for series in [Series::Scs, Series::Sts] {
                let mut data = [[0u8; 2]; N_SERVOS];
                let mut ids = [0u8; N_SERVOS];
                let mut n = 0;
                for &i in members.iter() {
                    if self.cfg.series[i] != series {
                        continue;
                    }
                    let want = self.desired_torque(i);
                    if self.torque_written[i] != Some(want) {
                        data[n] = feetech::put_u16(series, want);
                        ids[n] = servo::id(i);
                        self.torque_written[i] = Some(want);
                        n += 1;
                    }
                }
                if n == 0 {
                    continue;
                }
                let mut items: [(u8, &[u8]); N_SERVOS] = [(0, &[]); N_SERVOS];
                for k in 0..n {
                    items[k] = (ids[k], &data[k]);
                }
                let mut p = [0u8; 8 + 3 * N_SERVOS];
                let len = feetech::encode_sync_write(feetech::torque_limit_addr(series), 2, &items[..n], &mut p);
                self.queue_send(b, &p[..len]);
                wrote[b] = true;
            }
        }
        wrote
    }

    /// Queues the goal-position SYNC_WRITE of each bus (address 42 on both series).
    fn queue_goals(&mut self) {
        let mut spool = mapping::joint_to_spool(&self.cfg, &self.targets);
        // The PIP (thumb IP) loop also wraps the MCP pulley: take up the MCP's present lag on
        // its target too, so the PIP angle does not run ahead while the MCP is held back.
        if self.cfg.coupling_from_measured {
            let pairs = [
                (servo::finger(0, 1), servo::finger(0, 2)),
                (servo::finger(1, 1), servo::finger(1, 2)),
                (servo::finger(2, 1), servo::finger(2, 2)),
                (servo::finger(3, 1), servo::finger(3, 2)),
                (servo::THUMB_MCP, servo::THUMB_IP),
            ];
            for (m, p) in pairs {
                if self.seen[m] {
                    spool[p] += self.cfg.cross_coupling * (self.spool_meas[m] - spool[m]);
                }
            }
        }
        let mut data = [[0u8; 2]; N_SERVOS];
        for i in 0..N_SERVOS {
            let c = mapping::spool_to_counts(&self.cfg, i, spool[i]);
            data[i] = feetech::put_u16(self.cfg.series[i], c);
        }
        for (b, members) in bus::SERVOS.iter().enumerate() {
            let mut items: [(u8, &[u8]); N_SERVOS] = [(0, &[]); N_SERVOS];
            for (k, &i) in members.iter().enumerate() {
                items[k] = (servo::id(i), &data[i]);
            }
            let mut p = [0u8; 8 + 3 * N_SERVOS];
            let n = feetech::encode_sync_write(feetech::sts::GOAL_POSITION, 2, &items[..members.len()], &mut p);
            self.queue_send(b, &p[..n]);
        }
    }

    /// Queues a torque-enable 0 SYNC_WRITE (address 40, 1 byte, no reply) on each bus to the
    /// servos cut by the temperature cutoff since the last tick.
    fn queue_thermal_off(&mut self) {
        for (b, members) in bus::SERVOS.iter().enumerate() {
            let mut items: [(u8, &[u8]); N_SERVOS] = [(0, &[]); N_SERVOS];
            let mut n = 0;
            for &i in members.iter() {
                if self.off_pending[i] {
                    items[n] = (servo::id(i), &[0u8]);
                    n += 1;
                    self.off_pending[i] = false;
                }
            }
            if n > 0 {
                let mut p = [0u8; 8 + 2 * N_SERVOS];
                let len = feetech::encode_sync_write(feetech::sts::TORQUE_ENABLE, 1, &items[..n], &mut p);
                self.queue_send(b, &p[..len]);
            }
        }
    }

    /// Queues this tick's feedback reads on bus `b`: one SYNC_READ of every STS servo of the
    /// bus (`sync_read_sts`), then `read_group[b]` single READs round robin over its other
    /// servos (the SC09). When the bus's planned wire time would pass [`BUS_BUDGET_US`] (a
    /// tick that also writes torque limits), the reads are dropped for this tick and the round
    /// robin does not advance. Returns whether the reads were queued.
    fn queue_reads(&mut self, b: usize) -> bool {
        let per = feetech::OVERHEAD + FEEDBACK_LEN as usize;
        let n0 = self.jobs[b].n;
        let mut p = [0u8; 8 + MAX_READ_GROUP];
        let mut ids = [0u8; MAX_READ_GROUP];
        let mut mask = 0u32;
        let mut n_sts = 0;
        let mut singles = [0usize; MAX_READ_GROUP];
        let mut n_single = 0;
        for &i in bus::SERVOS[b].iter() {
            if self.cfg.sync_read_sts && self.cfg.series[i] == Series::Sts {
                ids[n_sts] = servo::id(i);
                n_sts += 1;
                mask |= 1 << i;
            } else {
                singles[n_single] = i;
                n_single += 1;
            }
        }
        if n_sts > 0 {
            let n = feetech::encode_sync_read(FEEDBACK_ADDR, FEEDBACK_LEN, &ids[..n_sts], &mut p);
            let expect = n_sts * per;
            self.jobs[b].push(&p[..n], expect, Self::reply_timeout(expect), JobKind::Feedback { mask });
        }
        let g = (self.cfg.read_group[b] as usize).min(n_single);
        let start = if n_single > 0 { self.rr[b] % n_single } else { 0 };
        for k in 0..g {
            let i = singles[(start + k) % n_single];
            let n = feetech::encode_read(servo::id(i), FEEDBACK_ADDR, FEEDBACK_LEN, &mut p);
            self.jobs[b].push(&p[..n], per, Self::reply_timeout(per), JobKind::Feedback { mask: 1 << i });
        }
        if self.jobs[b].wire_us() > BUS_BUDGET_US {
            self.jobs[b].truncate(n0);
            return false;
        }
        if n_single > 0 {
            self.rr[b] = (start + g) % n_single;
        }
        true
    }

    /// Runs the queued transactions of the three buses side by side: each bus starts its next
    /// transaction as soon as the previous one completed; returns when every bus is done.
    fn run_jobs(&mut self, ports: &mut [&mut dyn Port; N_BUSES]) {
        for b in 0..N_BUSES {
            self.bus_us[b] = self.jobs[b].wire_us();
        }
        let mut next = [0usize; N_BUSES];
        let mut busy = [false; N_BUSES];
        let mut rx = [[0u8; RX_MAX]; N_BUSES];
        loop {
            let mut pending = false;
            for b in 0..N_BUSES {
                if !busy[b] {
                    if next[b] >= self.jobs[b].n {
                        continue;
                    }
                    let j = &self.jobs[b].j[next[b]];
                    ports[b].start(&j.tx[..j.len], j.expect, j.timeout_us);
                    busy[b] = true;
                }
                pending = true;
                if let Some(n) = ports[b].poll(&mut rx[b]) {
                    busy[b] = false;
                    let kind = self.jobs[b].j[next[b]].kind;
                    next[b] += 1;
                    if let JobKind::Feedback { mask } = kind {
                        let got = rx[b];
                        self.apply_reply(mask, &got[..n.min(RX_MAX)]);
                    }
                }
            }
            if !pending {
                break;
            }
        }
        for b in 0..N_BUSES {
            self.jobs[b].n = 0;
        }
    }

    fn apply_feedback(&mut self, i: usize, err: u8, p: &[u8]) {
        let s = self.cfg.series[i];
        let pos = feetech::get_u16(s, [p[0], p[1]]);
        let pos = match s {
            // STS position carries a sign bit (multi-turn modes); position mode stays 0..4095.
            Series::Sts => feetech::decode_signed(pos, feetech::sts::POSITION_SIGN_BIT).max(0) as u16,
            Series::Scs => pos,
        };
        let load_raw = feetech::get_u16(s, [p[4], p[5]]);
        self.spool_meas[i] = mapping::counts_to_spool(&self.cfg, i, pos);
        self.load[i] = feetech::decode_signed(load_raw, feetech::sts::LOAD_SIGN_BIT);
        // p[6] is the present voltage (0.1 V), p[7] the present temperature (C).
        self.temp[i] = p[7];
        self.seen[i] = true;
        self.misses[i] = 0;
        self.no_reply[i] = false;
        let rising = err & !self.last_err[i];
        if rising & feetech::error::OVERLOAD != 0 {
            self.push_msg(&Msg::Fault { code: fault::OVERLOAD, servo: servo::id(i) });
        }
        if rising & feetech::error::OVERHEAT != 0 {
            self.push_msg(&Msg::Fault { code: fault::OVERHEAT, servo: servo::id(i) });
        }
        if rising & feetech::error::VOLTAGE != 0 {
            self.push_msg(&Msg::Fault { code: fault::VOLTAGE, servo: servo::id(i) });
        }
        self.last_err[i] = err;
    }

    /// Parses the status packets of a feedback read of the servos whose index bit is set in
    /// `mask`; a servo of the mask without a valid reply counts a miss.
    fn apply_reply(&mut self, mask: u32, rx: &[u8]) {
        let mut ok = 0u32;
        let mut at = 0;
        while at < rx.len() {
            match feetech::find_packet(&rx[at..]) {
                Some((p, end)) => {
                    let id = p.id as usize;
                    if (1..=N_SERVOS).contains(&id) && mask & (1 << (id - 1)) != 0 && p.params.len() == FEEDBACK_LEN as usize {
                        let mut c = [0u8; FEEDBACK_LEN as usize];
                        c.copy_from_slice(p.params);
                        self.apply_feedback(id - 1, p.code, &c);
                        ok |= 1 << (id - 1);
                    }
                    at += end;
                }
                None => break,
            }
        }
        for i in 0..N_SERVOS {
            if mask & (1 << i) != 0 && ok & (1 << i) == 0 {
                self.misses[i] = self.misses[i].saturating_add(1);
                if self.misses[i] >= self.cfg.miss_limit && !self.no_reply[i] {
                    self.no_reply[i] = true;
                    self.push_msg(&Msg::Fault { code: fault::NO_REPLY, servo: servo::id(i) });
                }
            }
        }
    }

    /// Tendon peak budget (rule C2), thermal derating and cutoff (rule D3), fan duty and fan
    /// stall, on the latest feedback (protocol.md section 6c).
    fn update_thermal(&mut self, now: u64, dt_us: u32) {
        let peak = self.cfg.peak_us.max(1);
        for i in 0..N_SERVOS {
            let h = self.cfg.hold_cap[i] as u32;
            if h == 0 {
                self.hold_limited[i] = false;
                self.over_hold_us[i] = 0;
            } else {
                let thr = if self.hold_limited[i] { h * self.cfg.hold_release_pm as u32 / 1000 } else { h };
                if self.load[i].unsigned_abs() as u32 > thr {
                    self.over_hold_us[i] = self.over_hold_us[i].saturating_add(dt_us).min(peak);
                } else {
                    self.over_hold_us[i] = self.over_hold_us[i].saturating_sub(dt_us);
                }
                if !self.hold_limited[i] && self.over_hold_us[i] >= peak {
                    self.hold_limited[i] = true;
                } else if self.hold_limited[i] && self.over_hold_us[i] == 0 {
                    self.hold_limited[i] = false;
                }
            }
            let t = self.temp[i];
            self.derate_pm[i] = thermal::derate_pm(&self.cfg, t);
            if t != 0 && t >= self.cfg.temp_cutoff_c && !self.therm_off[i] {
                self.therm_off[i] = true;
                self.off_pending[i] = true;
                self.push_msg(&Msg::Fault { code: fault::OVERHEAT, servo: servo::id(i) });
            }
        }
        let hottest = self.temp.iter().copied().max().unwrap_or(0);
        self.fan_duty = thermal::fan_duty_pct(&self.cfg, hottest);
        let rising = self.fans.update(&self.cfg, now, self.fan_duty, self.fan_rpm);
        for (k, r) in rising.iter().enumerate() {
            if *r {
                self.push_msg(&Msg::Fault { code: fault::FAN, servo: k as u8 + 1 });
            }
        }
    }

    /// Supply current limiter (electrical.md section 3): up to `current_peak_ma` for
    /// `current_peak_us`, then `current_cap_ma`. Above the allowed current the torque limits
    /// are scaled by allowed / measured at once (down to `current_min_scale`); below it the
    /// scale recovers by 2 % per tick. The scale is quantised to 1/64 so the torque-limit
    /// registers are only rewritten on a real change.
    fn update_current(&mut self, ma: u16, dt_us: u32) {
        self.current_ma = ma;
        if ma == 0 {
            return;
        }
        let (cap, peak) = (self.cfg.current_cap_ma, self.cfg.current_peak_ma.max(self.cfg.current_cap_ma));
        if ma > cap {
            self.over_us = self.over_us.saturating_add(dt_us).min(self.cfg.current_peak_us.saturating_add(dt_us));
        } else {
            self.over_us = self.over_us.saturating_sub(dt_us);
        }
        let allowed = if self.over_us <= self.cfg.current_peak_us { peak } else { cap };
        let mut scale = self.current_scale;
        if ma > allowed {
            scale = (scale * allowed as f32 / ma as f32).max(self.cfg.current_min_scale);
            if !self.current_limiting {
                self.push_msg(&Msg::Fault { code: fault::OVERCURRENT, servo: fault::ANY_SERVO });
            }
            self.current_limiting = true;
        } else if self.current_limiting {
            scale = (scale + 0.02).min(1.0);
            if scale >= 1.0 {
                self.current_limiting = false;
            }
        }
        self.current_scale = ((scale * 64.0) as i32 as f32 / 64.0).clamp(self.cfg.current_min_scale, 1.0);
        if !self.current_limiting {
            self.current_scale = 1.0;
        }
    }

    // ------------------------------------------------------------------ public API

    /// Pings every id on its bus, reads each present position, writes the torque caps, sets
    /// the goals to the present positions and enables torque (mode Hold). The watchdog starts
    /// at the first tick: without host frames the hand relaxes 0.6 s later.
    pub fn init(&mut self, ports: &mut [&mut dyn Port; N_BUSES]) {
        let mut b = [0u8; 16];
        let mut rx = [0u8; 16];
        for i in 0..N_SERVOS {
            let port = &mut *ports[bus::of(i)];
            let id = servo::id(i);
            let n = feetech::encode_ping(id, &mut b);
            let got = Self::ask(port, &b[..n], &mut rx, 0);
            self.present[i] = matches!(feetech::find_packet(&rx[..got]), Some((p, _)) if p.id == id);
            if !self.present[i] {
                continue;
            }
            let s = self.cfg.series[i];
            let pos_addr = feetech::sts::PRESENT_POSITION;
            let n = feetech::encode_read(id, pos_addr, 2, &mut b);
            let got = Self::ask(port, &b[..n], &mut rx, 2);
            if let Some((p, _)) = feetech::find_packet(&rx[..got]) {
                if p.id == id && p.params.len() == 2 {
                    let c = feetech::get_u16(s, [p.params[0], p.params[1]]);
                    self.spool_meas[i] = mapping::counts_to_spool(&self.cfg, i, c);
                    self.seen[i] = true;
                }
            }
            let want = self.cfg.torque_cap[i].min(1000);
            let n = feetech::encode_write(id, feetech::torque_limit_addr(s), &feetech::put_u16(s, want), &mut b);
            Self::ask(port, &b[..n], &mut rx, 0);
            self.torque_written[i] = Some(want);
        }
        self.targets = self.joint_estimate();
        self.clamped = mapping::clamp_joints(&mut self.targets);
        mapping::derive_dips(&mut self.targets);
        self.queue_goals();
        self.queue_torque_enable(true);
        self.run_jobs(ports);
        self.armed = true;
        self.grip = false;
        self.mode = GraspMode::Hold;
    }

    /// Ids that answered the ping in [`Firmware::init`].
    pub fn servos_present(&self) -> [bool; N_SERVOS] {
        self.present
    }

    /// Feeds bytes received from the host. `now_us` is the firmware time of reception.
    pub fn on_host_bytes(&mut self, bytes: &[u8], now_us: u64) {
        for &b in bytes {
            if let Some(m) = self.deframer.push(b) {
                self.handle(m, now_us);
            }
        }
        while let Some(m) = self.deframer.poll() {
            self.handle(m, now_us);
        }
    }

    fn active(&self) -> bool {
        self.armed && !self.estop_latched && self.wd_since.is_none()
    }

    fn set_mode(&mut self, m: GraspMode, now: u64) {
        self.mode = m;
        self.t_mode = now;
    }

    fn handle(&mut self, m: Msg, now: u64) {
        // Any valid frame feeds the watchdog; a frame during the watchdog hold resumes.
        self.last_frame_us = Some(now);
        if self.wd_since.is_some() && !self.wd_relaxed {
            self.wd_since = None;
        }
        match m {
            Msg::Joints { host_us, .. } | Msg::Grasp { host_us, .. } | Msg::Catch { host_us, .. } | Msg::Ping { host_us } => {
                self.clock.observe(now, host_us, self.cfg.clock_window_us);
            }
            _ => {}
        }
        match m {
            Msg::Hello { .. } => self.push_msg(&Msg::Hello { fw_version: FW_VERSION, n_servos: N_SERVOS as u8 }),
            Msg::Ping { host_us } => self.push_msg(&Msg::Ping { host_us }),
            Msg::Estop => self.estop_pending = true,
            Msg::Clear => {
                if !self.estop_input {
                    self.estop_latched = false;
                    if self.mode == GraspMode::Estop {
                        self.set_mode(GraspMode::Relaxed, now);
                    }
                }
            }
            Msg::Arm { enable } => {
                if enable {
                    if self.estop_latched || self.estop_input {
                        self.push_msg(&Msg::Fault { code: fault::ESTOP, servo: fault::ANY_SERVO });
                        return;
                    }
                    if !self.armed {
                        self.arm_pending = true;
                        // A servo cut at the temperature cutoff comes back only once it read
                        // under the quarter-cap point (65 C).
                        for i in 0..N_SERVOS {
                            if self.therm_off[i] && self.temp[i] < self.cfg.derate_low_c {
                                self.therm_off[i] = false;
                            }
                        }
                        self.targets = self.joint_estimate();
                        self.clamped = mapping::clamp_joints(&mut self.targets);
                        mapping::derive_dips(&mut self.targets);
                    }
                    self.wd_since = None;
                    self.wd_relaxed = false;
                    self.grip = false;
                    self.catch = None;
                    self.set_mode(GraspMode::Hold, now);
                } else {
                    self.relax(now);
                }
            }
            Msg::Poses { preshape_mrad, close_mrad } => {
                for j in 0..N_JOINTS {
                    self.cfg.preshape[j] = host::from_mrad(preshape_mrad[j]);
                    self.cfg.close[j] = host::from_mrad(close_mrad[j]);
                }
                mapping::clamp_joints(&mut self.cfg.preshape);
                mapping::clamp_joints(&mut self.cfg.close);
                mapping::derive_dips(&mut self.cfg.preshape);
                mapping::derive_dips(&mut self.cfg.close);
            }
            Msg::Joints { mask, q_mrad, .. } => {
                if !self.active() || !matches!(self.mode, GraspMode::Open | GraspMode::Preshape | GraspMode::Hold) {
                    return;
                }
                for j in 0..N_JOINTS {
                    if mask & (1 << j) != 0 {
                        self.targets[j] = host::from_mrad(q_mrad[j]);
                    }
                }
                self.clamped = mapping::clamp_joints(&mut self.targets);
                mapping::derive_dips(&mut self.targets);
            }
            Msg::Grasp { mode, speed_q8, strength_q8, .. } => {
                match mode {
                    GraspMode::Estop => {
                        self.estop_pending = true;
                        return;
                    }
                    GraspMode::Relaxed => {
                        self.relax(now);
                        return;
                    }
                    _ => {}
                }
                if !self.active() {
                    return;
                }
                self.catch = None;
                match mode {
                    GraspMode::Open => {
                        self.grip = false;
                        self.set_mode(GraspMode::Open, now);
                    }
                    GraspMode::Preshape => {
                        self.grip = false;
                        self.set_mode(GraspMode::Preshape, now);
                    }
                    GraspMode::Close => self.fire(now, speed_q8 as f32 / 255.0, strength_q8 as f32 / 255.0),
                    GraspMode::Hold => self.set_mode(GraspMode::Hold, now),
                    GraspMode::Release => {
                        self.ramp_from = self.targets;
                        self.grip = false;
                        self.set_mode(GraspMode::Release, now);
                    }
                    GraspMode::Relaxed | GraspMode::Estop => {}
                }
            }
            Msg::Catch { fire_at_host_us, speed_q8, strength_q8, wrist_q8, soft_10ms, .. } => {
                if !self.active() {
                    return;
                }
                // The host refines the fire time until just before it; a refinement that
                // arrives after a sensed contact fired the closure must not reopen the hand.
                if let Some(f) = self.fired_catch_host_us {
                    let gripping = self.grip && matches!(self.mode, GraspMode::Close | GraspMode::Hold);
                    if gripping && (fire_at_host_us.wrapping_sub(f) as i32).unsigned_abs() <= crate::CATCH_REFINE_US {
                        return;
                    }
                }
                self.grip = false;
                self.set_mode(GraspMode::Preshape, now);
                self.catch = Some(PendingCatch {
                    fire_at_host_us,
                    speed: speed_q8 as f32 / 255.0,
                    strength: strength_q8 as f32 / 255.0,
                    wrist: wrist_q8 as f32 / 255.0,
                    soft_us: soft_10ms as u32 * 10_000,
                });
                self.fired_by_contact = false;
            }
            // Device-to-host types arriving from the host are ignored.
            Msg::State { .. } | Msg::Thermal { .. } | Msg::Fault { .. } => {}
        }
    }

    fn fire(&mut self, t_fire: u64, speed: f32, strength: f32) {
        self.speed = speed;
        self.strength = strength;
        self.fired_catch_host_us = None;
        if let Some(c) = self.catch {
            self.wrist_soft = c.wrist;
            self.soft_until = t_fire + c.soft_us as u64;
            self.fired_catch_host_us = Some(c.fire_at_host_us);
        }
        self.grip = true;
        self.catch = None;
        self.mode = GraspMode::Close;
        self.t_mode = t_fire;
    }

    fn relax(&mut self, now: u64) {
        if self.armed || self.arm_pending {
            self.disarm_pending = true;
        }
        self.armed = false;
        self.arm_pending = false;
        self.grip = false;
        self.catch = None;
        if self.mode != GraspMode::Estop {
            self.set_mode(GraspMode::Relaxed, now);
        }
    }

    /// Firmware time at which a pending catch fires, from the current clock offset.
    pub fn catch_fire_fw_us(&self) -> Option<u64> {
        let c = self.catch?;
        let off = self.clock.offset()?;
        let fire32 = c.fire_at_host_us.wrapping_add(off);
        let delta = fire32.wrapping_sub(self.now_us as u32) as i32 as i64;
        Some((self.now_us as i64 + delta).max(0) as u64)
    }

    /// Current clock offset estimate (fw_us - host_us mod 2^32).
    pub fn clock_offset_us(&self) -> Option<u32> {
        self.clock.offset()
    }

    /// Closure progress in [0, 1] at time `t` for the current Close (ramp formula).
    fn close_progress(&self, t: u64) -> f32 {
        let dt = (t as i64 - self.t_mode as i64) as f32 * 1e-6;
        (dt * self.speed * CLOSE_RATE_PER_S).clamp(0.0, 1.0)
    }

    fn update_targets(&mut self, now: u64) {
        let pre = self.cfg.preshape;
        let close = self.cfg.close;
        match self.mode {
            GraspMode::Open => {
                self.targets = [0.0; N_JOINTS];
            }
            GraspMode::Preshape => self.targets = pre,
            GraspMode::Close => {
                let a = self.close_progress(now);
                for j in 0..N_JOINTS {
                    self.targets[j] = pre[j] + (close[j] - pre[j]) * a;
                }
                if a >= 1.0 {
                    self.mode = GraspMode::Hold;
                }
            }
            GraspMode::Release => {
                let dt = now.saturating_sub(self.t_mode) as f32;
                let a = (dt / self.cfg.release_us.max(1) as f32).clamp(0.0, 1.0);
                for j in 0..N_JOINTS {
                    self.targets[j] = self.ramp_from[j] + (pre[j] - self.ramp_from[j]) * a;
                }
                if a >= 1.0 {
                    self.set_mode(GraspMode::Open, now);
                    self.targets = [0.0; N_JOINTS];
                }
            }
            GraspMode::Hold | GraspMode::Relaxed | GraspMode::Estop => {}
        }
        mapping::clamp_joints(&mut self.targets);
        mapping::derive_dips(&mut self.targets);
    }

    /// One 500 Hz control tick (see protocol.md section 6 for the exact order). The bus work
    /// of the tick is queued per bus, then the three buses run side by side.
    pub fn tick(&mut self, ports: &mut [&mut dyn Port; N_BUSES], inp: &Inputs) {
        let now = inp.now_us;
        self.now_us = now;
        if self.first_tick {
            self.first_tick = false;
            if self.last_frame_us.is_none() {
                self.last_frame_us = Some(now);
            }
        }
        let dt_us = self.last_tick_us.map_or(TICK_US, |t| now.saturating_sub(t).min(u32::MAX as u64) as u32);
        self.last_tick_us = Some(now);
        self.estop_input = inp.estop;

        // 1. E-stop: physical input or host frame, torque off at once on every bus.
        if (inp.estop || self.estop_pending) && !self.estop_latched {
            for _ in 0..ESTOP_REPEAT {
                self.queue_torque_enable(false);
            }
            self.estop_latched = true;
            self.armed = false;
            self.arm_pending = false;
            self.disarm_pending = false;
            self.grip = false;
            self.catch = None;
            self.set_mode(GraspMode::Estop, now);
            self.estop_event = true;
            self.push_msg(&Msg::Fault { code: fault::ESTOP, servo: fault::ANY_SERVO });
        }
        self.estop_pending = false;

        // 2. Explicit disarm.
        if self.disarm_pending {
            self.queue_torque_enable(false);
            self.disarm_pending = false;
        }

        // 3. Watchdog.
        if self.armed {
            let last = self.last_frame_us.unwrap_or(now);
            match self.wd_since {
                None if now.saturating_sub(last) > self.cfg.watchdog_us as u64 => {
                    self.wd_since = Some(now);
                    self.catch = None;
                    self.mode = GraspMode::Hold;
                    self.push_msg(&Msg::Fault { code: fault::WATCHDOG, servo: fault::ANY_SERVO });
                }
                Some(t0) if now.saturating_sub(t0) >= self.cfg.watchdog_hold_us as u64 => {
                    self.queue_torque_enable(false);
                    self.armed = false;
                    self.wd_relaxed = true;
                    self.grip = false;
                    self.set_mode(GraspMode::Relaxed, now);
                }
                _ => {}
            }
        }

        // 4. Catch trigger (planned time, or a contact sensed on the previous tick inside the
        // window) and ramps.
        if let Some(c) = self.catch {
            if let Some(t_fire) = self.catch_fire_fw_us() {
                if now >= t_fire {
                    self.fire(t_fire, c.speed, c.strength);
                } else if now + self.cfg.catch_contact_window_us as u64 >= t_fire && self.seen_contact() {
                    self.fire(now, c.speed, c.strength);
                    self.fired_by_contact = true;
                }
            }
        }
        if self.wd_since.is_none() {
            self.update_targets(now);
        }

        // 5. Supply current limiter (scales the torque limits written below), then the tendon
        // peak budget, thermal derating and cutoff, fans.
        self.update_current(inp.current_ma, dt_us);
        self.update_thermal(now, dt_us);

        // 6. Bus writes (armed only): torque limits on change, goals, torque enable on arm
        // (then torque off again for any servo still cut by heat); thermal cut-offs always.
        if self.armed || self.arm_pending {
            self.queue_torque_limits();
            self.queue_goals();
            if self.arm_pending {
                self.queue_torque_enable(true);
                self.arm_pending = false;
                self.armed = true;
                for i in 0..N_SERVOS {
                    if self.therm_off[i] {
                        self.off_pending[i] = true;
                    }
                }
            }
        }
        self.queue_thermal_off();

        // 7. Feedback per bus, unless the bus's writes leave no room under the budget.
        for b in 0..N_BUSES {
            self.queue_reads(b);
        }
        self.run_jobs(ports);

        // 8. Sensors and flags.
        self.fsr = inp.fsr_raw;
        for i in 0..N_FSR {
            self.contacts[i] = inp.fsr_raw[i] > self.cfg.fsr_threshold;
        }
        self.load_spike = self.load.iter().any(|l| l.unsigned_abs() > self.cfg.load_spike);
        let low = inp.supply_mv != 0 && inp.supply_mv < self.cfg.supply_min_mv;
        if low && !self.supply_low {
            self.push_msg(&Msg::Fault { code: fault::VOLTAGE, servo: fault::ANY_SERVO });
        }
        self.supply_low = low;

        // 9. Telemetry.
        let every = self.cfg.telemetry_every.max(1) as u64;
        if self.tick_n % every == 0 || self.estop_event {
            let st = self.state_msg();
            self.push_msg(&st);
            self.estop_event = false;
        }
        let te = self.cfg.thermal_every as u64;
        if te > 0 && self.tick_n % te == te / 2 {
            let m = self.thermal_msg();
            self.push_msg(&m);
        }
        self.tick_n += 1;
    }

    /// Planned wire time of the last tick on each bus (fingers, thumb, wrist), microseconds;
    /// the tick's bus time is the largest of the three.
    pub fn bus_time_us(&self) -> [u32; N_BUSES] {
        self.bus_us
    }

    /// Current limiter state: torque-limit scale in (0, 1], last measured current (mA).
    pub fn current_limit(&self) -> (f32, u16) {
        (self.current_scale, self.current_ma)
    }

    pub fn flags(&self) -> u16 {
        let mut f = 0;
        if self.armed {
            f |= flag::ARMED;
        }
        if self.wd_since.is_some() && !self.wd_relaxed {
            f |= flag::WATCHDOG_HOLD;
        }
        if self.wd_relaxed {
            f |= flag::WATCHDOG_RELAXED;
        }
        if self.estop_latched {
            f |= flag::ESTOP_LATCHED;
        }
        if self.estop_input {
            f |= flag::ESTOP_INPUT;
        }
        if self.load_spike {
            f |= flag::LOAD_SPIKE;
        }
        if self.no_reply.iter().any(|x| *x) {
            f |= flag::NO_REPLY;
        }
        if self.clamped {
            f |= flag::CLAMPED;
        }
        if self.clock.offset().is_some() {
            f |= flag::CLOCK_SYNCED;
        }
        if self.catch.is_some() {
            f |= flag::CATCH_PENDING;
        }
        if self.supply_low {
            f |= flag::SUPPLY_LOW;
        }
        if self.contacts.iter().any(|x| *x) {
            f |= flag::CONTACT;
        }
        if self.current_limiting {
            f |= flag::CURRENT_LIMIT;
        }
        if self.fired_by_contact {
            f |= flag::FIRED_BY_CONTACT;
        }
        if self.fans.stalled.iter().any(|x| *x) {
            f |= flag::FAN_STALL;
        }
        if (0..N_SERVOS).any(|i| self.derate_pm[i] < 1000 || self.hold_limited[i] || self.therm_off[i]) {
            f |= flag::THERMAL;
        }
        f
    }

    /// The THERMAL message the firmware would send now (protocol.md section 3).
    pub fn thermal_msg(&self) -> Msg {
        let mut derate_q8 = [0u8; N_SERVOS];
        let mut hold_mask = 0u32;
        let mut tf = 0u16;
        for i in 0..N_SERVOS {
            let d = if self.therm_off[i] { 0 } else { self.derate_pm[i].min(1000) as u32 };
            derate_q8[i] = ((d * 255 + 500) / 1000) as u8;
            if self.hold_limited[i] {
                hold_mask |= 1 << i;
            }
            if d < 1000 {
                tf |= tflag::DERATING;
            }
            if self.therm_off[i] {
                tf |= tflag::THERMAL_OFF;
            }
        }
        if hold_mask != 0 {
            tf |= tflag::HOLD_LIMIT;
        }
        if self.fans.stalled[0] {
            tf |= tflag::FAN1_STALL;
        }
        if self.fans.stalled[1] {
            tf |= tflag::FAN2_STALL;
        }
        if self.fan_rpm.is_some() {
            tf |= tflag::FAN_RPM_VALID;
        }
        Msg::Thermal { fw_us: self.now_us as u32, temp_c: self.temp, fan_rpm: self.fan_rpm.unwrap_or([0; 2]), fan_duty: self.fan_duty, derate_q8, hold_mask, flags: tf }
    }

    /// Feeds the two fan tach readings, rpm (fan 1 on GP14, fan 2 on GP16), every
    /// [`FAN_RPM_PERIOD_US`]. Until the first call fan stall is not judged.
    pub fn set_fan_rpm(&mut self, rpm: [u16; 2]) {
        self.fan_rpm = Some(rpm);
    }

    /// Fan PWM duty the board should drive on GP13, percent (both fans).
    pub fn fan_duty_pct(&self) -> u8 {
        self.fan_duty
    }

    /// Fans judged stalled now.
    pub fn fans_stalled(&self) -> [bool; 2] {
        self.fans.stalled
    }

    /// Last present temperature per servo, C (0 = not read yet).
    pub fn temperatures(&self) -> [u8; N_SERVOS] {
        self.temp
    }

    /// Thermal cap multiplier per servo, per mille (0 = cut at the cutoff).
    pub fn derate_pm(&self) -> [u16; N_SERVOS] {
        let mut d = self.derate_pm;
        for i in 0..N_SERVOS {
            if self.therm_off[i] {
                d[i] = 0;
            }
        }
        d
    }

    /// Servos clamped to their hold cap (2 s peak budget spent).
    pub fn hold_limited(&self) -> [bool; N_SERVOS] {
        self.hold_limited
    }

    /// Time each servo has spent above its hold cap (the peak budget used), microseconds.
    pub fn peak_used_us(&self) -> [u32; N_SERVOS] {
        self.over_hold_us
    }

    /// The STATE message the firmware would send now.
    pub fn state_msg(&self) -> Msg {
        let est = self.joint_estimate();
        let mut q = [0i16; N_JOINTS];
        for j in 0..N_JOINTS {
            q[j] = host::to_mrad(est[j]);
        }
        Msg::State { fw_us: self.now_us as u32, state: self.mode, flags: self.flags(), q_mrad: q, load: self.load, fsr: self.fsr }
    }

    fn push_msg(&mut self, m: &Msg) {
        let mut b = [0u8; host::MAX_FRAME];
        let n = host::encode(m, self.tx_seq, &mut b);
        if self.tx.push(&b[..n]) {
            self.tx_seq = self.tx_seq.wrapping_add(1);
        } else {
            self.tx_dropped += 1;
        }
    }

    /// Drains queued outgoing bytes (STATE, FAULT, HELLO and PING replies) into `out`.
    pub fn host_tx(&mut self, out: &mut [u8]) -> usize {
        self.tx.pop_into(out)
    }

    pub fn mode(&self) -> GraspMode {
        self.mode
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    /// Current commanded joint targets, rad (DIPs derived).
    pub fn joint_targets(&self) -> [f32; N_JOINTS] {
        self.targets
    }

    /// Joint estimate from the last feedback of each servo, rad (DIPs derived).
    pub fn joint_estimate(&self) -> [f32; N_JOINTS] {
        mapping::spool_to_joint(&self.cfg, &self.spool_meas)
    }

    /// Last present load per servo (0.1 % units, signed).
    pub fn loads(&self) -> [i16; N_SERVOS] {
        self.load
    }

    pub fn contacts(&self) -> [bool; N_FSR] {
        self.contacts
    }

    /// Torque-limit value currently wanted per servo (register units).
    pub fn torque_limits(&self) -> [u16; N_SERVOS] {
        let mut t = [0; N_SERVOS];
        for (i, v) in t.iter_mut().enumerate() {
            *v = self.desired_torque(i);
        }
        t
    }

    /// Host frames accepted, resync byte drops, rejected frames.
    pub fn link_stats(&self) -> (u32, u32, u32) {
        (self.deframer.ok, self.deframer.dropped, self.deframer.rejected)
    }
}
