//! Time-domain simulation of a driver, a chain of lossless line segments and a termination,
//! by the method of characteristics (each segment is an exact delay with its characteristic
//! impedance at both ends). Handles a nonlinear driver (simplified IBIS: pull-up and pull-down
//! V-I tables switched by a ramp) and a capacitive load. Losses belong to the frequency-domain
//! path in [`crate::channel`].

use crate::math::sample_at;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One lossless segment.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// Characteristic impedance, ohm.
    pub z0: f64,
    /// One-way delay, s.
    pub delay: f64,
}

/// What drives the near end.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Driver {
    /// Ideal source behind a resistance, swinging between two levels.
    Resistive {
        /// Output resistance (include any series termination), ohm.
        r: f64,
        #[serde(default)]
        v_low: f64,
        #[serde(default = "one")]
        v_high: f64,
    },
    /// Simplified IBIS buffer. Tables are in absolute output voltage:
    /// `pullup` gives the current the pull-up sources into the pin, `pulldown` the current
    /// the pull-down sinks from it, both in amperes, `[volts, amps]` sorted by voltage.
    /// The ramp is linear over the stimulus rise time.
    Ibis {
        pullup: Vec<[f64; 2]>,
        pulldown: Vec<[f64; 2]>,
        /// Die capacitance, F.
        #[serde(default)]
        c_comp: f64,
    },
}

fn one() -> f64 {
    1.0
}

/// Far-end termination: a resistor to `vtt` (none when `r` is absent) in parallel with `c`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Termination {
    #[serde(default)]
    pub r: Option<f64>,
    #[serde(default)]
    pub vtt: f64,
    /// Load capacitance, F.
    #[serde(default)]
    pub c: f64,
}

/// The logic level the driver follows.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stimulus {
    /// Low until `delay`, then a ramp to high.
    Step {
        #[serde(default)]
        delay: f64,
    },
    /// A bit sequence, `ui` seconds per bit, starting at `delay`.
    Bits {
        bits: Vec<u8>,
        ui: f64,
        #[serde(default)]
        delay: f64,
    },
}

impl Stimulus {
    /// Logic level in `[0, 1]` at `t` for a linear edge of `rise` seconds (0 to 100 %).
    pub fn level(&self, t: f64, rise: f64) -> f64 {
        let ramp = |x: f64| if rise <= 0.0 { if x >= 0.0 { 1.0 } else { 0.0 } } else { (x / rise).clamp(0.0, 1.0) };
        match self {
            Stimulus::Step { delay } => ramp(t - delay),
            Stimulus::Bits { bits, ui, delay } => {
                if bits.is_empty() {
                    return 0.0;
                }
                let x = t - delay;
                let k = if x < 0.0 { 0 } else { ((x / ui).floor() as usize).min(bits.len() - 1) };
                let cur = f64::from(bits[k].min(1));
                if x < 0.0 {
                    return 0.0; // the line rests low before the first bit
                }
                if k == 0 {
                    return blend(0.0, cur, ramp(x));
                }
                let prev = f64::from(bits[k - 1].min(1));
                blend(prev, cur, ramp(x - k as f64 * ui))
            }
        }
    }
}

fn blend(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// A driver, segments and termination.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Chain {
    pub driver: Driver,
    pub segments: Vec<Segment>,
    #[serde(default)]
    pub termination: Termination,
}

/// Sampled waveforms at the near and far ends.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Waveforms {
    /// Time step, s; sample `n` is at `n * dt`.
    pub dt: f64,
    pub near: Vec<f64>,
    pub far: Vec<f64>,
}

impl Waveforms {
    pub fn time(&self) -> Vec<f64> {
        (0..self.near.len()).map(|n| n as f64 * self.dt).collect()
    }
}

