//! Signal side of the test loop (step E1): from a tap recording to identified modes.
//!
//! 1. [`hits::detect`] finds each hit, its decay and its quality (saturation, double impact,
//!    SNR).
//! 2. For every kept hit, the decay's FFT ([`spectrum`]) gives peaks with half-power widths.
//! 3. [`fit::fit_damped`] refines frequency and damping of all peaks together in the time
//!    domain (method `fit`), or the half-power values are used as they are (`half_power`, the
//!    control method).
//! 4. Modes are matched across hits (same frequency within 1 %), averaged, and their spread
//!    gives a type A uncertainty.
//!
//! Pure functions, no I/O, deterministic for a given input.

pub mod fit;
pub mod hits;
pub mod spectrum;
pub mod synth;
pub mod wav;

use serde::{Deserialize, Serialize};

use hits::{DetectOptions, Detection};
use spectrum::{PeakOptions, Window};

/// How modal parameters are estimated from each hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Peaks, then a time-domain fit of damped sinusoids (default).
    #[default]
    Fit,
    /// Peak frequency and half-power bandwidth only.
    HalfPower,
}

/// Identification settings. Every field has a default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IdentifyOptions {
    pub method: Method,
    /// Frequency band searched. Default: 20 Hz to 45 % of the sample rate.
    pub band_hz: Option<[f64; 2]>,
    pub max_modes: usize,
    pub min_prominence_db: f64,
    pub window: Window,
    /// Two hits see the same mode when their frequencies differ by less than this ratio.
    pub match_tolerance: f64,
    /// A mode is reported when seen in at least this share of the kept hits.
    pub min_presence: f64,
    /// Fitted modes below this energy-to-noise ratio are dropped.
    pub min_mode_snr_db: f64,
    pub detect: DetectOptions,
    /// Points of the display spectrum in the output (0: none).
    pub spectrum_points: usize,
}

impl Default for IdentifyOptions {
    fn default() -> Self {
        IdentifyOptions {
            method: Method::Fit,
            band_hz: None,
            max_modes: 6,
            min_prominence_db: 20.0,
            window: Window::Rectangular,
            match_tolerance: 0.01,
            min_presence: 0.5,
            min_mode_snr_db: 10.0,
            detect: DetectOptions::default(),
            spectrum_points: 0,
        }
    }
}

/// One mode in one hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitMode {
    pub f_hz: f64,
    pub zeta: f64,
    /// Standard errors of this hit's estimate (fit method only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sigma_f_hz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sigma_zeta: Option<f64>,
    pub amp: f64,
    pub snr_db: f64,
}

/// What one kept hit gave.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitResult {
    pub hit: usize,
    pub modes: Vec<HitMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residual_rms: Option<f64>,
    pub converged: bool,
}

/// How the uncertainty of a mode was evaluated (GUM type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UncertaintyType {
    /// Spread over repeated hits.
    A,
    /// One hit only: the fit's standard error, or the spectral resolution.
    B,
}

/// A mode averaged over the hits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdentifiedMode {
    pub order: u32,
    /// Mean natural frequency.
    pub f_hz: f64,
    /// Standard uncertainty of the mean.
    pub sigma_hz: f64,
    /// Standard deviation across hits (0 with one hit).
    pub spread_hz: f64,
    pub zeta: f64,
    pub sigma_zeta: f64,
    pub spread_zeta: f64,
    pub hits: u32,
    pub snr_db: f64,
    pub uncertainty: UncertaintyType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    Good,
    Fair,
    Poor,
}

/// Summary of the take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quality {
    pub grade: Grade,
    pub hits_kept: u32,
    pub hits_rejected: u32,
    pub noise_dbfs: f64,
    /// Lowest peak SNR over kept hits.
    pub min_snr_db: f64,
    /// Largest relative spread of a mode frequency across hits, percent.
    pub max_spread_pct: f64,
}

/// Display spectrum: frequencies and levels in dB below the top.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplaySpectrum {
    pub f_hz: Vec<f64>,
    pub db: Vec<f64>,
}

/// The result of [`identify`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Identification {
    pub method: Method,
    pub rate_hz: f64,
    pub detection: Detection,
    pub per_hit: Vec<HitResult>,
    pub modes: Vec<IdentifiedMode>,
    pub quality: Quality,
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spectrum: Option<DisplaySpectrum>,
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

