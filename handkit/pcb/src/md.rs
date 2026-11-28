//! HK-MD, the R5 muscle driver, and HK-ENC, its encoder board.
//!
//! Since the 2026-11-27 review the driver no longer rides on the muscle unit (the two stacked
//! discs made the unit 53 mm long and only 8 or 9 fit the forearm): each HK-MD stack (HK-MD-L
//! logic disc + HK-MD-P power disc, 30 mm, joined by a 1 x 13 1.27 mm header) sits in the
//! elbow cap (4 layers of 3 since the hand went to 12 units, `cap-envelope.md`), with the bus
//! bank, brake chopper and per-unit fuses. On
//! the unit only HK-ENC stays: a 30 mm 0.8 mm disc on the motor base (16 x 16 M3) carrying the
//! MT6701 under the shaft magnet, wired to HK-MD-L by a 6-way 1.27 mm ribbon. The motor's three
//! phase leads run to HK-MD-P (18 AWG, at most 0.25 m). GVDD of the DRV8300 is tied to VM (no
//! separate gate supply); the hardware stop is the hub's VM relay plus the RUN line.
//!
//! `cargo run --release -p handkit-pcb --bin handkit-md` writes `docs/handkit/pcb/md`.

use crate::md_parts;
use serde_json::{json, Value};
use viaform_pcb::{Result, Session};

pub const D: f64 = 30.0;
pub const C: f64 = 15.0;
/// Motor mount: iFlight XING2 2207 base, 16 x 16 mm M3.
pub const HOLES: [(f64, f64); 4] = [(7.0, 7.0), (23.0, 7.0), (7.0, 23.0), (23.0, 23.0)];
pub const HOLE_R: f64 = 1.6;
/// Keep-out radius round each screw (standoff on top, screw head on the bottom).
pub const HOLE_KEEP: f64 = 3.0;

/// The muscle driver is two stacked 30 mm discs joined by a 1 x 13 1.27 mm board-to-board
/// header (J8, same place on both): a 2-layer 30 mm disc cannot hold the RP2354A escape and the
/// power stage together (the single-disc attempt left 24 to 32 connections unrouted).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Board {
    /// HK-MD-L: MCU (bottom), RS-485, LDO, encoder ribbon pads (top).
    Logic,
    /// HK-MD-P, below it: gate driver, six MOSFETs, shunts, current amplifiers, power pads.
    Power,
    /// HK-ENC, on the motor base: MT6701 under the shaft magnet, cable solder row.
    Enc,
}

impl Board {
    pub const ALL: [Board; 3] = [Board::Logic, Board::Power, Board::Enc];
    pub fn slug(self) -> &'static str {
        match self {
            Board::Logic => "logic",
            Board::Power => "power",
            Board::Enc => "enc",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Board::Logic => "HK-MD-L",
            Board::Power => "HK-MD-P",
            Board::Enc => "HK-ENC",
        }
    }
}

pub struct Placed {
    pub reference: &'static str,
    pub part: &'static str,
    pub value: &'static str,
    /// LCSC / JLCPCB part number (verified ones are listed in docs/handkit/bom).
    pub lcsc: &'static str,
    pub x: f64,
    pub y: f64,
    pub rot: f64,
    pub bottom: bool,
    pub board: Board,
}

const fn t(reference: &'static str, part: &'static str, value: &'static str, lcsc: &'static str, x: f64, y: f64, rot: f64) -> Placed {
    Placed { reference, part, value, lcsc, x, y, rot, bottom: false, board: Board::Logic }
}
const fn b(reference: &'static str, part: &'static str, value: &'static str, lcsc: &'static str, x: f64, y: f64, rot: f64) -> Placed {
    Placed { reference, part, value, lcsc, x, y, rot, bottom: true, board: Board::Logic }
}
const fn et(reference: &'static str, part: &'static str, value: &'static str, lcsc: &'static str, x: f64, y: f64, rot: f64) -> Placed {
    Placed { reference, part, value, lcsc, x, y, rot, bottom: false, board: Board::Enc }
}
const fn pt(reference: &'static str, part: &'static str, value: &'static str, lcsc: &'static str, x: f64, y: f64, rot: f64) -> Placed {
    Placed { reference, part, value, lcsc, x, y, rot, bottom: false, board: Board::Power }
}
const fn pb(reference: &'static str, part: &'static str, value: &'static str, lcsc: &'static str, x: f64, y: f64, rot: f64) -> Placed {
    Placed { reference, part, value, lcsc, x, y, rot, bottom: true, board: Board::Power }
}

const R4: &str = "HK_R0402";
const C4: &str = "HK_C0402";
const C6: &str = "HK_C0603";
const FET: &str = "HK_PDFN33_NMOS";
const HDR: &str = "HK_HDR_1X13_127";
/// Board-to-board header position (both discs).
pub const HDR_AT: (f64, f64) = (15.0, 3.5);

