use std::f64::consts::PI;

use serde_json::{Value, json};
use viaform_system::flex::{self, Bend, BendUse, StackupSpec, ZoneKind};
use viaform_system::multiboard::{self, NetKind, find_net};
use viaform_system::variant::{self, Variant};
use viaform_system::{Severity, codes, commands, demo};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| close(a[i], b[i]))
}

// ---------------------------------------------------------------- multi-board

#[test]
fn three_board_netlist() {
    let p = demo::three_boards();
    let n = multiboard::netlist(&p);
    let names: Vec<&str> = n.nets.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["3V3", "GND", "INT", "SCL", "SDA"]);

    let v = find_net(&n, "3V3").unwrap();
    assert_eq!(v.kind, NetKind::Power);
    let mut members: Vec<String> = v.members.iter().map(|m| format!("{}:{}", m.board, m.net)).collect();
    members.sort();
    assert_eq!(members, ["display:VCC", "main:3V3", "sensor:VDD"]);
    assert_eq!(v.crossings["W1"], [1, 10]);
    assert_eq!(v.crossings["H1"], [2]);
    // main.J2.1, J2.10, J3.2, sensor.J1.1, J1.10, display.J1.2
    assert_eq!(v.pins.len(), 6);

    let sda = find_net(&n, "SDA").unwrap();
    assert_eq!(sda.members.len(), 3);
    assert_eq!(sda.crossings["W1"], [3]);
    assert_eq!(sda.crossings["H1"], [3]);
    // INT stays between main and sensor.
    let int = find_net(&n, "INT").unwrap();
    assert_eq!(int.members.len(), 2);
    assert!(!int.crossings.contains_key("H1"));

    assert_eq!(n.renames["sensor"]["VDD"], "3V3");
    assert_eq!(n.renames["display"]["VCC"], "3V3");
    assert!(!n.renames.contains_key("main"));

    assert!(multiboard::check(&p).is_empty(), "{:?}", multiboard::check(&p));

    let rows = multiboard::wiring(&p);
    assert_eq!(rows.len(), 14);
    let red = rows.iter().find(|r| r.link == "H1" && r.conductor == 2).unwrap();
    assert_eq!((red.net.as_str(), red.color.as_deref(), red.gauge_awg), ("3V3", Some("red"), Some(28)));
    let spare = rows.iter().find(|r| r.link == "W1" && r.conductor == 9).unwrap();
    assert_eq!(spare.net, "");
    let csv = multiboard::wiring_csv(&rows);
    assert!(csv.contains("H1,2,main,J3,2,display,J1,2,3V3,red,28,80\n"), "{csv}");
    let text = multiboard::netlist_text(&n);
    assert!(text.contains("NET 3V3 (power)\n") && text.contains("  display:VCC (renamed)\n") && text.contains("  via H1 conductor 2\n"));
}

#[test]
fn unconnected_pin_far_end_unused() {
    let mut p = demo::three_boards();
    p.boards[2].connectors[0].pins[2].net = None; // display SDA pin unused
    let iss = multiboard::check(&p);
    let e = iss.iter().find(|i| i.code == "unconnected_pin" && i.severity == Severity::Error).expect("error");
    assert_eq!(e.at["board"], "display");
    assert_eq!(e.at["pin"], "3");
}

#[test]
fn unconnected_pin_not_wired_and_unmated_connector() {
    let mut p = demo::three_boards();
    p.links[1].wires.pop(); // SCL wire missing from the harness
    p.boards[1].connectors.push(multiboard::Connector {
        refdes: "J9".into(),
        part: "test".into(),
        pins: vec![multiboard::ConnPin { number: "1".into(), net: Some("INT".into()) }],
        current_per_pin_a: None,
    });
    let iss = multiboard::check(&p);
    let w = iss.iter().find(|i| i.code == "unconnected_pin").expect("warning");
    assert_eq!(w.severity, Severity::Warning);
    assert_eq!((w.at["board"].as_str(), w.at["connector"].as_str(), w.at["pin"].as_str()), ("main", "J3", "4"));
    assert!(iss.iter().any(|i| i.code == "unconnected_pin" && i.at["board"] == "display"));
    assert!(iss.iter().any(|i| i.code == "unmated_connector" && i.at["connector"] == "J9"));
}

