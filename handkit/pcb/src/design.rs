//! The HandKit carrier board, drawn through the viaform-pcb command facade: library parts,
//! schematic (components and nets), board outline and holes, placement, power zones, autoroute,
//! ground pours.

use crate::parts::{self, PartType};
use serde_json::{json, Value};
use viaform_pcb::{Result, Session};

pub const BOARD_W: f64 = 90.0;
pub const BOARD_H: f64 = 60.0;
pub const HOLE_INSET: f64 = 4.0;
pub const HOLE_RADIUS: f64 = 1.6;

/// One placed part: reference, part type, value, x, y (mm, y down), rotation (deg), bottom side.
pub struct Placed {
    pub reference: &'static str,
    pub part: &'static str,
    pub value: &'static str,
    pub x: f64,
    pub y: f64,
    pub rot: f64,
    pub bottom: bool,
}

const fn p(reference: &'static str, part: &'static str, value: &'static str, x: f64, y: f64, rot: f64) -> Placed {
    Placed { reference, part, value, x, y, rot, bottom: false }
}

const R: &str = "HK_R_AX_P10.16";
const C: &str = "HK_C_P5.08";
const SERVO: &str = "HK_SERVO_5267_3";
const XH: &str = "HK_JST_XH_2";
const TP: &str = "HK_TESTPOINT";

/// Servo connector x positions (y = 55): fingers (index, middle, ring, little), thumb (2), wrist (2), palm.
pub const SERVO_X: [f64; 9] = [10.0, 17.5, 25.0, 32.5, 41.0, 48.5, 57.0, 64.5, 71.5];
pub const SERVO_Y: f64 = 55.0;
/// Servo bus connectors, in SERVO_X order.
pub const SERVO_REFS: [&str; 9] = ["J10", "J11", "J12", "J13", "J14", "J15", "J16", "J17", "J18"];
pub const FSR_X: [f64; 5] = [11.0, 19.0, 27.0, 35.0, 43.0];
pub const FSR_Y: f64 = 3.6;
/// Area where the buck module lies flat (on foam tape), wired to U5: x0, y0, x1, y1.
pub const BUCK_AREA: (f64, f64, f64, f64) = (54.5, 13.5, 71.5, 35.5);