/// Every part of both discs.
pub fn placement_all() -> Vec<Placed> {
    vec![
        // ======== HK-MD-L ========
        // top (motor side)
        // top (was the motor side; the stack now sits in the elbow cap)
        t("J9", "HK_PADS_ENC6", "ENC CABLE", "", 15.0, 15.0, 0.0),
        t("U4", "HK_VSSOP8_THVD1450", "THVD1450DGKR", "C2860896", 6.6, 15.0, 0.0),
        t("C33", C4, "100nF", "C1525", 6.6, 12.4, 0.0),
        t("R25", R4, "120R", "C25079", 6.6, 17.6, 0.0),
        t("JP1", "HK_SJ2", "TERM", "", 6.6, 19.0, 0.0),
        t("U5", "HK_SOT235_ME6211", "ME6211C33M5G-N", "C82942", 23.0, 15.0, 90.0),
        t("C34", C4, "1uF", "C52923", 21.0, 13.0, 0.0),
        t("C35", C4, "1uF", "C52923", 21.0, 17.0, 0.0),
        t("J6", "HK_PADS_BUS6", "BUS IN", "", 15.0, 24.6, 0.0),
        t("J7", "HK_PADS_BUS6", "BUS OUT", "", 15.0, 27.0, 0.0),
        t("R26", R4, "10k", "C25744", 11.0, 21.0, 90.0),
        t("R27", R4, "20k", "C25765", 19.0, 21.0, 90.0),
        b("TP1", "HK_TP1", "SWCLK", "", 3.4, 11.6, 0.0),
        b("TP2", "HK_TP1", "SWDIO", "", 3.0, 13.0, 0.0),
        b("TP3", "HK_TP1", "RUN", "", 3.0, 14.4, 0.0),
        t("TP4", "HK_TP1", "BOOT", "", 2.7, 18.2, 0.0),
        t("TP5", "HK_TP1", "GND", "", 27.5, 15.0, 0.0),
        t("J8", HDR, "B2B 1x13 1.27", "", HDR_AT.0, HDR_AT.1, 0.0),
        // bottom: MCU and its clock, core regulator and decoupling
        b("U1", "HK_QFN60_7X7_RP2354A", "RP2354A", "C41378174", 15.0, 15.0, 270.0),
        b("Y1", "HK_XTAL_3225", "12MHz 10pF", "C50430", 8.2, 18.4, 90.0),
        b("C20", C4, "15pF", "C1548", 10.3, 18.4, 90.0),
        b("C21", C4, "15pF", "C1548", 6.0, 18.4, 90.0),
        b("R20", R4, "1k", "C11702", 8.6, 15.4, 0.0),
        b("L1", "HK_IND_2016", "3.3uH", "C42411119", 21.2, 13.3, 90.0),
        b("C26", C6, "4.7uF", "C19666", 21.2, 16.1, 90.0),
        b("C27", C6, "4.7uF", "C19666", 20.4, 10.6, 90.0),
        b("C22", C4, "100nF", "C1525", 19.6, 19.6, 0.0),
        b("C23", C4, "100nF", "C1525", 12.0, 20.2, 0.0),
        b("C24", C4, "100nF", "C1525", 16.8, 21.0, 0.0),
        b("C25", C4, "100nF", "C1525", 10.2, 11.4, 0.0),
        b("C28", C4, "100nF", "C1525", 19.0, 9.4, 0.0),
        b("C29", C4, "100nF", "C1525", 20.2, 18.2, 90.0),
        // ======== HK-MD-P ========
        // top (faces HK-MD-L): bootstrap and gate supply caps, amplifiers, dividers
        pt("J8", HDR, "B2B 1x13 1.27", "", HDR_AT.0, HDR_AT.1, 0.0),
        pt("C5", C4, "100nF 50V", "C307331", 13.0, 9.2, 90.0),
        pt("C6", C4, "100nF 50V", "C307331", 15.0, 9.2, 90.0),
        pt("C7", C4, "100nF 50V", "C307331", 17.0, 9.2, 90.0),
        pt("C4", "HK_C0805", "10uF 25V", "C15850", 15.0, 11.8, 0.0),
        pt("R5", R4, "100k", "C25741", 20.2, 10.6, 90.0),
        pt("R6", R4, "10k", "C25744", 21.4, 10.6, 90.0),
        pt("U6", "HK_SOT236_INA181A1", "INA181A1IDBVR", "C2058943", 21.0, 18.0, 90.0),
        pt("U7", "HK_SOT236_INA181A1", "INA181A1IDBVR", "C2058943", 9.0, 18.0, 90.0),
        pt("C30", C4, "100nF", "C1525", 18.8, 18.0, 90.0),
        pt("C31", C4, "100nF", "C1525", 11.2, 18.0, 90.0),
        pt("R21", R4, "10k", "C25744", 14.2, 19.6, 90.0),
        pt("R22", R4, "10k", "C25744", 15.8, 19.6, 90.0),
        pt("C32", C4, "100nF", "C1525", 15.0, 21.4, 0.0),
        pt("R23", R4, "10k", "C25744", 24.5, 15.5, 90.0),
        // bottom: power stage (12 V in the centre, three half bridges round it)
        pb("U2", "HK_TSSOP20_DRV8300D", "DRV8300DPWR", "C3036056", 15.0, 9.2, 90.0),
        pb("D1", "HK_SMA_TVS", "SMAJ15A", "C113958", 15.0, 14.3, 0.0),
        pb("J1", "HK_PAD_PWR", "12V", "", 15.0, 17.4, 0.0),
        pb("J2", "HK_PAD_PWR", "GND", "", 15.0, 20.6, 0.0),
        pb("C1", "HK_C1206", "10uF 25V", "C13585", 11.1, 16.4, 90.0),
        pb("C2", "HK_C1206", "10uF 25V", "C13585", 18.9, 16.4, 90.0),
        pb("Q1", FET, "DMN3008SFG-7", "C384563", 23.4, 12.6, 0.0),
        pb("Q2", FET, "DMN3008SFG-7", "C384563", 23.7, 17.6, 270.0),
        pb("RS1", "HK_R1206_SHUNT", "2mR 1W", "C5127773", 20.85, 18.0, 90.0),
        pb("J3", "HK_PAD_PHASE", "PHASE A", "", 27.6, 14.8, 0.0),
        pb("Q3", FET, "DMN3008SFG-7", "C384563", 6.6, 12.6, 0.0),
        pb("Q4", FET, "DMN3008SFG-7", "C384563", 6.3, 17.6, 90.0),
        pb("RS2", "HK_R1206_SHUNT", "2mR 1W", "C5127773", 9.15, 18.0, 90.0),
        pb("J4", "HK_PAD_PHASE", "PHASE B", "", 2.4, 14.8, 0.0),
        pb("Q5", FET, "DMN3008SFG-7", "C384563", 12.9, 23.6, 90.0),
        pb("Q6", FET, "DMN3008SFG-7", "C384563", 17.1, 23.6, 90.0),
        pb("J5", "HK_PAD_PHASE", "PHASE C", "", 15.0, 27.6, 0.0),
        pb("RT1", R4, "NTC 10k B3950", "C525371", 21.4, 14.9, 0.0),
        // ======== HK-ENC ========
        // top (faces the magnet): the encoder on the shaft axis, its decoupling, the cable row.
        et("U3", "HK_SOP8_MT6701", "MT6701CT-STD-R", "C3003196", 15.0, 15.0, 270.0),
        et("C36", C4, "100nF", "C1525", 15.0, 10.6, 0.0),
        et("J10", "HK_PADS_ENC6", "ENC CABLE", "", 15.0, 24.2, 0.0),
    ]
}

