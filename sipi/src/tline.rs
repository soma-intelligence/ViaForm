//! Transmission lines: a single lossy line with frequency-dependent RLGC, and a symmetric
//! coupled pair solved by even and odd modes.
//!
//! The line is described by what a stackup solver hands over: the characteristic impedance
//! and the delay per metre at a reference frequency, the length, and the losses. Conductor
//! loss is a DC resistance plus a skin-effect term growing as the square root of frequency
//! (optionally raised by the Hammerstad roughness factor). Dielectric loss uses the causal
//! wideband Debye model of Djordjevic and Sarkar fitted to a loss tangent at one frequency, so
//! the capacitance and conductance both change with frequency and the line stays causal.

use crate::math::{C64, CMat, MU0};
use crate::sparams::{SParams, block_abcd_to_s};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::f64::consts::{LN_10, PI};

/// Annealed copper conductivity, S/m.
pub const COPPER_SIGMA: f64 = 5.8e7;

/// Causal dielectric loss (Djordjevic-Sarkar), fitted to `df` at `f_ref`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Dielectric {
    /// Loss tangent at `f_ref`.
    pub df: f64,
    /// Frequency where `df` (and the line's `z0` and delay) are given, Hz.
    #[serde(default = "default_f_ref")]
    pub f_ref: f64,
    /// Lower pole bound, log10 of angular frequency in rad/s.
    #[serde(default = "default_m1")]
    pub m1: f64,
    /// Upper pole bound, log10 of angular frequency in rad/s.
    #[serde(default = "default_m2")]
    pub m2: f64,
}

fn default_f_ref() -> f64 {
    1e9
}
fn default_m1() -> f64 {
    4.0
}
fn default_m2() -> f64 {
    12.0
}

impl Dielectric {
    /// Complex relative permittivity normalised to 1 (real part) at `f_ref`:
    /// `eps(f) / eps'(f_ref)`. The imaginary part is negative (loss).
    pub fn normalized(&self, f: f64) -> C64 {
        let w = 2.0 * PI * f;
        let wr = 2.0 * PI * self.f_ref;
        let (w1, w2) = (10f64.powf(self.m1), 10f64.powf(self.m2));
        // eps(w) = eps_inf + k log10((w2 + jw) / (w1 + jw)), k = d_eps / span.
        let arg_ref = (wr / w2).atan() - (wr / w1).atan();
        // Choose eps'(f_ref) = 1: then Im = -df at f_ref.
        let k = -self.df * LN_10 / arg_ref;
        let mag_ref = ((w2 * w2 + wr * wr) / (w1 * w1 + wr * wr)).sqrt().log10();
        let eps_inf = 1.0 - k * mag_ref;
        let ratio = C64::new(w2, w) / C64::new(w1, w);
        let lg = ratio.ln() / LN_10;
        C64::real(eps_inf) + lg.scale(k)
    }
}

/// Surface roughness for the Hammerstad factor.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Roughness {
    /// RMS surface roughness, m.
    pub rms: f64,
    /// Conductivity used for the skin depth, S/m.
    #[serde(default = "default_sigma")]
    pub sigma: f64,
}

fn default_sigma() -> f64 {
    COPPER_SIGMA
}

/// Skin depth `sqrt(1 / (pi f mu0 sigma))`, m.
pub fn skin_depth(f: f64, sigma: f64) -> f64 {
    (1.0 / (PI * f * MU0 * sigma)).sqrt()
}

impl Roughness {
    /// Hammerstad factor `1 + (2/pi) atan(1.4 (rms / delta)^2)`, between 1 and 2.
    pub fn factor(&self, f: f64) -> f64 {
        if f <= 0.0 {
            return 1.0;
        }
        let r = self.rms / skin_depth(f, self.sigma);
        1.0 + 2.0 / PI * (1.4 * r * r).atan()
    }
}

/// Conductor loss per metre.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Conductor {
    /// DC resistance, ohm/m (signal plus return).
    #[serde(default)]
    pub r_dc: f64,
    /// Skin-effect resistance at 1 GHz, ohm/m; scales as `sqrt(f)`.
    #[serde(default)]
    pub r_ac_1ghz: f64,
    #[serde(default)]
    pub roughness: Option<Roughness>,
}

