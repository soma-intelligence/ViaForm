//! Sampled time series: one channel of one instrument.
//!
//! Timing is either uniform (`rate_hz`) or explicit (one time per sample, in seconds from
//! `start_utc`). Samples sit inline for short series or in an external blob (FLAC, Parquet, CSV)
//! referenced by hash. The clock block says which clock stamped the samples and how that clock
//! was aligned to the record's reference clock: `t_ref = start + t + sync.offset_s`.

use serde::{Deserialize, Serialize};

use crate::anchor::Anchor;
use crate::uncertainty::Uncertainty;
use crate::units::{Quantity, Unit};
use crate::validate::Ctx;

/// A heavy payload stored beside the record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobRef {
    /// Location relative to the project (`measures/<id>/audio.flac`) or `blob://` in the cloud.
    pub uri: String,
    /// Media type (`audio/flac`, `application/vnd.apache.parquet`, `model/ply`).
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

impl BlobRef {
    pub(crate) fn validate(&self, cx: &mut Ctx, path: &str) {
        cx.non_empty(&format!("{path}.uri"), &self.uri);
        cx.non_empty(&format!("{path}.media_type"), &self.media_type);
        if let Some(h) = &self.sha256 {
            cx.sha256(&format!("{path}.sha256"), h);
        }
    }
}

/// Sample times.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Timing {
    /// Sample `i` at `i / rate_hz` seconds.
    Uniform { rate_hz: f64 },
    /// One time per sample, seconds from `start_utc`, strictly increasing.
    Explicit { times_s: Vec<f64> },
}

/// Sample values, in the series unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "storage", rename_all = "snake_case", deny_unknown_fields)]
pub enum SeriesData {
    Inline { values: Vec<f64> },
    External { blob: BlobRef, count: u64 },
}

/// The clock that stamped the samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockSource {
    /// Host monotonic clock (iPhone `mach_continuous_time`, audio clock).
    HostMonotonic,
    /// Kit hub crystal; probes of one hub share it through the SYNC line.
    HubCrystal,
    /// Wall clock disciplined by NTP.
    Ntp,
    Gps,
    /// Times read from an imported file.
    Imported,
    Unknown,
}

/// How the series clock was aligned to the record's reference clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMethod {
    /// Same clock as the reference: offset is zero by construction.
    SameClock,
    /// Shared hardware line between probes of one hub.
    SharedLine,
    /// Application ping exchange over BLE (NTP-like, minimum round trip).
    BlePing,
    /// A knock seen by both sides (hub IMU and iPhone microphone or IMU).
    Knock,
    /// The hub LED flash filmed by the camera.
    Flash,
    /// Beacon from a master hub (ESP-NOW).
    Beacon,
    Manual,
}

/// Estimated offset between this series and the reference clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncEstimate {
    pub method: SyncMethod,
    /// Add to series times to get reference times, seconds.
    pub offset_s: f64,
    /// Standard uncertainty of the offset, seconds.
    pub offset_u_s: f64,
    /// Series id or instrument id taken as reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    pub source: ClockSource,
    /// Drift against the reference, parts per million.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drift_ppm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncEstimate>,
}

/// One channel of samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeSeries {
    pub id: String,
    pub quantity: Quantity,
    pub unit: Unit,
    /// Id of the instrument in the record.
    pub instrument: String,
    /// Where on the design the channel measures, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Time of sample zero (`t = 0`).
    pub start_utc: String,
    pub timing: Timing,
    pub clock: Clock,
    /// Uncertainty of one sample, in `unit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<Uncertainty>,
    pub data: SeriesData,
}

