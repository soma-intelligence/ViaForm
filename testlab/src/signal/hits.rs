//! Hit detection and per-hit quality: onset, peak, decay end, saturation, double impact, SNR.
//!
//! Works on 2 ms block maxima of a 20 Hz high-passed copy of the signal. The noise floor is the
//! 20th percentile of the block maxima (hits rarely fill more than 80 % of a take), so no
//! separate silence recording is needed.

use serde::{Deserialize, Serialize};

/// Detection settings. Every field has a default; the JSON form may give any subset.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DetectOptions {
    /// A hit starts when the envelope rises this far above the noise floor.
    pub threshold_db: f64,
    /// Minimum time between two hit onsets.
    pub min_gap_ms: f64,
    /// Envelope block length.
    pub block_ms: f64,
    /// Analysis starts this long after the peak (lets the hammer leave the part).
    pub skip_ms: f64,
    /// Longest analysed decay.
    pub max_len_s: f64,
    /// Shortest usable decay.
    pub min_len_ms: f64,
    /// A second rise (twice the running minimum, back above 40 % of the peak) within this
    /// time of the onset makes a hit a double impact suspect. [`crate::signal::identify`] clears
    /// suspects whose decay a free-decay fit explains (two close modes beating).
    pub double_window_ms: f64,
    /// Hits with a peak below this SNR are rejected.
    pub min_snr_db: f64,
    /// High-pass corner of the detection copy (not of the analysed signal).
    pub highpass_hz: f64,
}

impl Default for DetectOptions {
    fn default() -> Self {
        DetectOptions {
            threshold_db: 20.0,
            min_gap_ms: 80.0,
            block_ms: 2.0,
            skip_ms: 1.0,
            max_len_s: 1.0,
            min_len_ms: 20.0,
            double_window_ms: 40.0,
            min_snr_db: 20.0,
            highpass_hz: 20.0,
        }
    }
}

/// Why a hit was not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    Saturated,
    DoubleImpact,
    TooShort,
    LowSnr,
}

/// One detected hit, kept or rejected. Sample indices are in the input signal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub index: usize,
    pub onset: usize,
    pub peak: usize,
    /// First and one-past-last sample of the analysed decay.
    pub start: usize,
    pub end: usize,
    pub t_s: f64,
    /// Peak magnitude, full scale = 1.
    pub peak_amp: f64,
    pub snr_db: f64,
    /// Samples at full scale, or a flat top that looks like analog clipping.
    pub clipped_samples: usize,
    pub double_impact: bool,
    pub kept: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<RejectReason>,
}

impl Hit {
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// The detection result for one signal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Detection {
    pub hits: Vec<Hit>,
    /// RMS of the quietest blocks (the background noise), full scale = 1.
    pub noise_rms: f64,
    /// `20 log10(noise_rms)`.
    pub noise_dbfs: f64,
}

impl Detection {
    pub fn kept(&self) -> impl Iterator<Item = &Hit> {
        self.hits.iter().filter(|h| h.kept)
    }

    pub fn rejected(&self) -> usize {
        self.hits.iter().filter(|h| !h.kept).count()
    }
}

fn highpass(x: &[f64], rate_hz: f64, fc: f64) -> Vec<f64> {
    if fc <= 0.0 {
        return x.to_vec();
    }
    let rc = 1.0 / (std::f64::consts::TAU * fc);
    let dt = 1.0 / rate_hz;
    let a = rc / (rc + dt);
    let mut y = Vec::with_capacity(x.len());
    let (mut yp, mut xp) = (0.0, x.first().copied().unwrap_or(0.0));
    for &v in x {
        let o = a * (yp + v - xp);
        y.push(o);
        yp = o;
        xp = v;
    }
    y
}

