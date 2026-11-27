//! PRBS patterns, eye synthesis from a step response and eye measurement (vertical and
//! horizontal opening, deterministic jitter).

use crate::math::sample_at;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Standard PRBS orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Prbs {
    Prbs7,
    Prbs9,
    Prbs11,
    Prbs15,
    Prbs23,
    Prbs31,
}

impl Prbs {
    /// `(order, tap)` of the polynomial `x^order + x^tap + 1`.
    fn poly(self) -> (u32, u32) {
        match self {
            Prbs::Prbs7 => (7, 6),
            Prbs::Prbs9 => (9, 5),
            Prbs::Prbs11 => (11, 9),
            Prbs::Prbs15 => (15, 14),
            Prbs::Prbs23 => (23, 18),
            Prbs::Prbs31 => (31, 28),
        }
    }

    /// Sequence period, `2^order - 1`.
    pub fn period(self) -> u64 {
        (1u64 << self.poly().0) - 1
    }

    /// First `n` bits from the all-ones seed.
    pub fn bits(self, n: usize) -> Vec<u8> {
        let (order, tap) = self.poly();
        let mask = (1u64 << order) - 1;
        let mut s = mask;
        (0..n)
            .map(|_| {
                let b = ((s >> (order - 1)) ^ (s >> (tap - 1))) & 1;
                s = ((s << 1) | b) & mask;
                b as u8
            })
            .collect()
    }
}

/// Waveform from a unit step response: `v_low` plus each transition times the step response
/// shifted to its bit edge. `step[i]` is the response at `i * dt` to a 0 to 1 source edge
/// starting at `t = 0`; the step is held at its last value beyond its length. `ui` must be a
/// whole number of `dt`.
pub fn synthesize(step: &[f64], dt: f64, bits: &[u8], ui: f64, v_low: f64, v_high: f64) -> Vec<f64> {
    let spu = (ui / dt).round().max(1.0) as usize;
    let len = bits.len() * spu + step.len();
    let swing = v_high - v_low;
    let final_gain = step.last().copied().unwrap_or(0.0);
    let mut y = vec![0.0; len];
    let mut prev = 0.0;
    for (k, b) in bits.iter().enumerate() {
        let cur = f64::from((*b).min(1));
        let d = (cur - prev) * swing;
        prev = cur;
        if d == 0.0 {
            continue;
        }
        let start = k * spu;
        for (i, yv) in y.iter_mut().enumerate().skip(start) {
            let j = i - start;
            *yv += d * if j < step.len() { step[j] } else { final_gain };
        }
    }
    // DC from v_low through the channel's DC gain.
    for yv in y.iter_mut() {
        *yv += v_low * final_gain;
    }
    y
}

/// Measured eye.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Eye {
    pub ui: f64,
    /// Decision threshold, V.
    pub threshold: f64,
    /// Inner eye height at the best phase (negative when closed), V.
    pub height: f64,
    /// Horizontal opening where the inner height stays positive, s.
    pub width: f64,
    /// Horizontal opening in unit intervals.
    pub width_ui: f64,
    /// Peak-to-peak spread of threshold crossings (deterministic jitter), s.
    pub dj_pp: f64,
    /// Mean one and zero levels at the eye centre, V.
    pub level_one: f64,
    pub level_zero: f64,
    /// Time of the first eye centre in the waveform, s.
    pub center: f64,
    /// Traces for plotting: each is two UI centred on an eye opening, `phases * 2` points.
    pub traces: Vec<Vec<f64>>,
    /// Points per UI in `traces`.
    pub phases: usize,
}

