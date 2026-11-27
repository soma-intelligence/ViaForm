//! Tick rate over USB adapters: the estimate per adapter layout, the period picked from
//! measured tick times, and the supply current estimate from servo loads.

use handkit_fw_core::{BAUD, Config, FEEDBACK_LEN, N_BUSES, N_SERVOS, REPLY_TURNAROUND_US, Series, bus, feetech};

/// Tick periods the driver picks from, microseconds (500, 400, 300, 250, 200, 150, 125, 100,
/// 80, 60, 50, 40, 30, 20, 10 Hz). Below 20 Hz the hand is not usable for a catch.
pub const PERIODS_US: [u32; 15] = [2000, 2500, 3333, 4000, 5000, 6667, 8000, 10000, 12500, 16667, 20000, 25000, 33333, 50000, 100000];
/// Loop overhead per tick outside the bus work on the Mac (firmware math, telemetry, timer
/// slack), microseconds.
pub const LOOP_OVERHEAD_US: u32 = 150;

/// Wire bytes of one tick on one bus with torque on (goals SYNC_WRITE every tick, torque
/// limits only on change, so not counted): (sends: bytes, reads: [(request bytes, reply
/// bytes, servos answering)]).
pub fn bus_tick_frames(cfg: &Config, b: usize) -> (usize, Vec<(usize, usize, usize)>) {
    let members = bus::SERVOS[b];
    let per = feetech::OVERHEAD + FEEDBACK_LEN as usize;
    let goals = 8 + members.len() * 3;
    let n_sts = members.iter().filter(|&&i| cfg.sync_read_sts && cfg.series[i] == Series::Sts).count();
    let n_single = members.len() - n_sts;
    let mut reads = Vec::new();
    if n_sts > 0 {
        reads.push((8 + n_sts, n_sts * per, n_sts));
    }
    for _ in 0..(cfg.read_group[b] as usize).min(n_single) {
        reads.push((8, per, 1));
    }
    (goals, reads)
}

/// Estimated time of one tick on an adapter carrying `buses`, when every read costs the wire
/// time plus `rt_us` of USB round trip (writes are pipelined: wire time only).
pub fn adapter_tick_us(cfg: &Config, buses: &[usize], rt_us: u32) -> u32 {
    let mut t = 0;
    for &b in buses {
        let (sends, reads) = bus_tick_frames(cfg, b);
        t += feetech::wire_us(sends, BAUD);
        for (req, rep, n) in reads {
            t += feetech::wire_us(req, BAUD) + feetech::wire_us(rep, BAUD) + n as u32 * REPLY_TURNAROUND_US + rt_us;
        }
    }
    t
}

/// Estimated tick time of a layout (adapter index of each bus): the slowest adapter, plus the
/// loop overhead.
pub fn layout_tick_us(cfg: &Config, adapter_of_bus: [usize; N_BUSES], rt_us: u32) -> u32 {
    let mut worst = 0;
    for a in 0..N_BUSES {
        let buses: Vec<usize> = (0..N_BUSES).filter(|&b| adapter_of_bus[b] == a).collect();
        if !buses.is_empty() {
            worst = worst.max(adapter_tick_us(cfg, &buses, rt_us));
        }
    }
    worst + LOOP_OVERHEAD_US
}

/// The shortest period of [`PERIODS_US`] at or above `need_us`.
pub fn period_for(need_us: u32) -> u32 {
    PERIODS_US.iter().copied().find(|&p| p >= need_us).unwrap_or(*PERIODS_US.last().unwrap())
}

/// Picks the tick period from measured tick durations: the 95th percentile plus 15 %.
pub fn choose_period_us(samples: &[u32]) -> u32 {
    if samples.is_empty() {
        return *PERIODS_US.last().unwrap();
    }
    let p95 = percentile(samples, 95);
    period_for(p95 + p95 / 100 * 15)
}

pub fn percentile(samples: &[u32], pct: usize) -> u32 {
    if samples.is_empty() {
        return 0;
    }
    let mut v = samples.to_vec();
    v.sort_unstable();
    v[((v.len() - 1) * pct.min(100)) / 100]
}

/// Ticks between STATE frames for about 100 Hz, and between THERMAL frames for about 10 Hz.
pub fn telemetry_divisors(period_us: u32) -> (u16, u16) {
    let p = period_us.max(1);
    (((10_000 + p / 2) / p).max(1) as u16, ((100_000 + p / 2) / p).max(1) as u16)
}

