//! HandKit firmware core.
//!
//! Everything the Pico 2 firmware does that is not hardware access lives here, so the same
//! code runs on the board (`handkit/fw-pico`) and in the simulator's software-in-the-loop
//! harness (`handkit/sim`, feature `std`):
//!
//! - [`feetech`]: Feetech SCS/STS serial bus packet codec and register maps.
//! - [`mapping`]: joint angles <-> tendon spool angles <-> servo counts, soft limits.
//! - [`host`]: framed binary link to the host over USB CDC.
//! - [`thermal`]: temperature derating curve, fan curve, fan stall monitor (pure).
//! - [`Firmware`]: the 500 Hz control tick, grasp state machine, watchdog, e-stop, tendon
//!   force caps (peak, hold), thermal derating.
//!
//! `no_std`, no allocation, f32 math only. Protocol and timing: `docs/handkit/firmware`.
#![cfg_attr(not(any(test, feature = "std")), no_std)]

pub mod feetech;
mod firmware;
pub mod host;
pub mod mapping;
pub mod r5;
pub mod thermal;

#[cfg(any(test, feature = "std"))]
pub mod emu;

pub use feetech::Series;
pub use firmware::*;

/// Bus servos, ids 1..=18 (index = id - 1), SPEC section 6 order.
pub const N_SERVOS: usize = 18;
/// Joints, SPEC order (see [`JOINT_NAMES`]).
pub const N_JOINTS: usize = 22;
/// Fingertip force sensors: thumb, index, middle, ring, little.
pub const N_FSR: usize = 5;
/// Servo buses (carrier board: fingers UART0, thumb UART1, wrist PIO UART).
pub const N_BUSES: usize = 3;
/// Firmware version reported in HELLO (major << 8 | minor). 0x0003: SPEC revision R3.
pub const FW_VERSION: u16 = 0x0003;

pub const JOINT_NAMES: [&str; N_JOINTS] = [
    "wrist_flex",
    "wrist_dev",
    "index_abd",
    "index_mcp",
    "index_pip",
    "index_dip",
    "middle_abd",
    "middle_mcp",
    "middle_pip",
    "middle_dip",
    "ring_abd",
    "ring_mcp",
    "ring_pip",
    "ring_dip",
    "little_abd",
    "little_mcp",
    "little_pip",
    "little_dip",
    "thumb_cmc_flex",
    "thumb_cmc_abd",
    "thumb_mcp",
    "thumb_ip",
];

/// Servo names, index = bus id - 1.
pub const SERVO_NAMES: [&str; N_SERVOS] = [
    "index_abd",
    "index_mcp",
    "index_pip",
    "middle_abd",
    "middle_mcp",
    "middle_pip",
    "ring_abd",
    "ring_mcp",
    "ring_pip",
    "little_abd",
    "little_mcp",
    "little_pip",
    "thumb_cmc_flex",
    "thumb_cmc_abd",
    "thumb_mcp",
    "thumb_ip",
    "wrist_flex",
    "wrist_dev",
];

/// Joint indices.
pub mod joint {
    pub const WRIST_FLEX: usize = 0;
    pub const WRIST_DEV: usize = 1;
    pub const THUMB_CMC_FLEX: usize = 18;
    pub const THUMB_CMC_ABD: usize = 19;
    pub const THUMB_MCP: usize = 20;
    pub const THUMB_IP: usize = 21;
    /// Finger `f` (0 index, 1 middle, 2 ring, 3 little), part `k` (0 abd, 1 mcp, 2 pip, 3 dip).
    pub const fn finger(f: usize, k: usize) -> usize {
        2 + 4 * f + k
    }
}

/// Servo indices (bus id - 1).
pub mod servo {
    pub const THUMB_CMC_FLEX: usize = 12;
    pub const THUMB_CMC_ABD: usize = 13;
    pub const THUMB_MCP: usize = 14;
    pub const THUMB_IP: usize = 15;
    pub const WRIST_FLEX: usize = 16;
    pub const WRIST_DEV: usize = 17;
    /// Finger `f` (0 index .. 3 little), part `k` (0 abd, 1 mcp, 2 pip).
    pub const fn finger(f: usize, k: usize) -> usize {
        3 * f + k
    }
    /// Bus id of a servo index.
    pub const fn id(i: usize) -> u8 {
        (i + 1) as u8
    }
}

