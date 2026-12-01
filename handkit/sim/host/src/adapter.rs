//! One USB bus adapter shared by one to three fw-core buses, and the fw-core [`Port`] of each
//! bus on it.
//!
//! The firmware starts one transaction per bus and polls the three buses side by side. Buses
//! on different adapters do run in parallel; buses that share an adapter share one wire, so
//! their transactions are queued and run one after the other, in start order.
//!
//! Timing over USB differs from the Pico's UARTs:
//! - A send-only transaction (SYNC_WRITE, broadcast) completes as soon as its bytes are handed
//!   to the driver. The bytes leave in order, so the next instruction simply queues behind
//!   them; `wire_free_at` tracks when they are estimated off the wire.
//! - A read waits for the reply bytes. Its deadline is the end of its own request on the wire
//!   plus the firmware's reply time plus `usb_timeout_us`, the USB round trip allowance (the
//!   firmware's 200 us margin assumes a local UART and would time out every read).
//! - Some adapters echo the transmitted bytes. `Echo::Auto` detects it on the first reply
//!   (the received bytes start with the request) and from then on drops as many bytes as were
//!   sent.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use handkit_fw_core::{BAUD, FEEDBACK_LEN, N_BUSES, N_SERVOS, Port, REPLY_TURNAROUND_US, feetech};

use crate::serial::Link;

pub trait Clock {
    fn now_us(&self) -> u64;
}

pub struct SysClock {
    t0: std::time::Instant,
}

impl SysClock {
    pub fn new() -> Self {
        Self { t0: std::time::Instant::now() }
    }
}

impl Clock for SysClock {
    fn now_us(&self) -> u64 {
        self.t0.elapsed().as_micros() as u64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Echo {
    Auto,
    On,
    Off,
}

#[derive(Clone, Copy, Debug)]
pub struct Opts {
    /// Allowance for the USB round trip on every read, microseconds.
    pub usb_timeout_us: u32,
    /// Silence after the first reply bytes that ends a short reply, microseconds (USB delivers
    /// a reply in one or more chunks about 1 ms apart).
    pub gap_us: u32,
    pub echo: Echo,
}

impl Default for Opts {
    fn default() -> Self {
        Self { usb_timeout_us: 4000, gap_us: 2500, echo: Echo::Auto }
    }
}

/// Counters and the last round-trip times of the reads, for `bench` and `monitor`.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub sends: u64,
    pub reads: u64,
    pub timeouts: u64,
    pub short: u64,
    pub bytes_tx: u64,
    pub bytes_rx: u64,
    /// Request written to reply complete, microseconds, the last `RT_KEEP` reads.
    pub rt_us: VecDeque<u32>,
}

const RT_KEEP: usize = 4096;

struct Txn {
    bus: usize,
    tx: Vec<u8>,
    expect: usize,
    timeout_us: u32,
}

struct Active {
    txn: Txn,
    t_start: u64,
    deadline: u64,
    rx: Vec<u8>,
    last_rx: u64,
    echo_checked: bool,
}

pub struct Adapter {
    pub name: String,
    link: Box<dyn Link>,
    clock: Rc<dyn Clock>,
    pub opts: Opts,
    echo: Echo,
    /// Echo bytes still to drop (echo on).
    echo_debt: usize,
    queue: VecDeque<Txn>,
    cur: Option<Active>,
    done: [Option<Vec<u8>>; N_BUSES],
    /// Estimated time the bytes written so far are off the wire, microseconds.
    wire_free_at: u64,
    pub stats: Stats,
    /// Present voltage of each servo from the feedback replies seen, 0.1 V (0 = none).
    pub volt_dv: [u8; N_SERVOS],
    /// Last link error (the adapter then completes every transaction empty).
    pub error: Option<String>,
}

impl Adapter {
    pub fn new(name: &str, link: Box<dyn Link>, clock: Rc<dyn Clock>, opts: Opts) -> Self {
        Self {
            name: name.to_string(),
            link,
            clock,
            opts,
            echo: opts.echo,
            echo_debt: 0,
            queue: VecDeque::new(),
            cur: None,
            done: [None, None, None],
            wire_free_at: 0,
            stats: Stats::default(),
            volt_dv: [0; N_SERVOS],
            error: None,
        }
    }

