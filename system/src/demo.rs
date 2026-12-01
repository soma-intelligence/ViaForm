//! Demo projects: two boards on a ribbon, three boards (ribbon plus harness), a rigid-flex
//! board folded at 90 degrees, and an assembly with variants. The CLI and the tests use them.

use std::collections::BTreeMap;

use viaform_ecadpro::stackup::{DielectricKind, Layer, Role, Stackup};

use crate::flex::{Bend, BendUse, FlexRules, Part, RigidFlex, StackupSpec, Stiffener, Track, Via, Zone, ZoneKind};
use crate::multiboard::{Board, BoardNet, ConnPin, Connector, End, Link, LinkKind, NetKind, SystemProject, Wire};
use crate::variant::{Assembly, Component, Replacement, Side, Variant};

fn net(name: &str, kind: NetKind, voltage: Option<f64>, current: Option<f64>, source: bool) -> BoardNet {
    BoardNet { name: name.into(), kind, voltage, current_a: current, source }
}

fn conn(refdes: &str, part: &str, nets: &[Option<&str>], rating: f64) -> Connector {
    Connector {
        refdes: refdes.into(),
        part: part.into(),
        pins: nets
            .iter()
            .enumerate()
            .map(|(i, n)| ConnPin { number: (i + 1).to_string(), net: n.map(String::from) })
            .collect(),
        current_per_pin_a: Some(rating),
    }
}

fn end(board: &str, connector: &str) -> End {
    End { board: board.into(), connector: connector.into(), flipped: false }
}

/// Main board (supplies 3V3) and a sensor board on a 10-way ribbon. The sensor calls its
/// supply `VDD`, aliased to `3V3`.
pub fn two_boards() -> SystemProject {
    let main = Board {
        name: "main".into(),
        nets: vec![
            net("3V3", NetKind::Power, Some(3.3), Some(0.15), true),
            net("GND", NetKind::Ground, None, None, true),
        ],
        connectors: vec![conn(
            "J2",
            "IDC-2x5",
            &[Some("3V3"), Some("GND"), Some("SDA"), Some("GND"), Some("SCL"), Some("GND"), Some("INT"), Some("GND"), None, Some("3V3")],
            1.0,
        )],
        aliases: BTreeMap::new(),
    };
    let sensor = Board {
        name: "sensor".into(),
        nets: vec![
            net("VDD", NetKind::Power, Some(3.3), Some(0.4), false),
            net("GND", NetKind::Ground, None, Some(0.4), false),
        ],
        connectors: vec![conn(
            "J1",
            "IDC-2x5",
            &[Some("VDD"), Some("GND"), Some("SDA"), Some("GND"), Some("SCL"), Some("GND"), Some("INT"), Some("GND"), None, Some("VDD")],
            1.0,
        )],
        aliases: [("VDD".to_string(), "3V3".to_string())].into(),
    };
    SystemProject {
        name: "two-boards".into(),
        boards: vec![main, sensor],
        links: vec![Link {
            name: "W1".into(),
            kind: LinkKind::Ribbon,
            a: end("main", "J2"),
            b: end("sensor", "J1"),
            wires: vec![],
            current_per_wire_a: Some(1.0),
            length_mm: Some(120.0),
        }],
    }
}

/// Three boards: [`two_boards`] plus a display board on a four-wire harness from the main
/// board. The display calls its supply `VCC` (aliased) and draws 0.25 A.
pub fn three_boards() -> SystemProject {
    let mut p = two_boards();
    p.name = "three-boards".into();
    p.boards[0].connectors.push(conn("J3", "JST-SH-4", &[Some("GND"), Some("3V3"), Some("SDA"), Some("SCL")], 1.0));
    p.boards.push(Board {
        name: "display".into(),
        nets: vec![
            net("VCC", NetKind::Power, Some(3.3), Some(0.25), false),
            net("GND", NetKind::Ground, None, Some(0.25), false),
        ],
        connectors: vec![conn("J1", "JST-SH-4", &[Some("GND"), Some("VCC"), Some("SDA"), Some("SCL")], 1.0)],
        aliases: [("VCC".to_string(), "3V3".to_string())].into(),
    });
    let w = |a: &str, b: &str, color: &str| Wire {
        a_pin: a.into(),
        b_pin: b.into(),
        color: Some(color.into()),
        gauge_awg: Some(28),
        current_a: None,
    };
    p.links.push(Link {
        name: "H1".into(),
        kind: LinkKind::Harness,
        a: end("main", "J3"),
        b: end("display", "J1"),
        wires: vec![w("1", "1", "black"), w("2", "2", "red"), w("3", "3", "blue"), w("4", "4", "yellow")],
        current_per_wire_a: Some(1.4),
        length_mm: Some(80.0),
    });
    p
}

