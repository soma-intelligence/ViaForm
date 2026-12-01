//! RS-485 slot timing model: the twelve HK-MD drivers and the hub on one bus, each driver a
//! preemptive priority scheduler running the interrupt design of `r5::slot` (P0 TIMER1 alarms,
//! P1 UART level and RX timeout, thread-mode control tick on the latched PWM wrap flag), with
//! the cycle costs of `slot::cost`, random entry latencies, a random control-tick phase and
//! length per driver, crystal error and hub jitter. Checks, over many bus cycles:
//!
//! - every unit replies every cycle (no alarm dropped as late);
//! - the reply start error of two neighbouring units differs by under 3 us (gap 8.3 us), and
//!   stays inside the analytic bound `spread_bound_ns`;
//! - DE of one unit drops at least 5 us before the next unit raises its own;
//! - no control tick is lost and none overruns its 50 us period.
//!
//! A second test runs the old polled loop through the same bus and shows why it was replaced.

use handkit_fw_core::r5::bus::{self, SETPOINTS_LEN, STATUS_LEN};
use handkit_fw_core::r5::slot::{self, SlotTimer, cost};
use handkit_fw_core::r5::N_UNITS;

const CYC_US: f64 = 1.0 / 150.0;
const BYTE_US: f64 = 10.0 / 6.0;
const BIT_US: f64 = 1.0 / 6.0;
const PERIOD_US: f64 = 50.0;
const CYCLE_US: f64 = 1000.0;
/// Control tick length, us (rs485-jitter.md: SSI 16.7 + ADC 8 + Driver::tick 5..10 + PWM 1).
const TICK_MIN_US: f64 = 31.0;
const TICK_MAX_US: f64 = 36.0;

fn c(n: u32) -> f64 {
    n as f64 * CYC_US
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.u()
    }
}

/// Analytic bound on the spread of one unit's reply start error, ns: every term that varies
/// from cycle to cycle or from unit to unit (the fixed parts are the same on every unit).
fn spread_bound_ns() -> f64 {
    let rx_detect = BIT_US; // PL011 timeout counts whole bit periods
    let p1_entry = c(cost::ENTRY_JITTER + cost::MASKED);
    let quant = 2.0 / slot::TICKS_PER_US as f64; // timestamp floor + alarm on a tick edge
    let p0_entry = c(cost::ENTRY_JITTER);
    let tx_align = BIT_US; // first start bit waits for the transmitter's bit clock
    let xtal = 2.0 * 50e-6 * (bus::slot_start_us(N_UNITS as u8) as f64 + 5.0);
    (rx_detect + p1_entry + quant + p0_entry + tx_align + xtal) * 1000.0
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Tick { wrap: f64 },
    Level,
    Timeout { setpoints: bool },
    Alarm { at: u32 },
    De,
}

#[derive(Clone, Debug)]
struct Job {
    kind: Kind,
    prio: u8,
    release: f64,
    entry: f64,
    body: f64,
    entered: Option<f64>,
    seq: u64,
}

/// A byte on the bus: end of its stop bit, and whether it ends a frame (and which).
#[derive(Clone, Copy)]
struct Byte {
    end: f64,
    last_of: Option<bool>, // Some(true) = end of a SETPOINTS frame, Some(false) = STATUS
}

#[derive(Default)]
struct UnitOut {
    tx_start: Vec<Option<f64>>, // per cycle
    de_high: Vec<Option<f64>>,
    de_low: Vec<Option<f64>>,
    late: u32,
    lost_ticks: u32,
    ticks: u32,
    worst_tick_end: f64, // finish - wrap, us
    worst_tick_start: f64,
}

struct Unit {
    addr: u8,
    phase: f64,
    ppm: f64,
    tick_off: f64,
}

impl Unit {
    fn count(&self, t: f64) -> u32 {
        (((t * (1.0 + self.ppm)) + self.tick_off) * slot::TICKS_PER_US as f64).floor() as u64 as u32
    }
    /// Real time at which the count reaches `a` (no wrap within a test run).
    fn time_of(&self, a: u32) -> f64 {
        (a as f64 / slot::TICKS_PER_US as f64 - self.tick_off) / (1.0 + self.ppm)
    }
}

