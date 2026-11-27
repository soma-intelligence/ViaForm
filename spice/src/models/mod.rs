//! Device models from the published literature: Shockley diode with series resistance,
//! depletion and diffusion charge; simplified Gummel-Poon bipolar transistor (Ebers-Moll
//! when the high-level and Early parameters are left at their defaults); Shichman-Hodges
//! MOSFET (SPICE level 1) with Meyer gate capacitances.
//!
//! Each model has a pure `eval` that returns currents, conductances and charges at given
//! junction voltages; the analyses stamp them (Newton, AC small signal, noise).

pub mod bjt;
pub mod diode;
pub mod mosfet;

pub use bjt::BjtModel;
pub use diode::DiodeModel;
pub use mosfet::MosModel;

/// Boltzmann constant (J/K).
pub const BOLTZMANN: f64 = 1.380_649e-23;
/// Elementary charge (C).
pub const CHARGE: f64 = 1.602_176_634e-19;

/// kT/q at `temp_c` degrees Celsius.
pub fn thermal_voltage(temp_c: f64) -> f64 {
    BOLTZMANN * (temp_c + 273.15) / CHARGE
}

/// Largest exponent argument used as is; beyond it the exponential continues linearly so
/// that a wild Newton guess cannot overflow.
const EXP_MAX: f64 = 80.0;

/// exp(x) and its derivative, linearised above `EXP_MAX`.
pub fn exp_lim(x: f64) -> (f64, f64) {
    if x > EXP_MAX {
        let e = EXP_MAX.exp();
        (e * (1.0 + x - EXP_MAX), e)
    } else {
        let e = x.exp();
        (e, e)
    }
}

/// Critical voltage of a junction: above it the Newton step is limited (Nagel 1975).
pub fn vcrit(is: f64, nvt: f64) -> f64 {
    nvt * (nvt / (std::f64::consts::SQRT_2 * is)).ln()
}

/// Junction voltage limiting (Nagel 1975): a step into strong forward bias follows the
/// logarithm of the current instead of the voltage. Returns the limited voltage and whether
/// it changed.
pub fn pnjlim(vnew: f64, vold: f64, nvt: f64, vcrit: f64) -> (f64, bool) {
    if vnew > vcrit && (vnew - vold).abs() > 2.0 * nvt {
        if vold > 0.0 {
            let arg = 1.0 + (vnew - vold) / nvt;
            if arg > 0.0 { (vold + nvt * arg.ln(), true) } else { (vcrit, true) }
        } else {
            (nvt * (vnew / nvt).ln(), true)
        }
    } else {
        (vnew, false)
    }
}

/// Depletion charge and capacitance of a junction: `cj0 (1 - v/vj)^-m` below `fc vj`,
/// continued linearly in capacitance above it. Returns (charge, capacitance).
pub fn depletion(v: f64, cj0: f64, vj: f64, m: f64, fc: f64) -> (f64, f64) {
    if cj0 == 0.0 {
        return (0.0, 0.0);
    }
    let vfc = fc * vj;
    let low = |v: f64| {
        let arg = 1.0 - v / vj;
        let s = arg.powf(-m);
        let q = if (m - 1.0).abs() < 1e-12 {
            -cj0 * vj * arg.ln()
        } else {
            cj0 * vj / (1.0 - m) * (1.0 - arg * s)
        };
        (q, cj0 * s)
    };
    if v < vfc {
        low(v)
    } else {
        // Charge at vfc, then the linear capacitance extension.
        let (q0, _) = low(vfc);
        let f1 = (1.0 - fc).powf(-(1.0 + m));
        let f2 = 1.0 - fc * (1.0 + m);
        let c = cj0 * f1 * (f2 + m * v / vj);
        let q = q0 + cj0 * f1 * (f2 * (v - vfc) + m / (2.0 * vj) * (v * v - vfc * vfc));
        (q, c)
    }
}

/// Sets one model parameter by (lower-case) name; returns false if the name is unknown.
pub trait ModelParams {
    fn set(&mut self, name: &str, value: f64) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depletion_is_continuous_and_consistent() {
        let (cj0, vj, m, fc) = (1e-12, 0.8, 0.4, 0.5);
        let (qa, ca) = depletion(0.4 - 1e-9, cj0, vj, m, fc);
        let (qb, cb) = depletion(0.4 + 1e-9, cj0, vj, m, fc);
        assert!((qa - qb).abs() < 1e-20 && (ca - cb).abs() < 1e-18);
        // dq/dv equals c on both sides.
        for v in [-2.0, 0.1, 0.6, 1.2] {
            let h = 1e-6;
            let num = (depletion(v + h, cj0, vj, m, fc).0 - depletion(v - h, cj0, vj, m, fc).0) / (2.0 * h);
            let c = depletion(v, cj0, vj, m, fc).1;
            assert!((num - c).abs() < 1e-6 * c, "v={v} {num} {c}");
        }
    }

    #[test]
    fn limiting_follows_log() {
        let nvt = 0.025852;
        let vc = vcrit(1e-14, nvt);
        let (v, lim) = pnjlim(5.0, 0.6, nvt, vc);
        assert!(lim && v < 0.8);
        assert_eq!(pnjlim(0.3, 0.29, nvt, vc), (0.3, false));
    }
}
