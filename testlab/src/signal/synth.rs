//! Synthetic tap recordings: known modes, known hits, known noise. For tests and the demo CLI.

use serde::{Deserialize, Serialize};

/// A deterministic random source (SplitMix64) with Gaussian draws (Box-Muller).
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
    spare: Option<f64>,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng {
            state: seed,
            spare: None,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `(0, 1)`.
    pub fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    pub fn gaussian(&mut self) -> f64 {
        if let Some(s) = self.spare.take() {
            return s;
        }
        let (u, v) = (self.uniform(), self.uniform());
        let r = (-2.0 * u.ln()).sqrt();
        let a = std::f64::consts::TAU * v;
        self.spare = Some(r * a.sin());
        r * a.cos()
    }
}

/// One mode of the synthetic part.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SynthMode {
    /// Undamped natural frequency.
    pub f_hz: f64,
    pub zeta: f64,
    pub amp: f64,
    #[serde(default)]
    pub phase: f64,
}

/// One hit: time and gain.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SynthHit {
    pub t_s: f64,
    pub gain: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SynthOptions {
    pub rate_hz: f64,
    pub duration_s: f64,
    pub modes: Vec<SynthMode>,
    pub hits: Vec<SynthHit>,
    /// Signal-to-noise ratio, dB: RMS of one unit-gain hit over three time constants of its
    /// slowest mode, over the RMS of the white noise. `None`: no noise.
    pub snr_db: Option<f64>,
    pub seed: u64,
}

impl SynthOptions {
    /// `n` evenly spaced hits of slightly varied gain, starting at 0.2 s.
    pub fn evenly(rate_hz: f64, modes: Vec<SynthMode>, n: usize, spacing_s: f64) -> Self {
        let hits = (0..n)
            .map(|i| SynthHit {
                t_s: 0.2 + i as f64 * spacing_s,
                gain: 0.9 + 0.05 * (i % 3) as f64,
            })
            .collect();
        SynthOptions {
            rate_hz,
            duration_s: 0.2 + n as f64 * spacing_s,
            modes,
            hits,
            snr_db: None,
            seed: 1,
        }
    }
}

fn response(modes: &[SynthMode], t: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    modes
        .iter()
        .map(|m| {
            let wn = tau * m.f_hz;
            let wd = wn * (1.0 - m.zeta * m.zeta).sqrt();
            m.amp * (-m.zeta * wn * t).exp() * (wd * t + m.phase).sin()
        })
        .sum()
}

/// RMS of one unit-gain hit over three time constants of the slowest mode.
pub fn reference_rms(modes: &[SynthMode], rate_hz: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let slow = modes
        .iter()
        .map(|m| 1.0 / (m.zeta * tau * m.f_hz))
        .fold(0.0, f64::max);
    let n = ((3.0 * slow * rate_hz).ceil() as usize).max(1);
    let ss: f64 = (0..n)
        .map(|k| response(modes, k as f64 / rate_hz).powi(2))
        .sum();
    (ss / n as f64).sqrt()
}

/// The synthetic recording.
pub fn tap_signal(o: &SynthOptions) -> Vec<f64> {
    let n = (o.duration_s * o.rate_hz).round() as usize;
    let mut x = vec![0.0; n];
    for h in &o.hits {
        let k0 = (h.t_s * o.rate_hz).ceil() as usize;
        for (k, v) in x.iter_mut().enumerate().skip(k0) {
            let t = k as f64 / o.rate_hz - h.t_s;
            *v += h.gain * response(&o.modes, t);
        }
    }
    if let Some(snr) = o.snr_db {
        let sigma = reference_rms(&o.modes, o.rate_hz) / 10f64.powf(snr / 20.0);
        let mut rng = Rng::new(o.seed);
        for v in &mut x {
            *v += sigma * rng.gaussian();
        }
    }
    x
}