fn simulate_unit(u: &Unit, bytes: &[Byte], n_cycles: usize, cycle_of: &dyn Fn(f64) -> usize, rng: &mut Rng) -> UnitOut {
    let mut out = UnitOut { tx_start: vec![None; n_cycles], de_high: vec![None; n_cycles], de_low: vec![None; n_cycles], ..Default::default() };
    let mut st = SlotTimer::new(u.addr);
    let t_end = n_cycles as f64 * CYCLE_US;
    let mut jobs: Vec<Job> = vec![];
    let mut timed: Vec<Job> = vec![]; // future releases (alarms, timeouts)
    let mut seq = 0u64;
    let mut fifo = 0usize;
    let mut bi = 0usize;
    let mut next_wrap = u.phase;
    let mut t = 0.0f64;
    let p1_entry = |r: &mut Rng| c(cost::ENTRY) + r.range(0.0, c(cost::ENTRY_JITTER + cost::MASKED));
    let mut level_pending = false;
    loop {
        // Next external event.
        let nb = bytes.get(bi).map(|b| b.end).unwrap_or(f64::INFINITY);
        let nt = timed.iter().map(|j| j.release).fold(f64::INFINITY, f64::min);
        let next_ext = nb.min(nt).min(next_wrap);
        if next_ext >= t_end && jobs.is_empty() {
            break;
        }
        // Highest-priority released job (lower number first, then FIFO).
        let cur = jobs.iter().enumerate().filter(|(_, j)| j.release <= t).min_by(|a, b| (a.1.prio, a.1.seq).cmp(&(b.1.prio, b.1.seq))).map(|(i, _)| i);
        if let Some(i) = cur {
            let j = &mut jobs[i];
            let need = j.entry + j.body;
            if t + need <= next_ext {
                // Runs to completion.
                if j.entered.is_none() {
                    j.entered = Some(t + j.entry);
                }
                t += need;
                let j = jobs.remove(i);
                finish(&j, t, u, &mut st, &mut out, &mut fifo, &mut level_pending, &mut timed, &mut seq, cycle_of, rng);
                continue;
            }
            // Runs until the next event, then may be preempted.
            let mut dt = next_ext - t;
            if j.entry > 0.0 {
                let e = j.entry.min(dt);
                j.entry -= e;
                dt -= e;
                if j.entry <= 0.0 && j.entered.is_none() {
                    j.entered = Some(t + e);
                }
            }
            j.body -= dt;
            t = next_ext;
        } else {
            t = next_ext;
        }
        if t >= t_end {
            break;
        }
        // External events at t.
        while bi < bytes.len() && bytes[bi].end <= t {
            let b = bytes[bi];
            bi += 1;
            fifo += 1;
            if fifo >= slot::RX_FIFO_TRIGGER && !level_pending {
                level_pending = true;
                seq += 1;
                jobs.push(Job { kind: Kind::Level, prio: 1, release: b.end, entry: p1_entry(rng), body: c(slot::RX_LEVEL_READ as u32 * cost::PUSH), entered: None, seq });
            }
            if let Some(sp) = b.last_of {
                seq += 1;
                let r = b.end + slot::RX_TIMEOUT_BITS as f64 * BIT_US + rng.range(0.0, BIT_US);
                timed.push(Job { kind: Kind::Timeout { setpoints: sp }, prio: 1, release: r, entry: p1_entry(rng), body: 0.0, entered: None, seq });
            }
        }
        let mut k = 0;
        while k < timed.len() {
            if timed[k].release <= t {
                let mut j = timed.remove(k);
                if let Kind::Timeout { setpoints } = j.kind {
                    // Body known now: the bytes left in the FIFO, plus decode and encode.
                    let left = fifo.max(1) as u32;
                    j.body = c(left * cost::PUSH + if setpoints { cost::DECODE + cost::ENCODE } else { 0 });
                }
                jobs.push(j);
            } else {
                k += 1;
            }
        }
        if next_wrap <= t {
            let wrap = next_wrap;
            next_wrap += PERIOD_US;
            out.ticks += 1;
            if jobs.iter().any(|j| matches!(j.kind, Kind::Tick { .. }) && j.entered.is_none()) {
                out.lost_ticks += 1;
            } else {
                seq += 1;
                jobs.push(Job { kind: Kind::Tick { wrap }, prio: 3, release: wrap, entry: rng.range(0.0, 0.05), body: rng.range(TICK_MIN_US, TICK_MAX_US), entered: None, seq });
            }
        }
    }
    out.late = st.late;
    out
}

