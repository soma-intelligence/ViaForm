//! MOSFET level 1 (Shichman and Hodges 1968): square-law drain current with body effect
//! (GAMMA, PHI) and channel-length modulation (LAMBDA); bulk junction diodes with depletion
//! charge; Meyer (1971) gate capacitances plus overlap capacitances.
//!
//! Everything is in the NMOS frame; the caller applies the PMOS polarity and swaps drain
//! and source when vds < 0.

use super::{ModelParams, depletion, exp_lim};

/// Permittivity of SiO2 (F/m).
const EPS_OX: f64 = 3.9 * 8.854_187_812_8e-12;

#[derive(Debug, Clone, PartialEq)]
pub struct MosModel {
    pub name: String,
    /// +1 NMOS, -1 PMOS.
    pub polarity: f64,
    pub vto: f64,
    /// Transconductance parameter (A/V^2); computed from U0 and TOX when not given.
    pub kp: Option<f64>,
    pub gamma: f64,
    pub phi: f64,
    pub lambda: f64,
    pub rd: f64,
    pub rs: f64,
    pub cbd: f64,
    pub cbs: f64,
    pub is: f64,
    pub pb: f64,
    pub mj: f64,
    pub fc: f64,
    pub cgso: f64,
    pub cgdo: f64,
    pub cgbo: f64,
    /// Oxide thickness (m); 0 means no intrinsic gate capacitance.
    pub tox: f64,
    /// Surface mobility (cm^2/Vs).
    pub u0: f64,
    /// Lateral diffusion (m).
    pub ld: f64,
}

impl MosModel {
    pub fn new(name: &str, polarity: f64) -> Self {
        MosModel {
            name: name.to_string(),
            polarity,
            vto: 0.0,
            kp: None,
            gamma: 0.0,
            phi: 0.6,
            lambda: 0.0,
            rd: 0.0,
            rs: 0.0,
            cbd: 0.0,
            cbs: 0.0,
            is: 1e-14,
            pb: 0.8,
            mj: 0.5,
            fc: 0.5,
            cgso: 0.0,
            cgdo: 0.0,
            cgbo: 0.0,
            tox: 0.0,
            u0: 600.0,
            ld: 0.0,
        }
    }

    pub fn cox(&self) -> f64 {
        if self.tox > 0.0 { EPS_OX / self.tox } else { 0.0 }
    }

    pub fn kp(&self) -> f64 {
        match self.kp {
            Some(k) => k,
            None if self.tox > 0.0 => self.u0 * 1e-4 * self.cox(),
            None => 2e-5,
        }
    }

    /// Threshold in the NMOS frame at vbs, and `-dvth/dvbs` (the body-effect factor of gmbs).
    pub fn vth(&self, vbs: f64) -> (f64, f64) {
        let vto = self.vto * self.polarity;
        if self.gamma == 0.0 {
            return (vto, 0.0);
        }
        let sphi = self.phi.sqrt();
        let arg = self.phi - vbs;
        if arg > 1e-3 {
            let s = arg.sqrt();
            (vto + self.gamma * (s - sphi), self.gamma / (2.0 * s))
        } else {
            // Forward body bias: continue linearly.
            let s = 1e-3f64.sqrt();
            let d = self.gamma / (2.0 * s);
            (vto + self.gamma * (s - sphi) - d * (vbs - (self.phi - 1e-3)), d)
        }
    }
}

impl ModelParams for MosModel {
    fn set(&mut self, name: &str, v: f64) -> bool {
        match name {
            "vto" | "vt0" => self.vto = v,
            "kp" => self.kp = Some(v),
            "gamma" => self.gamma = v,
            "phi" => self.phi = v,
            "lambda" => self.lambda = v,
            "rd" => self.rd = v,
            "rs" => self.rs = v,
            "cbd" => self.cbd = v,
            "cbs" => self.cbs = v,
            "is" => self.is = v,
            "pb" => self.pb = v,
            "mj" => self.mj = v,
            "fc" => self.fc = v,
            "cgso" => self.cgso = v,
            "cgdo" => self.cgdo = v,
            "cgbo" => self.cgbo = v,
            "tox" => self.tox = v,
            "u0" | "uo" => self.u0 = v,
            "ld" => self.ld = v,
            "level" | "kf" | "af" | "tnom" | "nsub" | "nss" | "tpg" | "js" | "cj" | "cjsw" | "mjsw" | "rsh" | "xj" => {}
            _ => return false,
        }
        true
    }
}

