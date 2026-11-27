//! A hub in software: the same GATT behaviour as the firmware, driven by a test clock.
//!
//! The sampling timer runs on the hub crystal (160 Hz tick, 6250 µs), which runs fast or slow
//! against true time by `drift_ppm`. Frames go into a ring of at most 32 768 frames; a
//! notification budget per connection event stands for the radio; a disconnection loses what
//! was in flight, and the hub then resends from the last acknowledged frame.

use std::collections::{BTreeMap, VecDeque};

use crate::command::{ChannelRate, Command, CommandError};
use crate::crc::crc16;
use crate::descriptor::{
    HubInfo, PortEntry, PortState, ProbeDescriptor, descriptor_read, encode_ports,
};
use crate::frame::{
    DataFrame, Echo, EventFrame, EventKind, FrameError, GapFrame, GapReason, Heartbeat, Ping,
    Response, Status, StreamFrame,
};
use crate::kit;
use crate::sim::rng::Rng;
use crate::sim::sensors::{self, Model, Signal};

/// Sampling tick of the hub, µs (160 Hz).
pub const TICK_US: u64 = 6_250;
pub const TICK_HZ: u16 = 160;
/// Ring size limit: half the 16-bit sequence space.
pub const MAX_RING_FRAMES: usize = 32_768;

/// One simulated channel.
#[derive(Debug)]
pub struct SimChannel {
    pub port: u8,
    pub voie: u8,
    pub model: Model,
    pub truth: Signal,
    pub max_rate_hz: u16,
}

#[derive(Debug)]
struct Active {
    idx: usize,
    every: u64,
    phase: u64,
    per_frame: usize,
    dt_us: u32,
    pending: Vec<i32>,
    t0_us: u64,
}

/// Simulated hub.
#[derive(Debug)]
pub struct SimHub {
    pub serial: String,
    pub firmware: String,
    /// Hub clock at true time zero, µs.
    pub clock_offset_us: f64,
    pub drift_ppm: f64,
    channels: Vec<SimChannel>,
    descriptors: BTreeMap<u8, (Vec<u8>, PortState)>,
    pending_writes: BTreeMap<u8, Vec<u8>>,
    active: Vec<Active>,
    /// Next tick index, on the hub clock.
    tick: u64,
    streaming: bool,
    ring: VecDeque<(u64, Vec<u8>)>,
    ring_capacity: usize,
    next_seq: u64,
    acked: Option<u64>,
    send_from: u64,
    unsequenced: VecDeque<Vec<u8>>,
    heartbeat_due: Option<u64>,
    connected: bool,
    nonce: u32,
    key: Option<[u8; 32]>,
    last_cmd_seq: Option<u16>,
    overflowed: bool,
    next_heartbeat_us: u64,
    sensor_rng: Rng,
    link_rng: Rng,
    /// Frames lost in flight by disconnections.
    pub lost_in_flight: usize,
    in_flight: Vec<u64>,
}

impl SimHub {
    pub fn new(serial: &str, seed: u64, channels: Vec<SimChannel>) -> Self {
        SimHub {
            serial: serial.into(),
            firmware: "0.1.0-sim".into(),
            clock_offset_us: 3_200_000.0,
            drift_ppm: 12.4,
            channels,
            descriptors: BTreeMap::new(),
            pending_writes: BTreeMap::new(),
            active: Vec::new(),
            tick: 0,
            streaming: false,
            ring: VecDeque::new(),
            ring_capacity: MAX_RING_FRAMES,
            next_seq: 0,
            acked: None,
            send_from: 0,
            unsequenced: VecDeque::new(),
            heartbeat_due: None,
            connected: false,
            nonce: 0,
            key: None,
            last_cmd_seq: None,
            overflowed: false,
            next_heartbeat_us: 0,
            sensor_rng: Rng::new(seed),
            link_rng: Rng::new(seed ^ 0xA5A5),
            lost_in_flight: 0,
            in_flight: Vec::new(),
        }
    }