#[allow(clippy::too_many_arguments)]
fn finish(
    j: &Job,
    t: f64,
    u: &Unit,
    st: &mut SlotTimer,
    out: &mut UnitOut,
    fifo: &mut usize,
    level_pending: &mut bool,
    timed: &mut Vec<Job>,
    seq: &mut u64,
    cycle_of: &dyn Fn(f64) -> usize,
    rng: &mut Rng,
) {
    let entered = j.entered.unwrap();
    match j.kind {
        Kind::Tick { wrap } => {
            out.worst_tick_end = out.worst_tick_end.max(t - wrap);
            out.worst_tick_start = out.worst_tick_start.max(entered - wrap);
        }
        Kind::Level => {
            *fifo = fifo.saturating_sub(slot::RX_LEVEL_READ);
            *level_pending = false;
        }
        Kind::Timeout { setpoints } => {
            *fifo = 0;
            if setpoints {
                let t_isr = u.count(entered);
                let at = st.reply_at(t_isr);
                if st.arm(at, u.count(t)) {
                    *seq += 1;
                    let r = u.time_of(at);
                    timed.push(Job { kind: Kind::Alarm { at }, prio: 0, release: r, entry: c(cost::ENTRY) + rng.range(0.0, c(cost::ENTRY_JITTER)), body: c(cost::ALARM), entered: None, seq: *seq });
                }
            }
        }
        Kind::Alarm { at } => {
            let k = cycle_of(entered);
            out.de_high[k] = Some(entered);
            // First FIFO write about 10 cycles in; the start bit waits for the bit clock.
            out.tx_start[k] = Some(entered + c(10) + rng.range(0.0, BIT_US));
            let de_at = st.fire(at);
            *seq += 1;
            let r = u.time_of(de_at);
            timed.push(Job { kind: Kind::De, prio: 0, release: r, entry: c(cost::ENTRY) + rng.range(0.0, c(cost::ENTRY_JITTER)), body: c(cost::DE), entered: None, seq: *seq });
        }
        Kind::De => {
            let k = cycle_of(entered);
            out.de_low[k] = Some(entered);
        }
    }
}

/// Bus bytes for `n` cycles: hub broadcasts (start jittered) and the replies at `starts`.
fn bus_bytes(bcast_start: &[f64], starts: &[Vec<f64>]) -> Vec<Byte> {
    let mut v = vec![];
    for (k, &s) in bcast_start.iter().enumerate() {
        for i in 0..SETPOINTS_LEN {
            v.push(Byte { end: s + (i + 1) as f64 * BYTE_US, last_of: (i == SETPOINTS_LEN - 1).then_some(true) });
        }
        for unit in starts {
            let t0 = unit[k];
            for i in 0..STATUS_LEN {
                v.push(Byte { end: t0 + (i + 1) as f64 * BYTE_US, last_of: (i == STATUS_LEN - 1).then_some(false) });
            }
        }
    }
    v.sort_by(|a, b| a.end.partial_cmp(&b.end).unwrap());
    v
}

struct Run {
    worst_neighbour_us: f64,
    worst_spread_us: f64,
    min_de_gap_us: f64,
    late: u32,
    lost: u32,
    ticks: u32,
    worst_tick_end: f64,
    worst_tick_start: f64,
}

fn run(seed: u64, n_cycles: usize) -> Run {
    let mut rng = Rng(seed);
    let bcast: Vec<f64> = (0..n_cycles).map(|k| 50.0 + k as f64 * CYCLE_US + rng.range(-20.0, 20.0)).collect();
    let e: Vec<f64> = bcast.iter().map(|s| s + SETPOINTS_LEN as f64 * BYTE_US).collect();
    let units: Vec<Unit> = (1..=N_UNITS as u8)
        .map(|addr| Unit { addr, phase: rng.range(0.0, PERIOD_US), ppm: rng.range(-50e-6, 50e-6), tick_off: rng.range(0.0, 1e6) })
        .collect();
    let nominal: Vec<Vec<f64>> = (1..=N_UNITS as u8).map(|a| e.iter().map(|&x| x + bus::slot_start_us(a) as f64).collect()).collect();
    let cycle_of = |t: f64| ((t - 50.0 + 30.0) / CYCLE_US).floor().max(0.0) as usize;
    // Pass 1 with nominal reply times on the bus, pass 2 with the times pass 1 produced.
    let mut starts = nominal.clone();
    let mut outs = vec![];
    for _pass in 0..2 {
        let bytes = bus_bytes(&bcast, &starts);
        outs = units.iter().map(|u| simulate_unit(u, &bytes, n_cycles, &cycle_of, &mut rng)).collect::<Vec<_>>();
        starts = outs.iter().enumerate().map(|(n, o)| o.tx_start.iter().enumerate().map(|(k, s)| s.unwrap_or(nominal[n][k])).collect()).collect();
    }
    let mut r = Run { worst_neighbour_us: 0.0, worst_spread_us: 0.0, min_de_gap_us: f64::INFINITY, late: 0, lost: 0, ticks: 0, worst_tick_end: 0.0, worst_tick_start: 0.0 };
    let mut lo = vec![f64::INFINITY; N_UNITS];
    let mut hi = vec![f64::NEG_INFINITY; N_UNITS];
    for k in 0..n_cycles {
        for n in 0..N_UNITS {
            let s = outs[n].tx_start[k].unwrap_or_else(|| panic!("seed {seed}: unit {} silent in cycle {k}", n + 1));
            let d = s - nominal[n][k];
            lo[n] = lo[n].min(d);
            hi[n] = hi[n].max(d);
            if n + 1 < N_UNITS {
                let s2 = outs[n + 1].tx_start[k].unwrap();
                let d2 = s2 - nominal[n + 1][k];
                r.worst_neighbour_us = r.worst_neighbour_us.max((d - d2).abs());
                r.min_de_gap_us = r.min_de_gap_us.min(outs[n + 1].de_high[k].unwrap() - outs[n].de_low[k].unwrap());
            }
        }
    }
    for n in 0..N_UNITS {
        r.worst_spread_us = r.worst_spread_us.max(hi[n] - lo[n]);
        r.late += outs[n].late;
        r.lost += outs[n].lost_ticks;
        r.ticks += outs[n].ticks;
        r.worst_tick_end = r.worst_tick_end.max(outs[n].worst_tick_end);
        r.worst_tick_start = r.worst_tick_start.max(outs[n].worst_tick_start);
    }
    r
}

