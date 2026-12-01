//! Closed-form line impedance. Every length in millimetres (only ratios matter), impedance in
//! ohms. Each formula cites its source; validity ranges are those the sources state.
//!
//! References:
//! - [HJ] E. Hammerstad and O. Jensen, "Accurate models for microstrip computer-aided design",
//!   IEEE MTT-S International Microwave Symposium Digest, 1980, pp. 407-409.
//! - [KJ] M. Kirschning and R. H. Jansen, "Accurate model for effective dielectric constant of
//!   microstrip with validity up to millimetre-wave frequencies", Electronics Letters 18(6), 1982.
//! - [IPC] IPC-2141A, "Design guide for high-speed controlled impedance circuit boards", 2004.
//! - [Cohn54] S. B. Cohn, "Characteristic impedance of the shielded-strip transmission line",
//!   IRE Trans. MTT 2(2), 1954 (exact conformal map, zero thickness).
//! - [Cohn55] S. B. Cohn, "Shielded coupled-strip transmission line", IRE Trans. MTT 3(5), 1955.
//! - [Wheeler] H. A. Wheeler, "Transmission-line properties of a strip line between parallel
//!   planes", IEEE Trans. MTT 26(11), 1978; as given in B. C. Wadell, "Transmission Line Design
//!   Handbook", Artech House, 1991, section 4.2.
//! - [Wadell] B. C. Wadell, "Transmission Line Design Handbook", Artech House, 1991.
//! - [GN] G. Ghione and C. U. Naldi, "Coplanar waveguides for MMIC applications: effect of upper
//!   shielding, conductor backing, finite-extent ground planes, and line-to-line coupling",
//!   IEEE Trans. MTT 35(3), 1987 (conductor-backed CPW, zero thickness); also [Wadell] 3.4.3.
//! - [Pozar] D. M. Pozar, "Microwave Engineering", 4th ed., Wiley, 2012, sections 3.7 and 3.8.

use crate::consts::ETA0;
use crate::elliptic::{k_ratio, k_ratio_k};
use std::f64::consts::{E, PI};

/// Impedance and effective permittivity of one line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub z0: f64,
    pub eps_eff: f64,
}

/// Modal impedances of a symmetric coupled pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pair {
    pub z_odd: f64,
    pub z_even: f64,
    pub eps_eff_odd: f64,
    pub eps_eff_even: f64,
}

impl Pair {
    pub fn z_diff(&self) -> f64 {
        2.0 * self.z_odd
    }
    pub fn z_comm(&self) -> f64 {
        0.5 * self.z_even
    }
}

// ---------------------------------------------------------------- microstrip