pub fn placement() -> Vec<Placed> {
    let mut v = vec![
        p("U1", "HK_PICO2_SOCKET", "Raspberry Pi Pico 2", 26.5, 18.5, 0.0),
        p("U2", "HK_74HC126_DIP14", "74HC126", 13.0, 36.5, 0.0),
        p("U3", "HK_CD4051_DIP16", "CD4051B", 30.0, 18.5, 0.0),
        p("U4", "HK_MCP6002_DIP8", "MCP6002", 46.0, 36.5, 0.0),
        p("U5", "HK_BUCK_HDR4", "5V buck MP1584EN", 61.5, 11.5, 0.0),
        p("Q1", "HK_TO220_V", "SQP120P06-07L + heatsink", 82.0, 41.5, 0.0),
        p("J1", "HK_WIRE2_12AWG", "6V 20A IN", 85.5, 16.0, 180.0),
        p("C1", "HK_CP_D10_P5", "1000uF 16V", 61.0, 46.3, 270.0),
        p("C2", "HK_CP_D10_P5", "1000uF 16V", 71.3, 45.6, 270.0),
        p("C3", C, "100nF", 24.6, 36.5, 270.0),
        p("C4", C, "100nF", 18.6, 18.5, 270.0),
        p("C5", C, "100nF", 46.0, 30.1, 0.0),
        p("C6", C, "100nF", 54.0, 44.7, 270.0),
        p("C7", C, "100nF", 47.6, 18.5, 270.0),
        p("D1", "HK_D_DO41_P10.16", "1N5819", 59.0, 38.5, 0.0),
        p("D2", "HK_LED_3MM", "RED PWR", 66.0, 3.5, 0.0),
        p("D3", "HK_LED_3MM", "GREEN STATUS", 36.0, 38.8, 0.0),
        p("J25", XH, "E-STOP", 30.0, 38.8, 0.0),
        p("R21", R, "330", 32.0, 31.6, 0.0),
        p("R22", R, "2.2k", 56.0, 3.5, 0.0),
        p("R23", R, "22k", 71.5, 38.7, 0.0),
        p("R24", R, "10k", 32.0, 34.4, 0.0),
        p("R16", R, "22k", 42.0, 18.5, 90.0),
        p("R17", R, "10k", 44.8, 18.5, 90.0),
        p("TP1", TP, "V6S", 88.4, 47.0, 0.0),
        p("J26", "HK_FAN4", "FAN 1", 77.0, 21.8, 90.0),
        p("J27", "HK_FAN4", "FAN 2", 77.0, 32.2, 90.0),
        p("TP2", TP, "5V", 58.0, 8.2, 0.0),
        p("TP3", TP, "3V3", 62.0, 8.2, 0.0),
        p("TP4", TP, "GND", 66.0, 8.2, 0.0),
        p("TP5", TP, "ISENSE", 53.4, 50.3, 0.0),
    ];
    v.push(Placed { reference: "R1", part: "HK_R2512_SHUNT", value: "5mR 2W", x: 77.0, y: 57.9, rot: 180.0, bottom: true });
    v.push(Placed { reference: "R25", part: "HK_R2512_SHUNT", value: "5mR 2W", x: 77.0, y: 53.6, rot: 180.0, bottom: true });
    // Bus resistors and op-amp resistors, four columns of three rows.
    let cols = [8.0, 21.0, 34.0, 47.0];
    let rows = [43.3, 46.1, 48.9];
    let grid: [[(&'static str, &'static str); 3]; 4] = [
        [("R2", "100"), ("R5", "10k"), ("R8", "1k")],
        [("R3", "100"), ("R6", "10k"), ("R9", "1k")],
        [("R4", "100"), ("R7", "10k"), ("R10", "1k")],
        [("R18", "1k"), ("R19", "39k"), ("R20", "1k")],
    ];
    for (ci, col) in grid.iter().enumerate() {
        for (ri, (r, val)) in col.iter().enumerate() {
            v.push(p(r, R, val, cols[ci], rows[ri], 0.0));
        }
    }
    // FSR pull-downs under the Pico.
    for (i, r) in ["R11", "R12", "R13", "R14", "R15"].iter().enumerate() {
        v.push(p(r, R, "10k", 4.5 + i as f64 * 2.8, 18.5, 90.0));
    }
    let servo = SERVO_REFS;
    let sval = ["INDEX 2-3", "MIDDLE 5-6", "RING 8-9", "LITTLE 11-12", "THUMB 13", "THUMB 15-16", "WRIST 17", "WRIST 18", "PALM 1 4 7 10 14"];
    for i in 0..9 {
        v.push(p(servo[i], SERVO, sval[i], SERVO_X[i], SERVO_Y, 0.0));
    }
    let fsr = ["J20", "J21", "J22", "J23", "J24"];
    let fval = ["FSR THUMB", "FSR INDEX", "FSR MIDDLE", "FSR RING", "FSR LITTLE"];
    for i in 0..5 {
        v.push(p(fsr[i], XH, fval[i], FSR_X[i], FSR_Y, 0.0));
    }
    v
}