impl Conductor {
    /// Rectangular trace estimate: DC from `sigma w t`, skin term from the surface resistance
    /// over the trace perimeter (return path not counted, a mild underestimate).
    pub fn from_trace(width: f64, thickness: f64, sigma: f64) -> Self {
        let rs_1g = (PI * 1e9 * MU0 / sigma).sqrt();
        Conductor {
            r_dc: 1.0 / (sigma * width * thickness),
            r_ac_1ghz: rs_1g / (2.0 * (width + thickness)),
            roughness: None,
        }
    }

    /// Series internal impedance per metre at `f`.
    pub fn impedance(&self, f: f64) -> C64 {
        let mut rac = self.r_ac_1ghz * (f.max(0.0) / 1e9).sqrt();
        if let Some(r) = &self.roughness {
            rac *= r.factor(f);
        }
        C64::new((self.r_dc * self.r_dc + rac * rac).sqrt(), rac)
    }
}

/// A uniform line as a stackup solver describes it.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LineSpec {
    /// Characteristic impedance (lossless part) at the reference frequency, ohm.
    pub z0: f64,
    /// Propagation delay per metre at the reference frequency, s/m (6.7 ns/m for eps_eff 4).
    pub delay_per_m: f64,
    /// Length, m.
    pub length: f64,
    #[serde(default)]
    pub conductor: Conductor,
    #[serde(default)]
    pub dielectric: Option<Dielectric>,
}

/// Per-unit-length parameters and derived figures at one frequency.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rlgc {
    pub f: f64,
    /// ohm/m
    pub r: f64,
    /// H/m
    pub l: f64,
    /// S/m
    pub g: f64,
    /// F/m
    pub c: f64,
    /// Characteristic impedance `[re, im]`, ohm.
    pub zc: [f64; 2],
    /// Attenuation, dB/m.
    pub loss_db_per_m: f64,
    /// Phase delay, s/m.
    pub phase_delay_per_m: f64,
}

impl LineSpec {
    pub fn lossless(z0: f64, delay_per_m: f64, length: f64) -> Self {
        LineSpec { z0, delay_per_m, length, conductor: Conductor::default(), dielectric: None }
    }

    /// Total one-way delay at the reference frequency, s.
    pub fn delay(&self) -> f64 {
        self.delay_per_m * self.length
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(self.z0 > 0.0 && self.z0.is_finite()) {
            return Err(format!("line z0 must be positive, got {}", self.z0));
        }
        if !(self.delay_per_m > 0.0 && self.delay_per_m.is_finite()) {
            return Err(format!("line delay_per_m must be positive, got {}", self.delay_per_m));
        }
        if !(self.length >= 0.0 && self.length.is_finite()) {
            return Err(format!("line length must be zero or positive, got {}", self.length));
        }
        if self.conductor.r_dc < 0.0 || self.conductor.r_ac_1ghz < 0.0 {
            return Err("conductor resistances must not be negative".into());
        }
        if let Some(d) = &self.dielectric
            && (d.df < 0.0 || d.f_ref <= 0.0 || d.m2 <= d.m1)
        {
            return Err("dielectric needs df >= 0, f_ref > 0 and m2 > m1".into());
        }
        Ok(())
    }

    /// Series impedance and shunt admittance per metre, `(Z, Y)`.
    pub fn zy(&self, f: f64) -> (C64, C64) {
        let w = 2.0 * PI * f;
        let l_ext = self.delay_per_m * self.z0;
        let c_ref = self.delay_per_m / self.z0;
        let z = self.conductor.impedance(f) + C64::new(0.0, w * l_ext);
        let eps = self.dielectric.as_ref().map_or(C64::ONE, |d| d.normalized(f));
        let y = C64::new(0.0, w * c_ref) * eps;
        (z, y)
    }

    pub fn rlgc(&self, f: f64) -> Rlgc {
        let w = 2.0 * PI * f;
        let (z, y) = self.zy(f);
        let (zc, gamma) = if f > 0.0 {
            let g = (z * y).sqrt();
            (z / g, g)
        } else {
            (C64::real(self.z0), C64::ZERO)
        };
        Rlgc {
            f,
            r: z.re,
            l: if w > 0.0 { z.im / w } else { self.delay_per_m * self.z0 },
            g: y.re,
            c: if w > 0.0 { y.im / w } else { self.delay_per_m / self.z0 },
            zc: [zc.re, zc.im],
            loss_db_per_m: 20.0 / LN_10 * gamma.re,
            phase_delay_per_m: if w > 0.0 { gamma.im / w } else { self.delay_per_m },
        }
    }