fn table(t: &[[f64; 2]], v: f64) -> f64 {
    if t.is_empty() {
        return 0.0;
    }
    if v <= t[0][0] {
        return t[0][1];
    }
    let last = t.len() - 1;
    if v >= t[last][0] {
        return t[last][1];
    }
    let i = t.partition_point(|p| p[0] <= v).saturating_sub(1);
    let (a, b) = (t[i], t[i + 1]);
    a[1] + (v - a[0]) / (b[0] - a[0]) * (b[1] - a[1])
}

/// Current leaving the node into the driver at voltage `v` for logic level `lv`.
fn driver_current(d: &Driver, v: f64, lv: f64) -> f64 {
    match d {
        Driver::Resistive { r, v_low, v_high } => (v - (v_low + (v_high - v_low) * lv)) / r,
        Driver::Ibis { pullup, pulldown, .. } => (1.0 - lv) * table(pulldown, v) - lv * table(pullup, v),
    }
}

fn term_current(t: &Termination, v: f64) -> f64 {
    t.r.map_or(0.0, |r| (v - t.vtt) / r)
}

/// Root of an increasing function by bisection, after bracketing.
fn solve_increasing(f: impl Fn(f64) -> f64) -> f64 {
    let (mut lo, mut hi) = (-1.0, 1.0);
    let mut k = 0;
    while f(lo) > 0.0 && k < 60 {
        lo *= 2.0;
        k += 1;
    }
    k = 0;
    while f(hi) < 0.0 && k < 60 {
        hi *= 2.0;
        k += 1;
    }
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if f(mid) > 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
        if hi - lo <= 1e-13 * (1.0 + mid.abs()) {
            break;
        }
    }
    0.5 * (lo + hi)
}

impl Chain {
    pub fn validate(&self) -> Result<(), String> {
        if self.segments.is_empty() {
            return Err("chain needs at least one segment".into());
        }
        for (k, s) in self.segments.iter().enumerate() {
            if !(s.z0 > 0.0 && s.delay > 0.0) {
                return Err(format!("segment {k} needs z0 > 0 and delay > 0"));
            }
        }
        match &self.driver {
            Driver::Resistive { r, .. } if *r <= 0.0 => return Err("driver resistance must be positive".into()),
            Driver::Ibis { pullup, pulldown, .. } => {
                for t in [pullup, pulldown] {
                    if t.len() < 2 || t.windows(2).any(|w| w[1][0] <= w[0][0]) {
                        return Err("IBIS tables need two or more points sorted by voltage".into());
                    }
                }
            }
            _ => {}
        }
        if let Some(r) = self.termination.r
            && r <= 0.0
        {
            return Err("termination resistance must be positive".into());
        }
        Ok(())
    }

    fn c_drv(&self) -> f64 {
        match self.driver {
            Driver::Ibis { c_comp, .. } => c_comp,
            _ => 0.0,
        }
    }