/// The three half-duplex servo buses of the carrier board (docs/handkit/pcb/electrical.md
/// sections 2 and 6, revision R3). Each bus has its own UART and direction pin and runs in
/// parallel with the other two inside every tick. R3 bus membership is not a contiguous id
/// range: the 5 palm SC09 (ids 1, 4, 7, 10, 14) share the thumb bus's 900 mm palm lead, so
/// the fingers bus carries only the 8 finger STS3215.
pub mod bus {
    pub const FINGERS: usize = 0;
    pub const THUMB: usize = 1;
    pub const WRIST: usize = 2;
    pub const NAMES: [&str; crate::N_BUSES] = ["fingers", "thumb", "wrist"];
    /// Most servos on one bus (fingers and thumb: 8).
    pub const MAX_SERVOS: usize = 8;
    /// Bus of each servo index (id - 1), the R3 table:
    /// fingers ids 2, 3, 5, 6, 8, 9, 11, 12 (STS3215 MCP and PIP flexors, forearm);
    /// thumb ids 13, 15, 16 (STS3215, forearm) and 1, 4, 7, 10, 14 (SC09, palm);
    /// wrist ids 17, 18.
    pub const OF_SERVO: [usize; crate::N_SERVOS] = [
        THUMB, FINGERS, FINGERS, // index abd, mcp, pip
        THUMB, FINGERS, FINGERS, // middle
        THUMB, FINGERS, FINGERS, // ring
        THUMB, FINGERS, FINGERS, // little
        THUMB, THUMB, THUMB, THUMB, // thumb cmc_flex, cmc_abd, mcp, ip
        WRIST, WRIST, // wrist flex, dev
    ];
    /// Servo indices on each bus, ascending (the order of the goals SYNC_WRITE).
    pub const SERVOS: [&[usize]; crate::N_BUSES] = [&[1, 2, 4, 5, 7, 8, 10, 11], &[0, 3, 6, 9, 12, 13, 14, 15], &[16, 17]];
    /// Bus of a servo index.
    pub const fn of(i: usize) -> usize {
        OF_SERVO[i]
    }
}

/// Grasp state machine modes (also the STATE.state byte, see [`GraspMode::code`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GraspMode {
    /// Targets = zero pose.
    Open,
    /// Targets = preshape pose.
    Preshape,
    /// Closure ramp from preshape to close.
    Close,
    /// Targets frozen, torque limit kept.
    Hold,
    /// Ramp from the current targets back to preshape over 0.3 s, then Open.
    Release,
    /// Torque off (unarmed, or watchdog timeout).
    Relaxed,
    /// E-stop latched, torque off, needs Clear then Arm.
    Estop,
}

impl GraspMode {
    pub const fn code(self) -> u8 {
        match self {
            GraspMode::Open => 0,
            GraspMode::Preshape => 1,
            GraspMode::Close => 2,
            GraspMode::Hold => 3,
            GraspMode::Release => 4,
            GraspMode::Relaxed => 5,
            GraspMode::Estop => 6,
        }
    }
    pub const fn from_code(c: u8) -> Option<Self> {
        Some(match c {
            0 => GraspMode::Open,
            1 => GraspMode::Preshape,
            2 => GraspMode::Close,
            3 => GraspMode::Hold,
            4 => GraspMode::Release,
            5 => GraspMode::Relaxed,
            6 => GraspMode::Estop,
            _ => return None,
        })
    }
}

/// One half-duplex servo bus.
pub trait Bus {
    /// One half-duplex transaction: send `tx` (direction pin to transmit), wait for the last
    /// stop bit, switch to receive, collect bytes into `rx` until `expect` bytes arrived or
    /// `timeout_us` passed. Returns the number of bytes received. `expect == 0` means no reply
    /// is expected (broadcast, SYNC_WRITE): return right after the last stop bit.
    fn transact(&mut self, tx: &[u8], rx: &mut [u8], expect: usize, timeout_us: u32) -> usize;
}

