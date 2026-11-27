//! Recorded frames decode, and the reference vectors match `PROTOCOL.md`.
//!
//! `tests/data/k1_10s.hex` is a K1 session of 10 s as notified on `stream` (one notification a
//! line, in arrival order). `VIAFORM_PROBE_REGEN=1 cargo test` rewrites it and
//! `tests/data/golden.txt` from the simulator.

mod common;

use std::path::PathBuf;

use common::Rig;
use viaform_probe::frame::{StreamFrame, from_hex, to_hex};
use viaform_probe::golden;
use viaform_probe::kit::{PORT_AMBIENT, PORT_BRIDGE, PORT_POWER, PORT_TC};
use viaform_probe::reassembly::Reassembler;
use viaform_probe::session::ChannelSpec;
use viaform_probe::sim::Signal;

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

fn regen() -> bool {
    std::env::var_os("VIAFORM_PROBE_REGEN").is_some()
}

/// The session behind the recording: 10 s, a 2 kg load put on at 4 s.
fn record_session() -> Vec<String> {
    let mut rig = Rig::k1(
        7,
        |p, v| match (p, v) {
            (1, 0) => Some(Signal::Steps(vec![(0.0, 0.0), (4.0, 2.0 * 9.806_65)])),
            _ => None,
        },
        vec![ChannelSpec::new(1, 0)],
    );
    rig.start(&[
        (PORT_BRIDGE, 0, 80),
        (PORT_BRIDGE, 1, 80),
        (PORT_TC, 0, 10),
        (PORT_POWER, 0, 80),
        (PORT_AMBIENT, 0, 1),
    ]);
    let mut lines = Vec::new();
    let end = rig.t_ns + 10_000_000_000;
    while rig.t_ns < end {
        rig.t_ns += common::EVENT_NS;
        rig.hub.run_until(rig.t_ns);
        for n in rig.hub.notify(common::BUDGET) {
            lines.push(to_hex(&n));
        }
    }
    lines
}

#[test]
fn recorded_session_decodes() {
    let path = data("k1_10s.hex");
    if regen() {
        let mut text = String::from(
            "# K1 simulated hub 7F3A, seed 7, 10 s: one stream notification a line (hex).\n",
        );
        for l in record_session() {
            text.push_str(&l);
            text.push('\n');
        }
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path)
        .expect("tests/data/k1_10s.hex missing: run VIAFORM_PROBE_REGEN=1 cargo test");
    let mut r = Reassembler::new();
    let mut lines = 0;
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let bytes = from_hex(line).expect("hex");
        assert!(bytes.len() <= 244, "a notification fits a 247-byte MTU");
        StreamFrame::decode(&bytes).expect("each line is one frame");
        let rep = r.ingest(&bytes);
        assert!(rep.errors.is_empty());
        lines += 1;
    }
    assert!(lines > 300, "{lines} notifications");
    assert_eq!(r.gap_count(), 0);
    assert_eq!(r.duplicates, 0);
    let force = r.samples(PORT_BRIDGE, 0).unwrap();
    assert!(force.is_continuous());
    assert!(force.raw.len() >= 790, "{} force samples", force.raw.len());
    // Recording starts at 2 s. Before the load the cell reads its zero (3412 codes); with 2 kg
    // on it, 2.031 mV/V x 2/5 (bowed by 0.02 % FS) x 2^23 x 128 + zero = 876 139 codes.
    let before: f64 = force.raw[..100].iter().map(|r| f64::from(*r)).sum::<f64>() / 100.0;
    let n = force.raw.len();
    let after: f64 = force.raw[n - 200..].iter().map(|r| f64::from(*r)).sum::<f64>() / 200.0;
    assert!((before - 3_412.0).abs() < 10.0, "zero {before}");
    assert!((after - 876_139.0).abs() < 150.0, "loaded {after}");
    // Thermocouple 1: 24 °C true, +0.8 °C sensor error, codes of 2^-7 °C.
    let tc = r.samples(PORT_TC, 0).unwrap();
    let mean = tc.raw.iter().map(|r| f64::from(*r)).sum::<f64>() / tc.raw.len() as f64;
    assert!((mean * 0.0078125 - 24.8).abs() < 0.05, "tc {}", mean * 0.0078125);
    assert!(!r.events().is_empty(), "the start event");
}

#[test]
fn golden_vectors_match_the_protocol_document() {
    let path = data("golden.txt");
    let vectors = golden::vectors();
    if regen() {
        let mut text = String::from("# name hex (see PROTOCOL.md, section 12)\n");
        for (name, bytes) in &vectors {
            text.push_str(&format!("{name} {}\n", to_hex(bytes)));
        }
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap();
    let stored: Vec<(&str, &str)> = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split_once(' ').unwrap())
        .collect();
    assert_eq!(stored.len(), vectors.len());
    let doc = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("PROTOCOL.md"))
        .unwrap()
        .replace(char::is_whitespace, "");
    for ((name, bytes), (sname, shex)) in vectors.iter().zip(stored) {
        assert_eq!(*name, sname);
        assert_eq!(to_hex(bytes), shex, "{name} changed: the wire format moved");
        assert!(doc.contains(shex), "{name} vector is not in PROTOCOL.md");
    }
}