/// Parts of one disc.
pub fn placement(board: Board) -> Vec<Placed> {
    placement_all().into_iter().filter(|p| p.board == board).collect()
}

/// Board-to-board header J8: pin, net (west to east, in the order of the RP2354A pins above it).
pub const HEADER: [(&str, &str); 13] = [
    ("1", "GND"), ("2", "INHA"), ("3", "INLA"), ("4", "INHB"), ("5", "INLB"), ("6", "INHC"), ("7", "INLC"),
    ("8", "3V3"), ("9", "IA"), ("10", "IB"), ("11", "VSENSE"), ("12", "TEMP"), ("13", "GND"),
];

/// Nets: name, members (reference, pin).
/// Nets of both discs together (J8 joins them); `nets_of` cuts them per disc.
pub fn nets() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let rp = md_parts::rp_pin;
    let mut n: Vec<(&'static str, Vec<(&'static str, &'static str)>)> = vec![
        // 12 V motor supply.
        ("VM", vec![("J1", "1"), ("Q1", "D"), ("Q3", "D"), ("Q5", "D"), ("C1", "1"), ("C2", "1"), ("D1", "1"), ("R5", "1"), ("U2", "7"), ("C4", "1")]),
        ("PHA", vec![("J3", "1"), ("Q1", "S1"), ("Q1", "S2"), ("Q1", "S3"), ("Q2", "D"), ("U2", "18"), ("C5", "2")]),
        ("PHB", vec![("J4", "1"), ("Q3", "S1"), ("Q3", "S2"), ("Q3", "S3"), ("Q4", "D"), ("U2", "15"), ("C6", "2")]),
        ("PHC", vec![("J5", "1"), ("Q5", "S1"), ("Q5", "S2"), ("Q5", "S3"), ("Q6", "D"), ("U2", "12"), ("C7", "2")]),
        ("BSTA", vec![("U2", "20"), ("C5", "1")]),
        ("BSTB", vec![("U2", "17"), ("C6", "1")]),
        ("BSTC", vec![("U2", "14"), ("C7", "1")]),
        ("GHA", vec![("U2", "19"), ("Q1", "G")]),
        ("GLA", vec![("U2", "11"), ("Q2", "G")]),
        ("GHB", vec![("U2", "16"), ("Q3", "G")]),
        ("GLB", vec![("U2", "10"), ("Q4", "G")]),
        ("GHC", vec![("U2", "13"), ("Q5", "G")]),
        ("GLC", vec![("U2", "9"), ("Q6", "G")]),
        ("ISA_P", vec![("Q2", "S1"), ("Q2", "S2"), ("Q2", "S3"), ("RS1", "1"), ("U6", "3")]),
        ("ISB_P", vec![("Q4", "S1"), ("Q4", "S2"), ("Q4", "S3"), ("RS2", "1"), ("U7", "3")]),
        // RUN from the hub (5 V while the e-stop loop is closed); the hub cuts VM in hardware.
        ("RUN_BUS", vec![("J6", "5"), ("J7", "5"), ("R26", "1")]),
        ("RUN_IO", vec![("R26", "2"), ("R27", "1"), ("U1", rp("GPIO10"))]),
        // PWM, 6 inputs: GPIO20..25 = PWM slices 2, 3, 4 (A high side, B low side), on the QFN edge
        // that faces the board-to-board header.
        ("INHA", vec![("U1", rp("GPIO20")), ("U2", "1")]),
        ("INLA", vec![("U1", rp("GPIO21")), ("U2", "4")]),
        ("INHB", vec![("U1", rp("GPIO22")), ("U2", "2")]),
        ("INLB", vec![("U1", rp("GPIO23")), ("U2", "5")]),
        ("INHC", vec![("U1", rp("GPIO24")), ("U2", "3")]),
        ("INLC", vec![("U1", rp("GPIO25")), ("U2", "6")]),
        // Current, bus voltage, temperature.
        ("IA", vec![("U6", "1"), ("U1", rp("GPIO26"))]),
        ("IB", vec![("U7", "1"), ("U1", rp("GPIO27"))]),
        ("VREF", vec![("R21", "2"), ("R22", "1"), ("C32", "1"), ("U6", "5"), ("U7", "5")]),
        ("VSENSE", vec![("R5", "2"), ("R6", "1"), ("U1", rp("GPIO28"))]),
        ("TEMP", vec![("RT1", "1"), ("R23", "2"), ("U1", rp("GPIO29"))]),
        // Encoder SSI, bit-banged (DO GPIO6, CLK GPIO5, CSn GPIO4), over the 6-way ribbon from
        // J9 (HK-MD-L) to J10 (HK-ENC): cable pads in the QFN pins' west-to-east order, joined
        // by three hand-placed vias.
        ("ENC_DO", vec![("U3", "6"), ("J10", "2"), ("J9", "2"), ("U1", rp("GPIO6"))]),
        ("ENC_CS", vec![("U3", "8"), ("J10", "6"), ("J9", "6"), ("U1", rp("GPIO4"))]),
        ("ENC_CLK", vec![("U3", "7"), ("J10", "4"), ("J9", "4"), ("U1", rp("GPIO5"))]),
        // RS-485 (UART0 TX GPIO0, RX GPIO1, DE GPIO12: the west-edge corner pin, next to U4).
        ("TXD", vec![("U4", "4"), ("U1", rp("GPIO0"))]),
        ("RXD", vec![("U4", "1"), ("U1", rp("GPIO1"))]),
        ("DE", vec![("U4", "3"), ("U1", rp("GPIO12"))]),
        ("BUS_A", vec![("U4", "6"), ("J6", "3"), ("J7", "3"), ("R25", "1")]),
        ("BUS_B", vec![("U4", "7"), ("J6", "4"), ("J7", "4"), ("JP1", "2")]),
        ("TERM", vec![("R25", "2"), ("JP1", "1")]),
        // Clock, core regulator, debug.
        ("XIN", vec![("U1", "21"), ("Y1", "1"), ("C20", "1")]),
        ("XOUT", vec![("U1", "22"), ("R20", "1")]),
        ("XO_Y", vec![("R20", "2"), ("Y1", "3"), ("C21", "1")]),
        ("VREG_LX", vec![("U1", "48"), ("L1", "1")]),
        ("DVDD", vec![("L1", "2"), ("U1", "50"), ("U1", "6"), ("U1", "23"), ("U1", "39"), ("C27", "1"), ("C24", "1"), ("C29", "1")]),
        ("SWCLK", vec![("U1", "24"), ("TP1", "1")]),
        ("SWDIO", vec![("U1", "25"), ("TP2", "1")]),
        ("RUN", vec![("U1", "26"), ("TP3", "1")]),
        ("BOOT", vec![("U1", "60"), ("TP4", "1")]),
        ("5V", vec![("J6", "1"), ("J7", "1"), ("U5", "1"), ("U5", "3"), ("C34", "1")]),
    ];
    let mut v3 = vec![("U5", "5"), ("C35", "1"), ("U3", "1"), ("C36", "1"), ("J9", "1"), ("J10", "1"), ("U4", "8"), ("C33", "1"), ("U6", "6"), ("U7", "6"), ("C30", "1"), ("C31", "1"), ("R21", "1"), ("R23", "1"), ("C22", "1"), ("C23", "1"), ("C25", "1"), ("C26", "1"), ("C28", "1")];
    for p in ["1", "11", "20", "30", "38", "45", "44", "46", "49", "53", "54"] {
        v3.push(("U1", p));
    }
    n.push(("3V3", v3));
    let mut gnd = vec![
        ("J2", "1"), ("RS1", "2"), ("RS2", "2"), ("Q6", "S1"), ("Q6", "S2"), ("Q6", "S3"), ("U2", "8"), ("C1", "2"), ("C2", "2"), ("C4", "2"), ("D1", "2"), ("R6", "2"), ("RT1", "2"),
        ("U1", "47"), ("U1", "61"), ("U3", "4"), ("C36", "2"), ("J9", "3"), ("J9", "5"), ("J10", "3"), ("J10", "5"), ("U4", "5"), ("U4", "2"), ("U5", "2"), ("U6", "2"), ("U6", "4"), ("U7", "2"), ("U7", "4"), ("R22", "2"), ("C32", "2"), ("R27", "2"),
        ("Y1", "2"), ("Y1", "4"), ("C20", "2"), ("C21", "2"), ("C22", "2"), ("C23", "2"), ("C24", "2"), ("C25", "2"), ("C26", "2"), ("C27", "2"), ("C28", "2"), ("C29", "2"), ("C30", "2"), ("C31", "2"), ("C33", "2"),
        ("C34", "2"), ("C35", "2"), ("J6", "2"), ("J6", "6"), ("J7", "2"), ("J7", "6"), ("TP5", "1"),
    ];
    gnd.sort();
    n.push(("GND", gnd));
    for (pin, net) in HEADER {
        n.iter_mut().find(|e| e.0 == net).unwrap_or_else(|| panic!("header net {net}")).1.push(("J8", pin));
    }
    n
}

