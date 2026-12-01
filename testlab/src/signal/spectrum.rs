//! Windows, FFT magnitude spectra and peak picking with half-power bandwidths.

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;
use serde::{Deserialize, Serialize};

/// Time window applied before the FFT.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Window {
    /// No taper. Right for a free decay recorded to the noise floor: the peak keeps its
    /// Lorentzian shape and the half-power width gives the damping directly.
    #[default]
    Rectangular,
    Hann,
    Hamming,
    /// 4-term Blackman-Harris, for low leakage between modes of very different levels.
    BlackmanHarris,
    /// `exp(-t / tau_s)`: forces a decay into the record. Adds `1 / (tau_s * omega)` to every
    /// apparent damping ratio; [`exponential_damping_correction`] removes it.
    Exponential {
        tau_s: f64,
    },
}

impl Window {
    /// Weight of sample `i` of `n` (rate `rate_hz` for the exponential window).
    pub fn weight(&self, i: usize, n: usize, rate_hz: f64) -> f64 {
        let x = if n > 1 {
            i as f64 / (n - 1) as f64
        } else {
            0.0
        };
        let tau = std::f64::consts::TAU;
        match *self {
            Window::Rectangular => 1.0,
            Window::Hann => 0.5 - 0.5 * (tau * x).cos(),
            Window::Hamming => 0.54 - 0.46 * (tau * x).cos(),
            Window::BlackmanHarris => {
                0.35875 - 0.48829 * (tau * x).cos() + 0.14128 * (2.0 * tau * x).cos()
                    - 0.01168 * (3.0 * tau * x).cos()
            }
            Window::Exponential { tau_s } => (-(i as f64) / rate_hz / tau_s).exp(),
        }
    }

    /// Apply in place.
    pub fn apply(&self, x: &mut [f64], rate_hz: f64) {
        let n = x.len();
        for (i, v) in x.iter_mut().enumerate() {
            *v *= self.weight(i, n, rate_hz);
        }
    }
}

/// Damping ratio added by an exponential window of time constant `tau_s` at `f_hz`.
pub fn exponential_damping_correction(tau_s: f64, f_hz: f64) -> f64 {
    1.0 / (tau_s * std::f64::consts::TAU * f_hz)
}

/// One-sided magnitude spectrum.
#[derive(Debug, Clone, PartialEq)]
pub struct Spectrum {
    /// Bin spacing.
    pub df: f64,
    /// `|X(k)|` for `k = 0 ..= n/2`.
    pub mag: Vec<f64>,
    /// Length of the signal before zero padding, in seconds.
    pub record_s: f64,
}

impl Spectrum {
    pub fn freq(&self, k: usize) -> f64 {
        k as f64 * self.df
    }

    /// Bin index of a frequency, clamped to the spectrum.
    pub fn bin(&self, f: f64) -> usize {
        ((f / self.df).round().max(0.0) as usize).min(self.mag.len().saturating_sub(1))
    }

    /// Median magnitude between two frequencies: the noise floor estimate.
    pub fn median(&self, lo_hz: f64, hi_hz: f64) -> f64 {
        let (a, b) = (self.bin(lo_hz), self.bin(hi_hz));
        if b <= a {
            return 0.0;
        }
        let mut v: Vec<f64> = self.mag[a..=b].to_vec();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }

    /// Downsampled view for display: `points` log-magnitude values (dB re the largest bin)
    /// between `lo_hz` and `hi_hz`, each the maximum of its range of bins.
    pub fn display(&self, lo_hz: f64, hi_hz: f64, points: usize) -> (Vec<f64>, Vec<f64>) {
        let (a, b) = (self.bin(lo_hz), self.bin(hi_hz));
        let max = self.mag[a..=b].iter().cloned().fold(1e-300, f64::max);
        let span = (b - a + 1) as f64;
        let points = points.min(b - a + 1).max(1);
        let mut f = Vec::with_capacity(points);
        let mut db = Vec::with_capacity(points);
        for p in 0..points {
            let s = a + (p as f64 * span / points as f64) as usize;
            let e = (a + ((p + 1) as f64 * span / points as f64) as usize).min(b + 1);
            let (mut km, mut vm) = (s, 0.0);
            for k in s..e.max(s + 1) {
                if self.mag[k] > vm {
                    vm = self.mag[k];
                    km = k;
                }
            }
            f.push(round_to(self.freq(km), 1e-3));
            db.push(round_to(20.0 * (vm.max(1e-300) / max).log10(), 1e-2));
        }
        (f, db)
    }
}