    /// Simulates `t_stop` seconds. `dt` defaults to the smaller of `rise / 20` and a quarter
    /// of the shortest segment delay; it is capped at the shortest delay.
    pub fn simulate(&self, stim: &Stimulus, rise: f64, t_stop: f64, dt: Option<f64>) -> Result<Waveforms, String> {
        self.validate()?;
        let dmin = self.segments.iter().map(|s| s.delay).fold(f64::INFINITY, f64::min);
        let mut dt = dt.unwrap_or_else(|| (rise / 20.0).min(dmin / 4.0));
        if dt.is_nan() || dt <= 0.0 {
            dt = dmin / 4.0;
        }
        dt = dt.min(dmin);
        let steps = (t_stop / dt).ceil() as usize + 1;
        if steps > 20_000_000 {
            return Err(format!("{steps} time steps is too many; raise dt or shorten t_stop"));
        }
        let ns = self.segments.len();
        let nodes = ns + 1;
        // DC operating point at the initial level.
        let l0 = stim.level(0.0, rise);
        let v0 = solve_increasing(|v| driver_current(&self.driver, v, l0) + term_current(&self.termination, v));
        let i0 = term_current(&self.termination, v0);
        // Outgoing (reflected) waves at end a (left) and b (right) of each segment.
        let mut out_a: Vec<Vec<f64>> = self.segments.iter().map(|s| { let mut v = Vec::with_capacity(steps); v.push((v0 + s.z0 * i0) / 2.0); v }).collect();
        let mut out_b: Vec<Vec<f64>> = self.segments.iter().map(|s| { let mut v = Vec::with_capacity(steps); v.push((v0 - s.z0 * i0) / 2.0); v }).collect();
        let mut volts = vec![v0; nodes];
        let mut near = Vec::with_capacity(steps);
        let mut far = Vec::with_capacity(steps);
        near.push(v0);
        far.push(v0);
        // Trapezoidal capacitor state (current) at the driver and the load.
        let (cd, cl) = (self.c_drv(), self.termination.c);
        let (gd, gl) = (2.0 * cd / dt, 2.0 * cl / dt);
        let (mut icd, mut icl) = (0.0, 0.0);
        for n in 1..steps {
            let t = n as f64 * dt;
            let lv = stim.level(t, rise);
            let mut new_v = vec![0.0; nodes];
            let mut inc_left = vec![0.0; ns]; // incident at end a of segment k
            let mut inc_right = vec![0.0; ns]; // incident at end b
            for (k, s) in self.segments.iter().enumerate() {
                let pos = n as f64 - s.delay / dt;
                inc_left[k] = sample_at(&out_b[k], pos);
                inc_right[k] = sample_at(&out_a[k], pos);
            }
            for (node, slot) in new_v.iter_mut().enumerate() {
                // (z, incident) of the segment ends meeting at this node.
                let mut ends: Vec<(f64, f64)> = Vec::with_capacity(2);
                if node > 0 {
                    ends.push((self.segments[node - 1].z0, inc_right[node - 1]));
                }
                if node < ns {
                    ends.push((self.segments[node].z0, inc_left[node]));
                }
                let lines = |v: f64| ends.iter().map(|(z, u)| (v - 2.0 * u) / z).sum::<f64>();
                let vp = volts[node];
                *slot = if node == 0 {
                    let hist = gd * vp + icd;
                    solve_increasing(|v| lines(v) + driver_current(&self.driver, v, lv) + gd * v - hist)
                } else if node == ns {
                    let hist = gl * vp + icl;
                    solve_increasing(|v| lines(v) + term_current(&self.termination, v) + gl * v - hist)
                } else {
                    let g: f64 = ends.iter().map(|(z, _)| 1.0 / z).sum();
                    ends.iter().map(|(z, u)| 2.0 * u / z).sum::<f64>() / g
                };
            }
            if cd > 0.0 {
                icd = gd * (new_v[0] - volts[0]) - icd;
            }
            if cl > 0.0 {
                icl = gl * (new_v[ns] - volts[ns]) - icl;
            }
            for k in 0..ns {
                out_a[k].push(new_v[k] - inc_left[k]);
                out_b[k].push(new_v[k + 1] - inc_right[k]);
            }
            volts = new_v;
            near.push(volts[0]);
            far.push(volts[ns]);
        }
        Ok(Waveforms { dt, near, far })
    }
}

/// Reflection coefficient of a real load on a real line.
pub fn gamma(z_load: f64, z0: f64) -> f64 {
    if z_load.is_infinite() {
        return 1.0;
    }
    (z_load - z0) / (z_load + z0)
}

/// Step-response summary at one node.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StepSummary {
    pub initial: f64,
    pub final_value: f64,
    /// Peak above the final value, as a fraction of the swing.
    pub overshoot: f64,
    /// Lowest dip below the final value after first crossing it, as a fraction of the swing.
    pub ringback: f64,
    /// Time after which the waveform stays within 5 % of the swing around the final value, s.
    pub settling_time: f64,
    /// First 50 % crossing, s.
    pub t50: Option<f64>,
}