    /// The K1 kit on the E1 prototype: ambient on port 0, bridge on 1, thermocouples on 2, power
    /// on 3, with the built-in nominal descriptors. `truth` gives each channel's physical signal
    /// (`(port, voie)`), constants otherwise.
    pub fn k1(serial: &str, seed: u64, mut truth: impl FnMut(u8, u8) -> Option<Signal>) -> Self {
        let mut t = |p: u8, v: u8, d: f64| truth(p, v).unwrap_or(Signal::Constant(d));
        let channels = vec![
            SimChannel {
                port: kit::PORT_AMBIENT,
                voie: 0,
                model: Model::Bme280Temperature { noise_counts: 1.0 },
                truth: t(0, 0, 21.4),
                max_rate_hz: 1,
            },
            SimChannel {
                port: kit::PORT_AMBIENT,
                voie: 1,
                model: Model::Bme280Pressure { noise_counts: 300.0 },
                truth: t(0, 1, 101_100.0),
                max_rate_hz: 1,
            },
            SimChannel {
                port: kit::PORT_AMBIENT,
                voie: 2,
                model: Model::Bme280Humidity { noise_counts: 20.0 },
                truth: t(0, 2, 41.0),
                max_rate_hz: 1,
            },
            SimChannel {
                port: kit::PORT_BRIDGE,
                voie: 0,
                model: sensors::k1_load_cell(),
                truth: t(1, 0, 0.0),
                max_rate_hz: 80,
            },
            SimChannel {
                port: kit::PORT_BRIDGE,
                voie: 1,
                model: sensors::k1_gauge(),
                truth: t(1, 1, 0.0),
                max_rate_hz: 80,
            },
            SimChannel {
                port: kit::PORT_TC,
                voie: 0,
                model: sensors::k1_thermocouple(0.8),
                truth: t(2, 0, 24.0),
                max_rate_hz: 10,
            },
            SimChannel {
                port: kit::PORT_TC,
                voie: 1,
                model: sensors::k1_thermocouple(-0.4),
                truth: t(2, 1, 31.0),
                max_rate_hz: 10,
            },
            SimChannel {
                port: kit::PORT_POWER,
                voie: 0,
                model: sensors::k1_shunt(),
                truth: t(3, 0, 0.42),
                max_rate_hz: 160,
            },
            SimChannel {
                port: kit::PORT_POWER,
                voie: 1,
                model: sensors::k1_bus(),
                truth: t(3, 1, 5.02),
                max_rate_hz: 160,
            },
        ];
        let mut hub = SimHub::new(serial, seed, channels);
        for port in 0..4u8 {
            let probe_serial = if port == 0 {
                serial.to_string()
            } else {
                kit::e1_probe_serial(serial, port)
            };
            let d = kit::builtin_descriptor(port, &probe_serial).expect("K1 port");
            hub.descriptors.insert(port, (d.to_cbor(), PortState::Builtin));
        }
        hub
    }

    /// Install a descriptor as if read from the probe EEPROM.
    pub fn set_descriptor(&mut self, port: u8, d: &ProbeDescriptor) {
        self.descriptors.insert(port, (d.to_cbor(), PortState::Eeprom));
    }

    pub fn set_ring_capacity(&mut self, frames: usize) {
        self.ring_capacity = frames.clamp(1, MAX_RING_FRAMES);
    }

    /// Change the physical signal of a channel.
    pub fn set_truth(&mut self, port: u8, voie: u8, s: Signal) {
        if let Some(c) = self.channels.iter_mut().find(|c| c.port == port && c.voie == voie) {
            c.truth = s;
        }
    }

    // -------------------------------------------------------------- clocks

    /// Hub clock (µs) at a true time (ns).
    pub fn hub_us(&self, true_ns: u64) -> u64 {
        (true_ns as f64 * 1e-3 * (1.0 + self.drift_ppm * 1e-6) + self.clock_offset_us) as u64
    }

    /// True time (ns) of a hub time (µs).
    pub fn true_ns(&self, hub_us: u64) -> u64 {
        ((hub_us as f64 - self.clock_offset_us) / (1.0 + self.drift_ppm * 1e-6) * 1e3) as u64
    }

    // -------------------------------------------------------------- GATT reads

    pub fn hub_info(&self) -> Vec<u8> {
        HubInfo {
            protocol: crate::frame::VERSION,
            model: "VF-HUB-1-E1".into(),
            serial: self.serial.clone(),
            firmware: self.firmware.clone(),
            battery: None,
            caps: 0b1_1010,
            ring_frames: self.ring_capacity as u32,
            nonce: self.nonce,
            key_set: self.key.is_some(),
        }
        .to_cbor()
    }

