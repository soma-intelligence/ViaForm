//! E1 criteria on the simulated hub: 30 minutes at 80 Hz on four channels without a gap, and
//! no loss across a radio outage thanks to the hub ring.

mod common;

use common::Rig;
use viaform_measure::{Anchor, Frame, MeasureRecord, Placement, SeriesData, SyncMethod, Timing};
use viaform_probe::frame::GapReason;
use viaform_probe::kit::{PORT_AMBIENT, PORT_BRIDGE, PORT_POWER, PORT_TC};
use viaform_probe::session::ChannelSpec;
use viaform_probe::sim::Signal;

const MIN: u64 = 60_000_000_000;
const SEC: u64 = 1_000_000_000;

/// The four 80 Hz channels (force, strain, current, voltage), the two thermocouples at 10 Hz and
/// the ambient sensor at 1 Hz.
const RATES: [(u8, u8, u16); 9] = [
    (PORT_BRIDGE, 0, 80),
    (PORT_BRIDGE, 1, 80),
    (PORT_POWER, 0, 80),
    (PORT_POWER, 1, 80),
    (PORT_TC, 0, 10),
    (PORT_TC, 1, 10),
    (PORT_AMBIENT, 0, 1),
    (PORT_AMBIENT, 1, 1),
    (PORT_AMBIENT, 2, 1),
];

fn specs() -> Vec<ChannelSpec> {
    [(1, 0), (1, 1), (3, 0), (3, 1), (2, 0), (2, 1)]
        .iter()
        .map(|&(p, v)| ChannelSpec::new(p, v))
        .collect()
}

fn truth(port: u8, voie: u8) -> Option<Signal> {
    match (port, voie) {
        // A load cycled every 20 s, the strain that follows it, a board drawing a varying current.
        (1, 0) => Some(Signal::Sine {
            offset: 20.0,
            amplitude: 15.0,
            hz: 0.05,
        }),
        (1, 1) => Some(Signal::Sine {
            offset: 4e-4,
            amplitude: 3e-4,
            hz: 0.05,
        }),
        (3, 0) => Some(Signal::Sine {
            offset: 0.8,
            amplitude: 0.3,
            hz: 0.5,
        }),
        _ => None,
    }
}

#[test]
fn thirty_minutes_at_80_hz_on_four_channels_without_a_gap() {
    let mut rig = Rig::k1(1, truth, specs());
    rig.start(&RATES);
    rig.run(30 * MIN);
    rig.run(SEC); // the last frames and their acknowledgement
    let s = &rig.session;
    assert_eq!(s.stream.gap_count(), 0, "missing {:?}", s.stream.missing());
    assert_eq!(s.stream.duplicates, 0);
    // Four 80 Hz channels at 8 samples a frame, 10 frames a second each, wrapped the 16-bit
    // sequence number once.
    assert!(rig.hub.frames_made() > 65_536);
    for (p, v) in [(1, 0), (1, 1), (3, 0), (3, 1)] {
        let c = s.samples(p, v).unwrap();
        assert!(c.is_continuous(), "p{p}v{v} holes {:?}", c.holes);
        assert_eq!(c.dt_us, 12_500);
        assert!(c.raw.len() >= 30 * 60 * 80, "p{p}v{v}: {} samples", c.raw.len());
    }
    let tc = s.samples(2, 0).unwrap();
    assert!(tc.is_continuous() && tc.raw.len() >= 30 * 60 * 10);

    let (rec, summary) = s.to_record(rig.meta()).expect("record");
    assert_eq!(summary.missing + summary.lost, 0);
    assert_eq!(rec.kind(), "sensor_stream");
    rec.validate().expect("valid");
    let viaform_measure::Measurement::SensorStream(c) = &rec.measurement else {
        panic!("kind");
    };
    assert_eq!(c.channels.len(), 6);
    for ch in &c.channels {
        assert!(matches!(ch.timing, Timing::Uniform { .. }), "{}", ch.id);
    }
    // Ambient conditions came from the hub BME280.
    let cond = rec.conditions.as_ref().unwrap();
    assert!((cond.temperature.as_ref().unwrap().value - 294.55).abs() < 0.1);
    assert!((cond.humidity.as_ref().unwrap().value - 0.41).abs() < 0.01);
}

#[test]
fn outage_is_recovered_from_the_ring() {
    let mut rig = Rig::k1(2, truth, specs());
    rig.start(&RATES);
    // 25 s out of range, twice.
    let t0 = rig.t_ns;
    rig.outages = vec![(t0 + 30 * SEC, t0 + 55 * SEC), (t0 + 70 * SEC, t0 + 95 * SEC)];
    rig.cut_in_flight = true;
    rig.run(2 * MIN);
    rig.run(2 * SEC);
    // Frames were on the air when the link dropped, and the host asked twice for a replay.
    assert!(rig.hub.lost_in_flight > 0, "the outage must cut frames in flight");
    assert_eq!(rig.resumes, 2);
    let s = &rig.session;
    assert_eq!(s.stream.gap_count(), 0, "missing {:?}", s.stream.missing());
    for (p, v) in [(1, 0), (1, 1), (3, 0), (3, 1)] {
        let c = s.samples(p, v).unwrap();
        assert!(c.is_continuous(), "p{p}v{v} holes {:?}", c.holes);
        assert!(c.raw.len() >= 120 * 80);
    }
    // Same samples as a session that never lost its link.
    let mut clean = Rig::k1(2, truth, specs());
    clean.start(&RATES);
    clean.run(2 * MIN);
    clean.run(2 * SEC);
    let a = s.samples(1, 0).unwrap();
    let b = clean.session.samples(1, 0).unwrap();
    let n = a.raw.len().min(b.raw.len());
    assert_eq!(a.raw[..n], b.raw[..n]);
    assert_eq!(a.t_us[..n], b.t_us[..n]);
}