impl TimeSeries {
    /// Number of samples.
    pub fn len(&self) -> u64 {
        match &self.data {
            SeriesData::Inline { values } => values.len() as u64,
            SeriesData::External { count, .. } => *count,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Time of sample `i` on the series clock, seconds from `start_utc`.
    pub fn time_of(&self, i: u64) -> Option<f64> {
        if i >= self.len() {
            return None;
        }
        match &self.timing {
            Timing::Uniform { rate_hz } => Some(i as f64 / rate_hz),
            Timing::Explicit { times_s } => times_s.get(i as usize).copied(),
        }
    }

    /// Time of sample `i` on the reference clock (sync offset applied).
    pub fn reference_time_of(&self, i: u64) -> Option<f64> {
        let offset = self.clock.sync.as_ref().map_or(0.0, |s| s.offset_s);
        self.time_of(i).map(|t| t + offset)
    }

    /// Span from the first to the last sample, seconds.
    pub fn duration_s(&self) -> f64 {
        match self.len() {
            0 => 0.0,
            n => self.time_of(n - 1).unwrap_or(0.0) - self.time_of(0).unwrap_or(0.0),
        }
    }

    pub(crate) fn validate(&self, cx: &mut Ctx, path: &str) {
        cx.non_empty(&format!("{path}.id"), &self.id);
        cx.non_empty(&format!("{path}.instrument"), &self.instrument);
        if self.unit.quantity() != self.quantity {
            cx.err(
                &format!("{path}.unit"),
                format!(
                    "unit `{}` measures {}, but the series declares {}",
                    self.unit,
                    self.unit.quantity(),
                    self.quantity
                ),
            );
        }
        if let Some(a) = &self.anchor {
            a.validate(cx, &format!("{path}.anchor"));
        }
        cx.timestamp(&format!("{path}.start_utc"), &self.start_utc);
        let n = self.len();
        if n == 0 {
            cx.err(
                &format!("{path}.data"),
                "a series needs at least one sample",
            );
        }
        match &self.timing {
            Timing::Uniform { rate_hz } => cx.positive(&format!("{path}.timing.rate_hz"), *rate_hz),
            Timing::Explicit { times_s } => {
                let p = format!("{path}.timing.times_s");
                if times_s.iter().any(|t| !t.is_finite()) {
                    cx.err(&p, "times must be finite numbers");
                } else if let Some(i) = times_s.windows(2).position(|w| w[1] <= w[0]) {
                    cx.err(
                        &p,
                        format!(
                            "times must strictly increase (sample {} is not after sample {i})",
                            i + 1
                        ),
                    );
                }
                if times_s.len() as u64 != n {
                    cx.err(&p, format!("{} times for {n} samples", times_s.len()));
                }
            }
        }
        match &self.data {
            SeriesData::Inline { values } => {
                if let Some(i) = values.iter().position(|v| !v.is_finite()) {
                    cx.err(
                        &format!("{path}.data.values[{i}]"),
                        "must be a finite number",
                    );
                }
            }
            SeriesData::External { blob, .. } => blob.validate(cx, &format!("{path}.data.blob")),
        }
        if let Some(d) = self.clock.drift_ppm {
            cx.finite(&format!("{path}.clock.drift_ppm"), d);
        }
        if let Some(s) = &self.clock.sync {
            let p = format!("{path}.clock.sync");
            cx.finite(&format!("{p}.offset_s"), s.offset_s);
            let pu = format!("{p}.offset_u_s");
            if cx.finite(&pu, s.offset_u_s) && s.offset_u_s < 0.0 {
                cx.err(&pu, "must not be negative");
            }
            if s.method != SyncMethod::SameClock && s.offset_u_s == 0.0 {
                cx.err(
                    &pu,
                    "only `same_clock` sync may claim a zero offset uncertainty",
                );
            }
        }
        if let Some(u) = &self.uncertainty {
            cx.uncertainty(&format!("{path}.uncertainty"), u);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(timing: Timing, values: Vec<f64>) -> TimeSeries {
        TimeSeries {
            id: "ch1".into(),
            quantity: Quantity::Force,
            unit: Unit::Newton,
            instrument: "load".into(),
            anchor: None,
            start_utc: "2026-12-03T14:02:11Z".into(),
            timing,
            clock: Clock {
                source: ClockSource::HubCrystal,
                drift_ppm: Some(12.4),
                sync: Some(SyncEstimate {
                    method: SyncMethod::Knock,
                    offset_s: 0.25,
                    offset_u_s: 0.002,
                    reference: None,
                }),
            },
            uncertainty: None,
            data: SeriesData::Inline { values },
        }
    }

    #[test]
    fn uniform_timing() {
        let s = series(Timing::Uniform { rate_hz: 80.0 }, vec![0.0; 81]);
        assert_eq!(s.len(), 81);
        assert_eq!(s.time_of(40), Some(0.5));
        assert_eq!(s.reference_time_of(40), Some(0.75));
        assert_eq!(s.duration_s(), 1.0);
        assert_eq!(s.time_of(81), None);
        let mut cx = Ctx::default();
        s.validate(&mut cx, "s");
        assert!(cx.errors.is_empty(), "{:?}", cx.errors);
    }

    #[test]
    fn explicit_timing_must_match_and_increase() {
        let mut cx = Ctx::default();
        series(
            Timing::Explicit {
                times_s: vec![0.0, 0.1, 0.1],
            },
            vec![1.0, 2.0],
        )
        .validate(&mut cx, "s");
        let msgs: Vec<_> = cx.errors.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(
            msgs,
            [
                "times must strictly increase (sample 2 is not after sample 1)",
                "3 times for 2 samples"
            ]
        );
    }

    #[test]
    fn unit_must_match_quantity_and_rate_positive() {
        let mut s = series(Timing::Uniform { rate_hz: 0.0 }, vec![1.0]);
        s.unit = Unit::Millimetre;
        let mut cx = Ctx::default();
        s.validate(&mut cx, "s");
        let paths: Vec<_> = cx.errors.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["s.unit", "s.timing.rate_hz"]);
    }
}
