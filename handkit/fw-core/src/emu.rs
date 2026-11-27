//! Emulated Feetech buses (feature `std`): servos with a register file each, answering PING,
//! READ, WRITE, SYNC_WRITE and SYNC_READ like the real ones. [`EmuHand`] is the carrier
//! board: three [`EmuBus`] with the R3 membership of [`crate::bus::SERVOS`] (fingers ids 2, 3,
//! 5, 6, 8, 9, 11, 12; thumb 1, 4, 7, 10, 13, 14, 15, 16; wrist 17, 18), each with its own
//! wire-time clock. Servos start at 25 C and 6.0 V ([`EmuHand::set_temperature`] heats one). Used by the tests and the simulator's software-in-the-loop harness.
//! Motion model: present position jumps to the goal when torque is on (call
//! [`EmuHand::set_present`] to impose a physics state instead).

use std::vec::Vec;

use crate::feetech::{self, BROADCAST, Series, instr};
use crate::{Bus, Config, N_BUSES, N_SERVOS, Port, bus};

pub const REGS: usize = 128;

#[derive(Clone)]
pub struct EmuServo {
    pub series: Series,
    pub regs: [u8; REGS],
    /// When false the servo never answers (unplugged).
    pub alive: bool,
    /// When true the present position follows the goal at once while torque is on.
    pub follow_goal: bool,
}

impl EmuServo {
    pub fn new(id: u8, series: Series) -> Self {
        let mut regs = [0u8; REGS];
        regs[feetech::sts::ID as usize] = id;
        regs[feetech::sts::END as usize] = matches!(series, Series::Scs) as u8;
        let (centre, max_torque) = match series {
            Series::Scs => (512u16, 1000u16),
            Series::Sts => (2048u16, 1000u16),
        };
        let mut s = Self { series, regs, alive: true, follow_goal: true };
        s.set_u16(feetech::sts::PRESENT_POSITION, centre);
        s.set_u16(feetech::sts::GOAL_POSITION, centre);
        s.set_u16(feetech::sts::MAX_TORQUE, max_torque);
        if series == Series::Sts {
            s.set_u16(feetech::sts::TORQUE_LIMIT, max_torque);
        } else {
            s.regs[feetech::scs::LOCK as usize] = 1;
        }
        s.regs[feetech::sts::LOCK as usize] = 1;
        s.regs[feetech::sts::PRESENT_VOLTAGE as usize] = 60;
        s.regs[feetech::sts::PRESENT_TEMPERATURE as usize] = 25;
        s
    }
    pub fn temperature(&self) -> u8 {
        self.regs[feetech::sts::PRESENT_TEMPERATURE as usize]
    }
    pub fn u16_at(&self, addr: u8) -> u16 {
        feetech::get_u16(self.series, [self.regs[addr as usize], self.regs[addr as usize + 1]])
    }
    pub fn set_u16(&mut self, addr: u8, v: u16) {
        let b = feetech::put_u16(self.series, v);
        self.regs[addr as usize] = b[0];
        self.regs[addr as usize + 1] = b[1];
    }
    pub fn torque_on(&self) -> bool {
        self.regs[feetech::sts::TORQUE_ENABLE as usize] != 0
    }
    pub fn goal(&self) -> u16 {
        self.u16_at(feetech::sts::GOAL_POSITION)
    }
    pub fn torque_limit(&self) -> u16 {
        self.u16_at(feetech::torque_limit_addr(self.series))
    }
    fn write(&mut self, addr: u8, data: &[u8]) {
        let a = addr as usize;
        if a + data.len() <= REGS {
            self.regs[a..a + data.len()].copy_from_slice(data);
        }
        if self.follow_goal && self.torque_on() {
            let g = self.goal();
            self.set_u16(feetech::sts::PRESENT_POSITION, g);
        }
    }
}

/// One logged transaction.
#[derive(Clone, Debug)]
pub struct Transaction {
    pub tx: Vec<u8>,
    pub rx: Vec<u8>,
    pub expect: usize,
    pub timeout_us: u32,
}

pub struct EmuBus {
    pub servos: Vec<EmuServo>,
    /// Reply of the transaction started by [`Port::start`], waiting for [`Port::poll`].
    pending: Option<Vec<u8>>,
    pub log: Vec<Transaction>,
    /// Accumulated wire time (request + replies) at `baud`, microseconds.
    pub bus_us: u64,
    pub baud: u32,
    /// Fixed servo return delay per reply, microseconds (counted in `bus_us`).
    pub return_delay_us: u32,
}

