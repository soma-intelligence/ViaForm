//! A recording session: the stream, the clock, the descriptors, and the `viaform.measure/1`
//! record they make (`kind: sensor_stream`).
//!
//! The record keeps SI values; the raw codes stay in the session (and in the `.viaform` data
//! folder), so a later calibration can rebuild the record.

use std::collections::BTreeMap;
use std::fmt;

use viaform_measure::{
    Anchor, Clock, ClockSource, Conditions, Consent, Instrument, InstrumentKind, MeasureRecord,
    Measured, Measurement, ModelLink, Prediction, Producer, SensorStreamContent,
    SeriesData, StreamEvent, SyncMethod, TimeSeries, Timing, Unit, ValidationErrors,
};

use crate::clock::{ClockModel, ClockSync, SyncEvent};
use crate::convert::{ConvertError, Converter};
use crate::descriptor::{HubInfo, ProbeDescriptor};
use crate::frame::{Echo, EventKind, FrameError, HUB_PORT};
use crate::reassembly::{ChannelSamples, Hole, IngestReport, Reassembler};

/// A channel to record, and where it sits on the design.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelSpec {
    pub port: u8,
    pub voie: u8,
    /// Channel id in the record (default `p<port>v<voie>`).
    pub id: Option<String>,
    pub anchor: Option<Anchor>,
}

impl ChannelSpec {
    pub fn new(port: u8, voie: u8) -> Self {
        ChannelSpec {
            port,
            voie,
            id: None,
            anchor: None,
        }
    }

    pub fn record_id(&self) -> String {
        self.id
            .clone()
            .unwrap_or_else(|| format!("p{}v{}", self.port, self.voie))
    }
}

/// Everything the record needs that the stream does not carry.
#[derive(Debug, Clone)]
pub struct RecordMeta {
    pub id: String,
    pub created_utc: String,
    pub producer: Producer,
    pub consent: Consent,
    pub model: Option<ModelLink>,
    pub operator: Option<String>,
    pub notes: Option<String>,
    pub load_case: Option<String>,
    pub predictions: Vec<Prediction>,
}

/// How complete the session is.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSummary {
    pub frames: u64,
    pub duplicates: u64,
    /// Frames still missing (a replay could bring them).
    pub missing: usize,
    /// Frames the hub said are gone for good.
    pub lost: usize,
    /// Holes per channel id.
    pub holes: BTreeMap<String, Vec<Hole>>,
    /// Samples per channel id.
    pub samples: BTreeMap<String, usize>,
}

#[derive(Debug)]
pub enum RecordError {
    NoProbe(u8),
    NoChannel { port: u8, voie: u8 },
    NoData { port: u8, voie: u8 },
    Convert { port: u8, voie: u8, error: ConvertError },
    Invalid(ValidationErrors),
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordError::NoProbe(p) => write!(f, "no probe descriptor for port {p}"),
            RecordError::NoChannel { port, voie } => {
                write!(f, "probe on port {port} has no channel {voie}")
            }
            RecordError::NoData { port, voie } => {
                write!(f, "no samples received for port {port} channel {voie}")
            }
            RecordError::Convert { port, voie, error } => {
                write!(f, "port {port} channel {voie}: {error}")
            }
            RecordError::Invalid(e) => write!(f, "record does not validate: {e}"),
        }
    }
}

impl std::error::Error for RecordError {}

/// A session in progress.
#[derive(Debug, Clone)]
pub struct Session {
    pub hub: HubInfo,
    pub probes: BTreeMap<u8, ProbeDescriptor>,
    pub channels: Vec<ChannelSpec>,
    pub stream: Reassembler,
    pub clock: ClockSync,
    /// Host monotonic time (ns) of the instant written as `start_utc`.
    pub start_host_ns: u64,
    pub start_utc: String,
    tares: BTreeMap<(u8, u8), f64>,
    marks: Vec<(u64, String)>,
}

impl Session {
    pub fn new(
        hub: HubInfo,
        probes: BTreeMap<u8, ProbeDescriptor>,
        channels: Vec<ChannelSpec>,
        start_host_ns: u64,
        start_utc: &str,
    ) -> Self {
        Session {
            hub,
            probes,
            channels,
            stream: Reassembler::new(),
            clock: ClockSync::new(),
            start_host_ns,
            start_utc: start_utc.into(),
            tares: BTreeMap::new(),
            marks: Vec::new(),
        }
    }

    /// Feed a `stream` notification.
    pub fn ingest(&mut self, bytes: &[u8]) -> IngestReport {
        self.stream.ingest(bytes)
    }

    /// Feed a `clock` notification received at `t_recv_ns` (host monotonic clock).
    pub fn echo(&mut self, bytes: &[u8], t_recv_ns: u64) -> Result<(), FrameError> {
        let e = Echo::decode(bytes)?;
        self.clock.add_echo(&e, t_recv_ns);
        Ok(())
    }