/// Stall current at 6 V, milliamps (electrical.md section 3: STS3215 2.2 A scaled from 2.7 A
/// at 7.4 V, SC09 1.0 A), and the no-load holding current.
pub const STS_STALL_MA: u32 = 2200;
pub const SCS_STALL_MA: u32 = 1000;
pub const IDLE_MA: u32 = 20;

/// Supply current estimate from the servos' present load (per mille of stall, i.e. PWM duty),
/// taking current as proportional to load (electrical.md section 3). It reads high while a
/// servo moves fast (back EMF) and cannot see a short or a servo that stopped answering.
/// `seen`: servos with feedback.
pub fn current_estimate_ma(cfg: &Config, load: &[i16; N_SERVOS], seen: &[bool; N_SERVOS]) -> u32 {
    let mut ma = 0;
    for i in 0..N_SERVOS {
        if !seen[i] {
            continue;
        }
        let stall = if cfg.series[i] == Series::Sts { STS_STALL_MA } else { SCS_STALL_MA };
        ma += IDLE_MA + load[i].unsigned_abs().min(1000) as u32 * stall / 1000;
    }
    ma
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_match_electrical_md_section_6() {
        let cfg = Config::default();
        let (g, r) = bus_tick_frames(&cfg, bus::FINGERS);
        assert_eq!(g, 32);
        assert_eq!(r, vec![(16, 112, 8)]);
        let (g, r) = bus_tick_frames(&cfg, bus::THUMB);
        assert_eq!(g, 32);
        assert_eq!(r.len(), 4, "1 SYNC_READ of 3 STS3215 + 3 SC09 READs");
        assert_eq!(r[0], (11, 42, 3));
        let (g, r) = bus_tick_frames(&cfg, bus::WRIST);
        assert_eq!(g, 14);
        assert_eq!(r, vec![(10, 28, 2)]);
        // With no USB round trip the adapter times are the electrical.md wire budgets.
        assert_eq!(adapter_tick_us(&cfg, &[bus::FINGERS], 0), 320 + 160 + 1120 + 160);
        assert_eq!(adapter_tick_us(&cfg, &[bus::WRIST], 0), 140 + 100 + 280 + 40);
    }

    #[test]
    fn layouts_rank_as_expected() {
        let cfg = Config::default();
        let three = layout_tick_us(&cfg, [0, 1, 2], 1000);
        let two = layout_tick_us(&cfg, [0, 1, 1], 1000);
        let one = layout_tick_us(&cfg, [0, 0, 0], 1000);
        assert!(three < two && two < one, "{three} {two} {one}");
        // Thumb bus alone: 4 reads x 1 ms + its wire time.
        assert_eq!(three, adapter_tick_us(&cfg, &[bus::THUMB], 1000) + LOOP_OVERHEAD_US);
        assert_eq!(three, 5780);
        assert_eq!(one, 10100);
        assert_eq!(period_for(three), 6667);
        assert_eq!(period_for(one), 12500);
    }

    #[test]
    fn chooses_period_from_p95_with_margin() {
        assert_eq!(choose_period_us(&[1500; 100]), 2000);
        assert_eq!(choose_period_us(&[1800; 100]), 2500, "1800 + 15 % = 2070");
        let mut s = vec![3000u32; 95];
        s.extend([30_000; 5]);
        assert_eq!(choose_period_us(&s), 4000, "rare spikes above p95 are ignored");
        assert_eq!(choose_period_us(&[]), 100_000);
        assert_eq!(choose_period_us(&[15_000]), 20000);
        assert_eq!(choose_period_us(&[500_000]), 100_000);
    }

    #[test]
    fn telemetry_divisors_keep_100_and_10_hz() {
        assert_eq!(telemetry_divisors(2000), (5, 50));
        assert_eq!(telemetry_divisors(5000), (2, 20));
        assert_eq!(telemetry_divisors(20000), (1, 5));
    }

    #[test]
    fn current_estimate_from_load() {
        let cfg = Config::default();
        let mut load = [0i16; N_SERVOS];
        let seen = [true; N_SERVOS];
        assert_eq!(current_estimate_ma(&cfg, &load, &seen), 18 * IDLE_MA);
        // A flexor at the 110 N cap (509 per mille) draws about 1.12 A in this model.
        load[1] = -509;
        assert_eq!(current_estimate_ma(&cfg, &load, &seen), 18 * IDLE_MA + 509 * 2200 / 1000);
        assert_eq!(current_estimate_ma(&cfg, &load, &[false; N_SERVOS]), 0);
    }
}
