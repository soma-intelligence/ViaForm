//! Bipolar transistor, simplified Gummel-Poon (Gummel and Poon 1970, in the form given by
//! Massobrio and Antognetti, "Semiconductor Device Modeling with SPICE"): transport current
//! divided by the normalised base charge `qb` (Early effect through VAF/VAR, high injection
//! through IKF/IKR), non-ideal base currents ISE/NE and ISC/NC, depletion charges of both
//! junctions and transit-time diffusion charges. With default parameters it is the
//! transport form of Ebers-Moll.
//!
//! Everything is in the NPN frame; the caller applies the PNP polarity.

use super::{ModelParams, depletion, exp_lim};

#[derive(Debug, Clone, PartialEq)]
pub struct BjtModel {
    pub name: String,
    /// +1 NPN, -1 PNP.
    pub polarity: f64,
    pub is: f64,
    pub bf: f64,
    pub br: f64,
    pub nf: f64,
    pub nr: f64,
    /// Forward and reverse Early voltages (infinite when not given).
    pub vaf: f64,
    pub var: f64,
    /// Forward and reverse knee currents (infinite when not given).
    pub ikf: f64,
    pub ikr: f64,
    pub ise: f64,
    pub ne: f64,
    pub isc: f64,
    pub nc: f64,
    pub rb: f64,
    pub re: f64,
    pub rc: f64,
    pub cje: f64,
    pub vje: f64,
    pub mje: f64,
    pub cjc: f64,
    pub vjc: f64,
    pub mjc: f64,
    pub tf: f64,
    pub tr: f64,
    pub fc: f64,
}

impl BjtModel {
    pub fn new(name: &str, polarity: f64) -> Self {
        BjtModel {
            name: name.to_string(),
            polarity,
            is: 1e-16,
            bf: 100.0,
            br: 1.0,
            nf: 1.0,
            nr: 1.0,
            vaf: f64::INFINITY,
            var: f64::INFINITY,
            ikf: f64::INFINITY,
            ikr: f64::INFINITY,
            ise: 0.0,
            ne: 1.5,
            isc: 0.0,
            nc: 2.0,
            rb: 0.0,
            re: 0.0,
            rc: 0.0,
            cje: 0.0,
            vje: 0.75,
            mje: 0.33,
            cjc: 0.0,
            vjc: 0.75,
            mjc: 0.33,
            tf: 0.0,
            tr: 0.0,
            fc: 0.5,
        }
    }
}

impl ModelParams for BjtModel {
    fn set(&mut self, name: &str, v: f64) -> bool {
        let inf_if_zero = |v: f64| if v == 0.0 { f64::INFINITY } else { v };
        match name {
            "is" => self.is = v,
            "bf" => self.bf = v,
            "br" => self.br = v,
            "nf" => self.nf = v,
            "nr" => self.nr = v,
            "vaf" | "va" => self.vaf = inf_if_zero(v),
            "var" | "vb" => self.var = inf_if_zero(v),
            "ikf" | "ik" => self.ikf = inf_if_zero(v),
            "ikr" => self.ikr = inf_if_zero(v),
            "ise" => self.ise = v,
            "ne" => self.ne = v,
            "isc" => self.isc = v,
            "nc" => self.nc = v,
            "rb" => self.rb = v,
            "re" => self.re = v,
            "rc" => self.rc = v,
            "cje" => self.cje = v,
            "vje" | "pe" => self.vje = v,
            "mje" | "me" => self.mje = v,
            "cjc" => self.cjc = v,
            "vjc" | "pc" => self.vjc = v,
            "mjc" | "mc" => self.mjc = v,
            "tf" => self.tf = v,
            "tr" => self.tr = v,
            "fc" => self.fc = v,
            // Accepted and ignored (temperature, noise, substrate, excess phase, quasi-saturation).
            "level" | "eg" | "xti" | "xtb" | "kf" | "af" | "tnom" | "irb" | "rbm" | "xtf" | "vtf" | "itf"
            | "ptf" | "xcjc" | "cjs" | "vjs" | "mjs" | "ccs" | "ns" | "iss" | "mfg" | "vceo" | "icrating"
            | "type" => {}
            _ => return false,
        }
        true
    }
}

/// Operating point in the NPN frame: terminal currents into the collector and base and
/// their derivatives with respect to vbe and vbc; junction charges and capacitances.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BjtOp {
    pub ic: f64,
    pub ib: f64,
    pub dic_dvbe: f64,
    pub dic_dvbc: f64,
    pub dib_dvbe: f64,
    pub dib_dvbc: f64,
    pub qbe: f64,
    pub cbe: f64,
    pub qbc: f64,
    pub cbc: f64,
    /// Transconductance and output conductance at the point, for reports.
    pub gm: f64,
}