/// One half-duplex servo bus driven without blocking, so the firmware can run the three buses
/// side by side: [`Port::start`] begins the same transaction as [`Bus::transact`] and returns
/// at once (the port copies `tx`), [`Port::poll`] advances it and returns `Some(n)` once the
/// reply is complete or timed out (`n` bytes copied into `rx`). A transaction with
/// `expect == 0` completes after its last stop bit.
pub trait Port {
    fn start(&mut self, tx: &[u8], expect: usize, timeout_us: u32);
    fn poll(&mut self, rx: &mut [u8]) -> Option<usize>;
}

/// Runs one transaction to completion on a [`Port`] (busy polling).
pub fn transact_blocking(p: &mut dyn Port, tx: &[u8], rx: &mut [u8], expect: usize, timeout_us: u32) -> usize {
    p.start(tx, expect, timeout_us);
    loop {
        if let Some(n) = p.poll(rx) {
            return n;
        }
    }
}

/// Sensor inputs sampled by the board before each tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Inputs {
    /// Monotonic firmware time, microseconds.
    pub now_us: u64,
    /// FSR ADC readings (12 bit), thumb, index, middle, ring, little. Higher = more force.
    pub fsr_raw: [u16; N_FSR],
    /// true = e-stop pressed (or its loop open).
    pub estop: bool,
    /// Servo supply voltage, millivolts (0 = not measured).
    pub supply_mv: u16,
    /// Total servo supply current from the shunt amplifier, milliamps (0 = not measured;
    /// see [`isense_ma`]).
    pub current_ma: u16,
}

/// Current sense (R2 board, electrical.md section 3): MCP6002 gain 40 on two 5 mOhm shunts in
/// parallel (2.5 mOhm) = 0.1 V/A into ADC2 (GP28), 12-bit ADC at 3.3 V, so 3300 / 4095 / 0.1 =
/// 8.06 mA per count, 33 A full scale (R1 was 0.2 V/A, 16.5 A). The 16 A cap reads 1.6 V.
pub const ISENSE_MV_PER_A: u16 = 100;

/// Supply current in milliamps from an ADC2 reading, the zero-current reading taken at
/// start-up with torque off (`offset_raw`, the amplifier's offset) and the amplifier scale in
/// millivolts per amp (`Config::isense_mv_per_a`).
pub fn isense_ma(raw: u16, offset_raw: u16, mv_per_a: u16) -> u16 {
    let d = raw.saturating_sub(offset_raw) as u64;
    (d * 3300 * 1000 / (4095 * mv_per_a.max(1) as u64)).min(u16::MAX as u64) as u16
}

const DEG: f32 = core::f32::consts::PI / 180.0;