/// Summarises a rising step at `dt` spacing.
pub fn step_summary(v: &[f64], dt: f64) -> StepSummary {
    let initial = v.first().copied().unwrap_or(0.0);
    let final_value = v.last().copied().unwrap_or(0.0);
    let swing = final_value - initial;
    let s = if swing.abs() > 1e-15 { swing } else { 1.0 };
    let peak = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mid = initial + 0.5 * swing;
    let t50 = v.windows(2).position(|w| (w[0] - mid) * (w[1] - mid) <= 0.0 && w[0] != w[1]).map(|i| {
        let f = (mid - v[i]) / (v[i + 1] - v[i]);
        (i as f64 + f) * dt
    });
    let first_cross = v.iter().position(|&x| (x - final_value) * s.signum() >= 0.0).unwrap_or(v.len());
    let low_after = v[first_cross.min(v.len().saturating_sub(1))..].iter().copied().fold(f64::INFINITY, f64::min);
    let band = 0.05 * s.abs();
    let last_out = v.iter().rposition(|&x| (x - final_value).abs() > band);
    StepSummary {
        initial,
        final_value,
        overshoot: ((peak - final_value) / s).max(0.0),
        ringback: ((final_value - low_after) / s).max(0.0),
        settling_time: last_out.map_or(0.0, |i| (i + 1) as f64 * dt),
        t50,
    }
}

/// TDR impedance profile from the near-end voltage of a step `amplitude` launched through
/// `z_ref`: `Z = z_ref (1 + rho) / (1 - rho)`, `rho = (v - A/2) / (A/2)`. Clamped to 1e6 ohm.
pub fn tdr_impedance(near: &[f64], amplitude: f64, z_ref: f64) -> Vec<f64> {
    let inc = amplitude / 2.0;
    near.iter()
        .map(|&v| {
            let rho = ((v - inc) / inc).clamp(-1.0, 1.0);
            if rho >= 1.0 - 1e-9 { 1e6 } else { (z_ref * (1.0 + rho) / (1.0 - rho)).min(1e6) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(rs: f64, z0: f64, rl: Option<f64>) -> Chain {
        Chain {
            driver: Driver::Resistive { r: rs, v_low: 0.0, v_high: 1.0 },
            segments: vec![Segment { z0, delay: 1e-9 }],
            termination: Termination { r: rl, vtt: 0.0, c: 0.0 },
        }
    }

    #[test]
    fn open_line_doubles_after_one_delay() {
        let w = chain(50.0, 50.0, None).simulate(&Stimulus::Step { delay: 0.0 }, 50e-12, 5e-9, Some(10e-12)).unwrap();
        let at = |t: f64| w.far[(t / w.dt).round() as usize];
        assert!(at(0.9e-9).abs() < 1e-9);
        assert!((at(1.5e-9) - 1.0).abs() < 1e-9);
        assert!((w.near[(0.5e-9 / w.dt) as usize] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn ibis_driver_with_linear_tables_matches_resistor() {
        // Pull-up sources (1 - v)/25 A, pull-down sinks v/25 A: a 25 ohm driver to 0 / 1 V.
        let pu = vec![[-5.0, 6.0 / 25.0], [5.0, -4.0 / 25.0]];
        let pd = vec![[-5.0, -5.0 / 25.0], [5.0, 5.0 / 25.0]];
        let mut ch = chain(25.0, 50.0, Some(100.0));
        let a = ch.simulate(&Stimulus::Step { delay: 0.1e-9 }, 100e-12, 6e-9, Some(5e-12)).unwrap();
        ch.driver = Driver::Ibis { pullup: pu, pulldown: pd, c_comp: 0.0 };
        let b = ch.simulate(&Stimulus::Step { delay: 0.1e-9 }, 100e-12, 6e-9, Some(5e-12)).unwrap();
        for (x, y) in a.far.iter().zip(&b.far) {
            assert!((x - y).abs() < 1e-9);
        }
    }
}