pub fn eval(m: &BjtModel, area: f64, vbe: f64, vbc: f64, vt: f64, gmin: f64) -> BjtOp {
    let is = m.is * area;
    let (ef, def) = exp_lim(vbe / (m.nf * vt));
    let (er, der) = exp_lim(vbc / (m.nr * vt));
    let i_f = is * (ef - 1.0);
    let gif = is * def / (m.nf * vt);
    let i_r = is * (er - 1.0);
    let gir = is * der / (m.nr * vt);

    // Normalised base charge.
    let inv = 1.0 - vbe / m.var - vbc / m.vaf;
    let inv = inv.max(1e-3);
    let q1 = 1.0 / inv;
    let dq1_dvbe = q1 * q1 / m.var;
    let dq1_dvbc = q1 * q1 / m.vaf;
    let ikf = m.ikf * area;
    let ikr = m.ikr * area;
    let q2 = i_f / ikf + i_r / ikr;
    let dq2_dvbe = gif / ikf;
    let dq2_dvbc = gir / ikr;
    let s = (1.0 + 4.0 * q2).max(1e-12).sqrt();
    let qb = q1 * (1.0 + s) / 2.0;
    let dqb_dvbe = dq1_dvbe * qb / q1 + q1 * dq2_dvbe / s;
    let dqb_dvbc = dq1_dvbc * qb / q1 + q1 * dq2_dvbc / s;

    let it = (i_f - i_r) / qb;
    let dit_dvbe = (gif - it * dqb_dvbe) / qb;
    let dit_dvbc = (-gir - it * dqb_dvbc) / qb;

    // Non-ideal base currents.
    let (ile, gle) = if m.ise > 0.0 {
        let (e, de) = exp_lim(vbe / (m.ne * vt));
        (m.ise * area * (e - 1.0), m.ise * area * de / (m.ne * vt))
    } else {
        (0.0, 0.0)
    };
    let (ilc, glc) = if m.isc > 0.0 {
        let (e, de) = exp_lim(vbc / (m.nc * vt));
        (m.isc * area * (e - 1.0), m.isc * area * de / (m.nc * vt))
    } else {
        (0.0, 0.0)
    };

    let ibe = i_f / m.bf + ile + gmin * vbe;
    let gbe = gif / m.bf + gle + gmin;
    let ibc = i_r / m.br + ilc + gmin * vbc;
    let gbc = gir / m.br + glc + gmin;

    let ic = it - ibc;
    let ib = ibe + ibc;

    let (qde, cde) = depletion(vbe, m.cje * area, m.vje, m.mje, m.fc);
    let (qdc, cdc) = depletion(vbc, m.cjc * area, m.vjc, m.mjc, m.fc);

    BjtOp {
        ic,
        ib,
        dic_dvbe: dit_dvbe,
        dic_dvbc: dit_dvbc - gbc,
        dib_dvbe: gbe,
        dib_dvbc: gbc,
        qbe: qde + m.tf * i_f,
        cbe: cde + m.tf * gif,
        qbc: qdc + m.tr * i_r,
        cbc: cdc + m.tr * gir,
        gm: dit_dvbe,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jacobian_matches_finite_differences() {
        let mut m = BjtModel::new("q", 1.0);
        m.vaf = 80.0;
        m.var = 20.0;
        m.ikf = 0.05;
        m.ikr = 0.01;
        m.ise = 1e-14;
        m.isc = 1e-13;
        let vt = 0.025852;
        for (vbe, vbc) in [(0.65, -3.0), (0.75, 0.6), (0.2, -0.2), (0.8, -0.5)] {
            let o = eval(&m, 1.0, vbe, vbc, vt, 1e-12);
            let h = 1e-7;
            let a = eval(&m, 1.0, vbe + h, vbc, vt, 1e-12);
            let b = eval(&m, 1.0, vbe - h, vbc, vt, 1e-12);
            let c = eval(&m, 1.0, vbe, vbc + h, vt, 1e-12);
            let d = eval(&m, 1.0, vbe, vbc - h, vt, 1e-12);
            let near = |x: f64, y: f64| (x - y).abs() <= 1e-4 * y.abs().max(1e-9);
            assert!(near((a.ic - b.ic) / (2.0 * h), o.dic_dvbe));
            assert!(near((c.ic - d.ic) / (2.0 * h), o.dic_dvbc));
            assert!(near((a.ib - b.ib) / (2.0 * h), o.dib_dvbe));
            assert!(near((c.ib - d.ib) / (2.0 * h), o.dib_dvbc));
        }
    }
}