fn std_dev(v: &[f64]) -> f64 {
    if v.len() < 2 {
        return 0.0;
    }
    let m = mean(v);
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() - 1) as f64).sqrt()
}

/// Modes of one hit's decay.
fn analyse_hit(
    seg: &[f64],
    rate_hz: f64,
    opts: &IdentifyOptions,
    band: (f64, f64),
) -> Result<(HitResult, spectrum::Spectrum), String> {
    let m0 = mean(seg);
    let mut w: Vec<f64> = seg.iter().map(|v| v - m0).collect();
    opts.window.apply(&mut w, rate_hz);
    let spec = spectrum::magnitude(&w, rate_hz, (8 * seg.len()).max(1 << 16));
    let popts = PeakOptions {
        band_hz: band,
        min_prominence_db: opts.min_prominence_db,
        max_peaks: opts.max_modes,
        ..PeakOptions::default()
    };
    let peaks = spectrum::peaks(&spec, &popts);
    let corr = |f: f64| match opts.window {
        Window::Exponential { tau_s } => spectrum::exponential_damping_correction(tau_s, f),
        _ => 0.0,
    };
    // A peak without a resolvable half-power band starts the fit at 1 %.
    let init: Vec<(f64, f64)> = peaks
        .iter()
        .map(|p| {
            let z = p
                .zeta_half_power()
                .map_or(0.01, |z| (z - corr(p.f_hz)).max(1e-4));
            (p.f_hz, z)
        })
        .collect();
    if init.is_empty() {
        return Ok((
            HitResult {
                hit: 0,
                modes: Vec::new(),
                residual_rms: None,
                converged: false,
            },
            spec,
        ));
    }
    match opts.method {
        Method::HalfPower => {
            let floor = spec.median(band.0, band.1).max(1e-300);
            let modes = peaks
                .iter()
                .zip(&init)
                .filter(|(p, _)| p.bandwidth_hz.is_some())
                .map(|(p, &(f, z))| HitMode {
                    f_hz: f,
                    zeta: z,
                    sigma_f_hz: None,
                    sigma_zeta: None,
                    amp: p.mag,
                    snr_db: 20.0 * (p.mag / floor).log10(),
                })
                .collect();
            Ok((
                HitResult {
                    hit: 0,
                    modes,
                    residual_rms: None,
                    converged: true,
                },
                spec,
            ))
        }
        Method::Fit => {
            // Fit over five time constants of the slowest mode: later samples hold only noise.
            let tau = std::f64::consts::TAU;
            let slow = peaks
                .iter()
                .zip(&init)
                .filter(|(p, _)| p.bandwidth_hz.is_some())
                .map(|(_, &(f, z))| 1.0 / (z * tau * f))
                .fold(0.0, f64::max);
            let slow = if slow > 0.0 { slow } else { 0.05 };
            let min_len = (opts.detect.min_len_ms * 1e-3 * rate_hz) as usize;
            let len = ((5.0 * slow * rate_hz) as usize).clamp(min_len.min(seg.len()), seg.len());
            let mut init = init;
            let fit = loop {
                let fit = fit::fit_damped(&seg[..len], rate_hz, &init)?;
                // Drop modes the fit could not support, then refit without them.
                let weak: Vec<usize> = fit
                    .modes
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.snr_db < opts.min_mode_snr_db || m.zeta >= 0.3)
                    .map(|(i, _)| i)
                    .collect();
                if weak.is_empty() || weak.len() == init.len() {
                    break fit;
                }
                init = init
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !weak.contains(i))
                    .map(|(_, v)| *v)
                    .collect();
            };
            let mut modes: Vec<HitMode> = fit
                .modes
                .iter()
                .filter(|m| m.snr_db >= opts.min_mode_snr_db && m.zeta < 0.3)
                .map(|m| HitMode {
                    f_hz: m.f_hz,
                    zeta: m.zeta,
                    sigma_f_hz: Some(m.sigma_f_hz),
                    sigma_zeta: Some(m.sigma_zeta),
                    amp: m.amp,
                    snr_db: m.snr_db,
                })
                .collect();
            modes.sort_by(|a, b| a.f_hz.total_cmp(&b.f_hz));
            Ok((
                HitResult {
                    hit: 0,
                    modes,
                    residual_rms: Some(fit.residual_rms),
                    converged: fit.converged,
                },
                spec,
            ))
        }
    }
}

