//! A host and a simulated hub joined by a simulated BLE link.
//!
//! Host clock = true time (ns). Every 15 ms connection event the hub may notify up to 8
//! frames; every second the host acknowledges and pings. An outage drops the link: what was in
//! flight is lost, and on reconnection the host asks the hub to resume.

#![allow(dead_code)]

use std::collections::BTreeMap;

use viaform_measure::{Consent, ModelLink, Producer};
use viaform_probe::command::{ChannelRate, Command};
use viaform_probe::descriptor::{DescriptorReader, HubInfo, ProbeDescriptor, decode_ports};
use viaform_probe::frame::{Ping, Response, Status};
use viaform_probe::session::{ChannelSpec, RecordMeta, Session};
use viaform_probe::sim::rng::Rng;
use viaform_probe::sim::{Signal, SimHub};

pub const KEY: [u8; 32] = [0x5A; 32];
pub const EVENT_NS: u64 = 15_000_000;
pub const BUDGET: usize = 8;

pub struct Rig {
    pub hub: SimHub,
    pub session: Session,
    pub t_ns: u64,
    pub nonce: u32,
    cmd_seq: u16,
    ping_id: u32,
    rng: Rng,
    next_ack_ns: u64,
    next_ping_ns: u64,
    pub outages: Vec<(u64, u64)>,
    pub connected: bool,
    /// Notifications of the last connection event, delivered at the next one.
    on_air: Vec<Vec<u8>>,
    pub resumes: usize,
    /// Drop the notifications of the event just before each outage (cut mid-transfer).
    pub cut_in_flight: bool,
}

/// Read every descriptor the hub offers.
pub fn read_descriptors(hub: &SimHub) -> BTreeMap<u8, ProbeDescriptor> {
    let mut out = BTreeMap::new();
    for p in decode_ports(&hub.ports()).expect("ports decode") {
        if p.descriptor_len == 0 {
            continue;
        }
        let mut r = DescriptorReader::new(p.port);
        while let Some(req) = r.next_request() {
            r.push(&hub.read_descriptor(req)).expect("descriptor chunk");
        }
        let (d, bytes) = r.finish().expect("descriptor");
        assert_eq!(viaform_probe::crc::crc16(&bytes), p.descriptor_crc);
        out.insert(p.port, d);
    }
    out
}

impl Rig {
    pub fn k1(seed: u64, truth: impl FnMut(u8, u8) -> Option<Signal>, channels: Vec<ChannelSpec>) -> Rig {
        let mut hub = SimHub::k1("7F3A", seed, truth);
        hub.connect();
        let info = HubInfo::from_cbor(&hub.hub_info()).expect("hub info");
        let nonce = info.nonce;
        let probes = read_descriptors(&hub);
        let t_ns = 2_000_000_000;
        hub.run_until(t_ns);
        let session = Session::new(info, probes, channels, t_ns, "2026-12-03T14:02:11Z");
        let mut rig = Rig {
            hub,
            session,
            t_ns,
            nonce,
            cmd_seq: 0,
            ping_id: 0,
            rng: Rng::new(seed ^ 0x77),
            next_ack_ns: 0,
            next_ping_ns: 0,
            outages: Vec::new(),
            connected: true,
            on_air: Vec::new(),
            resumes: 0,
            cut_in_flight: false,
        };
        assert_eq!(rig.command(Command::KeySetup(KEY)), Status::Ok);
        rig
    }

    pub fn command(&mut self, cmd: Command) -> Status {
        self.cmd_seq = self.cmd_seq.wrapping_add(1);
        let bytes = cmd.encode(self.cmd_seq, &KEY, self.nonce);
        let r = Response::decode(&self.hub.control(&bytes)).expect("response");
        assert_eq!(r.seq, self.cmd_seq);
        r.status
    }

    pub fn start(&mut self, rates: &[(u8, u8, u16)]) {
        let list = rates
            .iter()
            .map(|&(port, voie, rate_hz)| ChannelRate { port, voie, rate_hz })
            .collect();
        assert_eq!(self.command(Command::Start(list)), Status::Ok);
    }

    fn in_outage(&self, t: u64) -> bool {
        self.outages.iter().any(|(a, b)| t >= *a && t < *b)
    }

    /// Run the link for `dur_ns`.
    pub fn run(&mut self, dur_ns: u64) {
        let end = self.t_ns + dur_ns;
        while self.t_ns < end {
            self.t_ns += EVENT_NS;
            let t = self.t_ns;
            self.hub.run_until(t);
            let down = self.in_outage(t);
            if down && self.connected {
                self.hub.disconnect();
                self.on_air.clear();
                self.connected = false;
            } else if !down && !self.connected {
                self.hub.connect();
                self.nonce = HubInfo::from_cbor(&self.hub.hub_info()).unwrap().nonce;
                self.connected = true;
                if let Some(c) = self.session.stream.contiguous() {
                    assert_eq!(self.command(Command::Resume(c)), Status::Ok);
                    self.resumes += 1;
                }
            }
            if !self.connected {
                continue;
            }
            for n in std::mem::take(&mut self.on_air) {
                let rep = self.session.ingest(&n);
                assert!(rep.errors.is_empty(), "{:?}", rep.errors);
            }
            self.on_air = self.hub.notify(BUDGET);
            // About to go out of range: the radio is cut while these are on the air.
            if self.cut_in_flight && self.in_outage(t + EVENT_NS) {
                while self.on_air.is_empty() {
                    self.t_ns += EVENT_NS / 3;
                    self.hub.run_until(self.t_ns);
                    self.on_air = self.hub.notify(BUDGET);
                }
            }
            if t >= self.next_ack_ns {
                self.next_ack_ns = t + 1_000_000_000;
                if let Some(c) = self.session.stream.contiguous() {
                    assert_eq!(self.command(Command::Ack(c)), Status::Ok);
                }
            }
            if t >= self.next_ping_ns {
                self.next_ping_ns = t + 1_000_000_000;
                self.ping_id += 1;
                let up = 1_000_000 + (self.rng.uniform() * 30e6) as u64;
                let down = 1_000_000 + (self.rng.uniform() * 30e6) as u64;
                let ping = Ping {
                    id: self.ping_id,
                    t_host_ns: t,
                }
                .encode();
                let echo = self.hub.ping(&ping, t + up, 200_000).expect("echo");
                self.session.echo(&echo, t + up + 200_000 + down).expect("echo decodes");
            }
        }
    }

    pub fn meta(&self) -> RecordMeta {
        RecordMeta {
            id: "4c0d6f0e-5a8b-4d61-9a0e-7f3a00000001".into(),
            created_utc: "2026-12-03T14:40:00Z".into(),
            producer: Producer {
                app: "viaform".into(),
                version: "0.9.0".into(),
                engine: Some("viaform-probe 0.1.0".into()),
            },
            consent: Consent::shared("2026-11-27", "2026-11-20T09:12:00Z"),
            model: Some(ModelLink {
                project: "prj-bracket".into(),
                revision: "r3".into(),
                anchor: None,
            }),
            operator: Some("op-3f2a".into()),
            notes: None,
            load_case: Some("LC1 tip load".into()),
            predictions: Vec::new(),
        }
    }
}