/// Calibration and tuning. Plain data so the board can keep it in flash later.
#[derive(Clone, Debug)]
pub struct Config {
    pub series: [Series; N_SERVOS],
    /// +1 or -1: sign between spool angle and servo counts.
    pub dir: [i8; N_SERVOS],
    /// Count offset added after the centre count (calibration).
    pub offset_counts: [i16; N_SERVOS],
    /// Fraction of the MCP angle the PIP (and thumb IP) loop picks up over the MCP pulley.
    pub cross_coupling: f32,
    /// Compensate that coupling with the measured MCP (and thumb MCP) spool angle instead of
    /// the MCP target: the PIP (IP) goal then gives the PIP angle asked for even while the MCP
    /// lags its target (closing on a ball). False = feedforward from the MCP target only.
    pub coupling_from_measured: bool,
    /// Torque-limit register value (0..1000 = 0..100 %) applied at full grasp strength. On a
    /// flexor this is the 110 N peak tendon cap (SPEC section 4S, rule C2).
    pub torque_cap: [u16; N_SERVOS],
    /// Sustained (hold) cap per servo, same units, 0 = none. Flexors: 55 N on the tendon. A
    /// flexor may pull above it for at most `peak_us` (see `peak_us`).
    pub hold_cap: [u16; N_SERVOS],
    /// Time budget above the hold cap, microseconds (2 s). The budget is spent while the
    /// servo's |present load| is above its hold cap and recovers at the same rate below it;
    /// once spent, the torque limit is clamped to the hold cap until the budget has fully
    /// recovered. While clamped, a load above `hold_release_pm` per mille of the hold cap
    /// still counts as above (a grasp squeezing at the hold cap keeps the clamp).
    pub peak_us: u32,
    pub hold_release_pm: u16,
    /// Thermal derating (rule D3), servo present temperature in C (register 63):
    /// full cap up to `derate_start_c`, linear to half the cap at `derate_half_c`, linear to a
    /// quarter of the cap (half the hold cap on a flexor) at `derate_low_c`, kept there, and
    /// torque off for that servo plus FAULT overheat at `temp_cutoff_c`.
    pub derate_start_c: u8,
    pub derate_half_c: u8,
    pub derate_low_c: u8,
    pub temp_cutoff_c: u8,
    /// Fan curve (both fans on GP13): `fan_min_pct` up to `fan_low_c` (hottest servo), linear
    /// to 100 % at `fan_full_c`; 100 % while no servo temperature has been read.
    pub fan_min_pct: u8,
    pub fan_low_c: u8,
    pub fan_full_c: u8,
    /// Fan stall: tach under `fan_stall_rpm` while the duty is above `fan_stall_duty_pct` for
    /// `fan_stall_us` gives FAULT fan (servo field = fan 1 or 2) and the FAN_STALL flag.
    pub fan_stall_rpm: u16,
    pub fan_stall_duty_pct: u8,
    pub fan_stall_us: u32,
    /// FSR ADC count above which a fingertip is in contact.
    pub fsr_threshold: u16,
    /// |present load| (0.1 % units) that sets the LOAD_SPIKE flag.
    pub load_spike: u16,
    /// Send a STATE frame every N ticks (1 = 500 Hz, 5 = 100 Hz).
    pub telemetry_every: u16,
    /// Send a THERMAL frame every N ticks (50 = 10 Hz, 0 = never).
    pub thermal_every: u16,
    /// Host silence before the watchdog holds, microseconds.
    pub watchdog_us: u32,
    /// Hold time after the watchdog fired, then Relaxed, microseconds.
    pub watchdog_hold_us: u32,
    /// Release ramp duration, microseconds.
    pub release_us: u32,
    /// Consecutive missed feedback reads before a NO_REPLY fault.
    pub miss_limit: u8,
    /// Supply voltage below which SUPPLY_LOW is flagged, millivolts.
    pub supply_min_mv: u16,
    /// Clock-offset window length, microseconds (the estimate is the min over 2 windows).
    pub clock_window_us: u32,
    /// Continuous total servo current cap, milliamps (16 A on the 6 V 20 A supply, SPEC
    /// section 4R; the fuse is sized to it).
    pub current_cap_ma: u16,
    /// Short-term current allowed for up to `current_peak_us`, milliamps.
    pub current_peak_ma: u16,
    pub current_peak_us: u32,
    /// Lowest torque-limit scale the current limiter may apply (fraction of the cap).
    pub current_min_scale: f32,
    /// Single READs per tick on each bus, round robin over that bus's servos that are not in
    /// its SYNC_READ (R3: fingers none, thumb the 5 SC09 three per tick, wrist none).
    pub read_group: [u8; N_BUSES],
    /// Read every STS servo of a bus with one SYNC_READ per tick (confirmed on the STS3215).
    /// SC09 servos are always read with one READ each (SYNC_READ not confirmed on the SCS0009,
    /// electrical.md section 7).
    pub sync_read_sts: bool,
    /// Current-sense amplifier scale, millivolts per amp (R2 and R3 boards: 100).
    pub isense_mv_per_a: u16,
    /// Catch contact trigger (protocol.md section 8): armed from this long before the planned
    /// fire, microseconds; fires on any FSR above `fsr_threshold`, a flexor (STS finger or
    /// thumb servo) |load| above `catch_load_trigger` (per mille of stall), or a wrist |load|
    /// above `catch_wrist_trigger` per mille of the wrist's present torque limit.
    pub catch_contact_window_us: u32,
    pub catch_load_trigger: u16,
    pub catch_wrist_trigger: u16,
    /// Preshape pose, rad (joint order).
    pub preshape: [f32; N_JOINTS],
    /// Close pose, rad (joint order).
    pub close: [f32; N_JOINTS],
}