impl EmuBus {
    /// 18 servos with the series of `cfg`, ids 1..=18, at their centre count.
    pub fn new(cfg: &Config) -> Self {
        Self::with_servos(cfg, 0, N_SERVOS)
    }

    /// Servo indices `lo..hi` (ids `lo + 1..=hi`).
    pub fn with_servos(cfg: &Config, lo: usize, hi: usize) -> Self {
        let idx: Vec<usize> = (lo..hi).collect();
        Self::with_indices(cfg, &idx)
    }

    /// The servos of the given indices (id = index + 1), in that order.
    pub fn with_indices(cfg: &Config, idx: &[usize]) -> Self {
        let servos = idx.iter().map(|&i| EmuServo::new((i + 1) as u8, cfg.series[i])).collect();
        Self { servos, pending: None, log: Vec::new(), bus_us: 0, baud: 1_000_000, return_delay_us: 20 }
    }

    fn by_id(&mut self, id: u8) -> Option<&mut EmuServo> {
        self.servos.iter_mut().find(|s| s.regs[feetech::sts::ID as usize] == id)
    }

    /// Imposes a present position (counts) and load (raw register value) on servo `id`.
    pub fn set_present(&mut self, id: u8, counts: u16, load_raw: u16) {
        if let Some(s) = self.by_id(id) {
            s.set_u16(feetech::sts::PRESENT_POSITION, counts);
            s.set_u16(feetech::sts::PRESENT_LOAD, load_raw);
        }
    }

    fn status(id: u8, params: &[u8], out: &mut Vec<u8>) {
        let mut b = [0u8; 300];
        let n = feetech::encode_status(id, 0, params, &mut b);
        out.extend_from_slice(&b[..n]);
    }