/// Measures the eye of `wave` (sampled at `dt`) carrying `bits` at `ui` per bit. The first
/// `skip` bits are ignored (start-up). The bit-to-sample alignment is found by correlation,
/// so any channel delay up to a quarter of the record is handled. `threshold` defaults to
/// the midpoint between the mean levels.
pub fn analyze(wave: &[f64], dt: f64, bits: &[u8], ui: f64, skip: usize, threshold: Option<f64>, max_traces: usize) -> Result<Eye, String> {
    const P: usize = 64;
    if bits.len() < skip + 8 {
        return Err("need at least 8 bits after the skipped ones".into());
    }
    let span = (wave.len() as f64 - 1.0) * dt;
    let v_at = |t: f64| sample_at(wave, t / dt);
    let step = ui / P as f64;
    let thr0 = threshold.unwrap_or_else(|| {
        let lo = wave.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = wave.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        0.5 * (lo + hi)
    });
    let sign = |b: u8| if b > 0 { 1.0 } else { -1.0 };
    // Usable bits for lag L: k * ui + L * step < span.
    let max_lag = ((span / 4.0) / step) as usize;
    let mut best = (0usize, f64::NEG_INFINITY);
    for lag in 0..=max_lag {
        let t0 = lag as f64 * step;
        let mut score = 0.0;
        let mut cnt = 0;
        for (k, b) in bits.iter().enumerate().skip(skip) {
            let t = t0 + k as f64 * ui;
            if t > span {
                break;
            }
            score += sign(*b) * (v_at(t) - thr0);
            cnt += 1;
        }
        if cnt > 0 && score / cnt as f64 > best.1 {
            best = (lag, score / cnt as f64);
        }
    }
    let used = |t0: f64| bits.iter().enumerate().skip(skip).filter(move |(k, _)| t0 + *k as f64 * ui <= span);
    let height_at = |t0: f64| -> (f64, f64, f64) {
        let (mut lo1, mut hi0, mut s1, mut s0, mut n1, mut n0) = (f64::INFINITY, f64::NEG_INFINITY, 0.0, 0.0, 0, 0);
        for (k, b) in used(t0) {
            let v = v_at(t0 + k as f64 * ui);
            if *b > 0 {
                lo1 = lo1.min(v);
                s1 += v;
                n1 += 1;
            } else {
                hi0 = hi0.max(v);
                s0 += v;
                n0 += 1;
            }
        }
        (lo1 - hi0, if n1 > 0 { s1 / n1 as f64 } else { 0.0 }, if n0 > 0 { s0 / n0 as f64 } else { 0.0 })
    };
    // Refine: best inner height within one UI of the correlation peak.
    let base = best.0 as f64 * step;
    let mut center = base;
    let mut hbest = f64::NEG_INFINITY;
    for p in 0..=2 * P {
        let t0 = base - ui + p as f64 * step;
        if t0 < 0.0 {
            continue;
        }
        let h = height_at(t0).0;
        if h > hbest {
            hbest = h;
            center = t0;
        }
    }
    let (height, l1, l0) = height_at(center);
    let thr = threshold.unwrap_or(0.5 * (l1 + l0));
    // Width: walk out from the centre while the eye stays open, interpolating the edge.
    let edge = |dir: f64| -> f64 {
        let mut prev_h = height;
        for p in 1..=P {
            let t0 = center + dir * p as f64 * step;
            if t0 < 0.0 {
                return (p - 1) as f64 * step;
            }
            let h = height_at(t0).0;
            if h <= 0.0 {
                let frac = if prev_h > h { prev_h / (prev_h - h) } else { 0.0 };
                return (p as f64 - 1.0 + frac) * step;
            }
            prev_h = h;
        }
        P as f64 * step
    };
    let width = if height > 0.0 { (edge(-1.0) + edge(1.0)).min(ui) } else { 0.0 };
    // Deterministic jitter: threshold crossings at bit transitions, relative to the boundary.
    let mut offs: Vec<f64> = Vec::new();
    for (k, b) in used(center).skip(1) {
        if bits[k - 1] == *b {
            continue;
        }
        let boundary = center + k as f64 * ui - ui / 2.0;
        let fine = 4 * P;
        let mut prev_t = boundary - ui / 2.0;
        let mut prev_v = v_at(prev_t) - thr;
        for i in 1..=fine {
            let t = boundary - ui / 2.0 + i as f64 * ui / fine as f64;
            let v = v_at(t) - thr;
            if prev_v * v <= 0.0 && prev_v != v {
                offs.push(prev_t + (t - prev_t) * prev_v / (prev_v - v) - boundary);
                break;
            }
            prev_t = t;
            prev_v = v;
        }
    }
    let dj_pp = if offs.is_empty() {
        0.0
    } else {
        offs.iter().copied().fold(f64::NEG_INFINITY, f64::max) - offs.iter().copied().fold(f64::INFINITY, f64::min)
    };
    let mut traces = Vec::new();
    for (k, _) in used(center) {
        if traces.len() >= max_traces {
            break;
        }
        let t_start = center + k as f64 * ui - ui;
        if t_start < 0.0 || t_start + 2.0 * ui > span {
            continue;
        }
        traces.push((0..2 * P).map(|i| v_at(t_start + i as f64 * step)).collect());
    }
    Ok(Eye {
        ui,
        threshold: thr,
        height,
        width,
        width_ui: width / ui,
        dj_pp,
        level_one: l1,
        level_zero: l0,
        center,
        traces,
        phases: P,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prbs7_has_full_period_and_balance() {
        let b = Prbs::Prbs7.bits(254);
        assert_eq!(&b[..127], &b[127..]);
        assert_eq!(b[..127].iter().filter(|x| **x == 1).count(), 64);
        for p in 1..127 {
            assert_ne!(&b[..127 - p], &b[p..127], "period {p} too short");
            if p > 3 {
                break;
            }
        }
    }

    #[test]
    fn ideal_channel_has_open_eye() {
        let dt = 1e-12;
        // Step response: 0.5 V/V after 20 ps delay, 30 ps ramp.
        let step: Vec<f64> = (0..200).map(|i| ((i as f64 - 20.0) / 30.0).clamp(0.0, 1.0)).collect();
        let bits = Prbs::Prbs7.bits(127);
        let w = synthesize(&step, dt, &bits, 100e-12, 0.0, 1.0);
        let e = analyze(&w, dt, &bits, 100e-12, 4, None, 50).unwrap();
        assert!((e.height - 1.0).abs() < 1e-6, "height {}", e.height);
        assert!(e.dj_pp < 1e-13);
        assert!(e.width_ui > 0.6);
    }
}