#[test]
fn net_conflicts() {
    // Power names differ without an alias: error.
    let mut p = demo::three_boards();
    p.boards[2].aliases.clear();
    let iss = multiboard::check(&p);
    let c = iss.iter().find(|i| i.code == "net_conflict").unwrap();
    assert_eq!(c.severity, Severity::Error);
    assert!(c.message.contains("display.VCC"), "{}", c.message);

    // Same name, different voltages: error.
    let mut p = demo::three_boards();
    p.boards[2].nets[0].voltage = Some(5.0);
    let iss = multiboard::check(&p);
    let c = iss.iter().find(|i| i.code == "net_conflict").unwrap();
    assert_eq!(c.severity, Severity::Error);
    assert!(c.message.contains("different voltages"), "{}", c.message);

    // Signal names differ: warning.
    let mut p = demo::three_boards();
    p.boards[2].connectors[0].pins[3].net = Some("I2C_CLK".into());
    let iss = multiboard::check(&p);
    let c = iss.iter().find(|i| i.code == "net_conflict").unwrap();
    assert_eq!(c.severity, Severity::Warning);
    assert_eq!(codes(&iss), ["net_conflict"]);
}

#[test]
fn power_over_undersized_connector() {
    // The harness is one 3V3 wire rated 1.4 A; the display now draws 2 A.
    let mut p = demo::three_boards();
    p.boards[2].nets[0].current_a = Some(2.0);
    let iss = multiboard::check(&p);
    let o: Vec<_> = iss.iter().filter(|i| i.code == "connector_overcurrent").collect();
    assert_eq!(o.len(), 1, "{iss:?}");
    assert_eq!(o[0].at["link"], "H1");
    assert_eq!(o[0].at["net"], "3V3");
    // Contacts are 1 A, under the 1.4 A wire: they set the limit.
    assert!(o[0].message.contains("main.J3 contacts are rated 1 A"), "{}", o[0].message);

    // Through current: the sensor's 0.4 A on two contacts of 0.15 A.
    let mut p = demo::three_boards();
    p.boards[0].connectors[0].current_per_pin_a = Some(0.15);
    let iss = multiboard::check(&p);
    let o = iss.iter().find(|i| i.code == "connector_overcurrent").unwrap();
    assert_eq!(o.at["link"], "W1");
    assert!(o.message.contains("0.4 A of 3V3 over 2 conductor(s)"), "{}", o.message);
}

#[test]
fn current_passes_through_a_middle_board() {
    // Chain main -> sensor -> display: the ribbon carries both loads.
    let mut p = demo::three_boards();
    p.boards[1].connectors.push(multiboard::Connector {
        refdes: "J4".into(),
        part: "JST-SH-4".into(),
        pins: ["GND", "VDD", "SDA", "SCL"]
            .iter()
            .enumerate()
            .map(|(i, n)| multiboard::ConnPin { number: (i + 1).to_string(), net: Some(n.to_string()) })
            .collect(),
        current_per_pin_a: Some(1.0),
    });
    p.boards[0].connectors.pop();
    p.links[1].a = multiboard::End { board: "sensor".into(), connector: "J4".into(), flipped: false };
    p.boards[0].connectors[0].current_per_pin_a = Some(0.3);
    let iss = multiboard::check(&p);
    let o = iss.iter().find(|i| i.code == "connector_overcurrent").expect("overcurrent");
    assert!(o.message.contains("0.65 A of 3V3"), "{}", o.message);
}

#[test]
fn reversed_connector() {
    let mut p = demo::three_boards();
    p.links[0].b.flipped = true;
    let iss = multiboard::check(&p);
    let r: Vec<_> = iss.iter().filter(|i| i.code == "connector_reversed").collect();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].at["link"], "W1");
    assert_eq!(r[0].at["connector"], "J1");
}

#[test]
fn pin_count_and_unknown_pin() {
    let mut p = demo::three_boards();
    p.boards[1].connectors[0].pins.pop();
    p.links[1].wires[0].b_pin = "7".into();
    let iss = multiboard::check(&p);
    assert!(codes(&iss).contains(&"pin_count_mismatch"));
    assert!(codes(&iss).contains(&"unknown_pin"));
}

// ---------------------------------------------------------------- rigid-flex

