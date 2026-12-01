//! The HK-HUB (Pico 2 in the elbow cap with the drivers): host link, catch controller, RS-485 master, the
//! e-stop and the 12 V supply budget. `cycle` runs every 1 ms.
//!
//! Safety chain: the e-stop button loop, a host ESTOP frame or a fault opens RUN (drivers
//! disable their bridges at once) and the hub turns the 12 V switch off (VM cut in hardware).
//! Not armed: every unit `Off`. Host silent for `HOST_TIMEOUT_MS`: catch modes go on, `Track`
//! holds the last setpoints for `HOST_TIMEOUT_MS` then goes to `Hold` at the hold cap (a held
//! object is not dropped), then after `DISARM_MS` the hand disarms.
//! Supply budget: the DC current each unit draws is estimated as (Kt iq w + 1.5 iq^2 R) / Vbus; when
//! the sum passes `SUPPLY_A` the units share it in proportion and the hub sends each one a
//! phase-current ceiling.

use super::bus::UnitCmd;
use super::catch::{Catch, CatchCmd, CatchMode};
use super::driver::Status;
use super::link::{self, ty};
use super::muscle::{Mode, Setpoint};
use super::{N_UNITS, params};

/// Mean Well RSP-750-12 is 62.5 A; keep 12 % margin. Peaks above this for a few ms come from
/// the 19.8 mF bus bank (docs/handkit/pcb/power.md).
pub const SUPPLY_A: f32 = 55.0;
pub const HOST_TIMEOUT_MS: u32 = 100;
pub const DISARM_MS: u32 = 2000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HubOut {
    pub cmds: [UnitCmd; N_UNITS],
    /// RUN line to the drivers (e-stop loop healthy and armed).
    pub run: bool,
    /// 12 V switch on.
    pub vm_on: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Hub {
    pub armed: bool,
    pub estop: bool,
    pub catch: Catch,
    pub track: [Setpoint; N_UNITS],
    pub status: [Status; N_UNITS],
    pub since_host_ms: u32,
    pub t_ms: u32,
    clear: bool,
    /// Estimated DC supply current, A.
    pub supply_a: f32,
    pub fault: Option<(u8, u8)>,
}

impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    /// One host frame.
    pub fn on_host(&mut self, t: u8, p: &[u8]) {
        self.since_host_ms = 0;
        match t {
            ty::ARM if p.len() == 1 => {
                self.armed = p[0] != 0 && !self.estop;
                if !self.armed {
                    self.catch.command(CatchCmd::default(), &self.status);
                }
            }
            ty::UNITS => {
                if let Some(u) = link::decode_units(p) {
                    for (i, c) in u.iter().enumerate() {
                        self.track[i] = c.sp;
                    }
                }
            }
            ty::CATCH => {
                if let Some(c) = link::decode_catch(p) {
                    self.catch.command(c, &self.status);
                }
            }
            ty::ESTOP => {
                self.estop = true;
                self.armed = false;
            }
            ty::CLEAR => {
                self.estop = false;
                self.fault = None;
                self.clear = true;
            }
            _ => {}
        }
    }

    /// One 1 ms cycle. `button_ok`: the e-stop loop is closed. `status`: last replies.
    pub fn cycle(&mut self, button_ok: bool, status: &[Status; N_UNITS]) -> HubOut {
        self.t_ms = self.t_ms.wrapping_add(1);
        self.since_host_ms = self.since_host_ms.saturating_add(1);
        self.status = *status;
        if !button_ok {
            self.estop = true;
            self.armed = false;
        }
        for (i, s) in status.iter().enumerate() {
            if s.fault != 0 && self.fault.is_none() {
                self.fault = Some((s.fault, i as u8 + 1));
            }
        }
        if self.since_host_ms == HOST_TIMEOUT_MS && self.catch.cmd.mode == CatchMode::Track {
            let hold = CatchCmd { mode: CatchMode::Hold, ..CatchCmd::default() };
            self.catch.command(hold, status);
        }
        if self.since_host_ms >= DISARM_MS {
            self.armed = false;
        }
        let mut out = HubOut { run: !self.estop, vm_on: !self.estop, ..Default::default() };
        let sps = if self.armed { self.catch.step(0.001, status, &self.track) } else { [Setpoint::default(); N_UNITS] };
        // Supply budget.
        let mut draw = [0.0f32; N_UNITS];
        let mut total = 0.0;
        for (i, s) in status.iter().enumerate() {
            let p = params(i);
            let vb = if s.vbus > 6.0 { s.vbus } else { 12.0 };
            // Motor shaft power (Kt iq w: it feeds the rotor's acceleration, not only the
            // tendon) plus the copper.
            let w = s.v / p.spool_r * p.ratio;
            draw[i] = ((p.kt() * s.iq * w).max(0.0) + 1.5 * s.iq * s.iq * p.r_total()) / vb;
            total += draw[i];
        }
        self.supply_a = total;
        let scale = if total > SUPPLY_A { SUPPLY_A / total } else { 1.0 };
        for i in 0..N_UNITS {
            let mut sp = sps[i];
            if !self.armed {
                sp.mode = Mode::Off;
            }
            let share = if scale < 1.0 { (status[i].iq.abs() * scale).max(params(i).i_cont * 0.25) } else { 0.0 };
            out.cmds[i] = UnitCmd { sp, clear: self.clear, share };
        }
        self.clear = false;
        out
    }

    pub fn flags(&self) -> u8 {
        (self.armed as u8) | ((self.estop as u8) << 1) | (((self.since_host_ms >= HOST_TIMEOUT_MS) as u8) << 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estop_button_drops_run_and_disarms() {
        let mut h = Hub::new();
        h.on_host(ty::ARM, &[1]);
        let st = [Status::default(); N_UNITS];
        assert!(h.cycle(true, &st).run);
        let o = h.cycle(false, &st);
        assert!(!o.run && !o.vm_on && !h.armed);
        h.on_host(ty::ARM, &[1]);
        assert!(!h.armed, "cannot arm while e-stopped");
        h.on_host(ty::CLEAR, &[]);
        let o = h.cycle(true, &st);
        assert!(o.run && o.cmds[0].clear);
        assert!(o.cmds.iter().all(|c| c.sp.mode == Mode::Off));
    }

    #[test]
    fn host_silence_holds_then_disarms() {
        let mut h = Hub::new();
        h.on_host(ty::ARM, &[1]);
        let st = [Status::default(); N_UNITS];
        for _ in 0..HOST_TIMEOUT_MS + 5 {
            h.cycle(true, &st);
        }
        assert_eq!(h.catch.cmd.mode, CatchMode::Hold);
        let o = h.cycle(true, &st);
        assert_eq!(o.cmds[0].sp.mode, Mode::Force);
        for _ in 0..DISARM_MS {
            h.cycle(true, &st);
        }
        assert!(!h.armed);
    }

    #[test]
    fn supply_budget_shares_current() {
        let mut h = Hub::new();
        h.on_host(ty::ARM, &[1]);
        let mut st = [Status::default(); N_UNITS];
        for s in st.iter_mut().take(6) {
            *s = Status { f: 80.0, v: 1.0, iq: 30.0, vbus: 12.0, ..Default::default() };
        }
        let o = h.cycle(true, &st);
        assert!(h.supply_a > SUPPLY_A, "{}", h.supply_a);
        assert!(o.cmds[0].share > 0.0 && o.cmds[0].share < 30.0, "{}", o.cmds[0].share);
    }
}
