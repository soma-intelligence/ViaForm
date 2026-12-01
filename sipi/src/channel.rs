//! Frequency-domain path to the time domain: a source resistance, a cascade of lossy lines
//! and S-parameter blocks, and a load; impulse and step responses by inverse FFT, the
//! causality measure of those responses, and convolution.

use crate::math::{C64, CMat, fft};
use crate::sparams::{SParams, s_to_abcd};
use crate::tline::LineSpec;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// One block of a frequency-domain chain.
#[derive(Clone, Debug)]
pub enum Block {
    Line(LineSpec),
    /// A measured or simulated two-port (port 1 toward the source).
    Network(SParams),
}

/// Source resistance, blocks and a load `r` parallel `c` to ground (no `r` means open).
#[derive(Clone, Debug)]
pub struct FreqChain {
    pub rs: f64,
    pub blocks: Vec<Block>,
    pub load_r: Option<f64>,
    pub load_c: f64,
}

/// Causality measure of a sampled impulse response.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Causality {
    /// Energy found at negative time (the last eighth of the FFT period) over the total.
    pub acausal_energy_ratio: f64,
    pub tolerance: f64,
    pub causal: bool,
}

/// Responses on a uniform time grid.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Responses {
    pub dt: f64,
    /// Far-end voltage for a source ramp from 0 to 1 V.
    pub far: Vec<f64>,
    /// Near-end voltage for the same ramp.
    pub near: Vec<f64>,
    pub causality: Causality,
}

impl FreqChain {
    /// Highest frequency the chain is defined at (the smallest S-parameter band), if any.
    pub fn band_limit(&self) -> Option<f64> {
        self.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Network(s) => s.freqs.last().copied(),
                Block::Line(_) => None,
            })
            .reduce(f64::min)
    }

    /// Total ABCD at `f`.
    pub fn abcd(&self, f: f64) -> Result<CMat, String> {
        let mut m = CMat::identity(2);
        for b in &self.blocks {
            let k = match b {
                Block::Line(l) => l.abcd(f),
                Block::Network(s) => {
                    if s.ports != 2 {
                        return Err(format!("chain blocks are two-ports, got {} ports", s.ports));
                    }
                    s_to_abcd(&s.at(f), s.z0).ok_or_else(|| format!("block has no transmission at {f} Hz"))?
                }
            };
            m = m.mul(&k);
        }
        Ok(m)
    }

    /// `(V_far / V_s, V_near / V_s)` at `f`.
    pub fn transfer(&self, f: f64) -> Result<(C64, C64), String> {
        let m = self.abcd(f)?;
        let (a, b, c, d) = (m.get(0, 0), m.get(0, 1), m.get(1, 0), m.get(1, 1));
        let yl = C64::new(self.load_r.map_or(0.0, |r| 1.0 / r), 2.0 * PI * f * self.load_c);
        let near_over_far = a + b * yl;
        let den = near_over_far + (c + d * yl).scale(self.rs);
        let far = den.inv();
        Ok((far, far * near_over_far))
    }

    /// Ramp responses (0 to 1 V source, linear edge of `rise` s) sampled at `dt` up to `t_stop`.
    pub fn ramp_response(&self, rise: f64, dt: f64, t_stop: f64) -> Result<Responses, String> {
        if !(dt > 0.0 && t_stop > dt) {
            return Err("need dt > 0 and t_stop > dt".into());
        }
        let n_keep = (t_stop / dt).ceil() as usize + 1;
        let n = (4 * n_keep).next_power_of_two().max(256);
        if n > 1 << 24 {
            return Err("time grid too fine for the span; raise dt".into());
        }
        let df = 1.0 / (n as f64 * dt);
        let limit = self.band_limit();
        let mut far = vec![C64::ZERO; n];
        let mut near = vec![C64::ZERO; n];
        for k in 0..=n / 2 {
            let f = k as f64 * df;
            let w = taper(f, limit);
            if w == 0.0 {
                continue;
            }
            let (hf, hn) = self.transfer(f)?;
            far[k] = hf.scale(w);
            near[k] = hn.scale(w);
        }
        let hf = hermitian_ifft(far);
        let hn = hermitian_ifft(near);
        let causality = causality_of(&hf, 1e-3);
        Ok(Responses {
            dt,
            far: ramp_from_impulse(&hf, rise, dt, n_keep),
            near: ramp_from_impulse(&hn, rise, dt, n_keep),
            causality,
        })
    }
}

/// Hann roll-off over the top 20 % of a band-limited spectrum, zero above it.
fn taper(f: f64, limit: Option<f64>) -> f64 {
    match limit {
        None => 1.0,
        Some(fm) => {
            let f0 = 0.8 * fm;
            if f <= f0 {
                1.0
            } else if f >= fm {
                0.0
            } else {
                0.5 * (1.0 + (PI * (f - f0) / (fm - f0)).cos())
            }
        }
    }
}

