//! The fw-core firmware wired to the bus adapters, with the inputs the carrier board would
//! sample replaced by what the Mac can know.

use std::cell::RefCell;
use std::rc::Rc;

use handkit_fw_core::host::{self, Msg};
use handkit_fw_core::{Config, Firmware, Inputs, N_BUSES, N_SERVOS, Port};

use crate::adapter::{Adapter, BusPort, Clock};
use crate::rate;

pub struct Hand {
    pub adapters: Vec<Rc<RefCell<Adapter>>>,
    pub ports: [BusPort; N_BUSES],
    pub fw: Firmware,
    pub clock: Rc<dyn Clock>,
    /// Feed the firmware's current limiter with the load-based estimate.
    pub current_estimate: bool,
    seq: u16,
    /// Last estimate, milliamps.
    pub est_ma: u32,
}

impl Hand {
    pub fn new(adapters: Vec<Rc<RefCell<Adapter>>>, adapter_of_bus: [Option<usize>; N_BUSES], cfg: Config, clock: Rc<dyn Clock>) -> Self {
        let ports = std::array::from_fn(|b| BusPort::new(adapter_of_bus[b].map(|a| adapters[a].clone()), b));
        Self { adapters, ports, fw: Firmware::new(cfg), clock, current_estimate: true, seq: 0, est_ma: 0 }
    }

    pub fn now_us(&self) -> u64 {
        self.clock.now_us()
    }

    /// Host clock for outgoing frames: the same clock as the firmware (offset 0).
    pub fn host_us(&self) -> u32 {
        self.now_us() as u32
    }

    /// Hands one host frame to the firmware, exactly as if it came over USB.
    pub fn send(&mut self, m: &Msg) {
        let mut b = [0u8; host::MAX_FRAME];
        let n = host::encode(m, self.seq, &mut b);
        self.seq = self.seq.wrapping_add(1);
        let now = self.now_us();
        self.fw.on_host_bytes(&b[..n], now);
    }

    pub fn init(&mut self) {
        let [a, b, c] = &mut self.ports;
        let mut p: [&mut dyn Port; N_BUSES] = [a, b, c];
        self.fw.init(&mut p);
    }

    /// Servos with feedback (temperature read at least once).
    pub fn seen(&self) -> [bool; N_SERVOS] {
        let t = self.fw.temperatures();
        std::array::from_fn(|i| t[i] != 0)
    }

    /// Lowest present voltage reported by a servo, millivolts (0 = none yet).
    pub fn supply_mv(&self) -> u16 {
        let mut v = u8::MAX;
        for a in &self.adapters {
            for &d in a.borrow().volt_dv.iter() {
                if d != 0 {
                    v = v.min(d);
                }
            }
        }
        if v == u8::MAX { 0 } else { v as u16 * 100 }
    }

    /// One control tick: no FSR (zeros), no e-stop input (the e-stop is on the supply's AC
    /// side), supply voltage from the servos, current from the load estimate.
    pub fn tick(&mut self) {
        self.est_ma = rate::current_estimate_ma(self.fw.config(), &self.fw.loads(), &self.seen());
        let current_ma = if self.current_estimate && self.est_ma > 0 { self.est_ma.min(u16::MAX as u32) as u16 } else { 0 };
        let inp = Inputs { now_us: self.now_us(), fsr_raw: [0; handkit_fw_core::N_FSR], estop: false, supply_mv: self.supply_mv(), current_ma };
        let [a, b, c] = &mut self.ports;
        let mut p: [&mut dyn Port; N_BUSES] = [a, b, c];
        self.fw.tick(&mut p, &inp);
    }

    /// Torque-off broadcast written straight to every adapter, three times.
    pub fn torque_off_direct(&mut self) {
        for a in &self.adapters {
            a.borrow_mut().torque_off_direct();
        }
    }
}