/// Nets: name, members as (reference, pin number).
pub fn nets() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let mut n: Vec<(&'static str, Vec<(&'static str, &'static str)>)> = vec![
        ("VIN", vec![("J1", "1"), ("Q1", "2")]),
        ("QG", vec![("Q1", "1"), ("R23", "2")]),
        ("3V3", vec![("U1", "36"), ("U2", "14"), ("U3", "16"), ("U4", "8"), ("R5", "1"), ("R6", "1"), ("R7", "1"), ("R24", "1"), ("C3", "1"), ("C4", "1"), ("C5", "1"), ("TP3", "1")]),
        ("5V", vec![("U5", "4"), ("D1", "2"), ("TP2", "1"), ("J26", "2"), ("J27", "2")]),
        // Fans: one PWM (GP13) for both, a tach each (GP14, GP16, Pico internal pull-ups).
        ("FAN_PWM", vec![("U1", "17"), ("J26", "4"), ("J27", "4")]),
        ("FAN_TACH1", vec![("U1", "19"), ("J26", "3")]),
        ("FAN_TACH2", vec![("U1", "21"), ("J27", "3")]),
        ("VSYS", vec![("D1", "1"), ("U1", "39")]),
        // Fingers bus: UART0 TX GP0, RX GP1, direction GP2; gate 1.
        ("TX_F", vec![("U1", "1"), ("U2", "2")]),
        ("RX_F", vec![("U1", "2"), ("R8", "2")]),
        ("DIR_F", vec![("U1", "4"), ("U2", "1")]),
        ("Y_F", vec![("U2", "3"), ("R2", "1")]),
        ("BUS_F", vec![("R2", "2"), ("R5", "2"), ("R8", "1"), ("J10", "3"), ("J11", "3"), ("J12", "3"), ("J13", "3")]),
        // Thumb bus: UART1 TX GP8, RX GP9, direction GP7; gate 2.
        ("TX_T", vec![("U1", "11"), ("U2", "5")]),
        ("RX_T", vec![("U1", "12"), ("R9", "2")]),
        ("DIR_T", vec![("U1", "10"), ("U2", "4")]),
        ("Y_T", vec![("U2", "6"), ("R3", "1")]),
        ("BUS_T", vec![("R3", "2"), ("R6", "2"), ("R9", "1"), ("J14", "3"), ("J15", "3"), ("J18", "3")]),
        // Wrist bus: PIO UART TX GP10, RX GP11, direction GP12; gate 3.
        ("TX_W", vec![("U1", "14"), ("U2", "9")]),
        ("RX_W", vec![("U1", "15"), ("R10", "2")]),
        ("DIR_W", vec![("U1", "16"), ("U2", "10")]),
        ("Y_W", vec![("U2", "8"), ("R4", "1")]),
        ("BUS_W", vec![("R4", "2"), ("R7", "2"), ("R10", "1"), ("J16", "3"), ("J17", "3")]),
        ("MUX_A", vec![("U1", "5"), ("U3", "11")]),
        ("MUX_B", vec![("U1", "6"), ("U3", "10")]),
        ("MUX_C", vec![("U1", "7"), ("U3", "9")]),
        ("ESTOP", vec![("U1", "9"), ("J25", "1"), ("R24", "2")]),
        ("LED_ST", vec![("U1", "20"), ("R21", "1")]),
        ("LED_ST_A", vec![("R21", "2"), ("D3", "2")]),
        ("LED_PW_A", vec![("R22", "2"), ("D2", "2")]),
        ("ADC_MUX", vec![("U3", "3"), ("U1", "31")]),
        ("VSENSE", vec![("R16", "2"), ("R17", "1"), ("C7", "1"), ("U1", "32")]),
        ("ISENSE_RAW", vec![("U4", "1"), ("R19", "1"), ("R20", "1")]),
        ("OPA_FB", vec![("U4", "2"), ("R19", "2"), ("R18", "1")]),
        ("ISENSE", vec![("R20", "2"), ("C6", "1"), ("U1", "34"), ("TP5", "1")]),
        ("OPB", vec![("U4", "6"), ("U4", "7")]),
    ];
    // FSRs: 3V3 on pin 1 of each connector, the divider node on pin 2, mux channels X0..X4.
    let fsr = [("FSR_THUMB", "J20", "R11", "13"), ("FSR_INDEX", "J21", "R12", "14"), ("FSR_MIDDLE", "J22", "R13", "15"), ("FSR_RING", "J23", "R14", "12"), ("FSR_LITTLE", "J24", "R15", "1")];
    for (name, j, r, x) in fsr {
        n.push((name, vec![(j, "2"), (r, "1"), ("U3", x)]));
        n.iter_mut().find(|e| e.0 == "3V3").unwrap().1.push((j, "1"));
    }
    let mut v6s = vec![("Q1", "3"), ("C1", "1"), ("C2", "1"), ("U5", "1"), ("R16", "1"), ("R22", "1"), ("TP1", "1")];
    let mut gnds = vec![("C1", "2"), ("C2", "2"), ("R1", "1"), ("R25", "1"), ("U4", "3")];
    for j in SERVO_REFS {
        v6s.push((j, "2"));
        gnds.push((j, "1"));
    }
    n.push(("V6S", v6s));
    n.push(("GND_S", gnds));
    let mut gnd = vec![("J1", "2"), ("J26", "1"), ("J27", "1"), ("R1", "2"), ("R25", "2"), ("R23", "1"), ("U1", "33"), ("U2", "7"), ("U2", "12"), ("U2", "13"), ("U3", "6"), ("U3", "7"), ("U3", "8"), ("U3", "5"), ("U3", "2"), ("U3", "4"),
        ("U4", "4"), ("U4", "5"), ("U5", "2"), ("U5", "3"), ("R17", "2"), ("R18", "2"), ("C3", "2"), ("C4", "2"), ("C5", "2"), ("C6", "2"), ("C7", "2"), ("D2", "1"), ("D3", "1"), ("J25", "2"), ("TP4", "1")];
    for g in ["3", "8", "13", "18", "23", "28", "38"] {
        gnd.push(("U1", g));
    }
    for r in ["R11", "R12", "R13", "R14", "R15"] {
        gnd.push((r, "2"));
    }
    n.push(("GND", gnd));
    n
}