    pub fn ports(&self) -> Vec<u8> {
        let list: Vec<PortEntry> = (0..5u8)
            .map(|p| match self.descriptors.get(&p) {
                Some((b, st)) => PortEntry {
                    port: p,
                    state: *st,
                    descriptor_len: b.len() as u16,
                    descriptor_crc: crc16(b),
                },
                None => PortEntry {
                    port: p,
                    state: PortState::Empty,
                    descriptor_len: 0,
                    descriptor_crc: 0,
                },
            })
            .collect();
        encode_ports(&list)
    }

    /// Answer to a read of `descriptor` after the host wrote `[port, offset_le]`.
    pub fn read_descriptor(&self, request: [u8; 3]) -> Vec<u8> {
        let port = request[0];
        let offset = u16::from_le_bytes([request[1], request[2]]);
        let bytes = self.descriptors.get(&port).map_or(&[][..], |(b, _)| b.as_slice());
        descriptor_read(port, bytes, offset)
    }

    // -------------------------------------------------------------- link

    pub fn connect(&mut self) {
        self.connected = true;
        self.nonce = self.link_rng.next_u64() as u32;
        self.last_cmd_seq = None;
    }

    /// The link drops: notifications sent in the last connection event are lost, and the hub
    /// will resend from the frame after the last acknowledged one.
    pub fn disconnect(&mut self) {
        self.connected = false;
        self.lost_in_flight += self.in_flight.len();
        self.in_flight.clear();
        self.send_from = self.acked.map_or(0, |a| a + 1);
        self.unsequenced.clear();
        self.heartbeat_due = None;
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn nonce(&self) -> u32 {
        self.nonce
    }

    fn unwrap_seq(&self, s: u16) -> u64 {
        let reference = self.next_seq;
        let base = reference & !0xFFFF;
        [base.wrapping_sub(0x1_0000), base, base + 0x1_0000]
            .iter()
            .map(|b| b | u64::from(s))
            .filter(|c| *c < u64::MAX / 2)
            .min_by_key(|c| c.abs_diff(reference))
            .expect("a candidate")
    }

    /// Notifications for one connection event (at most `budget`). What went in the previous
    /// event is now delivered (the link layer acknowledged it).
    pub fn notify(&mut self, budget: usize) -> Vec<Vec<u8>> {
        self.in_flight.clear();
        let mut out = Vec::new();
        if !self.connected {
            return out;
        }
        if let Some(t) = self.heartbeat_due.take()
            && self.send_from > 0
        {
            out.push(self.heartbeat(t));
        }
        while out.len() < budget {
            if let Some(u) = self.unsequenced.pop_front() {
                out.push(u);
                continue;
            }
            if self.send_from >= self.next_seq {
                break;
            }
            let oldest = self.ring.front().map_or(self.next_seq, |(s, _)| *s);
            if self.send_from < oldest {
                self.send_from = oldest;
                continue;
            }
            let idx = (self.send_from - oldest) as usize;
            out.push(self.ring[idx].1.clone());
            self.in_flight.push(self.send_from);
            self.send_from += 1;
        }
        out
    }

    // -------------------------------------------------------------- commands

    /// Handle a write to `control`; returns the response indication.
    pub fn control(&mut self, bytes: &[u8]) -> Vec<u8> {
        let seq_hint = if bytes.len() >= 6 {
            u16::from_le_bytes([bytes[4], bytes[5]])
        } else {
            0
        };
        let key = self.key.unwrap_or([0u8; 32]);
        let status = match Command::decode(bytes, &key, self.nonce) {
            Err(CommandError::Frame(FrameError::BadCrc { .. })) => Status::BadCrc,
            Err(CommandError::Frame(FrameError::UnknownType(_))) => Status::UnknownCommand,
            Err(CommandError::Frame(_)) | Err(CommandError::BadPayload(_)) => Status::BadPayload,
            Err(CommandError::BadMac) if self.key.is_none() => Status::NoKey,
            Err(CommandError::BadMac) => Status::BadMac,
            Ok((cmd, seq)) => {
                if self.last_cmd_seq.is_some_and(|l| seq <= l) {
                    Status::Replay
                } else {
                    let st = self.apply(cmd);
                    if st == Status::Ok {
                        self.last_cmd_seq = Some(seq);
                    }
                    st
                }
            }
        };
        Response {
            seq: seq_hint,
            status,
        }
        .encode()
    }

    fn apply(&mut self, cmd: Command) -> Status {
        if self.key.is_none() && !matches!(cmd, Command::KeySetup(_)) {
            return Status::NoKey;
        }
        match cmd {
            Command::KeySetup(k) => {
                if self.key.is_some() {
                    return Status::Busy;
                }
                self.key = Some(k);
                Status::Ok
            }
            Command::Start(list) => self.start(&list),
            Command::Stop => {
                self.flush_all();
                self.event(EventKind::Stop, 0, 0, self.tick_hub_us(self.tick), 0);
                self.streaming = false;
                self.active.clear();
                Status::Ok
            }
            Command::Ack(s) => {
                let s = self.unwrap_seq(s);
                if s < self.next_seq {
                    self.acked = Some(self.acked.map_or(s, |a| a.max(s)));
                }
                Status::Ok
            }
            Command::Resume(s) => {
                let from = self.unwrap_seq(s) + 1;
                let oldest = self.ring.front().map_or(self.next_seq, |(s, _)| *s);
                self.unsequenced.clear();
                if from < oldest {
                    self.unsequenced.push_back(
                        StreamFrame::Gap(GapFrame {
                            seq: (from & 0xFFFF) as u16,
                            port: 0xFF,
                            voie: 0xFF,
                            t0_us: 0,
                            count: (oldest - from) as u32,
                            reason: GapReason::ResumeTooOld,
                        })
                        .encode(),
                    );
                    self.send_from = oldest;
                } else {
                    self.send_from = from.min(self.next_seq);
                }
                Status::Ok
            }
            Command::Tare { port, voie } => {
                self.event(EventKind::Tare, port, voie, self.tick_hub_us(self.tick), 0);
                Status::Ok
            }
            Command::Led { flash_ms, .. } => {
                if flash_ms > 0 {
                    self.event(EventKind::Flash, 0, 0, self.tick_hub_us(self.tick), i32::from(flash_ms));
                }
                Status::Ok
            }
            Command::WriteDescriptor {
                port,
                offset,
                total,
                chunk,
            } => {
                let buf = self.pending_writes.entry(port).or_default();
                if offset == 0 {
                    buf.clear();
                }
                if usize::from(offset) != buf.len() {
                    return Status::BadPayload;
                }
                buf.extend_from_slice(&chunk);
                if buf.len() == usize::from(total) {
                    let bytes = std::mem::take(buf);
                    if ProbeDescriptor::from_cbor(&bytes).is_err() {
                        return Status::BadPayload;
                    }
                    self.descriptors.insert(port, (bytes, PortState::Eeprom));
                }
                Status::Ok
            }
        }
    }

    fn start(&mut self, list: &[ChannelRate]) -> Status {
        let mut active = Vec::new();
        for c in list.iter().filter(|c| c.rate_hz > 0) {
            let Some(idx) = self
                .channels
                .iter()
                .position(|s| s.port == c.port && s.voie == c.voie)
            else {
                return Status::BadPayload;
            };
            let ch = &self.channels[idx];
            if c.rate_hz > ch.max_rate_hz || !TICK_HZ.is_multiple_of(c.rate_hz) {
                return Status::UnsupportedRate;
            }
            let every = u64::from(TICK_HZ / c.rate_hz);
            active.push(Active {
                idx,
                every,
                // The ADS1220 alternates its inputs: voie 1 converts one tick after voie 0.
                phase: u64::from(c.voie) % every,
                per_frame: usize::from((c.rate_hz / 10).max(1)).min(crate::frame::MAX_SAMPLES),
                dt_us: (TICK_US * every) as u32,
                pending: Vec::new(),
                t0_us: 0,
            });
        }
        self.active = active;
        self.ring.clear();
        self.unsequenced.clear();
        self.next_seq = 0;
        self.acked = None;
        self.send_from = 0;
        self.overflowed = false;
        self.streaming = true;
        let t = self.tick_hub_us(self.tick);
        self.event(EventKind::Start, 0, 0, t, 0);
        Status::Ok
    }

    // -------------------------------------------------------------- sampling

    /// Hub time of tick `k`. Ticks are counted from the hub's power-up at hub time
    /// `clock_offset_us` (its own crystal, so they are exactly 6250 µs apart on the hub clock).
    fn tick_hub_us(&self, k: u64) -> u64 {
        self.clock_offset_us as u64 + k * TICK_US
    }

    fn push(&mut self, frame: StreamFrame) {
        let bytes = frame.encode();
        if self.ring.len() >= self.ring_capacity {
            let (old, _) = self.ring.pop_front().expect("ring not empty");
            if self.acked.is_none_or(|a| old > a) {
                self.overflowed = true;
            }
        }
        self.ring.push_back((self.next_seq, bytes));
        self.next_seq += 1;
    }

    fn seq16(&self) -> u16 {
        (self.next_seq & 0xFFFF) as u16
    }

    fn event(&mut self, kind: EventKind, port: u8, voie: u8, t_us: u64, value: i32) {
        let f = StreamFrame::Event(EventFrame {
            seq: self.seq16(),
            kind,
            port,
            voie,
            t_us,
            value,
        });
        self.push(f);
    }

    /// A tap on the part at a true time: the hub's knock input fires.
    pub fn knock(&mut self, true_ns: u64) {
        let t = self.hub_us(true_ns);
        self.event(EventKind::Knock, 0, 0, t, 0);
    }

    fn flush(&mut self, a: usize) {
        if self.active[a].pending.is_empty() {
            return;
        }
        let raw = std::mem::take(&mut self.active[a].pending);
        let ch = &self.channels[self.active[a].idx];
        let f = StreamFrame::Data(DataFrame {
            seq: self.seq16(),
            port: ch.port,
            voie: ch.voie,
            t0_us: self.active[a].t0_us,
            dt_us: self.active[a].dt_us,
            raw,
        });
        self.push(f);
    }

    fn flush_all(&mut self) {
        for a in 0..self.active.len() {
            self.flush(a);
        }
    }

    /// Run the hub until a true time (ns): sample, frame, heartbeat.
    pub fn run_until(&mut self, true_ns: u64) {
        let until_hub = self.hub_us(true_ns);
        while self.tick_hub_us(self.tick) <= until_hub {
            let k = self.tick;
            let t_hub = self.tick_hub_us(k);
            if self.streaming {
                let t_true_s = self.true_ns(t_hub) as f64 * 1e-9;
                for a in 0..self.active.len() {
                    let act = &self.active[a];
                    if k % act.every != act.phase {
                        continue;
                    }
                    let ch = &self.channels[act.idx];
                    let x = ch.truth.at(t_true_s);
                    let raw = ch.model.raw(x, &mut self.sensor_rng);
                    let act = &mut self.active[a];
                    if act.pending.is_empty() {
                        act.t0_us = t_hub;
                    }
                    act.pending.push(raw);
                    if act.pending.len() >= act.per_frame {
                        self.flush(a);
                    }
                }
            }
            if t_hub >= self.next_heartbeat_us {
                self.next_heartbeat_us = t_hub + 1_000_000;
                if self.connected && self.next_seq > 0 {
                    self.heartbeat_due = Some(t_hub);
                }
            }
            self.tick += 1;
        }
    }

    /// Heartbeat: `last_seq` is the last frame handed to the radio before it.
    fn heartbeat(&self, t_hub: u64) -> Vec<u8> {
        let oldest = self.ring.front().map_or(self.next_seq, |(s, _)| *s);
        let last = self.send_from - 1;
        StreamFrame::Heartbeat(Heartbeat {
            last_seq: (last & 0xFFFF) as u16,
            t_us: t_hub,
            battery: 255,
            oldest_seq: (oldest & 0xFFFF) as u16,
            unacked: (self.next_seq - self.acked.map_or(0, |a| a + 1)).min(65_535) as u16,
            flags: u8::from(self.streaming)
                | (u8::from(self.key.is_some()) << 2)
                | (u8::from(self.overflowed) << 3),
        })
        .encode()
    }

    /// Answer a ping that arrives at a true time; the echo leaves `turnaround_ns` later.
    pub fn ping(&mut self, bytes: &[u8], arrival_true_ns: u64, turnaround_ns: u64) -> Option<Vec<u8>> {
        let p = Ping::decode(bytes).ok()?;
        Some(
            Echo {
                id: p.id,
                t_host_ns: p.t_host_ns,
                t_rx_us: self.hub_us(arrival_true_ns),
                t_tx_us: self.hub_us(arrival_true_ns + turnaround_ns),
            }
            .encode(),
        )
    }

    pub fn ring_len(&self) -> usize {
        self.ring.len()
    }

    pub fn frames_made(&self) -> u64 {
        self.next_seq
    }

    pub fn overflowed(&self) -> bool {
        self.overflowed
    }
}