/// Builds the Hermitian spectrum from bins `0..=N/2` and returns the real inverse FFT
/// (samples are `dt * h(t)`).
fn hermitian_ifft(mut x: Vec<C64>) -> Vec<f64> {
    let n = x.len();
    x[0] = C64::real(x[0].re);
    x[n / 2] = C64::real(x[n / 2].re);
    for k in 1..n / 2 {
        x[n - k] = x[k].conj();
    }
    fft(&mut x, true);
    x.into_iter().map(|c| c.re).collect()
}

/// Energy share in the last eighth of the period, which stands for negative time.
pub fn causality_of(h: &[f64], tol: f64) -> Causality {
    let n = h.len();
    let total: f64 = h.iter().map(|v| v * v).sum();
    let tail: f64 = h[n - n / 8..].iter().map(|v| v * v).sum();
    let r = if total > 0.0 { tail / total } else { 0.0 };
    Causality { acausal_energy_ratio: r, tolerance: tol, causal: r <= tol }
}

/// Step response by cumulative sum, then a moving average over the rise time (linear edge).
fn ramp_from_impulse(h: &[f64], rise: f64, dt: f64, keep: usize) -> Vec<f64> {
    let mut step = Vec::with_capacity(keep);
    let mut acc = 0.0;
    for v in h.iter().take(keep) {
        acc += v;
        step.push(acc);
    }
    let m = (rise / dt).round() as usize;
    if m <= 1 {
        return step;
    }
    let mut pre = vec![0.0; step.len() + 1];
    for (i, v) in step.iter().enumerate() {
        pre[i + 1] = pre[i] + v;
    }
    (0..step.len())
        .map(|i| {
            // mean of step[i-m .. i), with step = 0 before t = 0: a ramp that starts at
            // t = 0 and reaches full height at t = rise, like the transient stimulus.
            let lo = i.saturating_sub(m);
            (pre[i] - pre[lo]) / m as f64
        })
        .collect()
}

/// Impulse response of one S-parameter term.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Impulse {
    pub dt: f64,
    /// `dt * h(t)`, so a convolution is a plain sum.
    pub h: Vec<f64>,
    /// Running sum of `h`: the unit step response.
    pub step: Vec<f64>,
    pub causality: Causality,
}

/// Impulse response of `S(out, in)` (zero-based) on `n` samples of `dt` (power of two).
/// The data is extrapolated to DC, tapered at its top frequency and zero above it.
pub fn impulse_from_sparams(sp: &SParams, out: usize, inp: usize, dt: f64, n: usize, tol: f64) -> Result<Impulse, String> {
    if out >= sp.ports || inp >= sp.ports {
        return Err(format!("port index out of range for a {}-port", sp.ports));
    }
    if !n.is_power_of_two() || n < 16 {
        return Err("n must be a power of two of 16 or more".into());
    }
    if sp.is_empty() {
        return Err("no data".into());
    }
    let df = 1.0 / (n as f64 * dt);
    let fmax = *sp.freqs.last().unwrap_or(&0.0);
    let mut x = vec![C64::ZERO; n];
    for (k, slot) in x.iter_mut().enumerate().take(n / 2 + 1) {
        let f = k as f64 * df;
        let w = taper(f, Some(fmax));
        if w > 0.0 {
            *slot = sp.at(f).get(out, inp).scale(w);
        }
    }
    let h = hermitian_ifft(x);
    let causality = causality_of(&h, tol);
    let mut acc = 0.0;
    let step = h.iter().map(|v| { acc += v; acc }).collect();
    Ok(Impulse { dt, h, step, causality })
}

/// Direct convolution `y[n] = sum h[k] x[n - k]`, same length as `x`.
pub fn convolve(h: &[f64], x: &[f64]) -> Vec<f64> {
    let mut y = vec![0.0; x.len()];
    for (n, out) in y.iter_mut().enumerate() {
        let kmax = n.min(h.len().saturating_sub(1));
        let mut acc = 0.0;
        for k in 0..=kmax {
            acc += h[k] * x[n - k];
        }
        *out = acc;
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tline::LineSpec;

    #[test]
    fn matched_lossless_chain_settles_at_half() {
        let ch = FreqChain {
            rs: 50.0,
            blocks: vec![Block::Line(LineSpec::lossless(50.0, 5e-9, 0.2))],
            load_r: Some(50.0),
            load_c: 0.0,
        };
        let r = ch.ramp_response(50e-12, 5e-12, 4e-9).unwrap();
        let at = |v: &Vec<f64>, t: f64| v[(t / r.dt).round() as usize];
        assert!(at(&r.far, 0.8e-9).abs() < 0.02);
        assert!((at(&r.far, 2.0e-9) - 0.5).abs() < 0.01);
        assert!((at(&r.near, 2.0e-9) - 0.5).abs() < 0.01);
        assert!(r.causality.causal, "{:?}", r.causality);
    }
}