#[test]
fn ipc2223_reference_cases() {
    let cases = [
        (1, 0.1, BendUse::Static, 6.0, 0.6),
        (2, 0.2, BendUse::Static, 12.0, 2.4),
        (4, 0.3, BendUse::Static, 24.0, 7.2),
        (1, 0.1, BendUse::Dynamic, 100.0, 10.0),
        (2, 0.12, BendUse::Dynamic, 150.0, 18.0),
        (3, 0.2, BendUse::Dynamic, 200.0, 40.0),
    ];
    for (l, t, u, ratio, r) in cases {
        let m = flex::min_bend_radius(l, t, u);
        assert_eq!(m.ratio, ratio);
        assert!(close(m.min_radius_mm, r), "{l} {t} {u:?}: {}", m.min_radius_mm);
    }
    // From a zone: 2 x 18 um copper + 25 um polyimide + 2 x 27.5 um coverlay = 0.116 mm.
    let rf = demo::rigid_flex_90();
    let (layers, th) = flex::zone_thickness(&rf.zones[1]).unwrap();
    assert_eq!(layers, 2);
    assert!(close(th, 0.116));
    assert!(close(flex::min_bend_radius(layers, th, BendUse::Static).min_radius_mm, 1.392));
}

#[test]
fn demo_rigid_flex_is_clean() {
    let iss = flex::check(&demo::rigid_flex_90());
    assert!(iss.is_empty(), "{iss:?}");
}

#[test]
fn flex_rule_violations() {
    let base = demo::rigid_flex_90();

    let mut rf = base.clone();
    rf.bends[0].radius_mm = 1.0;
    assert_eq!(codes(&flex::check(&rf)), ["bend_radius_too_small"]);

    let mut rf = base.clone();
    rf.vias.push(flex::Via { at: [26.0, 5.0], drill_mm: 0.2, net: None });
    assert_eq!(codes(&flex::check(&rf)), ["via_in_bend"]);
    // Just past the arc plus margin and drill: clean.
    let mut rf = base.clone();
    rf.vias.push(flex::Via { at: [24.0 + PI + 0.5 + 0.2, 5.0], drill_mm: 0.2, net: None });
    assert!(flex::check(&rf).is_empty());

    let mut rf = base.clone();
    rf.tracks.push(flex::Track { layer: "F.Cu".into(), net: None, width_mm: 0.1, points: vec![[22.0, 2.0], [29.0, 5.0]] });
    assert_eq!(codes(&flex::check(&rf)), ["track_not_perpendicular"]);
    // 5 degrees off square is within the 10 degree rule.
    let mut rf = base.clone();
    let dy = 7.0 * 5f64.to_radians().tan();
    rf.tracks.push(flex::Track { layer: "F.Cu".into(), net: None, width_mm: 0.1, points: vec![[22.0, 2.0], [29.0, 2.0 + dy]] });
    assert!(flex::check(&rf).is_empty());

    let mut rf = base.clone();
    rf.components.push(flex::Part { refdes: "R9".into(), at: [25.0, 8.0], size: Some([1.0, 0.5]) });
    let c = codes(&flex::check(&rf)).into_iter().map(String::from).collect::<Vec<_>>();
    assert!(c.contains(&"component_in_bend".to_string()) && c.contains(&"component_on_flex_unstiffened".to_string()), "{c:?}");

    let mut rf = base.clone();
    rf.zones[1].stiffeners[0].outline = vec![[25.0, 1.0], [38.0, 1.0], [38.0, 9.0], [25.0, 9.0]];
    assert_eq!(codes(&flex::check(&rf)), ["stiffener_in_bend"]);

    let mut rf = base.clone();
    rf.bends[0].from = [20.5, 0.0];
    rf.bends[0].to = [20.5, 10.0];
    let c = flex::check(&rf);
    assert!(codes(&c).contains(&"bend_too_close_to_rigid"), "{c:?}");

    let mut rf = base.clone();
    rf.bends[0].from = [24.0, -2.0];
    assert!(codes(&flex::check(&rf)).contains(&"bend_outside_flex"));

    let mut rf = base.clone();
    rf.tracks.push(flex::Track { layer: "In1.Cu".into(), net: None, width_mm: 0.1, points: vec![[10.0, 3.0], [35.0, 3.0]] });
    assert!(codes(&flex::check(&rf)).contains(&"track_layer_not_in_flex"));

    let mut rf = base.clone();
    rf.zones[0].stackup = StackupSpec::Inline(viaform_ecadpro::stackup::Stackup {
        name: "1l".into(),
        source: String::new(),
        layers: vec![viaform_ecadpro::stackup::Layer::Copper { name: "F.Cu".into(), thickness_mm: 0.035, role: Default::default() }],
        mask: None,
    });
    assert!(codes(&flex::check(&rf)).contains(&"flex_layers_not_in_rigid"));

    let mut rf = base.clone();
    rf.bends[0].usage = BendUse::Dynamic;
    rf.bends[0].radius_mm = 17.0;
    rf.bends[0].angle_deg = 10.0;
    // 150:1 x 0.116 mm = 17.4 mm.
    assert_eq!(codes(&flex::check(&rf)), ["bend_radius_too_small"]);
}