/// Nets of one disc: members on that disc only (J8 is on both); nets left with one pad are kept
/// only when they reach the header.
pub fn nets_of(board: Board) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let here: Vec<&str> = placement(board).iter().map(|p| p.reference).collect();
    nets()
        .into_iter()
        .map(|(n, m)| (n, m.into_iter().filter(|(r, _)| here.contains(r)).collect::<Vec<_>>()))
        .filter(|(_, m)| m.len() >= 2)
        .collect()
}

/// Power flags per disc (nets that arrive on pads or the header).
pub fn flags(board: Board) -> &'static [&'static str] {
    match board {
        Board::Logic => &["5V", "GND", "DVDD"],
        Board::Power => &["VM", "GND", "3V3"],
        Board::Enc => &["3V3", "GND"],
    }
}

/// Pins left open on purpose: unused GPIOs, USB, the QSPI pins wired to the stacked flash
/// inside the RP2354A, MT6701 MODE (internal pull-up), OUT and pin 5, the LDO's NC pin.
pub fn no_connect(board: Board) -> Vec<(&'static str, &'static str)> {
    match board {
        Board::Power => return vec![],
        Board::Enc => return vec![("U3", "2"), ("U3", "3"), ("U3", "5")],
        Board::Logic => {}
    }
    let mut v = vec![("U5", "4")];
    for p in ["4", "5", "10", "27", "28", "29", "12", "13", "15", "17", "18", "19", "31", "51", "52", "55", "56", "57", "58", "59"] {
        v.push(("U1", p));
    }
    v
}

fn id_of(v: &Value) -> u64 {
    v["result"]["id"].as_u64().expect("created id")
}