/// Pins left open on purpose (marked no-connect for the ERC).
pub const NO_CONNECT: [(&str, &str); 12] = [
    ("U1", "22"), ("U1", "24"), ("U1", "25"), ("U1", "26"), ("U1", "27"), ("U1", "29"), ("U1", "30"), ("U1", "35"), ("U1", "37"), ("U1", "40"),
    ("U2", "11"), ("U4", "6"),
];

fn id_of(v: &Value) -> u64 {
    v["result"]["id"].as_u64().expect("created id")
}

pub struct Built {
    pub session: Session,
    pub route_report: Value,
    pub route_seconds: f64,
}

/// Library, schematic, board, placement. No copper yet.
pub fn draw(s: &mut Session) -> Result<()> {
    s.call("project.rename", &json!({"name": "HandKit carrier"}))?;
    s.call("rules.set", &json!({"clearance": 0.2, "track_width": 0.3, "min_track_width": 0.2, "via_diameter": 0.7, "via_drill": 0.35, "edge_clearance": 0.3, "route_grid": 0.1}))?;
    for t in parts::all() {
        s.call("library.symbol.upsert", &json!({"definition": t.symbol_json(), "notice": "Original ViaForm HandKit part"}))?;
        s.call("library.footprint.upsert", &json!({"definition": t.footprint_json()}))?;
    }
    let placed = placement();
    let mut ids: Vec<(&str, u64)> = vec![];
    for (i, pl) in placed.iter().enumerate() {
        // Schematic sheet: parts on a 25.4 mm grid.
        let at = json!({"x": (i % 10) as f64 * 25.4, "y": (i / 10) as f64 * 25.4});
        let id = id_of(&s.call("component.place_custom", &json!({"name": pl.part, "position": at, "reference": pl.reference, "value": pl.value}))?);
        s.call("footprint.assign_custom", &json!({"id": id, "name": pl.part}))?;
        ids.push((pl.reference, id));
    }
    let cid = |r: &str| ids.iter().find(|x| x.0 == r).unwrap_or_else(|| panic!("no component {r}")).1;
    for (name, members) in nets() {
        let id = id_of(&s.call("net.create", &json!({"name": name}))?);
        let pins: Vec<Value> = members.iter().map(|(r, pin)| json!({"component": cid(r), "pin": pin})).collect();
        s.call("net.connect", &json!({"net": id, "pins": pins}))?;
    }
    for (r, pin) in NO_CONNECT {
        s.call("component.no_connect", &json!({"component": cid(r), "pin": pin}))?;
    }
    s.call("board.resize", &json!({"width": BOARD_W, "height": BOARD_H}))?;
    for (x, y) in [(HOLE_INSET, HOLE_INSET), (BOARD_W - HOLE_INSET, HOLE_INSET), (HOLE_INSET, BOARD_H - HOLE_INSET), (BOARD_W - HOLE_INSET, BOARD_H - HOLE_INSET)] {
        s.call("board.cutout.add", &json!({"center": {"x": x, "y": y}, "radius": HOLE_RADIUS}))?;
    }
    s.call("board.sync", &json!({}))?;
    for pl in &placed {
        let c = cid(pl.reference);
        let f = s.project.board.footprints.iter().find(|f| f.component == c).unwrap().id;
        s.call("footprint.move", &json!({"id": f, "position": {"x": pl.x, "y": pl.y}}))?;
        if pl.bottom {
            s.call("footprint.flip", &json!({"id": f}))?;
        }
        if pl.rot != 0.0 {
            s.call("footprint.rotate", &json!({"id": f, "degrees": pl.rot}))?;
        }
    }
    Ok(())
}