    pub fn echo(&self) -> Echo {
        self.echo
    }

    fn enqueue(&mut self, bus: usize, tx: &[u8], expect: usize, timeout_us: u32) {
        self.done[bus] = None;
        self.queue.push_back(Txn { bus, tx: tx.to_vec(), expect, timeout_us });
    }

    fn take(&mut self, bus: usize) -> Option<Vec<u8>> {
        self.done[bus].take()
    }

    /// Advances the queue as far as possible without waiting.
    pub fn pump(&mut self) {
        loop {
            if self.cur.is_none() {
                let Some(t) = self.queue.pop_front() else { return };
                self.begin(t);
                continue;
            }
            if !self.progress() {
                return;
            }
        }
    }

    /// Reads whatever arrived; drops pending echo bytes first. Returns the payload bytes.
    fn read_some(&mut self, out: &mut Vec<u8>) -> usize {
        let mut buf = [0u8; 512];
        let mut got = 0;
        loop {
            let n = match self.link.read_avail(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    self.error = Some(e.to_string());
                    0
                }
            };
            if n == 0 {
                return got;
            }
            self.stats.bytes_rx += n as u64;
            let skip = self.echo_debt.min(n);
            self.echo_debt -= skip;
            out.extend_from_slice(&buf[skip..n]);
            got += n - skip;
        }
    }

    fn begin(&mut self, txn: Txn) {
        // Stale bytes (a late reply after a timeout, noise) must not reach this reply.
        let mut stale = Vec::new();
        self.read_some(&mut stale);
        let now = self.clock.now_us();
        if self.error.is_none() {
            if let Err(e) = self.link.write_all(&txn.tx) {
                self.error = Some(e.to_string());
            }
        }
        self.stats.bytes_tx += txn.tx.len() as u64;
        let start = now.max(self.wire_free_at);
        self.wire_free_at = start + feetech::wire_us(txn.tx.len(), BAUD) as u64;
        if self.echo == Echo::On {
            self.echo_debt += txn.tx.len();
        }
        if txn.expect == 0 || self.error.is_some() {
            if txn.expect == 0 {
                self.stats.sends += 1;
            }
            self.done[txn.bus] = Some(Vec::new());
            return;
        }
        let reply_us = txn.timeout_us.max(feetech::wire_us(txn.expect, BAUD) + REPLY_TURNAROUND_US * (txn.expect as u32 / 6).max(1));
        let deadline = self.wire_free_at + reply_us as u64 + self.opts.usb_timeout_us as u64;
        self.cur = Some(Active { txn, t_start: now, deadline, rx: Vec::new(), last_rx: now, echo_checked: false });
    }

    /// Advances the active read; true once it completed.
    fn progress(&mut self) -> bool {
        let mut a = self.cur.take().expect("active read");
        let got = self.read_some(&mut a.rx);
        let now = self.clock.now_us();
        if got > 0 {
            a.last_rx = now;
        }
        if self.echo == Echo::Auto && !a.echo_checked {
            let tx = &a.txn.tx;
            if a.rx.len() >= tx.len() && a.rx.starts_with(tx) {
                a.rx.drain(..tx.len());
                self.echo = Echo::On;
                a.echo_checked = true;
            } else if !a.rx.is_empty() && !tx.starts_with(&a.rx) {
                self.echo = Echo::Off;
                a.echo_checked = true;
            }
        }
        let complete = a.rx.len() >= a.txn.expect;
        let timed_out = now >= a.deadline;
        let gap = !a.rx.is_empty() && now.saturating_sub(a.last_rx) > self.opts.gap_us as u64;
        if !(complete || timed_out || gap || self.error.is_some()) {
            self.cur = Some(a);
            return false;
        }
        if !complete {
            if a.rx.is_empty() {
                self.stats.timeouts += 1;
            } else {
                self.stats.short += 1;
            }
        }
        a.rx.truncate(a.txn.expect);
        self.sniff(&a.rx);
        self.stats.reads += 1;
        if self.stats.rt_us.len() == RT_KEEP {
            self.stats.rt_us.pop_front();
        }
        self.stats.rt_us.push_back(now.saturating_sub(a.t_start) as u32);
        self.done[a.txn.bus] = Some(a.rx);
        true
    }

