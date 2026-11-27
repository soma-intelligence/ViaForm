//! Hub clock to host clock (`PROTOCOL.md`, section 9).
//!
//! Pings: the host writes its send time, the hub notes its arrival and reply times, the host its
//! receive time. iOS gives no radio timestamps, so each exchange bounds the offset only to half
//! its round trip. The model keeps the tenth of the exchanges with the shortest round trips (least queueing)
//! and fits a line `host - hub = a + b (hub - hub0)`: `a` is the offset, `-b` the hub drift.
//! Its standard uncertainty adds the fit residual and the path asymmetry the round trip leaves
//! (rectangular, half-width = half the shortest round trip).
//!
//! A physical event seen by both clocks (a knock heard by the phone and felt by the hub, an LED
//! flash filmed by the phone) is better: each one measures the offset directly, to the event
//! detection accuracy. With events, their mean residual corrects the ping model.

use viaform_measure::{SyncEstimate, SyncMethod};

use crate::frame::Echo;

/// One ping exchange.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockSample {
    pub t_send_ns: u64,
    pub t_rx_us: u64,
    pub t_tx_us: u64,
    pub t_recv_ns: u64,
}

impl ClockSample {
    /// Round trip without the hub's turnaround, ns.
    pub fn rtt_ns(&self) -> f64 {
        (self.t_recv_ns as f64 - self.t_send_ns as f64)
            - (self.t_tx_us as f64 - self.t_rx_us as f64) * 1e3
    }

    fn hub_mid_ns(&self) -> f64 {
        (self.t_rx_us as f64 + self.t_tx_us as f64) * 500.0
    }

    fn host_mid_ns(&self) -> f64 {
        (self.t_send_ns as f64 + self.t_recv_ns as f64) * 0.5
    }
}

/// A physical event timed on both clocks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncEvent {
    pub method: SyncMethod,
    pub t_hub_us: u64,
    pub t_host_ns: u64,
    /// Standard uncertainty of the host-side detection (audio onset, video frame), ns.
    pub u_detect_ns: f64,
}

/// The fitted mapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockModel {
    hub0_ns: f64,
    a_ns: f64,
    b: f64,
    /// Hub drift against the host, ppm (positive: the hub runs fast).
    pub drift_ppm: f64,
    /// RMS of the fit residuals, ns.
    pub residual_ns: f64,
    /// Standard uncertainty of a mapped time, ns.
    pub u_ns: f64,
    pub method: SyncMethod,
    pub samples_used: usize,
}

impl ClockModel {
    /// Host time (ns) of a hub time (µs).
    pub fn to_host_ns(&self, hub_us: u64) -> f64 {
        let m = hub_us as f64 * 1e3;
        m + self.a_ns + self.b * (m - self.hub0_ns)
    }

    /// For a `viaform.measure` series: `offset_s` is the host time of the series' first sample
    /// relative to `reference_host_ns` (the instant written as the record's `start_utc`).
    pub fn sync_estimate(&self, first_sample_hub_us: u64, reference_host_ns: u64) -> SyncEstimate {
        SyncEstimate {
            method: self.method,
            offset_s: (self.to_host_ns(first_sample_hub_us) - reference_host_ns as f64) * 1e-9,
            offset_u_s: (self.u_ns * 1e-9).max(1e-9),
            reference: Some("host".into()),
        }
    }
}

/// Collects pings and events, then fits.
#[derive(Debug, Clone, Default)]
pub struct ClockSync {
    samples: Vec<ClockSample>,
    events: Vec<SyncEvent>,
}

impl ClockSync {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_sample(&mut self, s: ClockSample) {
        self.samples.push(s);
    }

    /// Add an echo received at `t_recv_ns` (host monotonic clock).
    pub fn add_echo(&mut self, e: &Echo, t_recv_ns: u64) {
        self.samples.push(ClockSample {
            t_send_ns: e.t_host_ns,
            t_rx_us: e.t_rx_us,
            t_tx_us: e.t_tx_us,
            t_recv_ns,
        });
    }

    pub fn add_event(&mut self, e: SyncEvent) {
        self.events.push(e);
    }

    pub fn samples(&self) -> &[ClockSample] {
        &self.samples
    }

    /// Fit from the pings alone.
    pub fn ping_model(&self) -> Option<ClockModel> {
        let mut s: Vec<&ClockSample> = self.samples.iter().filter(|s| s.rtt_ns() >= 0.0).collect();
        if s.len() < 2 {
            return None;
        }
        s.sort_by(|a, b| a.rtt_ns().total_cmp(&b.rtt_ns()));
        let keep = (s.len() / 10).max(3).min(s.len());
        let kept = &s[..keep];
        let rtt_min = kept[0].rtt_ns();
        let n = kept.len() as f64;
        let hub0 = kept.iter().map(|x| x.hub_mid_ns()).sum::<f64>() / n;
        let xs: Vec<f64> = kept.iter().map(|x| x.hub_mid_ns() - hub0).collect();
        let ys: Vec<f64> = kept.iter().map(|x| x.host_mid_ns() - x.hub_mid_ns()).collect();
        let ybar = ys.iter().sum::<f64>() / n;
        let sxx: f64 = xs.iter().map(|x| x * x).sum();
        let b = if sxx > 0.0 && kept.len() >= 3 {
            xs.iter().zip(&ys).map(|(x, y)| x * (y - ybar)).sum::<f64>() / sxx
        } else {
            0.0
        };
        let a = ybar;
        let resid: f64 = xs
            .iter()
            .zip(&ys)
            .map(|(x, y)| (y - a - b * x).powi(2))
            .sum::<f64>();
        let dof = (kept.len() as f64 - 2.0).max(1.0);
        let residual_ns = (resid / dof).sqrt();
        let asym = rtt_min / 2.0 / 3f64.sqrt();
        Some(ClockModel {
            hub0_ns: hub0,
            a_ns: a,
            b,
            drift_ppm: -b * 1e6,
            residual_ns,
            u_ns: (residual_ns * residual_ns + asym * asym).sqrt(),
            method: SyncMethod::BlePing,
            samples_used: kept.len(),
        })
    }