pub fn net_id(s: &Session, name: &str) -> u64 {
    s.project.nets.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no net {name}")).id
}

/// Pad centre (mm) of `reference` pin `pad`.
pub fn pad_at(s: &Session, reference: &str, pad: &str) -> (f64, f64) {
    let c = s.project.components.iter().find(|c| c.reference == reference).unwrap();
    let f = s.project.board.footprints.iter().find(|f| f.component == c.id).unwrap();
    let q = f.pads.iter().find(|q| q.number == pad).unwrap();
    let at = f.pad_position(q);
    (at.x as f64 / 1e6, at.y as f64 / 1e6)
}

fn poly(pts: &[(f64, f64)]) -> Value {
    Value::Array(pts.iter().map(|(x, y)| json!({"x": x, "y": y})).collect())
}

/// High-current copper: power zones on both layers, filled before routing so the router keeps out.
pub fn power_zones(s: &mut Session) -> Result<()> {
    let z = |s: &mut Session, net: &str, layer: &str, pts: &[(f64, f64)]| -> Result<()> {
        let n = net_id(s, net);
        s.call("zone.add", &json!({"net": n, "layer": layer, "points": poly(pts), "clearance": 0.3, "thermal_gap": 0.4, "spoke_width": 1.0, "min_width": 0.3}))?;
        Ok(())
    };
    z(s, "VIN", "F.Cu", &[(80.3, 16.4), (89.4, 16.4), (89.4, 38.6), (83.3, 38.6), (83.3, 43.0), (80.7, 43.0), (80.7, 38.6), (80.3, 38.6)])?;
    z(s, "V6S", "F.Cu", &[(7.0, 53.7), (55.3, 53.7), (55.3, 42.4), (83.9, 42.4), (83.9, 39.3), (89.4, 39.3), (89.4, 56.3), (7.0, 56.3)])?;
    z(s, "V6S", "B.Cu", &[(7.0, 53.7), (53.0, 53.7), (53.0, 56.3), (7.0, 56.3)])?;
    z(s, "GND_S", "F.Cu", &[(7.0, 56.9), (67.5, 56.9), (67.5, 59.7), (7.0, 59.7)])?;
    z(
        s,
        "GND_S",
        "B.Cu",
        &[(7.0, 56.9), (59.6, 56.9), (59.6, 48.0), (62.4, 48.0), (62.4, 56.9), (73.2, 56.9), (73.2, 50.0), (69.9, 50.0), (69.9, 47.0), (75.4, 47.0), (75.4, 59.7), (7.0, 59.7)],
    )?;
    Ok(())
}

/// Solid (no thermal relief) joins from the high-current pads into their zones: short wide
/// tracks of the pad's net laid over the thermal gap.
pub fn power_straps(s: &mut Session) -> Result<()> {
    let straps: [(&str, &str, &str, &str, (f64, f64), f64); 10] = [
        // net, ref, pad, layer, end point offset from the pad (mm), width
        ("VIN", "J1", "1", "F.Cu", (0.0, 3.5), 3.0),
        ("VIN", "J1", "1", "F.Cu", (-3.5, 0.0), 3.0),
        ("VIN", "Q1", "2", "F.Cu", (0.0, -2.5), 1.6),
        ("V6S", "Q1", "3", "F.Cu", (2.5, 2.0), 1.6),
        ("GND", "J1", "2", "B.Cu", (-3.5, 0.0), 3.0),
        ("GND", "J1", "2", "F.Cu", (-3.5, 0.0), 3.0),
        ("GND", "R1", "2", "B.Cu", (3.0, 0.0), 2.0),
        ("GND_S", "R1", "1", "B.Cu", (-3.0, 0.0), 2.0),
        ("GND", "R25", "2", "B.Cu", (3.0, 0.0), 2.0),
        ("GND_S", "R25", "1", "B.Cu", (0.0, 2.5), 1.8),
    ];
    for (net, r, pad, layer, (dx, dy), w) in straps {
        let (x, y) = pad_at(s, r, pad);
        let n = net_id(s, net);
        s.call("track.add", &json!({"net": n, "layer": layer, "width": w, "start": {"x": x, "y": y}, "end": {"x": x + dx, "y": y + dy}}))?;
    }
    Ok(())
}