#[test]
fn outage_longer_than_the_ring_is_reported_lost() {
    let mut rig = Rig::k1(3, truth, specs());
    rig.hub.set_ring_capacity(300); // about 4 s of this stream
    rig.start(&RATES);
    let t0 = rig.t_ns;
    rig.outages = vec![(t0 + 10 * SEC, t0 + 30 * SEC)];
    rig.run(45 * SEC);
    let s = &rig.session;
    assert!(rig.hub.overflowed());
    assert_eq!(s.stream.missing().len(), 0);
    assert!(!s.stream.lost().is_empty());
    assert!(
        s.stream
            .hub_gaps()
            .iter()
            .any(|g| g.reason == GapReason::ResumeTooOld)
    );
    let c = s.samples(1, 0).unwrap();
    assert!(!c.is_continuous());
    // The record still builds, with explicit sample times on the holed channels.
    let (rec, summary) = s.to_record(rig.meta()).expect("record");
    assert!(summary.lost > 0);
    let viaform_measure::Measurement::SensorStream(content) = &rec.measurement else {
        panic!("kind");
    };
    assert!(matches!(content.channels[0].timing, Timing::Explicit { .. }));
}

#[test]
fn record_with_knock_sync_and_anchor_round_trips() {
    let mut specs = specs();
    specs[1].anchor = Some(Anchor::VirtualSensor {
        sensor_id: "vs-7".into(),
        body: "Bracket".into(),
        face: "F3:top".into(),
        frame: Frame {
            origin_mm: [12.0, 3.5, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            z_axis: [0.0, 0.0, 1.0],
        },
        gauge_length_mm: Some(3.0),
        placement: Placement::Manual,
        placement_u_mm: 1.0,
    });
    specs[1].id = Some("gauge".into());
    let mut rig = Rig::k1(4, truth, specs);
    rig.start(&RATES);
    rig.run(10 * SEC);
    // Five knocks, heard by the phone 1 ms late or early.
    let mut knocks = Vec::new();
    for k in 0..5u64 {
        let t = rig.t_ns + 2 * SEC;
        rig.run(2 * SEC);
        rig.hub.knock(t);
        knocks.push(t);
        let _ = k;
    }
    rig.run(3 * SEC);
    for (i, t) in knocks.iter().enumerate() {
        let jitter = if i % 2 == 0 { 1_000_000 } else { -1_000_000i64 as u64 };
        assert!(rig.session.sync_event(SyncMethod::Knock, t.wrapping_add(jitter), 1e6));
    }
    rig.session.mark("2 kg load applied", rig.t_ns - 4 * SEC);
    let model = rig.session.clock.model().unwrap();
    assert_eq!(model.method, SyncMethod::Knock);
    let worst = rig
        .session
        .clock
        .event_residuals()
        .iter()
        .fold(0.0f64, |a, r| a.max(r.abs()));
    assert!(worst <= 5e6, "knock residual {worst} ns over 5 ms");

    let (rec, _) = rig.session.to_record(rig.meta()).expect("record");
    let text = rec.to_json();
    let back = MeasureRecord::from_json_validated(&text).expect("reads back");
    assert_eq!(back.to_json(), text);
    assert_eq!(back.fingerprint(), rec.fingerprint());
    let viaform_measure::Measurement::SensorStream(c) = &back.measurement else {
        panic!("kind");
    };
    let gauge = c.channels.iter().find(|c| c.id == "gauge").unwrap();
    assert!(gauge.anchor.is_some());
    let sync = gauge.clock.sync.as_ref().unwrap();
    assert_eq!(sync.method, SyncMethod::Knock);
    assert!(sync.offset_u_s < 2e-3);
    assert_eq!(c.events.iter().filter(|e| e.label == "hub knock").count(), 5);
    assert!(c.events.iter().any(|e| e.label == "2 kg load applied"));
    let SeriesData::Inline { values } = &gauge.data else {
        panic!("inline");
    };
    // The nominal gauge factor is 2.0 and the real one 2.06: the reading is 3 % high, as it
    // should be until the gauge is calibrated.
    let max = values.iter().cloned().fold(f64::MIN, f64::max);
    assert!(max > 6.5e-4 && max < 7.6e-4, "max strain {max}");
    // Sharing pseudonymises the probe serials and drops the operator.
    let shared = back.shareable().unwrap();
    assert!(shared.get("operator").is_none());
    assert!(shared["instruments"][1]["serial"].as_str().unwrap().starts_with("hash:"));
}