    /// ABCD matrix of the whole line at `f`.
    pub fn abcd(&self, f: f64) -> CMat {
        let (z, y) = self.zy(f);
        line_abcd(z, y, self.length)
    }

    /// Two-port S parameters over `freqs` with reference `z_ref`.
    pub fn sparams(&self, freqs: &[f64], z_ref: f64) -> SParams {
        let mut sp = SParams::new(z_ref, 2);
        for &f in freqs {
            sp.push(f, crate::sparams::abcd_to_s(&self.abcd(f), z_ref));
        }
        sp
    }
}

/// ABCD of a line of per-metre `z`, `y` and length `len`. At zero admittance (DC) it is the
/// series resistance alone.
pub fn line_abcd(z: C64, y: C64, len: f64) -> CMat {
    if y.abs() == 0.0 {
        return CMat::from_rows(&[vec![C64::ONE, z.scale(len)], vec![C64::ZERO, C64::ONE]]);
    }
    let gamma = (z * y).sqrt();
    let zc = z / gamma;
    let gl = gamma.scale(len);
    let (ch, sh) = (gl.cosh(), gl.sinh());
    CMat::from_rows(&[vec![ch, zc * sh], vec![sh / zc, ch]])
}

/// A symmetric coupled pair described by its even and odd modes.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CoupledSpec {
    /// Even-mode impedance (one line, both driven alike), ohm.
    pub z_even: f64,
    /// Odd-mode impedance (one line, driven opposite), ohm. Differential impedance is `2 z_odd`.
    pub z_odd: f64,
    /// Even-mode delay, s/m.
    pub delay_even_per_m: f64,
    /// Odd-mode delay, s/m (equal to the even one in a homogeneous stripline).
    pub delay_odd_per_m: f64,
    pub length: f64,
    /// Same loss applied to both modes.
    #[serde(default)]
    pub conductor: Conductor,
    #[serde(default)]
    pub dielectric: Option<Dielectric>,
}

/// Closed-form crosstalk figures for a matched pair.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CrosstalkEstimate {
    /// Differential impedance `2 z_odd`, ohm.
    pub z_diff: f64,
    /// Common-mode impedance `z_even / 2`, ohm.
    pub z_common: f64,
    /// Impedance that matches each line alone, `sqrt(z_even z_odd)`, ohm.
    pub z_single: f64,
    /// Coupling coefficient `(ze - zo) / (ze + zo)`.
    pub k: f64,
    /// Saturated near-end crosstalk, fraction of the aggressor step (`k / 2`).
    pub next: f64,
    /// Far-end crosstalk peak for `rise_time`, fraction of the step (negative when the odd mode
    /// is faster, as on microstrip).
    pub fext: f64,
    /// Rise time used for `fext`, s.
    pub rise_time: f64,
}