/// [HJ] eq. 2: impedance of a zero-thickness microstrip in air, u = w/h.
fn hj_z01(u: f64) -> f64 {
    let f = 6.0 + (2.0 * PI - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
    ETA0 / (2.0 * PI) * (f / u + (1.0 + 4.0 / (u * u)).sqrt()).ln()
}

/// [HJ] eqs. 3-5: static effective permittivity, zero thickness.
fn hj_eeff(u: f64, er: f64) -> f64 {
    let a = 1.0
        + (1.0 / 49.0) * ((u.powi(4) + (u / 52.0).powi(2)) / (u.powi(4) + 0.432)).ln()
        + (1.0 / 18.7) * (1.0 + (u / 18.1).powi(3)).ln();
    let b = 0.564 * ((er - 0.9) / (er + 3.0)).powf(0.053);
    (er + 1.0) / 2.0 + (er - 1.0) / 2.0 * (1.0 + 10.0 / u).powf(-a * b)
}

/// Microstrip by [HJ], with their strip-thickness correction (eqs. 6-8): accurate to about 0.2 %
/// for 0.01 <= w/h <= 100 and Dk <= 128 (static).
pub fn microstrip_hj(w: f64, h: f64, t: f64, er: f64) -> Line {
    let u = w / h;
    let (u1, ur) = if t > 0.0 {
        let tn = t / h;
        let coth = 1.0 / (6.517 * u).sqrt().tanh();
        let du1 = tn / PI * (1.0 + 4.0 * E / (tn * coth * coth)).ln();
        let dur = 0.5 * (1.0 + 1.0 / (er - 1.0).max(0.0).sqrt().cosh()) * du1;
        (u + du1, u + dur)
    } else {
        (u, u)
    };
    let eeff_r = hj_eeff(ur, er);
    let z0 = hj_z01(ur) / eeff_r.sqrt();
    let eps_eff = eeff_r * (hj_z01(u1) / hj_z01(ur)).powi(2);
    Line { z0, eps_eff }
}

/// Dispersion of the microstrip effective permittivity by [KJ]: `fn_ghz_mm` = f (GHz) * h (mm).
/// Valid for 0.1 <= w/h <= 100, 1 <= Dk <= 20, f*h <= 25 GHz mm; within 0.6 %.
pub fn microstrip_eeff_kj(eeff0: f64, er: f64, u: f64, f_hz: f64, h: f64) -> f64 {
    let fnh = f_hz * 1e-9 * h;
    if fnh <= 0.0 {
        return eeff0;
    }
    let p1 = 0.27488 + (0.6315 + 0.525 / (1.0 + 0.0157 * fnh).powi(20)) * u
        - 0.065683 * (-8.7513 * u).exp();
    let p2 = 0.33622 * (1.0 - (-0.03442 * er).exp());
    let p3 = 0.0363 * (-4.6 * u).exp() * (1.0 - (-(fnh / 38.7).powf(4.97)).exp());
    let p4 = 1.0 + 2.751 * (1.0 - (-(er / 15.916).powi(8)).exp());
    let p = p1 * p2 * ((0.1844 + p3 * p4) * fnh).powf(1.5763);
    er - (er - eeff0) / (1.0 + p)
}

/// [IPC] microstrip: `87 / sqrt(er + 1.41) * ln(5.98 h / (0.8 w + t))`, stated for
/// 0.1 < w/h < 2.0 and 1 < Dk < 15; a quick estimate (several percent).
pub fn microstrip_ipc(w: f64, h: f64, t: f64, er: f64) -> f64 {
    87.0 / (er + 1.41).sqrt() * (5.98 * h / (0.8 * w + t)).ln()
}

// ---------------------------------------------------------------- stripline

/// Centred zero-thickness stripline, exact conformal map [Cohn54]:
/// `Z = 30 pi / sqrt(er) * K(k)/K(k')`, `k = sech(pi w / 2b)`, `b` = plane spacing.
pub fn stripline_cohn(w: f64, b: f64, er: f64) -> f64 {
    let x = PI * w / (2.0 * b);
    let k = 1.0 / x.cosh();
    let kp = x.tanh();
    30.0 * PI / er.sqrt() * k_ratio(k, kp)
}

/// Centred stripline of finite thickness, [Wheeler] (accurate to 0.5 % for w/(b-t) < 10):
/// `b` is the plane-to-plane spacing, the strip sits in the middle.
pub fn stripline_wheeler(w: f64, b: f64, t: f64, er: f64) -> f64 {
    let x = t / b;
    let wp = if x > 0.0 {
        let m = 2.0 / (1.0 + (2.0 / 3.0) * x / (1.0 - x));
        let dw = x / (PI * (1.0 - x))
            * (1.0
                - 0.5 * ((x / (2.0 - x)).powi(2) + (0.0796 * x / (w / b + 1.1 * x)).powf(m)).ln());
        w / (b - t) + dw
    } else {
        w / b
    };
    let a = 8.0 / (PI * wp);
    30.0 / er.sqrt() * (1.0 + 4.0 / (PI * wp) * (a + (a * a + 6.27).sqrt())).ln()
}

/// Off-centre stripline: Cohn's parallel combination of two centred striplines with plane
/// spacings `2 h1 + t` and `2 h2 + t` ([Wadell] 4.2.3); `h1`, `h2` are the gaps from the strip
/// faces to each plane. A few percent for moderate offsets.
pub fn stripline_offset(w: f64, h1: f64, h2: f64, t: f64, er: f64) -> f64 {
    let z1 = stripline_wheeler(w, 2.0 * h1 + t, t, er);
    let z2 = stripline_wheeler(w, 2.0 * h2 + t, t, er);
    2.0 * z1 * z2 / (z1 + z2)
}

/// [IPC] centred stripline: `60 / sqrt(er) * ln(1.9 b / (0.8 w + t))`, for w/b < 0.35 and
/// t/b < 0.25.
pub fn stripline_ipc(w: f64, b: f64, t: f64, er: f64) -> f64 {
    60.0 / er.sqrt() * (1.9 * b / (0.8 * w + t)).ln()
}

// ---------------------------------------------------------------- coplanar

/// Conductor-backed coplanar waveguide (grounded CPW) with infinite side grounds, zero
/// thickness, [GN] / [Wadell] 3.4.3: strip `w`, gaps `s`, substrate `h` over a ground plane.
pub fn cpwg(w: f64, s: f64, h: f64, er: f64) -> Line {
    let k = w / (w + 2.0 * s);
    let k3 = (PI * w / (4.0 * h)).tanh() / (PI * (w + 2.0 * s) / (4.0 * h)).tanh();
    let r = k_ratio_k(k); // K(k)/K(k')
    let r3 = k_ratio_k(k3);
    let q = r3 / r; // K(k')/K(k) * K(k3)/K(k3')
    let eps_eff = (1.0 + er * q) / (1.0 + q);
    let z0 = 60.0 * PI / eps_eff.sqrt() / (r + r3);
    Line { z0, eps_eff }
}

/// Coplanar waveguide on an infinitely thick substrate, no backing ([Wadell] 3.4.1):
/// `Z = 30 pi / sqrt(eeff) * K(k')/K(k)`, `eeff = (er + 1)/2`. Used as a limit check.
pub fn cpw_thick(w: f64, s: f64, er: f64) -> Line {
    let k = w / (w + 2.0 * s);
    let eps_eff = (er + 1.0) / 2.0;
    Line {
        z0: 30.0 * PI / eps_eff.sqrt() / k_ratio_k(k),
        eps_eff,
    }
}

// ---------------------------------------------------------------- coupled lines

/// Edge-coupled centred stripline, zero thickness, exact [Cohn55]:
/// `ke = tanh(pi w/2b) tanh(pi (w+s)/2b)`, `ko = tanh(pi w/2b) coth(pi (w+s)/2b)`,
/// `Z = 30 pi / sqrt(er) * K(k')/K(k)` for each mode.
pub fn coupled_stripline_cohn(w: f64, s: f64, b: f64, er: f64) -> Pair {
    let a = (PI * w / (2.0 * b)).tanh();
    let c = (PI * (w + s) / (2.0 * b)).tanh();
    let z = |k: f64| 30.0 * PI / er.sqrt() / k_ratio_k(k);
    Pair {
        z_odd: z(a / c),
        z_even: z(a * c),
        eps_eff_odd: er,
        eps_eff_even: er,
    }
}

/// Edge-coupled stripline with thickness: [Cohn55] scaled by the [Wheeler] thickness ratio
/// `Z(t) / Z(0)` of the single strip (an engineering correction; use the field solver when the
/// strip is thick against the plane spacing).
pub fn coupled_stripline(w: f64, s: f64, b: f64, t: f64, er: f64) -> Pair {
    let p = coupled_stripline_cohn(w, s, b, er);
    let r = stripline_wheeler(w, b, t, er) / stripline_wheeler(w, b, 0.0, er);
    Pair {
        z_odd: p.z_odd * r,
        z_even: p.z_even * r,
        ..p
    }
}

/// [IPC] edge-coupled microstrip: `Zdiff = 2 Z0 (1 - 0.48 exp(-0.96 s/h))`, with Z0 from [HJ]
/// (IPC uses its own Z0; HJ is the better single-line value). Stated for 0.1 < w/h < 2 and
/// 0.2 < s/h < 3; expect several percent.
pub fn diff_microstrip_ipc(w: f64, s: f64, h: f64, t: f64, er: f64) -> f64 {
    2.0 * microstrip_hj(w, h, t, er).z0 * (1.0 - 0.48 * (-0.96 * s / h).exp())
}

/// [IPC] edge-coupled stripline: `Zdiff = 2 Z0 (1 - 0.347 exp(-2.9 s/b))`.
pub fn diff_stripline_ipc(w: f64, s: f64, b: f64, t: f64, er: f64) -> f64 {
    2.0 * stripline_wheeler(w, b, t, er) * (1.0 - 0.347 * (-2.9 * s / b).exp())
}

// ---------------------------------------------------------------- synthesis references

/// [Pozar] eq. 3.197: microstrip w/h for a target Z0 (Wheeler/Hammerstad synthesis, about 1 %).
pub fn pozar_microstrip_wh(z0: f64, er: f64) -> f64 {
    let a = z0 / 60.0 * ((er + 1.0) / 2.0).sqrt() + (er - 1.0) / (er + 1.0) * (0.23 + 0.11 / er);
    let b = 377.0 * PI / (2.0 * z0 * er.sqrt());
    let narrow = 8.0 * a.exp() / ((2.0 * a).exp() - 2.0);
    if narrow < 2.0 {
        narrow
    } else {
        2.0 / PI
            * (b - 1.0 - (2.0 * b - 1.0).ln()
                + (er - 1.0) / (2.0 * er) * ((b - 1.0).ln() + 0.39 - 0.61 / er))
    }
}

/// [Pozar] eq. 3.181: microstrip effective permittivity (zero thickness).
pub fn pozar_microstrip_eeff(wh: f64, er: f64) -> f64 {
    (er + 1.0) / 2.0 + (er - 1.0) / 2.0 / (1.0 + 12.0 / wh).sqrt()
}