pub struct Built {
    pub session: Session,
    pub route_report: Value,
    pub route_seconds: f64,
}

fn circle_pts(cx: f64, cy: f64, r: f64, n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| {
        let a = i as f64 * std::f64::consts::TAU / n as f64;
        (cx + r * a.cos(), cy + r * a.sin())
    }).collect()
}

fn poly(pts: &[(f64, f64)]) -> Value {
    Value::Array(pts.iter().map(|(x, y)| json!({"x": x, "y": y})).collect())
}

pub fn net_id(s: &Session, name: &str) -> u64 {
    s.project.nets.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no net {name}")).id
}

pub fn pad_at(s: &Session, reference: &str, pad: &str) -> (f64, f64) {
    let c = s.project.components.iter().find(|c| c.reference == reference).unwrap();
    let f = s.project.board.footprints.iter().find(|f| f.component == c.id).unwrap();
    let q = f.pads.iter().find(|q| q.number == pad).unwrap_or_else(|| panic!("no pad {reference}.{pad}"));
    let at = f.pad_position(q);
    (at.x as f64 / 1e6, at.y as f64 / 1e6)
}

/// Library, schematic, outline, holes, placement.
pub fn draw(s: &mut Session, board: Board) -> Result<()> {
    s.call("project.rename", &json!({"name": format!("HandKit {} muscle driver ({})", board.name(), board.slug())}))?;
    // JLCPCB 2-layer limits: 0.127 mm track and space, 0.3 mm via drill (0.6 mm pad).
    s.call("rules.set", &json!({"clearance": 0.13, "track_width": 0.15, "min_track_width": 0.127, "via_diameter": 0.6, "via_drill": 0.3, "edge_clearance": 0.3, "route_grid": 0.05, "min_annular_ring": 0.13, "min_drill": 0.3, "hole_to_hole": 0.25}))?;
    for p in md_parts::all() {
        s.call("library.symbol.upsert", &json!({"definition": p.symbol_json(), "notice": "Original ViaForm HandKit part"}))?;
        s.call("library.footprint.upsert", &json!({"definition": p.footprint_json()}))?;
    }
    s.call("library.symbol.upsert", &json!({"definition": {"name": "HK_PWR_FLAG", "reference": "#FLG", "power": true, "pins": [{"number": "1", "name": "pwr", "position": {"x": 0, "y": -2.54}, "electrical_type": "power_out"}]}, "notice": "power source flag"}))?;
    let placed = placement(board);
    let mut ids: Vec<(&str, u64)> = vec![];
    for (i, pl) in placed.iter().enumerate() {
        let at = json!({"x": (i % 10) as f64 * 25.4, "y": (i / 10) as f64 * 25.4});
        let id = id_of(&s.call("component.place_custom", &json!({"name": pl.part, "position": at, "reference": pl.reference, "value": pl.value}))?);
        s.call("footprint.assign_custom", &json!({"id": id, "name": pl.part}))?;
        ids.push((pl.reference, id));
    }
    // Power flags: the 12 V, 5 V and GND come in on pads.
    for (i, net) in flags(board).iter().enumerate() {
        let r: &'static str = ["#FLG1", "#FLG2", "#FLG3", "#FLG4"][i];
        let id = id_of(&s.call("component.place_custom", &json!({"name": "HK_PWR_FLAG", "position": {"x": 300.0 + 10.0 * i as f64, "y": 0}, "reference": r, "value": net}))?);
        ids.push((r, id));
    }
    let cid = |r: &str| ids.iter().find(|x| x.0 == r).unwrap_or_else(|| panic!("no component {r}")).1;
    let mut all = nets_of(board);
    for (i, net) in flags(board).iter().enumerate() {
        let r: &'static str = ["#FLG1", "#FLG2", "#FLG3", "#FLG4"][i];
        all.iter_mut().find(|e| e.0 == *net).unwrap().1.push((r, "1"));
    }
    for (name, members) in all {
        let id = match s.project.nets.iter().find(|n| n.name == name) {
            Some(n) => n.id,
            None => id_of(&s.call("net.create", &json!({"name": name}))?),
        };
        let pins: Vec<Value> = members.iter().map(|(r, pin)| json!({"component": cid(r), "pin": pin})).collect();
        s.call("net.connect", &json!({"net": id, "pins": pins}))?;
    }
    for (r, pin) in no_connect(board) {
        s.call("component.no_connect", &json!({"component": cid(r), "pin": pin}))?;
    }
    s.call("board.outline.set", &json!({"points": poly(&circle_pts(C, C, D / 2.0, 72))}))?;
    for (x, y) in HOLES {
        s.call("board.cutout.add", &json!({"center": {"x": x, "y": y}, "radius": HOLE_R}))?;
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

/// High-current copper (12 V, phases, shunt nodes, power ground) as zones on the bottom, laid
/// before the router so it keeps out.
pub fn power_zones(s: &mut Session) -> Result<()> {
    let z = |s: &mut Session, net: &str, layer: &str, pts: &[(f64, f64)]| -> Result<()> {
        let n = net_id(s, net);
        s.call("zone.add", &json!({"net": n, "layer": layer, "points": poly(pts), "clearance": 0.2, "thermal_gap": 0.25, "spoke_width": 0.5, "min_width": 0.2}))?;
        Ok(())
    };
    let r = |x0: f64, y0: f64, x1: f64, y1: f64| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let m = |pts: &[(f64, f64)]| -> Vec<(f64, f64)> { pts.iter().map(|(x, y)| (D - x, *y)).collect() };
    // 12 V: centre (J1, TVS cathode, bulk caps), arms to the three high-side drains.
    z(s, "VM", "B.Cu", &[(11.0, 13.5), (16.0, 13.5), (16.0, 11.2), (19.4, 11.2), (19.4, 11.0), (24.9, 11.0), (24.9, 13.35), (19.3, 13.35), (19.3, 17.1), (13.7, 17.1), (13.7, 24.9), (11.2, 24.9), (11.2, 17.1), (11.0, 17.1)])?;
    z(s, "VM", "B.Cu", &r(5.1, 11.0, 11.2, 13.35))?;
    let pha = [(22.2, 13.6), (28.9, 13.6), (28.9, 15.9), (25.3, 15.9), (25.3, 18.95), (22.85, 18.95), (22.85, 16.3), (22.2, 16.3)];
    z(s, "PHA", "B.Cu", &pha)?;
    z(s, "PHB", "B.Cu", &m(&pha))?;
    let isa = r(19.6, 16.35, 22.5, 19.1);
    z(s, "ISA_P", "B.Cu", &isa)?;
    z(s, "ISB_P", "B.Cu", &m(&isa))?;
    z(s, "PHC", "B.Cu", &[(13.95, 22.2), (17.9, 22.2), (17.9, 25.0), (16.3, 25.0), (16.3, 28.7), (13.7, 28.7), (13.7, 25.0), (13.95, 25.0)])?;
    Ok(())
}

pub fn ground_pours(s: &mut Session) -> Result<()> {
    let n = net_id(s, "GND");
    let ring = circle_pts(C, C, D / 2.0, 72);
    for layer in ["F.Cu", "B.Cu"] {
        s.call("zone.add", &json!({"net": n, "layer": layer, "points": poly(&ring), "clearance": 0.2, "thermal_gap": 0.25, "spoke_width": 0.3, "min_width": 0.2}))?;
    }
    Ok(())
}

fn fp_of(s: &Session, reference: &str) -> u64 {
    let c = s.project.components.iter().find(|c| c.reference == reference).unwrap_or_else(|| panic!("no {reference}"));
    s.project.board.footprints.iter().find(|f| f.component == c.id).unwrap().id
}

/// Hand-placed copper before the autorouter, where its grid search does badly:
/// HK-MD-L: a DVDD ring inside the RP2354A pad ring (pins 6, 23, 39, 50; 1.0 mm from the
/// exposed pad) so DVDD pin 39 is not trapped between the header signals, then the 11-track fan
/// from the board-to-board header to the QFN edge, routed one by one from the middle out.
pub fn preroute(s: &mut Session, board: Board) -> Result<usize> {
    if board == Board::Enc {
        return Ok(0);
    }
    if board == Board::Power {
        // The two low-side gates that leave from the input side of the DRV8300 (GLB pin 10,
        // GLC pin 9) cross the whole disc: lay them first on the bottom.
        let u2 = fp_of(s, "U2");
        let mut ok = 0;
        for (q, upin) in [("Q6", "9"), ("Q4", "10")] {
            let f = fp_of(s, q);
            if s.call("track.route", &json!({"from": {"footprint": u2, "pad": upin}, "to": {"footprint": f, "pad": "G"}, "layer": "B.Cu", "width": 0.15})).is_ok() {
                ok += 1;
            }
        }
        return Ok(ok);
    }
    let dvdd = net_id(s, "DVDD");
    let (lo, hi) = (C - 2.6, C + 2.6);
    let inner = |s: &Session, pin: &str| -> (f64, f64) {
        let (x, y) = pad_at(s, "U1", pin);
        let (dx, dy) = (C - x, C - y);
        // Pad 0.8 long: its inner end is 0.4 toward the chip centre.
        if dx.abs() > dy.abs() { (x + 0.4 * dx.signum(), y) } else { (x, y + 0.4 * dy.signum()) }
    };
    let p39 = inner(s, "39");
    let p50 = inner(s, "50");
    let p23 = inner(s, "23");
    let p6 = inner(s, "6");
    let segs = [
        (p39, (p39.0, lo)),
        ((lo, lo), (hi, lo)),
        ((hi, lo), (hi, p50.1)),
        ((hi, p50.1), p50),
        ((lo, lo), (lo, hi)),
        ((lo, p23.1), p23),
        ((lo, hi), (p6.0, hi)),
        ((p6.0, hi), p6),
    ];
    for (a, b) in segs {
        s.call("track.add", &json!({"net": dvdd, "layer": "B.Cu", "width": 0.15, "start": {"x": a.0, "y": a.1}, "end": {"x": b.0, "y": b.1}}))?;
    }
    // Encoder: top pad -> via south of the QFN -> bottom to the QFN pin's outer end.
    for (net, upad, mpin, via) in [("ENC_DO", "2", "9", (C - 0.9, C + 4.5)), ("ENC_CLK", "4", "8", (C, C + 5.4)), ("ENC_CS", "6", "7", (C + 0.9, C + 4.5))] {
        let n = net_id(s, net);
        let a = pad_at(s, "J9", upad);
        let m = pad_at(s, "U1", mpin);
        let m_out = (m.0, m.1 + 0.4);
        s.call("via.add", &json!({"net": n, "at": {"x": via.0, "y": via.1}}))?;
        s.call("track.add", &json!({"net": n, "layer": "F.Cu", "width": 0.15, "start": {"x": a.0, "y": a.1}, "end": {"x": via.0, "y": via.1}}))?;
        s.call("track.add", &json!({"net": n, "layer": "B.Cu", "width": 0.15, "start": {"x": via.0, "y": via.1}, "end": {"x": m_out.0, "y": m_out.1}}))?;
        s.call("track.add", &json!({"net": n, "layer": "B.Cu", "width": 0.15, "start": {"x": m_out.0, "y": m_out.1}, "end": {"x": m.0, "y": m.1}}))?;
    }
    let u1 = fp_of(s, "U1");
    let j8 = fp_of(s, "J8");
    // Clock and IOVDD pin 20 on the west edge, by hand, before anything takes the channel:
    // XOUT (pin 22) straight west to R20, XIN (pin 21) west then south to C20 and the crystal,
    // IOVDD pin 20 (boxed in between XIN and the NC pins 16 to 19) into a via to the top side.
    let path = |s: &mut Session, net: &str, pts: &[(f64, f64)]| -> Result<()> {
        let n = net_id(s, net);
        for w in pts.windows(2) {
            s.call("track.add", &json!({"net": n, "layer": "B.Cu", "width": 0.15, "start": {"x": w[0].0, "y": w[0].1}, "end": {"x": w[1].0, "y": w[1].1}}))?;
        }
        Ok(())
    };
    let p20 = pad_at(s, "U1", "20");
    let v20 = (10.75, 16.25);
    path(s, "3V3", &[p20, v20])?;
    let v3 = net_id(s, "3V3");
    s.call("via.add", &json!({"net": v3, "at": {"x": v20.0, "y": v20.1}}))?;
    let p21 = pad_at(s, "U1", "21");
    let y1 = pad_at(s, "Y1", "1");
    let c20 = pad_at(s, "C20", "1");
    path(s, "XIN", &[p21, (11.0, 15.7), (10.2, 15.7), (10.2, y1.1), y1])?;
    path(s, "XIN", &[(10.2, y1.1), c20])?;
    let p22 = pad_at(s, "U1", "22");
    let r20 = pad_at(s, "R20", "1");
    path(s, "XOUT", &[p22, r20])?;
    // DE (GPIO12, pin 16, the west-edge corner) into a via clear of the crystal: the top side
    // carries it west to U4.
    {
        let p16 = pad_at(s, "U1", "16");
        let v = (11.1, 18.4);
        path(s, "DE", &[p16, v])?;
        let n = net_id(s, "DE");
        s.call("via.add", &json!({"net": n, "at": {"x": v.0, "y": v.1}}))?;
        let u4 = pad_at(s, "U4", "3");
        let top = [v, (v.0, 18.9), (9.4, 20.6), (6.2, 20.6), (5.2, 19.6), (5.2, 17.2), (5.4, 17.0), (5.4, u4.1 + 0.3), (5.1, u4.1), u4];
        for w in top.windows(2) {
            s.call("track.add", &json!({"net": n, "layer": "F.Cu", "width": 0.15, "start": {"x": w[0].0, "y": w[0].1}, "end": {"x": w[1].0, "y": w[1].1}}))?;
        }
    }
    // RUN_IO (pin 14) south into a via, then on the top side to R26 and R27 (the autorouter
    // left this layer change without its via: PCB gap).
    {
        let n = net_id(s, "RUN_IO");
        let p14 = pad_at(s, "U1", "14");
        let v = (p14.0, p14.1 + 0.95);
        path(s, "RUN_IO", &[p14, v])?;
        s.call("via.add", &json!({"net": n, "at": {"x": v.0, "y": v.1}}))?;
        let r26 = pad_at(s, "R26", "2");
        let r27 = pad_at(s, "R27", "1");
        for (a, b) in [(v, r26), (v, (v.0 + 2.1, v.1 + 2.1)), ((v.0 + 2.1, v.1 + 2.1), (r27.0, v.1 + 2.1)), ((r27.0, v.1 + 2.1), r27)] {
            s.call("track.add", &json!({"net": n, "layer": "F.Cu", "width": 0.15, "start": {"x": a.0, "y": a.1}, "end": {"x": b.0, "y": b.1}}))?;
        }
    }
    // Debug pads, west of the clock.
    for (other, opin, upin) in [("TP3", "1", "26"), ("TP2", "1", "25"), ("TP1", "1", "24")] {
        let f = fp_of(s, other);
        let _ = s.call("track.route", &json!({"from": {"footprint": u1, "pad": upin}, "to": {"footprint": f, "pad": opin}, "layer": "B.Cu", "width": 0.15}));
    }
    let fan = [("INLC", "37", "7"), ("3V3", "38", "8"), ("IA", "40", "9"), ("INHC", "36", "6"), ("IB", "41", "10"), ("INLB", "35", "5"), ("VSENSE", "42", "11"), ("INHB", "34", "4"), ("TEMP", "43", "12"), ("INLA", "33", "3"), ("INHA", "32", "2")];
    let mut ok = 0;
    for (_net, upin, jpin) in fan {
        if s.call("track.route", &json!({"from": {"footprint": j8, "pad": jpin}, "to": {"footprint": u1, "pad": upin}, "layer": "B.Cu", "width": 0.15})).is_ok() {
            ok += 1;
        }
    }
    Ok(ok)
}

pub fn build(board: Board) -> Result<Built> {
    let mut s = Session::new();
    draw(&mut s, board)?;
    preroute(&mut s, board)?;
    let t0 = std::time::Instant::now();
    let r = s.call("route.auto", &json!({"width": 0.15}))?;
    let secs = t0.elapsed().as_secs_f64();
    dedupe_vias(&mut s)?;
    // High-current copper goes in after the signal routing (the router treats zones as walls).
    if board == Board::Power {
        power_zones(&mut s)?;
    }
    ground_pours(&mut s)?;
    Ok(Built { session: s, route_report: r["result"].clone(), route_seconds: secs })
}

/// Body boxes (axis aligned) per side: reference, cx, cy, w, h, bottom.
pub fn bodies(board: Board) -> Vec<(String, f64, f64, f64, f64, bool)> {
    placement(board)
        .into_iter()
        .map(|p| {
            let part = md_parts::by_name(p.part);
            // Extent of body and pads together (courtyard).
            let mut x0 = -part.body.0 / 2.0;
            let mut x1 = -x0;
            let mut y0 = -part.body.1 / 2.0;
            let mut y1 = -y0;
            for q in &part.pads {
                x0 = x0.min(q.x - q.w / 2.0);
                x1 = x1.max(q.x + q.w / 2.0);
                y0 = y0.min(q.y - q.h / 2.0);
                y1 = y1.max(q.y + q.h / 2.0);
            }
            let (w, h) = (x1 - x0, y1 - y0);
            let (mut cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            if p.bottom {
                cx = -cx;
            }
            let quarter = (p.rot / 90.0).round() as i64 % 2 != 0;
            let a = p.rot.to_radians();
            let (c, sn) = (a.cos().round(), a.sin().round());
            let ox = cx * c + cy * sn;
            let oy = -cx * sn + cy * c;
            let (w, h) = if quarter { (h, w) } else { (w, h) };
            (p.reference.to_string(), p.x + ox, p.y + oy, w, h, p.bottom)
        })
        .collect()
}

/// Courtyard overlaps (pads and bodies, 0.1 mm margin), parts outside the circle (0.3 mm), parts
/// in a screw keep-out.
pub fn placement_problems(board: Board) -> Vec<String> {
    let bs = bodies(board);
    let mut out = vec![];
    for i in 0..bs.len() {
        let a = &bs[i];
        let corners = [(a.1 - a.3 / 2.0, a.2 - a.4 / 2.0), (a.1 + a.3 / 2.0, a.2 - a.4 / 2.0), (a.1 - a.3 / 2.0, a.2 + a.4 / 2.0), (a.1 + a.3 / 2.0, a.2 + a.4 / 2.0)];
        for (x, y) in corners {
            if ((x - C).powi(2) + (y - C).powi(2)).sqrt() > D / 2.0 - 0.3 {
                out.push(format!("{} corner ({x:.2}, {y:.2}) outside the board", a.0));
            }
        }
        for (hx, hy) in HOLES {
            let dx = (hx - a.1).abs() - a.3 / 2.0;
            let dy = (hy - a.2).abs() - a.4 / 2.0;
            let d = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            if d < HOLE_KEEP {
                out.push(format!("{} is {d:.2} mm from the screw at ({hx}, {hy})", a.0));
            }
        }
        for c in bs.iter().skip(i + 1) {
            if a.5 != c.5 && a.0 != "J8" && c.0 != "J8" {
                continue;
            }
            let ox = (a.3 + c.3) / 2.0 + 0.1 - (a.1 - c.1).abs();
            let oy = (a.4 + c.4) / 2.0 + 0.1 - (a.2 - c.2).abs();
            if ox > 0.0 && oy > 0.0 {
                out.push(format!("{} and {} overlap ({ox:.2} x {oy:.2} mm, {})", a.0, c.0, if a.5 { "bottom" } else { "top" }));
            }
        }
    }
    out
}

/// The router can drop two vias of one net on the same spot (two paths sharing a layer change);
/// the DRC then reports hole-to-hole errors. Keep one via per net within the hole-to-hole rule.
pub fn dedupe_vias(s: &mut Session) -> Result<usize> {
    let vias: Vec<(u64, u64, i64, i64, i64)> = s.project.board.vias.iter().map(|v| (v.id, v.net, v.at.x, v.at.y, v.drill)).collect();
    let mut gone: Vec<u64> = vec![];
    for i in 0..vias.len() {
        if gone.contains(&vias[i].0) {
            continue;
        }
        for j in i + 1..vias.len() {
            let (a, b) = (vias[i], vias[j]);
            if a.1 != b.1 || gone.contains(&b.0) {
                continue;
            }
            let d = (((a.2 - b.2) as f64).powi(2) + ((a.3 - b.3) as f64).powi(2)).sqrt() / 1e6;
            if d < 0.3 + 0.25 {
                gone.push(b.0);
            }
        }
    }
    // A via dropped inside a through-hole pad of its own net is redundant (the plated hole joins
    // the layers already) and breaks hole-to-hole.
    let th: Vec<(u64, f64, f64)> = s
        .project
        .board
        .footprints
        .iter()
        .flat_map(|f| f.pads.iter().filter(|q| q.drill.is_some()).map(move |q| (q.net.unwrap_or(0), f.pad_position(q))))
        .map(|(n, at)| (n, at.x as f64 / 1e6, at.y as f64 / 1e6))
        .collect();
    for v in &vias {
        if gone.contains(&v.0) {
            continue;
        }
        let (x, y) = (v.2 as f64 / 1e6, v.3 as f64 / 1e6);
        if th.iter().any(|(n, px, py)| *n == v.1 && ((px - x).powi(2) + (py - y).powi(2)).sqrt() < 1.2) {
            gone.push(v.0);
        }
    }
    for id in &gone {
        s.call("object.delete", &json!({"id": id}))?;
    }
    Ok(gone.len())
}

/// Where a board object is, for reading DRC findings.
pub fn describe(s: &Session, id: u64) -> String {
    let p = &s.project;
    let net = |n: u64| p.nets.iter().find(|x| x.id == n).map(|x| x.name.clone()).unwrap_or_default();
    if let Some(t) = p.board.tracks.iter().find(|t| t.id == id) {
        return format!("track {} {} ({:.2},{:.2})-({:.2},{:.2})", net(t.net), t.layer, t.start.x as f64 / 1e6, t.start.y as f64 / 1e6, t.end.x as f64 / 1e6, t.end.y as f64 / 1e6);
    }
    if let Some(v) = p.board.vias.iter().find(|v| v.id == id) {
        return format!("via {} ({:.2},{:.2})", net(v.net), v.at.x as f64 / 1e6, v.at.y as f64 / 1e6);
    }
    if let Some(f) = p.board.footprints.iter().find(|f| f.id == id || f.component == id) {
        let r = p.components.iter().find(|c| c.id == f.component).map(|c| c.reference.clone()).unwrap_or_default();
        return format!("footprint {r}");
    }
    if let Some(z) = p.board.zones.iter().find(|z| z.id == id) {
        return format!("zone {} {}", net(z.net), z.layer);
    }
    format!("object {id}")
}