fn round_to(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

/// Magnitude spectrum of `x` (already windowed), zero-padded to at least `min_len` points
/// (rounded up to a power of two).
pub fn magnitude(x: &[f64], rate_hz: f64, min_len: usize) -> Spectrum {
    let n = min_len.max(x.len()).max(2).next_power_of_two();
    let mut buf: Vec<Complex<f64>> = x.iter().map(|&v| Complex::new(v, 0.0)).collect();
    buf.resize(n, Complex::new(0.0, 0.0));
    let mut planner = FftPlanner::new();
    planner.plan_fft_forward(n).process(&mut buf);
    Spectrum {
        df: rate_hz / n as f64,
        mag: buf[..=n / 2].iter().map(|c| c.norm()).collect(),
        record_s: x.len() as f64 / rate_hz,
    }
}

/// A spectral peak.
#[derive(Debug, Clone, PartialEq)]
pub struct Peak {
    /// Interpolated peak frequency.
    pub f_hz: f64,
    pub mag: f64,
    /// Level above the noise floor.
    pub prominence_db: f64,
    /// Half-power (-3 dB) bandwidth. Always found for a reported peak (kept optional for
    /// callers that build peaks by hand).
    pub bandwidth_hz: Option<f64>,
}

impl Peak {
    /// Damping ratio from the half-power bandwidth: `zeta = df / (2 f)`.
    pub fn zeta_half_power(&self) -> Option<f64> {
        self.bandwidth_hz.map(|bw| bw / (2.0 * self.f_hz))
    }
}

/// Peak picking settings.
#[derive(Debug, Clone, Copy)]
pub struct PeakOptions {
    pub band_hz: (f64, f64),
    /// Minimum level above the median of the band.
    pub min_prominence_db: f64,
    /// Minimum level relative to the strongest peak.
    pub max_below_top_db: f64,
    /// A peak must be the largest bin within `+- neighbourhood * f`.
    pub neighbourhood: f64,
    pub max_peaks: usize,
}

impl Default for PeakOptions {
    fn default() -> Self {
        PeakOptions {
            band_hz: (20.0, 20_000.0),
            min_prominence_db: 15.0,
            max_below_top_db: 50.0,
            neighbourhood: 0.015,
            max_peaks: 6,
        }
    }
}

/// Find resonance peaks, strongest first trimmed to `max_peaks`, returned by frequency.
pub fn peaks(s: &Spectrum, opts: &PeakOptions) -> Vec<Peak> {
    let (lo, hi) = opts.band_hz;
    let (a, b) = (s.bin(lo).max(1), s.bin(hi).min(s.mag.len() - 2));
    if b <= a + 2 {
        return Vec::new();
    }
    let floor = s.median(lo, hi).max(1e-300);
    let top = s.mag[a..=b].iter().cloned().fold(0.0, f64::max);
    let mut found: Vec<Peak> = Vec::new();
    for k in a..=b {
        let m = s.mag[k];
        if m <= floor * 10f64.powf(opts.min_prominence_db / 20.0)
            || m < top * 10f64.powf(-opts.max_below_top_db / 20.0)
        {
            continue;
        }
        let w = ((opts.neighbourhood * s.freq(k) / s.df).round() as usize).max(2);
        let l = k.saturating_sub(w).max(1);
        let r = (k + w).min(s.mag.len() - 1);
        if (l..=r).any(|j| s.mag[j] > m || (s.mag[j] == m && j < k)) {
            continue;
        }
        // Parabolic interpolation on the log magnitude (exact for a Gaussian peak, close for
        // a Lorentzian sampled finely by zero padding).
        let (y0, y1, y2) = (s.mag[k - 1].ln(), m.ln(), s.mag[k + 1].ln());
        let den = y0 - 2.0 * y1 + y2;
        let d = if den.abs() > 1e-300 {
            (0.5 * (y0 - y2) / den).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let Some(bw) = half_power_bandwidth(s, k) else {
            continue;
        };
        let f = (k as f64 + d) * s.df;
        found.push(Peak {
            f_hz: f,
            mag: m,
            prominence_db: 20.0 * (m / floor).log10(),
            bandwidth_hz: Some(bw),
        });
    }
    // Merge peaks that sit inside the half-power band of a stronger one.
    found.sort_by(|p, q| q.mag.total_cmp(&p.mag));
    let mut kept: Vec<Peak> = Vec::new();
    for p in found {
        let shadowed = kept.iter().any(|q| {
            let bw = q.bandwidth_hz.unwrap_or(0.0).max(4.0 * s.df);
            (p.f_hz - q.f_hz).abs() < bw
        });
        if !shadowed {
            kept.push(p);
        }
        if kept.len() == opts.max_peaks {
            break;
        }
    }
    kept.sort_by(|p, q| p.f_hz.total_cmp(&q.f_hz));
    kept
}

/// Half-power bandwidth around bin `k`, interpolated linearly between bins on each side.
/// `None` when a side never drops 3 dB, or climbs above the peak first (then `k` is a bump on
/// the flank of a larger mode, not a mode).
fn half_power_bandwidth(s: &Spectrum, k: usize) -> Option<f64> {
    let peak = s.mag[k];
    let level = peak / std::f64::consts::SQRT_2;
    let mut l = k;
    while l > 0 && s.mag[l] > level {
        l -= 1;
        if s.mag[l] > peak {
            return None;
        }
    }
    let mut r = k;
    while r + 1 < s.mag.len() && s.mag[r] > level {
        r += 1;
        if s.mag[r] > peak {
            return None;
        }
    }
    if s.mag[l] > level || s.mag[r] > level {
        return None;
    }
    let fl = l as f64 + (level - s.mag[l]) / (s.mag[l + 1] - s.mag[l]);
    let fr = r as f64 - (level - s.mag[r]) / (s.mag[r - 1] - s.mag[r]);
    Some((fr - fl) * s.df)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decay(fs: f64, f: f64, zeta: f64, n: usize) -> Vec<f64> {
        let wn = std::f64::consts::TAU * f;
        let wd = wn * (1.0 - zeta * zeta).sqrt();
        (0..n)
            .map(|i| {
                let t = i as f64 / fs;
                (-zeta * wn * t).exp() * (wd * t).sin()
            })
            .collect()
    }

    #[test]
    fn half_power_gives_damping() {
        let fs = 48_000.0;
        let x = decay(fs, 1000.0, 0.01, 48_000);
        let s = magnitude(&x, fs, 1 << 18);
        let p = peaks(&s, &PeakOptions::default());
        assert_eq!(p.len(), 1);
        assert!((p[0].f_hz - 1000.0).abs() < 0.5, "{}", p[0].f_hz);
        let z = p[0].zeta_half_power().unwrap();
        assert!((z - 0.01).abs() < 0.0005, "{z}");
    }

    #[test]
    fn windows_are_sane() {
        for w in [Window::Hann, Window::Hamming, Window::BlackmanHarris] {
            let mid = w.weight(50, 101, 1.0);
            assert!((mid - 1.0).abs() < 1e-9, "{w:?}");
            assert!(w.weight(0, 101, 1.0) < 0.1);
        }
        let e = Window::Exponential { tau_s: 0.1 };
        assert!((e.weight(4800, 9600, 48_000.0) - (-1.0f64).exp()).abs() < 1e-12);
        assert!(
            (exponential_damping_correction(0.1, 100.0)
                - 1.0 / (0.2 * std::f64::consts::PI * 100.0))
                .abs()
                < 1e-12
        );
    }
}