impl CoupledSpec {
    fn mode(&self, odd: bool) -> LineSpec {
        LineSpec {
            z0: if odd { self.z_odd } else { self.z_even },
            delay_per_m: if odd { self.delay_odd_per_m } else { self.delay_even_per_m },
            length: self.length,
            conductor: self.conductor.clone(),
            dielectric: self.dielectric.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.mode(false).validate()?;
        self.mode(true).validate()?;
        if self.z_odd > self.z_even {
            return Err(format!("z_odd ({}) above z_even ({}) is not a coupled pair", self.z_odd, self.z_even));
        }
        Ok(())
    }

    /// Four-port S matrix at `f`, ports `1 = A near, 2 = A far, 3 = B near, 4 = B far`.
    pub fn s_at(&self, f: f64, z_ref: f64) -> CMat {
        let e = self.mode(false).abcd(f);
        let o = self.mode(true).abcd(f);
        // V_A = Ve + Vo, V_B = Ve - Vo; same map for the mode currents (Ie = (IA + IB) / 2).
        let t = CMat::from_rows(&[vec![C64::ONE, C64::ONE], vec![C64::ONE, C64::real(-1.0)]]);
        let t_inv = t.scale(C64::real(0.5));
        let diag = |i: usize, j: usize| {
            CMat::from_rows(&[vec![e.get(i, j), C64::ZERO], vec![C64::ZERO, o.get(i, j)]])
        };
        let blk = |i, j| t.mul(&diag(i, j)).mul(&t_inv);
        let s = block_abcd_to_s(&blk(0, 0), &blk(0, 1), &blk(1, 0), &blk(1, 1), z_ref)
            .unwrap_or_else(|| CMat::zeros(4, 4));
        // block order [A_n, B_n, A_f, B_f] -> [A_n, A_f, B_n, B_f]
        let map = [0usize, 2, 1, 3];
        let mut out = CMat::zeros(4, 4);
        for i in 0..4 {
            for j in 0..4 {
                out.set(i, j, s.get(map[i], map[j]));
            }
        }
        out
    }

    pub fn sparams(&self, freqs: &[f64], z_ref: f64) -> SParams {
        let mut sp = SParams::new(z_ref, 4);
        for &f in freqs {
            sp.push(f, self.s_at(f, z_ref));
        }
        sp
    }

    pub fn crosstalk(&self, rise_time: f64) -> CrosstalkEstimate {
        let (ze, zo) = (self.z_even, self.z_odd);
        let k = (ze - zo) / (ze + zo);
        let dt = self.length * (self.delay_odd_per_m - self.delay_even_per_m);
        let fext = if rise_time > 0.0 { (dt / (2.0 * rise_time)).clamp(-0.5, 0.5) } else { 0.0 };
        CrosstalkEstimate {
            z_diff: 2.0 * zo,
            z_common: ze / 2.0,
            z_single: (ze * zo).sqrt(),
            k,
            next: k / 2.0,
            fext,
            rise_time,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ds_model_matches_df_at_reference_and_is_flat_ish() {
        let d = Dielectric { df: 0.02, f_ref: 1e9, m1: 4.0, m2: 12.0 };
        let e = d.normalized(1e9);
        assert!((e.re - 1.0).abs() < 1e-12);
        assert!((-e.im / e.re - 0.02).abs() < 1e-12);
        // Dk drops slowly with frequency, loss tangent stays close to flat over the band.
        let lo = d.normalized(1e7);
        let hi = d.normalized(1e10);
        assert!(lo.re > 1.0 && hi.re < 1.0);
        let tan_hi = -hi.im / hi.re;
        assert!((tan_hi - 0.02).abs() < 0.004, "tan at 10 GHz {tan_hi}");
    }

    #[test]
    fn lossless_line_is_matched_and_delayed() {
        let l = LineSpec::lossless(50.0, 6.7e-9, 0.1);
        let s = crate::sparams::abcd_to_s(&l.abcd(1.234e9), 50.0);
        assert!(s.get(0, 0).abs() < 1e-12);
        assert!((s.get(1, 0).abs() - 1.0).abs() < 1e-12);
        let phase = -(s.get(1, 0)).arg();
        let expect = (2.0 * PI * 1.234e9 * 6.7e-10).rem_euclid(2.0 * PI);
        assert!((phase.rem_euclid(2.0 * PI) - expect).abs() < 1e-9);
    }

    #[test]
    fn skin_and_dielectric_losses_rise_with_frequency() {
        let l = LineSpec {
            z0: 50.0,
            delay_per_m: 6.7e-9,
            length: 0.2,
            conductor: Conductor::from_trace(150e-6, 35e-6, COPPER_SIGMA),
            dielectric: Some(Dielectric { df: 0.02, f_ref: 1e9, m1: 4.0, m2: 12.0 }),
        };
        let a1 = l.rlgc(1e8).loss_db_per_m;
        let a2 = l.rlgc(1e9).loss_db_per_m;
        let a3 = l.rlgc(1e10).loss_db_per_m;
        assert!(a1 < a2 && a2 < a3);
        assert!(l.rlgc(1e10).g > 10.0 * l.rlgc(1e9).g * 0.8);
    }

    #[test]
    fn uncoupled_pair_is_two_lines() {
        let c = CoupledSpec {
            z_even: 50.0,
            z_odd: 50.0,
            delay_even_per_m: 6e-9,
            delay_odd_per_m: 6e-9,
            length: 0.05,
            conductor: Conductor::default(),
            dielectric: None,
        };
        let s = c.s_at(2e9, 50.0);
        assert!(s.get(2, 0).abs() < 1e-12 && s.get(3, 0).abs() < 1e-12);
        assert!((s.get(1, 0).abs() - 1.0).abs() < 1e-12);
    }
}