    /// The phone saw a knock or a flash at `t_host_ns`: pair it with the nearest hub event of
    /// the same kind (by the ping model) and add it to the clock fit. Returns false when no hub
    /// event is within 250 ms.
    pub fn sync_event(&mut self, method: SyncMethod, t_host_ns: u64, u_detect_ns: f64) -> bool {
        let kind = match method {
            SyncMethod::Flash => EventKind::Flash,
            _ => EventKind::Knock,
        };
        let Some(model) = self.clock.ping_model() else {
            return false;
        };
        let best = self
            .stream
            .events()
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| (e.t_us, (model.to_host_ns(e.t_us) - t_host_ns as f64).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((t_us, d)) if d < 250e6 => {
                self.clock.add_event(SyncEvent {
                    method,
                    t_hub_us: t_us,
                    t_host_ns,
                    u_detect_ns,
                });
                true
            }
            _ => false,
        }
    }

    /// A marker typed by the user ("2 kg load applied").
    pub fn mark(&mut self, label: &str, t_host_ns: u64) {
        self.marks.push((t_host_ns, label.into()));
    }

    fn descriptor_channel(&self, port: u8, voie: u8) -> Result<&crate::descriptor::ChannelDescriptor, RecordError> {
        self.probes
            .get(&port)
            .ok_or(RecordError::NoProbe(port))?
            .channel(voie)
            .ok_or(RecordError::NoChannel { port, voie })
    }

    /// Converter of a channel, tare applied.
    pub fn converter(&self, port: u8, voie: u8) -> Result<Converter, RecordError> {
        let ch = self.descriptor_channel(port, voie)?;
        let mut c = Converter::new(ch).map_err(|error| RecordError::Convert { port, voie, error })?;
        c.tare_si = self.tares.get(&(port, voie)).copied().unwrap_or(0.0);
        Ok(c)
    }

    pub fn samples(&self, port: u8, voie: u8) -> Option<ChannelSamples> {
        self.stream.samples(port, voie)
    }

    /// Zero a channel on the samples between two hub times.
    pub fn tare(&mut self, port: u8, voie: u8, from_us: u64, to_us: u64) -> Result<f64, RecordError> {
        let s = self.samples(port, voie).ok_or(RecordError::NoData { port, voie })?;
        let raws: Vec<i32> = s
            .t_us
            .iter()
            .zip(&s.raw)
            .filter(|(t, _)| **t >= from_us && **t <= to_us)
            .map(|(_, r)| *r)
            .collect();
        let mut c = self.converter(port, voie)?;
        c.tare_si = 0.0;
        c.tare(&raws);
        self.tares.insert((port, voie), c.tare_si);
        Ok(c.tare_si)
    }

    /// Mean raw code of a channel between two hub times (for calibration points).
    pub fn mean_raw(&self, port: u8, voie: u8, from_us: u64, to_us: u64) -> Option<(f64, usize)> {
        let s = self.samples(port, voie)?;
        let v: Vec<f64> = s
            .t_us
            .iter()
            .zip(&s.raw)
            .filter(|(t, _)| **t >= from_us && **t <= to_us)
            .map(|(_, r)| f64::from(*r))
            .collect();
        if v.is_empty() {
            return None;
        }
        Some((v.iter().sum::<f64>() / v.len() as f64, v.len()))
    }

    pub fn summary(&self) -> SessionSummary {
        let mut holes = BTreeMap::new();
        let mut samples = BTreeMap::new();
        for spec in &self.channels {
            if let Some(s) = self.samples(spec.port, spec.voie) {
                holes.insert(spec.record_id(), s.holes.clone());
                samples.insert(spec.record_id(), s.raw.len());
            }
        }
        SessionSummary {
            frames: self.stream.frames,
            duplicates: self.stream.duplicates,
            missing: self.stream.missing().len(),
            lost: self.stream.lost().len(),
            holes,
            samples,
        }
    }

    fn instrument_for(&self, port: u8, voie: u8, id: &str) -> Result<Instrument, RecordError> {
        let probe = self.probes.get(&port).ok_or(RecordError::NoProbe(port))?;
        let ch = self.descriptor_channel(port, voie)?;
        let conv = self.converter(port, voie)?;
        let mut settings = BTreeMap::new();
        settings.insert("port".into(), port.into());
        settings.insert("voie".into(), voie.into());
        settings.insert("chip".into(), probe.chip.clone().into());
        if let Some(l) = &ch.label {
            settings.insert("label".into(), l.clone().into());
        }
        Ok(Instrument {
            id: id.into(),
            kind: InstrumentKind::KitProbe,
            model: Some(probe.model.clone()),
            serial: Some(probe.serial.clone()),
            firmware: None,
            host: Some(self.hub.serial.clone()),
            resolution: Some(Measured::exact(
                conv.calibration.slope(0.0).abs().max(f64::MIN_POSITIVE),
                conv.unit,
            )),
            calibration: Some(conv.calibration.to_measure(conv.unit)),
            settings,
        })
    }