/// Identify the modes in a tap recording `x` (one channel, full scale `full_scale`).
pub fn identify(
    x: &[f64],
    rate_hz: f64,
    full_scale: f64,
    opts: &IdentifyOptions,
) -> Result<Identification, String> {
    if x.is_empty() {
        return Err("the recording is empty".into());
    }
    let mut detection = hits::detect(x, rate_hz, full_scale, &opts.detect);
    let band = match opts.band_hz {
        Some([a, b]) if a >= 0.0 && b > a => (a, b.min(0.5 * rate_hz)),
        Some(_) => return Err("band_hz must be [low, high] with 0 <= low < high".into()),
        None => (20.0, 0.45 * rate_hz),
    };
    // The envelope cannot tell a bounce from two close modes beating. A bounce breaks the
    // free-decay model, beating does not: refit the suspects and keep those the model explains
    // down to the noise.
    let fit_opts = IdentifyOptions {
        method: Method::Fit,
        ..opts.clone()
    };
    for h in detection.hits.iter_mut() {
        if h.reasons != [hits::RejectReason::DoubleImpact] {
            continue;
        }
        if let Ok((res, _)) = analyse_hit(&x[h.start..h.end], rate_hz, &fit_opts, band)
            && !res.modes.is_empty()
            && res
                .residual_rms
                .is_some_and(|r| r < 2.5 * detection.noise_rms)
        {
            h.double_impact = false;
            h.reasons.clear();
            h.kept = true;
        }
    }
    let mut warnings = Vec::new();
    for h in &detection.hits {
        for r in &h.reasons {
            warnings.push(match r {
                hits::RejectReason::Saturated => format!(
                    "hit {} at {:.2} s is saturated: lower the input gain or tap softer",
                    h.index + 1,
                    h.t_s
                ),
                hits::RejectReason::DoubleImpact => format!(
                    "hit {} at {:.2} s bounced (double impact): tap with a quick flick",
                    h.index + 1,
                    h.t_s
                ),
                hits::RejectReason::TooShort => format!(
                    "hit {} at {:.2} s decays too fast or is cut by the next hit",
                    h.index + 1,
                    h.t_s
                ),
                hits::RejectReason::LowSnr => format!(
                    "hit {} at {:.2} s is too faint ({:.0} dB above the noise)",
                    h.index + 1,
                    h.t_s,
                    h.snr_db
                ),
            });
        }
    }
    let kept: Vec<&hits::Hit> = detection.kept().collect();
    if kept.is_empty() {
        return Err(if detection.hits.is_empty() {
            "no hit found in the recording".to_string()
        } else {
            format!(
                "no usable hit ({} found, all rejected): {}",
                detection.hits.len(),
                warnings.join("; ")
            )
        });
    }
    let mut per_hit = Vec::with_capacity(kept.len());
    let mut spectra = Vec::new();
    for h in &kept {
        let seg = &x[h.start..h.end];
        let (mut res, spec) = analyse_hit(seg, rate_hz, opts, band)?;
        res.hit = h.index;
        if !res.converged && opts.method == Method::Fit && !res.modes.is_empty() {
            warnings.push(format!(
                "hit {}: the fit did not fully converge",
                h.index + 1
            ));
        }
        per_hit.push(res);
        spectra.push(spec);
    }

    // Match modes across hits.
    struct Cluster {
        f: Vec<f64>,
        z: Vec<f64>,
        sf: Vec<f64>,
        sz: Vec<f64>,
        snr: Vec<f64>,
        hits: Vec<usize>,
    }
    let mut items: Vec<(usize, &HitMode)> = per_hit
        .iter()
        .flat_map(|r| r.modes.iter().map(move |m| (r.hit, m)))
        .collect();
    items.sort_by(|a, b| a.1.f_hz.total_cmp(&b.1.f_hz));
    let mut clusters: Vec<Cluster> = Vec::new();
    for (hit, m) in items {
        let target = clusters.iter_mut().rev().find(|c| {
            let cm = mean(&c.f);
            (m.f_hz - cm).abs() / cm < opts.match_tolerance && !c.hits.contains(&hit)
        });
        let c = match target {
            Some(c) => c,
            None => {
                clusters.push(Cluster {
                    f: Vec::new(),
                    z: Vec::new(),
                    sf: Vec::new(),
                    sz: Vec::new(),
                    snr: Vec::new(),
                    hits: Vec::new(),
                });
                clusters.last_mut().expect("just pushed")
            }
        };
        c.f.push(m.f_hz);
        c.z.push(m.zeta);
        c.sf.push(m.sigma_f_hz.unwrap_or(0.0));
        c.sz.push(m.sigma_zeta.unwrap_or(0.0));
        c.snr.push(m.snr_db);
        c.hits.push(hit);
    }
    let nk = kept.len();
    let need = ((opts.min_presence * nk as f64).ceil() as usize).max(1);
    let df = spectra.first().map_or(1.0, |s| s.df);
    let mut modes = Vec::new();
    for c in &clusters {
        let n = c.f.len();
        let f = mean(&c.f);
        if n < need {
            warnings.push(format!(
                "a peak near {f:.1} Hz appears in only {n} of {nk} hits and is left out"
            ));
            continue;
        }
        let z = mean(&c.z);
        let (spread_f, spread_z) = (std_dev(&c.f), std_dev(&c.z));
        let rn = (n as f64).sqrt();
        let fit_f = (c.sf.iter().map(|s| s * s).sum::<f64>() / n as f64).sqrt() / rn;
        let fit_z = (c.sz.iter().map(|s| s * s).sum::<f64>() / n as f64).sqrt() / rn;
        let (sigma_hz, sigma_zeta, kind) = if n >= 2 {
            (
                (spread_f / rn).max(fit_f).max(1e-9 * f),
                (spread_z / rn).max(fit_z).max(1e-9),
                UncertaintyType::A,
            )
        } else if opts.method == Method::Fit {
            (fit_f.max(1e-9 * f), fit_z.max(1e-9), UncertaintyType::B)
        } else {
            // One half-power reading: a quarter of the bin and a quarter of the damping.
            (df / 4.0, 0.25 * z, UncertaintyType::B)
        };
        modes.push(IdentifiedMode {
            order: 0,
            f_hz: f,
            sigma_hz,
            spread_hz: spread_f,
            zeta: z,
            sigma_zeta,
            spread_zeta: spread_z,
            hits: n as u32,
            snr_db: mean(&c.snr),
            uncertainty: kind,
        });
    }
    for (i, m) in modes.iter_mut().enumerate() {
        m.order = i as u32 + 1;
    }
    if modes.is_empty() {
        return Err("no mode found in the kept hits (check the band and the gain)".into());
    }

    let min_snr = kept.iter().map(|h| h.snr_db).fold(f64::INFINITY, f64::min);
    let max_spread_pct = modes
        .iter()
        .map(|m| 100.0 * m.spread_hz / m.f_hz)
        .fold(0.0, f64::max);
    if nk < 3 {
        warnings.push(format!(
            "only {nk} usable hit(s): tap five times for a spread estimate"
        ));
    }
    let grade = if nk >= 3 && max_spread_pct < 0.5 && min_snr >= 30.0 {
        Grade::Good
    } else if max_spread_pct < 2.0 && min_snr >= 20.0 {
        Grade::Fair
    } else {
        Grade::Poor
    };
    let quality = Quality {
        grade,
        hits_kept: nk as u32,
        hits_rejected: detection.rejected() as u32,
        noise_dbfs: detection.noise_dbfs,
        min_snr_db: min_snr,
        max_spread_pct,
    };

    let spectrum = (opts.spectrum_points > 0).then(|| {
        // Average the kept hits' spectra on the first one's grid.
        let base = &spectra[0];
        let mut avg = base.clone();
        for s in &spectra[1..] {
            for (k, v) in avg.mag.iter_mut().enumerate() {
                let f = base.freq(k);
                *v += s.mag[s.bin(f)];
            }
        }
        let (f_hz, db) = avg.display(band.0, band.1, opts.spectrum_points);
        DisplaySpectrum { f_hz, db }
    });

    Ok(Identification {
        method: opts.method,
        rate_hz,
        detection,
        per_hit,
        modes,
        quality,
        warnings,
        spectrum,
    })
}