    /// Executes one instruction packet; appends any replies.
    pub fn execute(&mut self, tx: &[u8], reply: &mut Vec<u8>) -> usize {
        let mut replies = 0;
        let mut at = 0;
        while let Some((p, end)) = feetech::find_packet(&tx[at..]) {
            at += end;
            let id = p.id;
            let params: Vec<u8> = p.params.to_vec();
            match p.code {
                instr::PING if id != BROADCAST => {
                    if let Some(s) = self.by_id(id) {
                        if s.alive {
                            Self::status(id, &[], reply);
                            replies += 1;
                        }
                    }
                }
                instr::READ if id != BROADCAST && params.len() == 2 => {
                    if let Some(s) = self.by_id(id) {
                        let (a, l) = (params[0] as usize, params[1] as usize);
                        if s.alive && a + l <= REGS {
                            let data = s.regs[a..a + l].to_vec();
                            Self::status(id, &data, reply);
                            replies += 1;
                        }
                    }
                }
                instr::WRITE if !params.is_empty() => {
                    let (a, data) = (params[0], &params[1..]);
                    if id == BROADCAST {
                        for s in self.servos.iter_mut().filter(|s| s.alive) {
                            s.write(a, data);
                        }
                    } else if let Some(s) = self.by_id(id) {
                        if s.alive {
                            s.write(a, data);
                            Self::status(id, &[], reply);
                            replies += 1;
                        }
                    }
                }
                instr::SYNC_WRITE if params.len() >= 2 => {
                    let (a, l) = (params[0], params[1] as usize);
                    for chunk in params[2..].chunks(l + 1) {
                        if chunk.len() == l + 1 {
                            if let Some(s) = self.by_id(chunk[0]) {
                                if s.alive {
                                    s.write(a, &chunk[1..]);
                                }
                            }
                        }
                    }
                }
                instr::SYNC_READ if params.len() >= 2 => {
                    let (a, l) = (params[0] as usize, params[1] as usize);
                    for &sid in &params[2..] {
                        if let Some(s) = self.by_id(sid) {
                            if s.alive && a + l <= REGS {
                                let data = s.regs[a..a + l].to_vec();
                                Self::status(sid, &data, reply);
                                replies += 1;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        replies
    }

    /// Transactions whose request has instruction `code`.
    pub fn count(&self, code: u8) -> usize {
        self.log.iter().filter(|t| t.tx.len() > 4 && t.tx[4] == code).count()
    }
}

impl Bus for EmuBus {
    fn transact(&mut self, tx: &[u8], rx: &mut [u8], expect: usize, timeout_us: u32) -> usize {
        let mut reply = Vec::new();
        let replies = self.execute(tx, &mut reply);
        let n = reply.len().min(expect).min(rx.len());
        rx[..n].copy_from_slice(&reply[..n]);
        self.bus_us += feetech::wire_us(tx.len(), self.baud) as u64
            + feetech::wire_us(reply.len(), self.baud) as u64
            + replies as u64 * self.return_delay_us as u64;
        self.log.push(Transaction { tx: tx.to_vec(), rx: rx[..n].to_vec(), expect, timeout_us });
        n
    }
}

impl Port for EmuBus {
    fn start(&mut self, tx: &[u8], expect: usize, timeout_us: u32) {
        let mut rx = std::vec![0u8; expect.max(1)];
        let n = self.transact(tx, &mut rx, expect, timeout_us);
        rx.truncate(n);
        self.pending = Some(rx);
    }
    fn poll(&mut self, rx: &mut [u8]) -> Option<usize> {
        let r = self.pending.take()?;
        let n = r.len().min(rx.len());
        rx[..n].copy_from_slice(&r[..n]);
        Some(n)
    }
}

/// The carrier board's three buses.
pub struct EmuHand {
    pub buses: [EmuBus; N_BUSES],
}

impl EmuHand {
    pub fn new(cfg: &Config) -> Self {
        let r = bus::SERVOS;
        Self { buses: [EmuBus::with_indices(cfg, r[0]), EmuBus::with_indices(cfg, r[1]), EmuBus::with_indices(cfg, r[2])] }
    }
    /// The three ports, for `Firmware::init` and `Firmware::tick`.
    pub fn ports(&mut self) -> [&mut dyn Port; N_BUSES] {
        let [a, b, c] = &mut self.buses;
        [a, b, c]
    }
    fn slot(i: usize) -> (usize, usize) {
        let b = bus::of(i);
        let k = bus::SERVOS[b].iter().position(|&x| x == i).expect("servo on its bus");
        (b, k)
    }
    /// Servo index `i` (id `i + 1`).
    pub fn servo(&self, i: usize) -> &EmuServo {
        let (b, k) = Self::slot(i);
        &self.buses[b].servos[k]
    }
    pub fn servo_mut(&mut self, i: usize) -> &mut EmuServo {
        let (b, k) = Self::slot(i);
        &mut self.buses[b].servos[k]
    }
    /// Every servo in index order (index = id - 1).
    pub fn servos(&self) -> impl Iterator<Item = &EmuServo> {
        (0..N_SERVOS).map(move |i| self.servo(i))
    }
    /// Every servo, bus by bus (not index order).
    pub fn servos_mut(&mut self) -> impl Iterator<Item = &mut EmuServo> {
        self.buses.iter_mut().flat_map(|b| b.servos.iter_mut())
    }
    /// Imposes a present temperature (C) on servo `id`.
    pub fn set_temperature(&mut self, id: u8, c: u8) {
        self.servo_mut(id as usize - 1).regs[feetech::sts::PRESENT_TEMPERATURE as usize] = c;
    }
    pub fn set_present(&mut self, id: u8, counts: u16, load_raw: u16) {
        let i = id as usize - 1;
        self.buses[bus::of(i)].set_present(id, counts, load_raw);
    }
    /// Transactions with instruction `code`, all buses.
    pub fn count(&self, code: u8) -> usize {
        self.buses.iter().map(|b| b.count(code)).sum()
    }
    /// Wire time used so far on each bus, microseconds.
    pub fn bus_us(&self) -> [u64; N_BUSES] {
        [self.buses[0].bus_us, self.buses[1].bus_us, self.buses[2].bus_us]
    }
    /// Log lengths per bus (mark before a tick, then read `log_since`).
    pub fn log_lens(&self) -> [usize; N_BUSES] {
        [self.buses[0].log.len(), self.buses[1].log.len(), self.buses[2].log.len()]
    }
    pub fn log_since(&self, b: usize, mark: [usize; N_BUSES]) -> &[Transaction] {
        &self.buses[b].log[mark[b]..]
    }
}