    /// Mean SI value of a hub ambient channel with its uncertainty, in `unit`.
    fn ambient(&self, voie: u8, unit: Unit) -> Option<Measured> {
        let s = self.samples(HUB_PORT, voie)?;
        if s.raw.is_empty() {
            return None;
        }
        let c = self.converter(HUB_PORT, voie).ok()?;
        let mean_raw = s.raw.iter().map(|r| f64::from(*r)).sum::<f64>() / s.raw.len() as f64;
        let si = s.raw.iter().map(|r| c.value_si(*r)).sum::<f64>() / s.raw.len() as f64;
        let u = c.uncertainty(mean_raw, None);
        let u_unit = c.si_unit.convert_delta(u.standard, unit).ok()?;
        Some(Measured::with_u(unit.from_si(si), unit, u_unit, u.k))
    }

    /// The record of the session. Holes in a channel switch it to explicit sample times; missing
    /// frames do not stop the record (the summary says what is incomplete).
    pub fn to_record(&self, meta: RecordMeta) -> Result<(MeasureRecord, SessionSummary), RecordError> {
        let model: Option<ClockModel> = self.clock.model();
        let mut instruments = vec![Instrument {
            id: "hub".into(),
            kind: InstrumentKind::KitHub,
            model: Some(self.hub.model.clone()),
            serial: Some(self.hub.serial.clone()),
            firmware: Some(self.hub.firmware.clone()),
            host: None,
            resolution: None,
            calibration: None,
            settings: BTreeMap::new(),
        }];
        let mut series = Vec::new();
        let mut first_sample_us: Option<u64> = None;
        for spec in &self.channels {
            let (port, voie) = (spec.port, spec.voie);
            let id = spec.record_id();
            let inst_id = format!("probe-{id}");
            instruments.push(self.instrument_for(port, voie, &inst_id)?);
            let s = self.samples(port, voie).ok_or(RecordError::NoData { port, voie })?;
            if s.raw.is_empty() {
                return Err(RecordError::NoData { port, voie });
            }
            let conv = self.converter(port, voie)?;
            let values: Vec<f64> = s.raw.iter().map(|r| conv.value_si(*r)).collect();
            let mean_raw = s.raw.iter().map(|r| f64::from(*r)).sum::<f64>() / s.raw.len() as f64;
            let t0 = s.t_us[0];
            first_sample_us = Some(first_sample_us.map_or(t0, |f| f.min(t0)));
            let timing = if s.is_continuous() {
                Timing::Uniform {
                    rate_hz: s.rate_hz(),
                }
            } else {
                Timing::Explicit {
                    times_s: s.t_us.iter().map(|t| (t - t0) as f64 * 1e-6).collect(),
                }
            };
            series.push(TimeSeries {
                id,
                quantity: conv.quantity,
                unit: conv.si_unit,
                instrument: inst_id,
                anchor: spec.anchor.clone(),
                start_utc: self.start_utc.clone(),
                timing,
                clock: Clock {
                    source: ClockSource::HubCrystal,
                    drift_ppm: model.map(|m| m.drift_ppm),
                    sync: model.map(|m| m.sync_estimate(t0, self.start_host_ns)),
                },
                uncertainty: Some(conv.uncertainty(mean_raw, None)),
                data: SeriesData::Inline { values },
            });
        }
        // Events on the reference clock, seconds from `start_utc`.
        let hub_t_s = |t_us: u64| -> f64 {
            match &model {
                Some(m) => (m.to_host_ns(t_us) - self.start_host_ns as f64) * 1e-9,
                None => (t_us as f64 - first_sample_us.unwrap_or(t_us) as f64) * 1e-6,
            }
        };
        let mut events: Vec<StreamEvent> = self
            .stream
            .events()
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Knock | EventKind::Flash | EventKind::Button | EventKind::Tare))
            .map(|e| StreamEvent {
                t_s: hub_t_s(e.t_us),
                label: format!("hub {}", e.kind.label()),
            })
            .collect();
        events.extend(self.marks.iter().map(|(t, l)| StreamEvent {
            t_s: (*t as f64 - self.start_host_ns as f64) * 1e-9,
            label: l.clone(),
        }));
        events.sort_by(|a, b| a.t_s.total_cmp(&b.t_s));

        let temperature = self.ambient(0, Unit::Kelvin);
        let humidity = self.ambient(2, Unit::One);
        let pressure = self.ambient(1, Unit::Pascal);
        let conditions = (temperature.is_some() || humidity.is_some() || pressure.is_some()).then(|| Conditions {
            temperature,
            humidity,
            pressure,
            source: Some("hub".into()),
        });

        let mut record = MeasureRecord::new(
            &meta.id,
            &meta.created_utc,
            meta.producer,
            meta.consent,
            Measurement::SensorStream(SensorStreamContent {
                hub: Some("hub".into()),
                channels: series,
                events,
                load_case: meta.load_case,
                predictions: meta.predictions,
            }),
        );
        record.model = meta.model;
        record.operator = meta.operator;
        record.notes = meta.notes;
        record.instruments = instruments;
        record.conditions = conditions;
        record.validate().map_err(RecordError::Invalid)?;
        Ok((record, self.summary()))
    }
}