/// Ground pours on both layers over the whole board, filled last.
pub fn ground_pours(s: &mut Session) -> Result<()> {
    let n = net_id(s, "GND");
    let outline = [(0.0, 0.0), (BOARD_W, 0.0), (BOARD_W, BOARD_H), (0.0, BOARD_H)];
    for layer in ["F.Cu", "B.Cu"] {
        s.call("zone.add", &json!({"net": n, "layer": layer, "points": poly(&outline), "clearance": 0.3, "thermal_gap": 0.4, "spoke_width": 0.6, "min_width": 0.3}))?;
    }
    Ok(())
}

/// Draws, places, pours the power copper, routes, pours ground.
pub fn build() -> Result<Built> {
    let mut s = Session::new();
    draw(&mut s)?;
    power_zones(&mut s)?;
    power_straps(&mut s)?;
    let t = std::time::Instant::now();
    let r = s.call("route.auto", &json!({"width": 0.3}))?;
    let secs = t.elapsed().as_secs_f64();
    ground_pours(&mut s)?;
    Ok(Built { session: s, route_report: r["result"].clone(), route_seconds: secs })
}

/// Body boxes of every placed part in board coordinates (axis aligned after rotation):
/// reference, part, centre, size, height, round, colour, bottom.
pub struct BodyBox {
    pub reference: String,
    pub value: String,
    pub part: PartType,
    pub cx: f64,
    pub cy: f64,
    pub w: f64,
    pub h: f64,
    pub bottom: bool,
}

pub fn bodies() -> Vec<BodyBox> {
    placement()
        .into_iter()
        .map(|pl| {
            let t = parts::by_name(pl.part);
            let (mut bx, by) = t.body_c;
            if pl.bottom {
                bx = -bx;
            }
            let a = (pl.rot).to_radians();
            // Board rotation: positive angle counterclockwise on screen (y down).
            let (c, sn) = (a.cos().round(), a.sin().round());
            let ox = bx * c + by * sn;
            let oy = -bx * sn + by * c;
            let (w, h) = if (pl.rot / 90.0).round() as i64 % 2 != 0 { (t.body.1, t.body.0) } else { t.body };
            BodyBox { reference: pl.reference.to_string(), value: pl.value.to_string(), part: t, cx: pl.x + ox, cy: pl.y + oy, w, h, bottom: pl.bottom }
        })
        .collect()
}

/// Courtyard check: body boxes on the same side that overlap (tall parts under the Pico are
/// allowed when they are lower than its socket clearance, 8 mm).
pub fn overlaps() -> Vec<String> {
    let b = bodies();
    let mut out = vec![];
    for i in 0..b.len() {
        for j in i + 1..b.len() {
            let (a, c) = (&b[i], &b[j]);
            if a.bottom != c.bottom {
                continue;
            }
            let ox = (a.w + c.w) / 2.0 - (a.cx - c.cx).abs();
            let oy = (a.h + c.h) / 2.0 - (a.cy - c.cy).abs();
            if ox > 0.05 && oy > 0.05 {
                let under_pico = |p: &BodyBox, q: &BodyBox| p.reference == "U1" && q.part.height <= 8.0;
                if under_pico(a, c) || under_pico(c, a) {
                    continue;
                }
                // Round bodies: compare the circle with the other box.
                if a.part.round || c.part.round {
                    let (r, o) = if a.part.round { (a, c) } else { (c, a) };
                    let rad = r.w.min(r.h) / 2.0;
                    let dx = (r.cx - o.cx).abs() - o.w / 2.0;
                    let dy = (r.cy - o.cy).abs() - o.h / 2.0;
                    let d = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
                    if d >= rad - 0.05 {
                        continue;
                    }
                }
                out.push(format!("{} and {} overlap by {:.2} x {:.2} mm", a.reference, c.reference, ox, oy));
            }
        }
    }
    out
}