    /// Best model: pings, corrected by the events when there are any.
    pub fn model(&self) -> Option<ClockModel> {
        let base = self.ping_model();
        if self.events.is_empty() {
            return base;
        }
        // Without pings, events alone fix the offset (no drift).
        let mut m = base.unwrap_or(ClockModel {
            hub0_ns: self.events[0].t_hub_us as f64 * 1e3,
            a_ns: self.events[0].t_host_ns as f64 - self.events[0].t_hub_us as f64 * 1e3,
            b: 0.0,
            drift_ppm: 0.0,
            residual_ns: 0.0,
            u_ns: 0.0,
            method: SyncMethod::Knock,
            samples_used: 0,
        });
        let r: Vec<f64> = self
            .events
            .iter()
            .map(|e| e.t_host_ns as f64 - m.to_host_ns(e.t_hub_us))
            .collect();
        let n = r.len() as f64;
        let mean = r.iter().sum::<f64>() / n;
        let sd = if r.len() > 1 {
            (r.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
        } else {
            0.0
        };
        let u_detect = (self.events.iter().map(|e| e.u_detect_ns.powi(2)).sum::<f64>() / n).sqrt();
        m.a_ns += mean;
        // Spread of the events (type A on their mean) and the detection accuracy of one event.
        m.u_ns = ((sd * sd) / n + u_detect * u_detect).sqrt().max(1.0);
        m.residual_ns = sd;
        // The most frequent event kind names the method.
        let flashes = self.events.iter().filter(|e| e.method == SyncMethod::Flash).count();
        m.method = if flashes * 2 > self.events.len() {
            SyncMethod::Flash
        } else {
            SyncMethod::Knock
        };
        Some(m)
    }

    /// Residual of each event after the final model, ns (for the E4 check).
    pub fn event_residuals(&self) -> Vec<f64> {
        let Some(m) = self.model() else {
            return Vec::new();
        };
        self.events
            .iter()
            .map(|e| e.t_host_ns as f64 - m.to_host_ns(e.t_hub_us))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::rng::Rng;

    /// Hub clock: starts 3.2 s after the host and runs 12.4 ppm fast.
    fn hub_us(host_ns: f64) -> u64 {
        ((host_ns * (1.0 + 12.4e-6) + 3.2e9) / 1e3) as u64
    }

    fn pings(rng: &mut Rng, n: usize) -> ClockSync {
        let mut c = ClockSync::new();
        for i in 0..n {
            let send = 1e9 + i as f64 * 1e9;
            // Uplink waits for the next connection event (0 to 30 ms) plus queueing; downlink too.
            let up = 1e6 + rng.uniform() * 30e6 + rng.exp(3e6);
            let turn = 200e3;
            let down = 1e6 + rng.uniform() * 30e6 + rng.exp(3e6);
            let rx = send + up;
            let tx = rx + turn;
            c.add_sample(ClockSample {
                t_send_ns: send as u64,
                t_rx_us: hub_us(rx),
                t_tx_us: hub_us(tx),
                t_recv_ns: (tx + down) as u64,
            });
        }
        c
    }

    #[test]
    fn pings_give_milliseconds_and_the_drift() {
        let mut rng = Rng::new(11);
        let c = pings(&mut rng, 1200);
        let m = c.ping_model().unwrap();
        // Connection events spread each leg over 30 ms: the drift is known to a couple of ppm.
        assert!((m.drift_ppm - 12.4).abs() < 2.0, "drift {}", m.drift_ppm);
        let truth = 300e9;
        let err = (m.to_host_ns(hub_us(truth)) - truth).abs();
        assert!(err < 3e6, "error {err} ns");
        assert!(m.u_ns > 0.3e6 && m.u_ns < 10e6, "u {}", m.u_ns);
    }

    #[test]
    fn knocks_tighten_to_the_detection_accuracy() {
        let mut rng = Rng::new(12);
        let mut c = pings(&mut rng, 600);
        for k in 0..20 {
            let t = 20e9 + k as f64 * 25e9;
            c.add_event(SyncEvent {
                method: SyncMethod::Knock,
                t_hub_us: hub_us(t),
                t_host_ns: (t + rng.normal() * 1e6) as u64,
                u_detect_ns: 1e6,
            });
        }
        let m = c.model().unwrap();
        assert_eq!(m.method, SyncMethod::Knock);
        let truth = 300e9;
        let err = (m.to_host_ns(hub_us(truth)) - truth).abs();
        assert!(err < 1e6, "error {err} ns");
        let worst = c.event_residuals().iter().fold(0.0f64, |a, r| a.max(r.abs()));
        assert!(worst < 5e6, "worst knock residual {worst} ns");
    }
}