/// SC09 cap on the 5 palm abduction servos: 81.4 % of stall. R3 drives the abductions by a
/// direct ball-link pushrod (no tendon), so this is a gear and ball-link protection kept at
/// the R1 value (25 N of 30.7 N on the old 7.5 mm spool).
pub const FINGER_TORQUE_CAP: u16 = 814;
/// SC09 torque cap (abductions), same as [`FINGER_TORQUE_CAP`].
pub const SC09_TORQUE_CAP: u16 = FINGER_TORQUE_CAP;
/// STS3215 (7.4 V version) stall at 6 V from the datasheet: 16.5 kg cm = 1.62 N m
/// (design-rules H3).
pub const STS_STALL_NM: f32 = 1.62;
/// Tendon caps (SPEC section 4S, rule C2): 110 N peak for at most 2 s, 55 N sustained.
pub const TENDON_CAP_N: f32 = 110.0;
pub const TENDON_HOLD_N: f32 = 55.0;
/// Time a flexor may stay above the hold cap, microseconds.
pub const TENDON_PEAK_US: u32 = 2_000_000;
/// Flexor peak cap: 110 N x 7.5 mm spool = 0.825 N m = 509 per mille of the 1.62 N m stall.
pub const FLEXOR_TORQUE_CAP: u16 = 509;
/// Flexor hold cap: 55 N x 7.5 mm = 0.4125 N m = 255 per mille of stall.
pub const FLEXOR_HOLD_CAP: u16 = 255;
/// Servos driven by an STS3215: index to little MCP and PIP, thumb CMC flexion, MCP and IP,
/// and the two wrist axes. The rest (4 finger abductions, thumb CMC abduction) are SC09.
pub const fn is_sts(i: usize) -> bool {
    !matches!(i, 0 | 3 | 6 | 9 | 13)
}
/// Tendon flexors: every STS3215 but the two wrist servos (they carry the tendon caps).
pub const fn is_flexor(i: usize) -> bool {
    is_sts(i) && i < servo::WRIST_FLEX
}
/// Wrist STS3215 cap: 60 % (robot-protocol.md section 5 default).
pub const WRIST_TORQUE_CAP: u16 = 600;

/// MCP joint speed of the STS3215 flexor at 6 V (SPEC section 4S): 42 rpm no load at the spool
/// x 7.5 / 7 = about 270 deg/s at the MCP.
pub const MCP_MAX_DEG_S: f32 = 270.0;

/// Largest Close / Catch `speed` (fraction, 1.0 = 255) whose ramp from `pre` to `close` keeps
/// every MCP (fingers and thumb) at or under [`MCP_MAX_DEG_S`]. The ramp covers the whole
/// preshape to close travel in `0.1 s / speed` whatever that travel is; a faster command only
/// saturates the servos. SPEC 4S: preshape early, close only the last 30 to 40 deg; a 40 deg
/// MCP travel at speed 1.0 asks 400 deg/s, so 0.675 is the most that one can follow (30 deg:
/// 0.9).
pub fn max_close_speed(pre: &[f32; N_JOINTS], close: &[f32; N_JOINTS]) -> f32 {
    let mut travel: f32 = 0.0;
    for j in [joint::finger(0, 1), joint::finger(1, 1), joint::finger(2, 1), joint::finger(3, 1), joint::THUMB_MCP] {
        travel = travel.max((close[j] - pre[j]).abs());
    }
    if travel <= 0.0 {
        return 1.0;
    }
    (MCP_MAX_DEG_S * DEG / (travel * firmware::CLOSE_RATE_PER_S)).min(1.0)
}

/// A wrist axis within this of its goal counts as settled; only a settled axis arms the
/// wrist load trigger of the catch (rad, 3 deg).
pub const WRIST_SETTLED_RAD: f32 = 0.052;

/// A CATCH whose fire time lies within this of the fire time of the Catch that already fired
/// (closure running or holding) is a late refinement of that catch and is ignored; any other
/// CATCH starts a new catch (us).
pub const CATCH_REFINE_US: u32 = 100_000;