/// Two-layer polyimide flex: 18 um copper on 25 um polyimide (no adhesive).
pub fn flex_2l() -> Stackup {
    Stackup {
        name: "flex_2l_polyimide".into(),
        source: "generic adhesiveless 2-layer polyimide flex".into(),
        layers: vec![
            Layer::Copper { name: "F.Cu".into(), thickness_mm: 0.018, role: Role::Signal },
            Layer::Dielectric {
                kind: DielectricKind::Core,
                thickness_mm: 0.025,
                material: "polyimide".into(),
                dk: 3.4,
                df: 0.004,
                freq_hz: 1e9,
            },
            Layer::Copper { name: "B.Cu".into(), thickness_mm: 0.018, role: Role::Signal },
        ],
        mask: None,
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// Rigid A (x 0..20), flex (x 20..40), rigid B (x 40..60), 10 mm wide; one 90 degree bend
/// of radius 2 mm starting at x = 24. Flex: 2 layers, 0.061 mm plus 2 x 0.0275 mm coverlay.
pub fn rigid_flex_90() -> RigidFlex {
    let rigid = StackupSpec::Template("jlcpcb_4l_jlc04161h_7628".into());
    RigidFlex {
        name: "rigid-flex-90".into(),
        zones: vec![
            Zone { name: "A".into(), kind: ZoneKind::Rigid, outline: rect(0.0, 0.0, 20.0, 10.0), stackup: rigid.clone(), coverlay_mm: 0.0, stiffeners: vec![] },
            Zone {
                name: "F".into(),
                kind: ZoneKind::Flex,
                outline: rect(20.0, 0.0, 40.0, 10.0),
                stackup: StackupSpec::Inline(flex_2l()),
                coverlay_mm: 0.0275,
                stiffeners: vec![Stiffener { material: "FR-4".into(), thickness_mm: 0.2, side: crate::flex::Side::Bottom, outline: rect(32.0, 1.0, 38.0, 9.0) }],
            },
            Zone { name: "B".into(), kind: ZoneKind::Rigid, outline: rect(40.0, 0.0, 60.0, 10.0), stackup: rigid, coverlay_mm: 0.0, stiffeners: vec![] },
        ],
        bends: vec![Bend {
            name: "fold".into(),
            zone: "F".into(),
            from: [24.0, 0.0],
            to: [24.0, 10.0],
            angle_deg: 90.0,
            radius_mm: 2.0,
            usage: BendUse::Static,
            moves: None,
        }],
        base: Some("A".into()),
        vias: vec![Via { at: [10.0, 5.0], drill_mm: 0.3, net: Some("GND".into()) }, Via { at: [35.0, 5.0], drill_mm: 0.3, net: None }],
        tracks: vec![
            Track { layer: "F.Cu".into(), net: Some("SDA".into()), width_mm: 0.15, points: vec![[15.0, 4.0], [45.0, 4.0]] },
            Track { layer: "B.Cu".into(), net: Some("SCL".into()), width_mm: 0.15, points: vec![[15.0, 6.0], [45.0, 6.0]] },
        ],
        components: vec![Part { refdes: "C7".into(), at: [35.0, 5.0], size: Some([1.0, 0.5]) }],
        rules: FlexRules::default(),
    }
}

fn comp(refdes: &str, value: &str, footprint: &str, mpn: &str, at: [f64; 2], pins: &[(&str, &str)]) -> Component {
    Component {
        refdes: refdes.into(),
        value: value.into(),
        footprint: footprint.into(),
        mpn: mpn.into(),
        manufacturer: String::new(),
        at,
        rotation_deg: 0.0,
        side: Side::Top,
        pins: pins.iter().map(|(p, n)| (p.to_string(), n.to_string())).collect(),
        supplies: vec![],
        requires: vec![],
        fitted: true,
    }
}

/// A small sensor node: USB input or battery, an LDO, a microcontroller, an optional sensor.
/// Variants `full` (as drawn), `lite` (no sensor, cheaper LDO) and `battery` (holder instead
/// of USB).
pub fn assembly() -> Assembly {
    let mut j1 = comp("J1", "USB-C", "USB_C_Receptacle", "USB4105-GF-A", [2.0, 10.0], &[("A4", "VIN"), ("A1", "GND")]);
    j1.supplies = vec!["VIN".into()];
    let mut bt1 = comp("BT1", "CR2032", "BatteryHolder_CR2032", "BS-7", [20.0, 10.0], &[("1", "VIN"), ("2", "GND")]);
    bt1.supplies = vec!["VIN".into()];
    bt1.fitted = false;
    let mut u1 = comp("U1", "MCP1700-3.3", "SOT-23", "MCP1700T-3302E/TT", [8.0, 10.0], &[("3", "VIN"), ("2", "3V3"), ("1", "GND")]);
    u1.supplies = vec!["3V3".into()];
    u1.requires = vec!["VIN".into()];
    let mut u2 = comp("U2", "nRF52832", "QFN-48", "NRF52832-QFAA", [14.0, 6.0], &[("13", "3V3"), ("45", "GND"), ("4", "SDA"), ("5", "SCL")]);
    u2.rotation_deg = 90.0;
    let mut u3 = comp("U3", "BME280", "LGA-8", "BME280", [24.0, 4.0], &[("8", "3V3"), ("1", "GND"), ("4", "SDA"), ("6", "SCL")]);
    u3.side = Side::Bottom;
    u3.rotation_deg = 180.0;
    Assembly {
        name: "sensor-node".into(),
        components: vec![
            j1,
            bt1,
            u1,
            u2,
            u3,
            comp("C1", "1uF", "C_0402", "GRM155R61A105KE15D", [6.0, 12.0], &[("1", "VIN"), ("2", "GND")]),
            comp("C2", "1uF", "C_0402", "GRM155R61A105KE15D", [10.0, 12.0], &[("1", "3V3"), ("2", "GND")]),
            comp("C10", "100nF", "C_0402", "GRM155R71C104KA88D", [16.0, 2.0], &[("1", "3V3"), ("2", "GND")]),
            comp("R1", "4.7k", "R_0402", "RC0402FR-074K7L", [18.0, 8.0], &[("1", "3V3"), ("2", "SDA")]),
            comp("R2", "4.7k", "R_0402", "RC0402FR-074K7L", [18.0, 9.0], &[("1", "3V3"), ("2", "SCL")]),
        ],
        power_nets: vec!["VIN".into(), "3V3".into()],
        variants: vec![
            Variant { name: "full".into(), description: "as drawn".into(), ..Default::default() },
            Variant {
                name: "lite".into(),
                description: "no sensor, cheaper LDO".into(),
                dnp: vec!["U3".into()],
                replace: [(
                    "U1".to_string(),
                    Replacement { value: Some("AP2112K-3.3".into()), footprint: Some("SOT-23-5".into()), mpn: Some("AP2112K-3.3TRG1".into()), manufacturer: None },
                )]
                .into(),
                ..Default::default()
            },
            Variant {
                name: "battery".into(),
                description: "coin cell instead of USB".into(),
                dnp: vec!["J1".into()],
                fit: vec!["BT1".into()],
                ..Default::default()
            },
        ],
    }
}
