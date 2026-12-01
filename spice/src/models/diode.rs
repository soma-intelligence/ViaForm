//! Junction diode: Shockley law with emission coefficient, optional reverse breakdown,
//! series resistance, depletion charge and transit-time diffusion charge.

use super::{ModelParams, depletion, exp_lim};

#[derive(Debug, Clone, PartialEq)]
pub struct DiodeModel {
    pub name: String,
    /// Saturation current (A).
    pub is: f64,
    /// Emission coefficient.
    pub n: f64,
    /// Series resistance (ohm).
    pub rs: f64,
    /// Zero-bias junction capacitance (F).
    pub cjo: f64,
    /// Junction potential (V).
    pub vj: f64,
    /// Grading coefficient.
    pub m: f64,
    /// Forward-bias depletion capacitance coefficient.
    pub fc: f64,
    /// Transit time (s).
    pub tt: f64,
    /// Reverse breakdown voltage (V, infinite when not given).
    pub bv: f64,
    /// Current at breakdown voltage (A).
    pub ibv: f64,
}

impl DiodeModel {
    pub fn new(name: &str) -> Self {
        DiodeModel {
            name: name.to_string(),
            is: 1e-14,
            n: 1.0,
            rs: 0.0,
            cjo: 0.0,
            vj: 1.0,
            m: 0.5,
            fc: 0.5,
            tt: 0.0,
            bv: f64::INFINITY,
            ibv: 1e-3,
        }
    }
}

impl ModelParams for DiodeModel {
    fn set(&mut self, name: &str, v: f64) -> bool {
        match name {
            "is" => self.is = v,
            "n" => self.n = v,
            "rs" => self.rs = v,
            "cjo" | "cj0" | "cj" => self.cjo = v,
            "vj" | "pb" => self.vj = v,
            "m" | "mj" => self.m = v,
            "fc" => self.fc = v,
            "tt" => self.tt = v,
            "bv" => self.bv = v,
            "ibv" => self.ibv = v,
            "level" | "eg" | "xti" | "kf" | "af" | "tnom" => {}
            _ => return false,
        }
        true
    }
}

/// Diode operating point at junction voltage `vd`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiodeOp {
    pub id: f64,
    pub gd: f64,
    pub q: f64,
    pub c: f64,
}

/// `area` scales currents and capacitance; `gmin` is added in parallel.
pub fn eval(m: &DiodeModel, area: f64, vd: f64, vt: f64, gmin: f64) -> DiodeOp {
    let nvt = m.n * vt;
    let is = m.is * area;
    let (e, de) = exp_lim(vd / nvt);
    let mut id = is * (e - 1.0);
    let mut gd = is * de / nvt;
    if m.bv.is_finite() {
        let (eb, deb) = exp_lim(-(vd + m.bv) / nvt);
        id -= m.ibv * area * eb;
        gd += m.ibv * area * deb / nvt;
    }
    let (qj, cj) = depletion(vd, m.cjo * area, m.vj, m.m, m.fc);
    let q = qj + m.tt * id;
    let c = cj + m.tt * gd;
    DiodeOp { id: id + gmin * vd, gd: gd + gmin, q, c }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conductance_matches_slope() {
        let mut m = DiodeModel::new("d");
        m.bv = 50.0;
        m.tt = 1e-9;
        m.cjo = 2e-12;
        let vt = 0.025852;
        for v in [-50.5, -10.0, 0.0, 0.5, 0.7] {
            let h = 1e-7;
            let a = eval(&m, 1.0, v + h, vt, 0.0);
            let b = eval(&m, 1.0, v - h, vt, 0.0);
            let o = eval(&m, 1.0, v, vt, 0.0);
            let g = (a.id - b.id) / (2.0 * h);
            assert!((g - o.gd).abs() <= 1e-5 * o.gd.abs() + 1e-18, "v={v}: {g} vs {}", o.gd);
            let c = (a.q - b.q) / (2.0 * h);
            assert!((c - o.c).abs() <= 1e-5 * o.c.abs() + 1e-20, "v={v}: {c} vs {}", o.c);
        }
        let bd = eval(&m, 1.0, -50.0, vt, 0.0);
        assert!((bd.id + 1e-3).abs() < 1e-6);
    }
}