/// The catch contact test on one tick's sensor values (see `Config::catch_contact_window_us`).
/// `load` is per mille of stall (servo order), `wrist_limit` the wrist servos' present torque
/// limits (per mille).
pub fn contact_trigger(cfg: &Config, fsr: &[u16; N_FSR], load: &[i16; N_SERVOS], wrist_limit: [u16; 2]) -> bool {
    if fsr.iter().any(|&f| f > cfg.fsr_threshold) {
        return true;
    }
    for i in 0..16 {
        if is_sts(i) && load[i].unsigned_abs() > cfg.catch_load_trigger {
            return true;
        }
    }
    for k in 0..2 {
        let lim = wrist_limit[k] as u32 * cfg.catch_wrist_trigger as u32 / 1000;
        if load[servo::WRIST_FLEX + k].unsigned_abs() as u32 > lim {
            return true;
        }
    }
    false
}

/// Default preshape pose (degrees, joint order) used until the host sends POSES.
pub const PRESHAPE_DEG: [f32; N_JOINTS] = [
    0.0, 0.0, // wrist
    0.0, 20.0, 20.0, 15.0, // index
    0.0, 20.0, 20.0, 15.0, // middle
    0.0, 20.0, 20.0, 15.0, // ring
    0.0, 20.0, 20.0, 15.0, // little
    20.0, 45.0, 10.0, 10.0, // thumb
];
/// Default close pose (degrees, joint order).
pub const CLOSE_DEG: [f32; N_JOINTS] = [
    0.0, 0.0, // wrist
    0.0, 75.0, 90.0, 67.5, // index
    0.0, 75.0, 90.0, 67.5, // middle
    0.0, 75.0, 90.0, 67.5, // ring
    0.0, 75.0, 90.0, 67.5, // little
    40.0, 60.0, 40.0, 50.0, // thumb
];

fn deg_pose(d: &[f32; N_JOINTS]) -> [f32; N_JOINTS] {
    let mut q = [0.0; N_JOINTS];
    for i in 0..N_JOINTS {
        q[i] = d[i] * DEG;
    }
    q
}

impl Default for Config {
    fn default() -> Self {
        let mut series = [Series::Scs; N_SERVOS];
        let mut torque_cap = [SC09_TORQUE_CAP; N_SERVOS];
        let mut hold_cap = [0; N_SERVOS];
        for i in 0..N_SERVOS {
            if is_sts(i) {
                series[i] = Series::Sts;
                torque_cap[i] = FLEXOR_TORQUE_CAP;
            }
            if is_flexor(i) {
                hold_cap[i] = FLEXOR_HOLD_CAP;
            }
        }
        torque_cap[servo::WRIST_FLEX] = WRIST_TORQUE_CAP;
        torque_cap[servo::WRIST_DEV] = WRIST_TORQUE_CAP;
        Self {
            series,
            dir: [1; N_SERVOS],
            offset_counts: [0; N_SERVOS],
            cross_coupling: 1.0,
            coupling_from_measured: true,
            torque_cap,
            hold_cap,
            peak_us: TENDON_PEAK_US,
            hold_release_pm: 900,
            derate_start_c: 55,
            derate_half_c: 60,
            derate_low_c: 65,
            temp_cutoff_c: 70,
            fan_min_pct: 30,
            fan_low_c: 40,
            fan_full_c: 55,
            fan_stall_rpm: 800,
            fan_stall_duty_pct: 50,
            fan_stall_us: 2_000_000,
            fsr_threshold: 600,
            load_spike: 900,
            telemetry_every: 5,
            thermal_every: 50,
            watchdog_us: 100_000,
            watchdog_hold_us: 500_000,
            release_us: 300_000,
            miss_limit: 3,
            supply_min_mv: 5200,
            clock_window_us: 2_000_000,
            current_cap_ma: 16000,
            // 18 A for up to 1 s, inside the 20 A supply.
            current_peak_ma: 18000,
            current_peak_us: 1_000_000,
            current_min_scale: 0.25,
            read_group: [8, 3, 2],
            sync_read_sts: true,
            isense_mv_per_a: ISENSE_MV_PER_A,
            catch_contact_window_us: 80_000,
            catch_load_trigger: 250,
            catch_wrist_trigger: 950,
            preshape: deg_pose(&PRESHAPE_DEG),
            close: deg_pose(&CLOSE_DEG),
        }
    }
}