/// Drain current of the channel, frame and mode already applied (vds >= 0).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Channel {
    pub ids: f64,
    pub gm: f64,
    pub gds: f64,
    pub gmbs: f64,
    /// 0 cutoff, 1 linear, 2 saturation.
    pub region: u8,
    pub vth: f64,
}

pub fn channel(m: &MosModel, w: f64, l: f64, vgs: f64, vds: f64, vbs: f64) -> Channel {
    let leff = (l - 2.0 * m.ld).max(1e-12);
    let beta = m.kp() * w / leff;
    let (vth, dvth_dvbs) = m.vth(vbs);
    let vgst = vgs - vth;
    if vgst <= 0.0 {
        return Channel { vth, ..Default::default() };
    }
    let cl = 1.0 + m.lambda * vds;
    let (ids, gm, gds, region) = if vds < vgst {
        let ids = beta * (vgst - vds / 2.0) * vds * cl;
        let gm = beta * vds * cl;
        let gds = beta * (vgst - vds) * cl + beta * (vgst - vds / 2.0) * vds * m.lambda;
        (ids, gm, gds, 1)
    } else {
        let ids = beta / 2.0 * vgst * vgst * cl;
        let gm = beta * vgst * cl;
        let gds = beta / 2.0 * vgst * vgst * m.lambda;
        (ids, gm, gds, 2)
    };
    Channel { ids, gm, gds, gmbs: gm * dvth_dvbs, region, vth }
}

/// Meyer gate capacitances (cgs, cgd, cgb) in the frame, mode applied, without overlap.
pub fn meyer(m: &MosModel, w: f64, l: f64, vgs: f64, vds: f64, vth: f64) -> (f64, f64, f64) {
    let leff = (l - 2.0 * m.ld).max(1e-12);
    let cox = m.cox() * w * leff;
    if cox == 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let vgst = vgs - vth;
    let phi = m.phi;
    if vgst <= -phi {
        (0.0, 0.0, cox)
    } else if vgst <= 0.0 {
        (2.0 / 3.0 * cox * (vgst / phi + 1.0), 0.0, -cox * vgst / phi)
    } else if vds >= vgst {
        (2.0 / 3.0 * cox, 0.0, 0.0)
    } else {
        let d = 2.0 * vgst - vds;
        let cgs = 2.0 / 3.0 * cox * (1.0 - ((vgst - vds) / d).powi(2));
        let cgd = 2.0 / 3.0 * cox * (1.0 - (vgst / d).powi(2));
        (cgs, cgd, 0.0)
    }
}

/// Bulk junction diode: current, conductance, charge, capacitance.
pub fn bulk_diode(m: &MosModel, v: f64, cj0: f64, vt: f64, gmin: f64) -> (f64, f64, f64, f64) {
    let (e, de) = exp_lim(v / vt);
    let i = m.is * (e - 1.0) + gmin * v;
    let g = m.is * de / vt + gmin;
    let (q, c) = depletion(v, cj0, m.pb, m.mj, m.fc);
    (i, g, q, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_derivatives() {
        let mut m = MosModel::new("n", 1.0);
        m.vto = 0.7;
        m.kp = Some(1e-4);
        m.gamma = 0.4;
        m.lambda = 0.02;
        let (w, l) = (10e-6, 1e-6);
        for (vgs, vds, vbs) in [(2.0, 0.3, -0.5), (2.0, 3.0, -1.0), (1.2, 0.05, 0.0)] {
            let o = channel(&m, w, l, vgs, vds, vbs);
            let h = 1e-7;
            let d = |a: Channel, b: Channel| (a.ids - b.ids) / (2.0 * h);
            let gm = d(channel(&m, w, l, vgs + h, vds, vbs), channel(&m, w, l, vgs - h, vds, vbs));
            let gds = d(channel(&m, w, l, vgs, vds + h, vbs), channel(&m, w, l, vgs, vds - h, vbs));
            let gmbs = d(channel(&m, w, l, vgs, vds, vbs + h), channel(&m, w, l, vgs, vds, vbs - h));
            let near = |x: f64, y: f64| (x - y).abs() <= 1e-4 * y.abs().max(1e-9);
            assert!(near(gm, o.gm) && near(gds, o.gds) && near(gmbs, o.gmbs), "{vgs} {vds} {vbs}");
        }
    }
}