    /// Keeps the present voltage of every feedback reply (the board measured the supply; here
    /// the servos do).
    fn sniff(&mut self, rx: &[u8]) {
        let mut at = 0;
        while let Some((p, end)) = feetech::find_packet(&rx[at..]) {
            let id = p.id as usize;
            if (1..=N_SERVOS).contains(&id) && p.params.len() == FEEDBACK_LEN as usize {
                self.volt_dv[id - 1] = p.params[6];
            }
            at += end;
        }
    }

    /// Runs one transaction to completion (CLI commands, outside the firmware).
    pub fn run(&mut self, tx: &[u8], expect: usize, timeout_us: u32) -> Vec<u8> {
        // Bus slot 0 is free outside a firmware tick.
        self.enqueue(0, tx, expect, timeout_us);
        loop {
            self.pump();
            if let Some(v) = self.take(0) {
                return v;
            }
            std::hint::spin_loop();
        }
    }

    /// Drops the queue and writes the torque-off broadcast `ESTOP_REPEAT` times.
    pub fn torque_off_direct(&mut self) {
        self.queue.clear();
        self.cur = None;
        self.done = [None, None, None];
        let mut p = [0u8; 16];
        let n = feetech::encode_write(feetech::BROADCAST, feetech::sts::TORQUE_ENABLE, &[0], &mut p);
        for _ in 0..handkit_fw_core::ESTOP_REPEAT {
            let _ = self.link.write_all(&p[..n]);
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }
}

/// The fw-core [`Port`] of one bus: a handle on its adapter, or nothing (bus not mapped: every
/// transaction completes empty at once, so its servos read as absent).
pub struct BusPort {
    pub ad: Option<Rc<RefCell<Adapter>>>,
    pub bus: usize,
    active: bool,
}

impl BusPort {
    pub fn new(ad: Option<Rc<RefCell<Adapter>>>, bus: usize) -> Self {
        Self { ad, bus, active: false }
    }
}

impl Port for BusPort {
    fn start(&mut self, tx: &[u8], expect: usize, timeout_us: u32) {
        if let Some(a) = &self.ad {
            a.borrow_mut().enqueue(self.bus, tx, expect, timeout_us);
            self.active = true;
        }
    }

    fn poll(&mut self, rx: &mut [u8]) -> Option<usize> {
        let Some(a) = &self.ad else { return Some(0) };
        if !self.active {
            return Some(0);
        }
        let mut a = a.borrow_mut();
        a.pump();
        let v = a.take(self.bus)?;
        self.active = false;
        let n = v.len().min(rx.len());
        rx[..n].copy_from_slice(&v[..n]);
        Some(n)
    }
}

#[cfg(test)]
pub mod testlink {
    //! A fake adapter around fw-core's servo emulator, on a fake clock.
    use super::*;
    use handkit_fw_core::emu::EmuBus;
    use std::cell::Cell;
    use std::io;

    /// Advances 5 us on every read, so busy loops make progress.
    pub struct FakeClock(pub Cell<u64>);
    impl Clock for FakeClock {
        fn now_us(&self) -> u64 {
            let t = self.0.get() + 5;
            self.0.set(t);
            t
        }
    }