/// Detect hits in `x` (raw samples, full scale `full_scale`).
pub fn detect(x: &[f64], rate_hz: f64, full_scale: f64, opts: &DetectOptions) -> Detection {
    let y = highpass(x, rate_hz, opts.highpass_hz);
    let block = ((opts.block_ms * 1e-3 * rate_hz).round() as usize).max(1);
    let nblk = y.len() / block;
    let env: Vec<f64> = (0..nblk)
        .map(|b| {
            y[b * block..(b + 1) * block]
                .iter()
                .fold(0.0, |m: f64, v| m.max(v.abs()))
        })
        .collect();
    let global = env.iter().cloned().fold(0.0, f64::max);
    let mut sorted: Vec<(f64, usize)> = env.iter().cloned().zip(0..).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let quiet = (nblk / 5).max(1).min(nblk);
    let noise_peak = sorted
        .get(quiet.saturating_sub(1))
        .map_or(0.0, |v| v.0)
        .max(global * 1e-6)
        .max(1e-12);
    let (mut ss, mut cnt) = (0.0, 0usize);
    for &(_, b) in sorted.iter().take(quiet) {
        for v in &y[b * block..(b + 1) * block] {
            ss += v * v;
            cnt += 1;
        }
    }
    let noise_rms = if cnt > 0 {
        (ss / cnt as f64).sqrt()
    } else {
        0.0
    }
    .max(1e-12);
    let threshold = noise_peak * 10f64.powf(opts.threshold_db / 20.0);
    let end_level = noise_peak * 2.0;
    let gap_blocks = (opts.min_gap_ms / opts.block_ms).ceil() as usize;
    let double_blocks = (opts.double_window_ms / opts.block_ms).ceil() as usize;

    // (onset block, end block exclusive, double impact)
    let mut raw: Vec<(usize, usize, bool)> = Vec::new();
    let mut k = 0;
    let mut last_onset: Option<usize> = None;
    let mut split = false;
    while k < nblk {
        let can_start = split || last_onset.is_none_or(|o| k >= o + gap_blocks);
        split = false;
        if env[k] <= threshold || !can_start {
            k += 1;
            continue;
        }
        let onset = k;
        last_onset = Some(onset);
        let mut peak = env[k];
        let mut low = f64::INFINITY;
        let mut double = false;
        let mut quiet_run = 0;
        let mut j = k + 1;
        let mut end = nblk;
        while j < nblk {
            let e = env[j];
            if e > peak && low == f64::INFINITY {
                peak = e;
            } else {
                low = low.min(e);
            }
            let rising = e > threshold && e > 2.0 * low && e > 0.4 * peak;
            if rising {
                if j - onset <= double_blocks {
                    double = true;
                    peak = peak.max(e);
                    low = f64::INFINITY;
                } else {
                    // A new hit before this one died out: cut here and start the next one.
                    end = j;
                    split = true;
                    break;
                }
            }
            if e < end_level {
                quiet_run += 1;
                if quiet_run >= 3 {
                    end = j + 1 - quiet_run;
                    break;
                }
            } else {
                quiet_run = 0;
            }
            j += 1;
        }
        raw.push((onset, end, double));
        k = end.max(onset + 1);
    }

    let skip = (opts.skip_ms * 1e-3 * rate_hz).round() as usize;
    let max_len = (opts.max_len_s * rate_hz).round() as usize;
    let min_len = (opts.min_len_ms * 1e-3 * rate_hz).round() as usize;
    let search = (5e-3 * rate_hz).round() as usize;
    let mut hits = Vec::with_capacity(raw.len());
    for (index, &(ob, eb, double)) in raw.iter().enumerate() {
        let b0 = ob * block;
        let onset = (b0..(b0 + block).min(y.len()))
            .find(|&i| y[i].abs() > threshold)
            .unwrap_or(b0);
        let next_onset = raw.get(index + 1).map_or(x.len(), |r| r.0 * block);
        let stop = (eb * block).min(next_onset).min(x.len());
        let (mut peak, mut peak_amp) = (onset, 0.0);
        for (i, v) in y
            .iter()
            .enumerate()
            .take((onset + search).min(stop))
            .skip(onset)
        {
            if v.abs() > peak_amp {
                peak_amp = v.abs();
                peak = i;
            }
        }
        let start = (peak + skip).min(stop);
        let end = stop.min(start + max_len);
        let clip_from = onset.saturating_sub(search / 5);
        let clipped_samples = count_clipped(&x[clip_from..end.max(clip_from)], full_scale);
        let snr_db = 20.0 * (peak_amp / noise_rms).log10();
        let mut reasons = Vec::new();
        if clipped_samples > 0 {
            reasons.push(RejectReason::Saturated);
        }
        if double {
            reasons.push(RejectReason::DoubleImpact);
        }
        if end - start < min_len {
            reasons.push(RejectReason::TooShort);
        }
        if snr_db < opts.min_snr_db {
            reasons.push(RejectReason::LowSnr);
        }
        hits.push(Hit {
            index,
            onset,
            peak,
            start,
            end,
            t_s: onset as f64 / rate_hz,
            peak_amp,
            snr_db,
            clipped_samples,
            double_impact: double,
            kept: reasons.is_empty(),
            reasons,
        });
    }
    Detection {
        hits,
        noise_rms,
        noise_dbfs: 20.0 * noise_rms.log10(),
    }
}

/// Samples at full scale, plus samples in flat tops (four or more equal consecutive values
/// above a quarter of full scale), which is how an analog stage clips before the converter.
fn count_clipped(x: &[f64], full_scale: f64) -> usize {
    let at_fs = x.iter().filter(|v| v.abs() >= full_scale * 0.999).count();
    let at_fs = if at_fs >= 2 { at_fs } else { 0 };
    let mut flat = 0;
    let mut run = 1;
    for i in 1..x.len() {
        if x[i] == x[i - 1] && x[i].abs() > 0.25 * full_scale {
            run += 1;
        } else {
            if run >= 4 {
                flat += run;
            }
            run = 1;
        }
    }
    if run >= 4 {
        flat += run;
    }
    at_fs.max(flat)
}