#[test]
fn fold_90_pose() {
    let f = flex::fold(&demo::rigid_flex_90()).unwrap();
    assert_eq!(f.base, "A");
    assert_eq!(f.bent_zones, ["F"]);
    let a = f.rigid.iter().find(|z| z.zone == "A").unwrap();
    assert_eq!(a.angle_deg, 0.0);
    assert_eq!(a.matrix, [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
    let b = f.rigid.iter().find(|z| z.zone == "B").unwrap();
    assert!(close(b.angle_deg, 90.0));
    assert!(close3(b.axis, [0.0, -1.0, 0.0]));
    // Board x turns to +z, y stays, z turns to -x.
    let m = b.matrix;
    assert!(close3([m[0][0], m[1][0], m[2][0]], [0.0, 0.0, 1.0]));
    assert!(close3([m[0][1], m[1][1], m[2][1]], [0.0, 1.0, 0.0]));
    assert!(close3([m[0][2], m[1][2], m[2][2]], [-1.0, 0.0, 0.0]));
    // Arc: starts at x = 24, radius 2, ends at (26, ., 2); B starts 16 - pi past the arc end.
    let c0 = b.outline_3d[0];
    assert!(close3(c0, [26.0, 0.0, 2.0 + 16.0 - PI]), "{c0:?}");
    assert!(close3(b.outline_3d[2], [26.0, 10.0, 2.0 + 36.0 - PI]));
    assert!(close(f.bends[0].arc_length_mm, PI));
}

#[test]
fn fold_downward_and_two_bends() {
    // Negative angle folds towards the bottom.
    let mut rf = demo::rigid_flex_90();
    rf.bends[0].angle_deg = -90.0;
    let f = flex::fold(&rf).unwrap();
    let b = f.rigid.iter().find(|z| z.zone == "B").unwrap();
    assert!(close3(b.outline_3d[0], [26.0, 0.0, -(2.0 + 16.0 - PI)]));

    // Two 90 degree bends: B ends up upside down above A, facing it.
    let mut rf = demo::rigid_flex_90();
    rf.zones[1].outline = vec![[20.0, 0.0], [60.0, 0.0], [60.0, 10.0], [20.0, 10.0]];
    rf.zones[1].stiffeners.clear();
    rf.components.clear();
    rf.vias.pop();
    rf.zones[2].outline = vec![[60.0, 0.0], [80.0, 0.0], [80.0, 10.0], [60.0, 10.0]];
    rf.bends.push(Bend { name: "fold2".into(), zone: "F".into(), from: [40.0, 0.0], to: [40.0, 10.0], angle_deg: 90.0, radius_mm: 2.0, usage: BendUse::Static, moves: None });
    // Listed far bend first: the order must not matter.
    rf.bends.swap(0, 1);
    assert!(flex::check(&rf).is_empty(), "{:?}", flex::check(&rf));
    let f = flex::fold(&rf).unwrap();
    let b = f.rigid.iter().find(|z| z.zone == "B").unwrap();
    assert!(close(b.angle_deg, 180.0));
    assert_eq!(b.bends, ["fold", "fold2"]);
    assert!(close3(b.outline_3d[0], [4.0 + PI, 0.0, 20.0 - PI]), "{:?}", b.outline_3d[0]);
    // B's x axis runs back towards -x.
    assert!(close3(b.outline_3d[1], [4.0 + PI - 20.0, 0.0, 20.0 - PI]), "{:?}", b.outline_3d[1]);
    // The second bend axis is carried up by the first.
    let s2 = f.bends.iter().find(|x| x.bend == "fold2").unwrap();
    assert!(close3(s2.axis_point, [26.0, 0.0, 2.0 + 16.0 - PI]), "{:?}", s2.axis_point);
    assert!(f.rigid.iter().all(|z| z.zone != "F") && rf.zones.iter().any(|z| z.kind == ZoneKind::Flex));
}

// ---------------------------------------------------------------- variants

#[test]
fn bom_per_variant() {
    let a = demo::assembly();
    let full = variant::bom(&a, Some("full")).unwrap();
    assert_eq!(full.iter().map(|l| l.qty).sum::<usize>(), 9);
    let caps = full.iter().find(|l| l.value == "1uF").unwrap();
    assert_eq!((caps.qty, caps.refdes.clone()), (2, vec!["C1".to_string(), "C2".to_string()]));
    // Natural order: C10 after C2.
    let order: Vec<&str> = full.iter().map(|l| l.refdes[0].as_str()).collect();
    assert_eq!(order, ["C1", "C10", "J1", "R1", "U1", "U2", "U3"]);
    assert!(!full.iter().any(|l| l.refdes.contains(&"BT1".to_string())));

    let lite = variant::bom(&a, Some("lite")).unwrap();
    assert_eq!(lite.iter().map(|l| l.qty).sum::<usize>(), 8);
    assert!(!lite.iter().any(|l| l.refdes.contains(&"U3".to_string())));
    let u1 = lite.iter().find(|l| l.refdes == ["U1"]).unwrap();
    assert_eq!((u1.value.as_str(), u1.footprint.as_str(), u1.mpn.as_str()), ("AP2112K-3.3", "SOT-23-5", "AP2112K-3.3TRG1"));

    let bat = variant::bom(&a, Some("battery")).unwrap();
    let all: Vec<&String> = bat.iter().flat_map(|l| &l.refdes).collect();
    assert!(all.contains(&&"BT1".to_string()) && !all.contains(&&"J1".to_string()));

    let csv = variant::bom_csv(&lite);
    assert!(csv.starts_with("Qty,Designators,Value,Footprint,MPN,Manufacturer\n2,C1 C2,1uF,C_0402,"));

    let pnp = variant::placement(&a, Some("lite")).unwrap();
    assert_eq!(pnp.len(), 8);
    let u2 = pnp.iter().find(|p| p.refdes == "U2").unwrap();
    assert_eq!((u2.x_mm, u2.y_mm, u2.rotation_deg), (14.0, 6.0, 90.0));
    let csv = variant::placement_csv(&variant::placement(&a, Some("full")).unwrap());
    assert!(csv.contains("U3,24mm,4mm,Bottom,180,BME280,LGA-8\n"), "{csv}");
    assert!(variant::bom(&a, Some("nope")).is_err());
}

#[test]
fn variant_power_check() {
    let mut a = demo::assembly();
    for v in [None, Some("full"), Some("lite"), Some("battery")] {
        assert!(variant::check(&a, v).unwrap().is_empty(), "{v:?}");
    }
    a.variants.push(Variant { name: "no-input".into(), dnp: vec!["J1".into()], ..Default::default() });
    let iss = variant::check(&a, Some("no-input")).unwrap();
    let nets: Vec<&str> = iss.iter().filter(|i| i.code == "unpowered_net").map(|i| i.at["net"].as_str()).collect();
    assert_eq!(nets, ["VIN", "3V3"]);
    // Regulator gone: VIN still fed, 3V3 is not.
    a.variants.push(Variant { name: "no-ldo".into(), dnp: vec!["U1".into()], ..Default::default() });
    let iss = variant::check(&a, Some("no-ldo")).unwrap();
    let nets: Vec<&str> = iss.iter().filter(|i| i.code == "unpowered_net").map(|i| i.at["net"].as_str()).collect();
    assert_eq!(nets, ["3V3"]);
    // Dangling net and unknown part.
    a.variants.push(Variant { name: "bare".into(), dnp: vec!["U2".into(), "U3".into(), "Q7".into()], ..Default::default() });
    let iss = variant::check(&a, Some("bare")).unwrap();
    assert!(iss.iter().any(|i| i.code == "unknown_refdes" && i.severity == Severity::Error));
    let dangling: Vec<&str> = iss.iter().filter(|i| i.code == "dangling_net").map(|i| i.at["net"].as_str()).collect();
    assert_eq!(dangling, ["SCL", "SDA"]);
}

// ---------------------------------------------------------------- commands

#[test]
fn commands_round_trip() {
    assert_eq!(commands::catalogue().as_array().unwrap().len(), commands::COMMANDS.len());
    let p = serde_json::to_value(demo::three_boards()).unwrap();
    // Serialization round trip.
    let back: multiboard::SystemProject = serde_json::from_value(p.clone()).unwrap();
    assert_eq!(back, demo::three_boards());

    let n = commands::execute("system.netlist", &json!({"project": p})).unwrap();
    assert_eq!(n["nets"][0]["name"], "3V3");
    let c = commands::execute("system.check", &json!({"project": p})).unwrap();
    assert_eq!((c["errors"].as_u64(), c["warnings"].as_u64()), (Some(0), Some(0)));
    for f in ["netlist_json", "netlist_text", "wiring_json", "wiring_csv"] {
        let e = commands::execute("system.export", &json!({"project": p, "format": f})).unwrap();
        assert_eq!(e["format"], f);
    }

    let r = commands::execute("flex.min_bend_radius", &json!({"copper_layers": 2, "thickness_mm": 0.2})).unwrap();
    assert_eq!(r["min_radius_mm"], 2.4);
    let r = commands::execute("flex.min_bend_radius", &json!({"stackup": "jlcpcb_2l_1.6", "use": "dynamic"})).unwrap();
    assert_eq!(r["copper_layers"], 2);
    assert!(commands::execute("flex.min_bend_radius", &json!({})).is_err());

    let b = serde_json::to_value(demo::rigid_flex_90()).unwrap();
    let back: flex::RigidFlex = serde_json::from_value(b.clone()).unwrap();
    assert_eq!(back, demo::rigid_flex_90());
    assert_eq!(commands::execute("flex.check", &json!({"board": b})).unwrap()["errors"], 0);
    let f = commands::execute("flex.fold", &json!({"board": b})).unwrap();
    assert_eq!(f["rigid"][1]["zone"], "B");
    assert_eq!(f["rigid"][1]["matrix"][0][3], 26.0);

    let a = serde_json::to_value(demo::assembly()).unwrap();
    let l = commands::execute("variant.list", &json!({"assembly": a})).unwrap();
    assert_eq!(l["variants"].as_array().unwrap().len(), 3);
    let bom = commands::execute("variant.bom", &json!({"assembly": a, "variant": "lite", "format": "csv"})).unwrap();
    assert!(bom["content"].as_str().unwrap().contains("AP2112K-3.3"));
    let pnp = commands::execute("variant.placement", &json!({"assembly": a})).unwrap();
    assert_eq!(pnp["content"].as_array().unwrap().len(), 9);
    let chk = commands::execute("variant.check", &json!({"assembly": a})).unwrap();
    assert_eq!(chk["results"].as_object().unwrap().len(), 4);
}

#[test]
fn commands_reject_bad_input() {
    let e = commands::execute("system.check", &json!({"project": {"name": "x", "boards": [{"nam": "a"}]}})).unwrap_err();
    assert!(!e.details.is_empty(), "{e}");
    let e = commands::execute("flex.fold", &json!({"board": {"name": "x", "zones": [{"name": "A", "kind": "stiff", "outline": [[0, 0], [1, 0], [1, 1]], "stackup": "jlcpcb_2l_1.6"}]}})).unwrap_err();
    assert!(e.details.iter().any(|d| d.contains("kind")), "{e}");
    assert!(commands::execute("nope.cmd", &Value::Null).is_err());
    let s = commands::schema("variant.bom").unwrap().0;
    assert!(s["$defs"]["assembly"].is_object());
}

#[test]
fn floats_round_trip_exactly() {
    let mut rf = demo::rigid_flex_90();
    rf.bends[0].radius_mm = 0.1 + 0.2;
    let text = serde_json::to_string(&rf).unwrap();
    let back: flex::RigidFlex = serde_json::from_str(&text).unwrap();
    assert_eq!(back.bends[0].radius_mm.to_bits(), (0.1f64 + 0.2).to_bits());
}