#[test]
fn interrupt_slots_hold_the_3us_bound_and_lose_no_tick() {
    let bound = spread_bound_ns() / 1000.0;
    assert!(bound < 3.0, "analytic spread bound {bound:.2} us");
    let mut worst = 0.0f64;
    for seed in [1u64, 7, 0x5eed, 0xdead_beef, 42_4242] {
        let r = run(seed, 120);
        println!(
            "seed {seed:#x}: neighbour {:.3} us, spread {:.3} us (bound {bound:.3}), DE gap {:.2} us, ticks {} lost {} late {}, tick start <= {:.2} us end <= {:.2} us",
            r.worst_neighbour_us, r.worst_spread_us, r.min_de_gap_us, r.ticks, r.lost, r.late, r.worst_tick_start, r.worst_tick_end
        );
        assert_eq!(r.late, 0, "seed {seed}: replies dropped as late");
        assert!(r.worst_neighbour_us < 3.0, "seed {seed}: neighbours {:.3} us apart", r.worst_neighbour_us);
        assert!(r.worst_spread_us <= bound + 1e-6, "seed {seed}: spread {:.3} over the bound {bound:.3}", r.worst_spread_us);
        assert!(r.min_de_gap_us >= 5.0, "seed {seed}: DE gap {:.2} us", r.min_de_gap_us);
        assert_eq!(r.lost, 0, "seed {seed}: control ticks lost");
        assert!(r.worst_tick_end < PERIOD_US, "seed {seed}: a tick ran {:.2} us past its wrap", r.worst_tick_end);
        assert!(r.ticks >= (120 * 20 - 2) as u32 * N_UNITS as u32);
        worst = worst.max(r.worst_neighbour_us);
    }
    println!("worst neighbour difference over all seeds: {worst:.3} us against the 8.3 us gap");
}

/// The polled loop this design replaces: the bus is read only between control ticks and the
/// reply is sent with a busy-wait. Same bus, same tick lengths.
#[test]
fn polled_loop_overruns_the_gap() {
    let mut rng = Rng(99);
    let mut worst = 0.0f64;
    let mut skipped = 0u32;
    for _cycle in 0..200 {
        let mut d = [0.0f64; N_UNITS];
        for (n, dn) in d.iter_mut().enumerate() {
            let phase = rng.range(0.0, PERIOD_US);
            let t_tick = rng.range(TICK_MIN_US, TICK_MAX_US);
            // First instant at or after x when the loop is between ticks.
            let free = |x: f64| {
                let p = (x - phase).rem_euclid(PERIOD_US);
                if p < t_tick { x + (t_tick - p) } else { x }
            };
            let e = 0.0;
            let seen = free(e);
            let due = seen + bus::slot_start_us(n as u8 + 1) as f64;
            let start = free(due);
            *dn = start - due + (seen - e);
            // The 36.7 us busy-wait covers the next period top unless it ends before it.
            let p = (start - phase).rem_euclid(PERIOD_US);
            if p + bus::wire_us(STATUS_LEN) as f64 > PERIOD_US {
                skipped += 1;
            }
        }
        for w in d.windows(2) {
            worst = worst.max((w[0] - w[1]).abs());
        }
    }
    println!("polled: neighbours up to {worst:.1} us apart, {skipped} of 2200 replies block a tick");
    assert!(worst > 8.3 * 3.0, "{worst}");
    assert!(skipped > 0);
}