    #[derive(Default)]
    pub struct Shared {
        /// Every write, in order.
        pub writes: Vec<Vec<u8>>,
        /// Writes made while reply bytes were still undelivered (a bus collision).
        pub collisions: usize,
    }

    pub struct EmuLink {
        pub bus: EmuBus,
        pub clock: Rc<FakeClock>,
        /// Bytes in flight with the time they become readable.
        pub inbox: VecDeque<(u64, u8)>,
        pub latency_us: u64,
        pub echo: bool,
        pub shared: Rc<RefCell<Shared>>,
    }

    impl Link for EmuLink {
        fn write_all(&mut self, b: &[u8]) -> io::Result<()> {
            let now = self.clock.0.get();
            {
                let mut s = self.shared.borrow_mut();
                s.writes.push(b.to_vec());
                // Echo bytes still in flight are not a collision; reply bytes are.
                if !self.echo && !self.inbox.is_empty() {
                    s.collisions += 1;
                }
            }
            let at = now + self.latency_us;
            if self.echo {
                for &x in b {
                    self.inbox.push_back((at, x));
                }
            }
            let mut reply = Vec::new();
            self.bus.execute(b, &mut reply);
            for x in reply {
                self.inbox.push_back((at, x));
            }
            Ok(())
        }
        fn read_avail(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let now = self.clock.0.get();
            let mut n = 0;
            while n < buf.len() {
                match self.inbox.front() {
                    Some(&(t, x)) if t <= now => {
                        buf[n] = x;
                        n += 1;
                        self.inbox.pop_front();
                    }
                    _ => break,
                }
            }
            Ok(n)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testlink::*;
    use super::*;
    use handkit_fw_core::emu::EmuBus;
    use handkit_fw_core::{Config, Firmware, Inputs, bus, feetech::instr};

    fn adapter(idx: &[usize], echo: bool, latency_us: u64) -> (Rc<RefCell<Adapter>>, Rc<FakeClock>, Rc<RefCell<Shared>>) {
        adapter_on(Rc::new(FakeClock(Cell::new(0))), idx, echo, latency_us)
    }

    fn adapter_on(clock: Rc<FakeClock>, idx: &[usize], echo: bool, latency_us: u64) -> (Rc<RefCell<Adapter>>, Rc<FakeClock>, Rc<RefCell<Shared>>) {
        let cfg = Config::default();
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut emu = EmuBus::with_indices(&cfg, idx);
        for s in emu.servos.iter_mut() {
            s.regs[feetech::sts::PRESENT_TEMPERATURE as usize] = 31;
            s.regs[feetech::sts::PRESENT_VOLTAGE as usize] = 60;
        }
        let link = EmuLink { bus: emu, clock: clock.clone(), inbox: VecDeque::new(), latency_us, echo, shared: shared.clone() };
        let ad = Adapter::new("emu", Box::new(link), clock.clone(), Opts::default());
        (Rc::new(RefCell::new(ad)), clock, shared)
    }
    use std::cell::Cell;

    fn run_fw(ports: &mut [BusPort; N_BUSES], clock: &FakeClock, ticks: usize) -> Firmware {
        let mut fw = Firmware::new(Config::default());
        {
            let [a, b, c] = ports;
            fw.init(&mut [a, b, c]);
        }
        for _ in 0..ticks {
            let inp = Inputs { now_us: clock.0.get(), ..Default::default() };
            let [a, b, c] = ports;
            fw.tick(&mut [a, b, c], &inp);
        }
        fw
    }

    #[test]
    fn shared_adapter_runs_three_buses_in_turn_without_collision() {
        let all: Vec<usize> = (0..N_SERVOS).collect();
        let (ad, clock, shared) = adapter(&all, false, 1000);
        let mut ports = [BusPort::new(Some(ad.clone()), 0), BusPort::new(Some(ad.clone()), 1), BusPort::new(Some(ad.clone()), 2)];
        let fw = run_fw(&mut ports, &clock, 20);
        assert_eq!(shared.borrow().collisions, 0);
        assert!(fw.servos_present().iter().all(|p| *p), "every id answered its ping");
        assert!(fw.temperatures().iter().all(|&t| t == 31), "feedback reached the firmware: {:?}", fw.temperatures());
        assert_eq!(ad.borrow().stats.timeouts, 0);
        assert!(ad.borrow().volt_dv.iter().all(|&v| v == 60));
        // Torque enabled by init on every bus (one broadcast per bus, all on this wire).
        let enables = shared.borrow().writes.iter().filter(|w| w.len() == 8 && w[2] == 0xFE && w[4] == instr::WRITE && w[5] == 40 && w[6] == 1).count();
        assert_eq!(enables, N_BUSES);
    }

    #[test]
    fn three_adapters_and_estop_sends_three_broadcasts_per_bus() {
        let clock = Rc::new(FakeClock(Cell::new(0)));
        let mut ads = Vec::new();
        let mut shareds = Vec::new();
        for b in 0..N_BUSES {
            let (ad, _, shared) = adapter_on(clock.clone(), bus::SERVOS[b], false, 800);
            ads.push(ad);
            shareds.push(shared);
        }
        let mut ports: [BusPort; N_BUSES] = std::array::from_fn(|b| BusPort::new(Some(ads[b].clone()), b));
        let mut fw = run_fw(&mut ports, &clock, 5);
        assert!(fw.armed());
        let mut b = [0u8; 64];
        let n = handkit_fw_core::host::encode(&handkit_fw_core::host::Msg::Estop, 0, &mut b);
        fw.on_host_bytes(&b[..n], clock.0.get());
        let marks: Vec<usize> = shareds.iter().map(|s| s.borrow().writes.len()).collect();
        let inp = Inputs { now_us: clock.0.get(), ..Default::default() };
        {
            let [a, bb, c] = &mut ports;
            fw.tick(&mut [a, bb, c], &inp);
        }
        for (k, s) in shareds.iter().enumerate() {
            let offs = s.borrow().writes[marks[k]..].iter().filter(|w| w.len() == 8 && w[2] == 0xFE && w[5] == 40 && w[6] == 0).count();
            assert_eq!(offs, 3, "bus {k}");
            assert_eq!(s.borrow().collisions, 0);
        }
        assert_eq!(fw.mode(), handkit_fw_core::GraspMode::Estop);
    }

    #[test]
    fn echo_is_detected_and_dropped() {
        let all: Vec<usize> = (0..N_SERVOS).collect();
        let (ad, clock, _shared) = adapter(&all, true, 700);
        let mut ports = [BusPort::new(Some(ad.clone()), 0), BusPort::new(Some(ad.clone()), 1), BusPort::new(Some(ad.clone()), 2)];
        let fw = run_fw(&mut ports, &clock, 10);
        assert_eq!(ad.borrow().echo(), Echo::On);
        assert!(fw.servos_present().iter().all(|p| *p));
        assert!(fw.temperatures().iter().all(|&t| t == 31));
        assert_eq!(ad.borrow().stats.timeouts, 0);
    }

    #[test]
    fn missing_servo_times_out_after_the_usb_allowance() {
        let (ad, clock, _) = adapter(&[], false, 500);
        let mut p = [0u8; 16];
        let n = feetech::encode_ping(5, &mut p);
        let t0 = clock.0.get();
        let r = ad.borrow_mut().run(&p[..n], 6, 260);
        let dt = clock.0.get() - t0;
        assert!(r.is_empty());
        assert!(dt >= 4000 && dt < 6000, "{dt}");
        assert_eq!(ad.borrow().stats.timeouts, 1);
    }

    #[test]
    fn unmapped_bus_completes_empty() {
        let mut p = BusPort::new(None, 2);
        p.start(&[0xFF, 0xFF, 1, 2, 1, 0xFB], 6, 300);
        let mut rx = [0u8; 8];
        assert_eq!(p.poll(&mut rx), Some(0));
    }
}
