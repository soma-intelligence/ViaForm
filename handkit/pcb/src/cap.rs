//! HK-CAP, option B of the R5 elbow cap: one 64 x 44 mm six-layer board carrying six complete
//! HK-MD channels (RP2354A + DRV8300 + six MOSFETs + two shunts, the same circuit and the same
//! RP2354A pin map as the HK-MD-L / HK-MD-P stack, so `hk_md` runs unchanged). Two boards
//! (CAP-A, CAP-B, one design ordered twice) give 12 channels, one per muscle unit
//! (12 since TAB was added on 2026-11-27), as option A's 12 stacks.
//!
//! Status (2026-11-27): routed, not the default. Tile and full board reach ERC 0, DRC 0 and 0
//! airwires on six layers; option A (HK-MD stacks) stays the elbow cap design. See
//! `docs/handkit/pcb/cap/README.md` and `cap/envelope.md`.
//!
//! Layout: six identical channel tiles, 21.33 x 21 mm, three per row; the lower row is the
//! upper one turned 180 degrees, so every tile has its motor edge (phase pads, MOSFETs) on a
//! long board edge and its bus edge on the 2 mm centre band (y = 21 to 23) that carries the
//! RS-485 pair, RUN and 5 V. Top (F.Cu): power stage, phase pads, shunts, amplifiers, the
//! 100 uF polymer bulk capacitor. Bottom (B.Cu): RP2354A, clock, LDO, transceiver, gate
//! driver. Copper count is `COPPER`:
//! with 4 layers In1.Cu is GND and In2.Cu is VM (keepouts reserve its routing window); with 6
//! layers (current) In1.Cu is GND, In4.Cu is split (VM under the power half, 3V3 under the
//! logic half), In2.Cu and In3.Cu route signals. Two plated M3 posts on the band ends carry
//! 12 V (P1) and GND (P2) between the two boards and take the supply pair's ring lugs.
//!
//! Routing: one tile is routed alone (its outline notched at the posts), then its copper is
//! copied to the six places (tile copper stays 0.3 mm inside the tile), and `route.auto` joins
//! the shared nets on the full board. Power copper (VM strip, phase, shunt nodes) is laid as
//! zones after routing, then GND pours on both outer layers.
//!
//! `cargo run --release -p handkit-pcb --bin handkit-cap` writes `docs/handkit/pcb/cap`.

use crate::md::{self, Placed};
use crate::md_parts;
use crate::parts::{Et, PadSpec, PartType};
use serde_json::{json, Value};
use viaform_pcb::{Result, Session};

/// Board size.
pub const BW: f64 = 64.0;
pub const BH: f64 = 44.0;
/// Tile size: three across, two rows, a 2 mm band between the rows.
pub const W: f64 = BW / 3.0;
pub const H: f64 = 21.0;
/// Band (bus) between the rows.
pub const BAND: (f64, f64) = (21.0, 23.0);
/// The 64 x 44 body starts at x = X0: two 6 x 8 mm ears on the short edges carry the posts.
pub const X0: f64 = 6.0;
pub const EAR: (f64, f64) = (6.0, 8.0);
/// Overall size with the ears.
pub const OW: f64 = BW + 2.0 * X0;
/// Plated M3 posts in the ears: P1 = VM, P2 = GND.
pub const POSTS: [(&str, &str, f64, f64); 2] = [("P1", "VM", 3.0, 22.0), ("P2", "GND", OW - 3.0, 22.0)];
pub const POST_DRILL: f64 = 3.2;
pub const POST_PAD: f64 = 5.4;
pub const TILES: usize = 6;

/// Nets shared by every tile (not suffixed).
pub const SHARED: [&str; 6] = ["GND", "VM", "5V", "BUS_A", "BUS_B", "RUN_BUS"];

fn smd(n: &str, x: f64, y: f64, w: f64, h: f64) -> PadSpec {
    PadSpec { number: n.to_string(), x, y, w, h, drill: None, shape: "rect" }
}

/// Parts this board adds to the HK-MD library.
pub fn extra_parts() -> Vec<PartType> {
    let p = |n: &str| (n.to_string(), n.to_string(), Et::Passive);
    vec![
        PartType {
            name: "HKC_PAD_PHASE_TH",
            description: "motor phase lead, plated hole 1.3 mm in a 2.4 mm pad, for an 18 AWG silicone lead soldered from either face",
            prefix: "J",
            pads: vec![PadSpec { number: "1".into(), x: 0.0, y: 0.0, w: 2.4, h: 2.4, drill: Some(1.3), shape: "circle" }],
            pins: vec![p("1")],
            body_c: (0.0, 0.0),
            body: (2.4, 2.4),
            height: 0.1,
            round: true,
            color: "#d8b25a",
        },
        PartType {
            name: "HKC_POST_M3",
            description: "plated M3 post hole, 3.2 mm drill, 5.4 mm pad: brass standoff between the boards and the supply ring lug",
            prefix: "P",
            pads: vec![PadSpec { number: "1".into(), x: 0.0, y: 0.0, w: POST_PAD, h: POST_PAD, drill: Some(POST_DRILL), shape: "circle" }],
            pins: vec![p("1")],
            body_c: (0.0, 0.0),
            body: (POST_PAD, POST_PAD),
            height: 0.1,
            round: true,
            color: "#d8b25a",
        },
        PartType {
            name: "HKC_PADS_ENC5_TH",
            description: "encoder cable solder row, 5 plated holes 0.6 mm in 1.0 mm pads at 1.27 mm (1 3V3, 2 DO, 3 GND, 4 CLK, 5 CSN), 28 AWG wires from the top face; the order follows the RP2354A pins so no line crosses another",
            prefix: "J",
            pads: (0..5).map(|i| PadSpec { number: (i + 1).to_string(), x: -2.54 + 1.27 * i as f64, y: 0.0, w: 1.0, h: 1.0, drill: Some(0.6), shape: "circle" }).collect(),
            pins: vec![(String::from("1"), String::from("3V3"), Et::Passive), (String::from("2"), String::from("DO"), Et::Passive), (String::from("3"), String::from("GND"), Et::Passive), (String::from("4"), String::from("CLK"), Et::Passive), (String::from("5"), String::from("CSN"), Et::Passive)],
            body_c: (0.0, 0.0),
            body: (6.3, 1.0),
            height: 0.1,
            round: false,
            color: "#d8b25a",
        },
        PartType {
            name: "HKC_CP_7343",
            description: "polymer tantalum capacitor EIA 7343-31 (D case), 100 uF 16 V, 1 = +, 2 = -; land 2.2 x 2.6 mm at +-3.0 mm (generic IPC nominal)",
            prefix: "C",
            pads: vec![smd("1", -3.0, 0.0, 2.2, 2.6), smd("2", 3.0, 0.0, 2.2, 2.6)],
            pins: vec![p("1"), p("2")],
            body_c: (0.0, 0.0),
            body: (7.3, 4.3),
            height: 3.1,
            round: false,
            color: "#e0b030",
        },
    ]
}

pub fn part_by_name(name: &str) -> PartType {
    extra_parts().into_iter().find(|t| t.name == name).unwrap_or_else(|| md_parts::by_name(name))
}

const R4: &str = "HK_R0402";
const C4: &str = "HK_C0402";
const C6: &str = "HK_C0603";
const FET: &str = "HK_PDFN33_NMOS";

/// Phase column x (FET stack centre) and phase pad x, in tile coordinates, named by firmware
/// phase. West to east A, B, C. The DRV8300 sits under the MOSFETs on the bottom, turned 270
/// degrees, so its channel C outputs face the west column: firmware phase A (PWM slice 2,
/// GPIO20/21, ADC0) drives DRV8300 channel C, phase C drives channel A. With that swap the
/// DRV8300 inputs (INLC INLB INLA INHC INHB INHA west to east) and the RP2354A outputs
/// (GPIO20 to 25 west to east) keep the same order within the high and the low group, which
/// is what lets the PWM fan route (`tile_preroute`).
pub const COLS: [(&str, f64, f64); 3] = [("A", 4.65, 1.55), ("B", 11.8, 8.7), ("C", 18.95, 15.85)];

fn col(ph: &str) -> (f64, f64) {
    let c = COLS.iter().find(|c| c.0 == ph).unwrap();
    (c.1, c.2)
}
const HS_Y: f64 = 3.0;
const LS_Y: f64 = 6.8;
const PAD_Y: f64 = 5.6;
const RS_Y: f64 = 9.6;
/// RP2354A centre (bottom), the MD-L cluster is kept relative to it.
pub const U1_AT: (f64, f64) = (11.0, 14.3);
/// MD-L had U1 at (15, 15): offset of the copied relative placement.
const MDL: (f64, f64) = (U1_AT.0 - 15.0, U1_AT.1 - 15.0);

fn tp(r: &'static str, part: &'static str, v: &'static str, l: &'static str, x: f64, y: f64, rot: f64, bottom: bool) -> Placed {
    Placed { reference: r, part, value: v, lcsc: l, x, y, rot, bottom, board: md::Board::Logic }
}

/// One channel tile, tile coordinates (y = 0 is the motor edge, y = 21 the bus band).
pub fn tile() -> Vec<Placed> {
    let (a, b, c) = (col("A"), col("B"), col("C"));
    let (a, b, c) = (("A", a.0, a.1), ("B", b.0, b.1), ("C", c.0, c.1));
    let m = |x: f64, y: f64| (x + MDL.0, y + MDL.1);
    let ph = "HK_PAD_PWR";
    let mut v = vec![
        // ---- top: MOSFETs, phase pads, shunts, amplifiers, bulk, sensing ----
        tp("Q1", FET, "DMN3008SFG-7", "C384563", a.1, HS_Y, 0.0, false),
        tp("Q2", FET, "DMN3008SFG-7", "C384563", a.1, LS_Y, 0.0, false),
        tp("Q3", FET, "DMN3008SFG-7", "C384563", b.1, HS_Y, 0.0, false),
        tp("Q4", FET, "DMN3008SFG-7", "C384563", b.1, LS_Y, 0.0, false),
        tp("Q5", FET, "DMN3008SFG-7", "C384563", c.1, HS_Y, 0.0, false),
        tp("Q6", FET, "DMN3008SFG-7", "C384563", c.1, LS_Y, 0.0, false),
        tp("J3", ph, "PHASE A", "", a.2, PAD_Y, 90.0, false),
        tp("J4", ph, "PHASE B", "", b.2, PAD_Y, 90.0, false),
        tp("J5", ph, "PHASE C", "", c.2, PAD_Y, 90.0, false),
        tp("RS1", "HK_R1206_SHUNT", "2mR 1W", "C5127773", a.1, RS_Y, 0.0, false),
        tp("RS2", "HK_R1206_SHUNT", "2mR 1W", "C5127773", b.1 - 1.1, RS_Y, 0.0, false),
        tp("U6", "HK_SOT236_INA181A1", "INA181A1IDBVR", "C2058943", a.1, 14.6, 180.0, false),
        tp("U7", "HK_SOT236_INA181A1", "INA181A1IDBVR", "C2058943", b.1, 14.6, 180.0, false),
        tp("C30", C4, "100nF", "C1525", 2.0, 14.6, 90.0, false),
        tp("C31", C4, "100nF", "C1525", 9.4, 14.6, 270.0, false),
        tp("R21", R4, "10k", "C25744", 13.8, 15.2, 270.0, false),
        tp("R22", R4, "10k", "C25744", 14.8, 15.2, 90.0, false),
        tp("C32", C4, "100nF", "C1525", 15.8, 15.2, 90.0, false),
        tp("C8", "HKC_CP_7343", "100uF 16V polymer", "", 18.8, 12.85, 90.0, false),
        tp("R5", R4, "100k", "C25741", 14.65, 16.95, 90.0, false),
        tp("R6", R4, "10k", "C25744", 13.8, 16.95, 270.0, false),
        tp("RT1", R4, "NTC 10k B3950", "C525371", 15.0, 9.4, 0.0, false),
        tp("R23", R4, "10k", "C25744", 15.0, 10.6, 0.0, false),
        tp("J9", "HKC_PADS_ENC5_TH", "ENC CABLE", "", 10.365, 19.9, 0.0, false),
        // ---- bottom: gate driver under the MOSFETs, then the logic ----
        tp("U2", "HK_TSSOP20_DRV8300D", "DRV8300DPWR", "C3036056", 9.625, 5.6, 270.0, true),
        tp("C5", C4, "100nF 50V", "C307331", 8.65, 1.1, 270.0, true),
        tp("C6", C4, "100nF 50V", "C307331", 10.6, 1.1, 270.0, true),
        tp("C7", C4, "100nF 50V", "C307331", 12.55, 1.1, 270.0, true),
        tp("C4", "HK_C0805", "10uF 25V", "C15850", 15.4, 7.0, 90.0, true),
        tp("C1", "HK_C0805", "10uF 25V", "C15850", 1.5, 2.5, 90.0, true),
        tp("C2", "HK_C0805", "10uF 25V", "C15850", 3.3, 2.5, 90.0, true),
        tp("D1", "HK_SMA_TVS", "SMAJ15A", "C113958", 18.2, 1.65, 0.0, true),
        tp("U4", "HK_VSSOP8_THVD1450", "THVD1450DGKR", "C2860896", 18.0, 19.35, 0.0, false),
        tp("C33", C4, "100nF", "C1525", 20.2, 17.4, 0.0, false),
        tp("C35", C4, "1uF", "C52923", 19.8, 15.6, 0.0, true),
        tp("U5", "HK_SOT235_ME6211", "ME6211C33M5G-N", "C82942", 19.5, 18.9, 0.0, true),
        tp("C34", C4, "1uF", "C52923", 17.6, 18.0, 90.0, true),
        tp("R26", R4, "10k", "C25744", 3.0, 9.8, 90.0, true),
        tp("R27", R4, "20k", "C25765", 3.0, 11.6, 90.0, true),
        tp("TP1", "HK_TP1", "SWCLK", "", 1.2, 13.2, 0.0, true),
        tp("TP2", "HK_TP1", "SWDIO", "", 1.2, 11.8, 0.0, true),
        tp("TP3", "HK_TP1", "RUN", "", 1.2, 10.4, 0.0, true),
        tp("TP4", "HK_TP1", "BOOT", "", 15.55, 15.9, 0.0, true),
        tp("TP5", "HK_TP1", "GND", "", 1.2, 16.0, 0.0, true),
    ];
    // RP2354A cluster, placed as on HK-MD-L (relative to the chip).
    let cl: [(&'static str, &'static str, &'static str, &'static str, f64, f64, f64); 14] = [
        ("U1", "HK_QFN60_7X7_RP2354A", "RP2354A", "C41378174", 15.0, 15.0, 270.0),
        ("Y1", "HK_XTAL_3225", "12MHz 10pF", "C50430", 8.2, 18.4, 90.0),
        ("C20", C4, "15pF", "C1548", 10.3, 18.4, 90.0),
        ("C21", C4, "15pF", "C1548", 6.0, 18.4, 90.0),
        ("R20", R4, "1k", "C11702", 8.6, 15.4, 0.0),
        ("L1", "HK_IND_2016", "3.3uH", "C42411119", 21.0, 13.3, 90.0),
        ("C26", C6, "4.7uF", "C19666", 21.2, 16.1, 90.0),
        ("C27", C6, "4.7uF", "C19666", 20.8, 10.6, 90.0),
        ("C22", C4, "100nF", "C1525", 19.6, 19.6, 180.0),
        ("C23", C4, "100nF", "C1525", 10.2, 21.0, 0.0),
        ("C24", C4, "100nF", "C1525", 22.7, 14.05, 180.0),
        ("C25", C4, "100nF", "C1525", 10.2, 11.4, 0.0),
        ("C28", C4, "100nF", "C1525", 19.6, 11.9, 90.0),
        ("C29", C4, "100nF", "C1525", 20.2, 18.2, 90.0),
    ];
    for (r, p, val, l, x, y, rot) in cl {
        let (x, y) = m(x, y);
        v.push(tp(r, p, val, l, x, y, rot, true));
    }
    v
}

/// Tile-local nets. Shared nets keep their names; every other net gets `_k` on the board.
pub fn tile_nets() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let rp = md_parts::rp_pin;
    let mut n: Vec<(&'static str, Vec<(&'static str, &'static str)>)> = vec![
        ("VM", vec![("Q1", "D"), ("Q3", "D"), ("Q5", "D"), ("C1", "1"), ("C2", "1"), ("C8", "1"), ("D1", "1"), ("R5", "1"), ("U2", "7"), ("C4", "1")]),
        ("PHA", vec![("J3", "1"), ("Q1", "S1"), ("Q1", "S2"), ("Q1", "S3"), ("Q2", "D"), ("U2", "12"), ("C5", "2")]),
        ("PHB", vec![("J4", "1"), ("Q3", "S1"), ("Q3", "S2"), ("Q3", "S3"), ("Q4", "D"), ("U2", "15"), ("C6", "2")]),
        ("PHC", vec![("J5", "1"), ("Q5", "S1"), ("Q5", "S2"), ("Q5", "S3"), ("Q6", "D"), ("U2", "18"), ("C7", "2")]),
        ("BSTA", vec![("U2", "14"), ("C5", "1")]),
        ("BSTB", vec![("U2", "17"), ("C6", "1")]),
        ("BSTC", vec![("U2", "20"), ("C7", "1")]),
        ("GHA", vec![("U2", "13"), ("Q1", "G")]),
        ("GLA", vec![("U2", "9"), ("Q2", "G")]),
        ("GHB", vec![("U2", "16"), ("Q3", "G")]),
        ("GLB", vec![("U2", "10"), ("Q4", "G")]),
        ("GHC", vec![("U2", "19"), ("Q5", "G")]),
        ("GLC", vec![("U2", "11"), ("Q6", "G")]),
        ("ISA_P", vec![("Q2", "S1"), ("Q2", "S2"), ("Q2", "S3"), ("RS1", "1"), ("U6", "3")]),
        ("ISB_P", vec![("Q4", "S1"), ("Q4", "S2"), ("Q4", "S3"), ("RS2", "1"), ("U7", "3")]),
        ("RUN_BUS", vec![("R26", "1")]),
        ("RUN_IO", vec![("R26", "2"), ("R27", "1"), ("U1", rp("GPIO10"))]),
        ("INHA", vec![("U1", rp("GPIO20")), ("U2", "3")]),
        ("INLA", vec![("U1", rp("GPIO21")), ("U2", "6")]),
        ("INHB", vec![("U1", rp("GPIO22")), ("U2", "2")]),
        ("INLB", vec![("U1", rp("GPIO23")), ("U2", "5")]),
        ("INHC", vec![("U1", rp("GPIO24")), ("U2", "1")]),
        ("INLC", vec![("U1", rp("GPIO25")), ("U2", "4")]),
        ("IA", vec![("U6", "1"), ("U1", rp("GPIO26"))]),
        ("IB", vec![("U7", "1"), ("U1", rp("GPIO27"))]),
        ("VREF", vec![("R21", "2"), ("R22", "1"), ("C32", "1"), ("U6", "5"), ("U7", "5")]),
        ("VSENSE", vec![("R5", "2"), ("R6", "1"), ("U1", rp("GPIO28"))]),
        ("TEMP", vec![("RT1", "1"), ("R23", "2"), ("U1", rp("GPIO29"))]),
        ("ENC_DO", vec![("J9", "2"), ("U1", rp("GPIO6"))]),
        ("ENC_CS", vec![("J9", "5"), ("U1", rp("GPIO4"))]),
        ("ENC_CLK", vec![("J9", "4"), ("U1", rp("GPIO5"))]),
        ("TXD", vec![("U4", "4"), ("U1", rp("GPIO0"))]),
        ("RXD", vec![("U4", "1"), ("U1", rp("GPIO1"))]),
        ("DE", vec![("U4", "3"), ("U1", rp("GPIO12"))]),
        ("BUS_A", vec![("U4", "6")]),
        ("BUS_B", vec![("U4", "7")]),
        ("XIN", vec![("U1", "21"), ("Y1", "1"), ("C20", "1")]),
        ("XOUT", vec![("U1", "22"), ("R20", "1")]),
        ("XO_Y", vec![("R20", "2"), ("Y1", "3"), ("C21", "1")]),
        ("VREG_LX", vec![("U1", "48"), ("L1", "1")]),
        ("DVDD", vec![("L1", "2"), ("U1", "50"), ("U1", "6"), ("U1", "23"), ("U1", "39"), ("C27", "1"), ("C24", "1"), ("C29", "1")]),
        ("SWCLK", vec![("U1", "24"), ("TP1", "1")]),
        ("SWDIO", vec![("U1", "25"), ("TP2", "1")]),
        ("RUN", vec![("U1", "26"), ("TP3", "1")]),
        ("BOOT", vec![("U1", "60"), ("TP4", "1")]),
        ("5V", vec![("U5", "1"), ("U5", "3"), ("C34", "1")]),
    ];
    let mut v3 = vec![("J9", "1"), ("U5", "5"), ("C35", "1"), ("U4", "8"), ("C33", "1"), ("U6", "6"), ("U7", "6"), ("C30", "1"), ("C31", "1"), ("R21", "1"), ("R23", "1"), ("C22", "1"), ("C23", "1"), ("C25", "1"), ("C26", "1"), ("C28", "1")];
    for p in ["1", "11", "20", "30", "38", "45", "44", "46", "49", "53", "54"] {
        v3.push(("U1", p));
    }
    n.push(("3V3", v3));
    let mut gnd = vec![
        ("RS1", "2"), ("RS2", "2"), ("Q6", "S1"), ("Q6", "S2"), ("Q6", "S3"), ("U2", "8"), ("C1", "2"), ("C2", "2"), ("C8", "2"), ("C4", "2"), ("D1", "2"), ("R6", "2"), ("RT1", "2"),
        ("U1", "47"), ("U1", "61"), ("J9", "3"), ("U4", "5"), ("U4", "2"), ("U5", "2"), ("U6", "2"), ("U6", "4"), ("U7", "2"), ("U7", "4"), ("R22", "2"), ("C32", "2"), ("R27", "2"),
        ("Y1", "2"), ("Y1", "4"), ("C20", "2"), ("C21", "2"), ("C22", "2"), ("C23", "2"), ("C24", "2"), ("C25", "2"), ("C26", "2"), ("C27", "2"), ("C28", "2"), ("C29", "2"), ("C30", "2"), ("C31", "2"), ("C33", "2"),
        ("C34", "2"), ("C35", "2"), ("TP5", "1"),
    ];
    gnd.sort();
    n.push(("GND", gnd));
    n
}

/// Pins left open: as HK-MD-L (unused GPIO, USB, QSPI to the stacked flash, LDO NC).
pub fn tile_no_connect() -> Vec<(&'static str, &'static str)> {
    let mut v = vec![("U5", "4")];
    for p in ["4", "5", "10", "27", "28", "29", "12", "13", "15", "17", "18", "19", "31", "51", "52", "55", "56", "57", "58", "59"] {
        v.push(("U1", p));
    }
    v
}

/// Tile index 0..6 to board placement: (x0, rotated). Tiles 0..2 upper row, 3..5 lower row
/// turned 180 degrees.
pub fn tile_origin(k: usize) -> (f64, bool) {
    ((k % 3) as f64 * W, k >= 3)
}

/// Tile coordinates to board coordinates.
pub fn to_board(k: usize, x: f64, y: f64) -> (f64, f64) {
    let (x0, rot) = tile_origin(k);
    if rot {
        (X0 + x0 + W - x, BH - y)
    } else {
        (X0 + x0 + x, y)
    }
}

/// `U1` in tile k (0-based) -> `U101` (tile 1) .. `U601`.
pub fn tile_ref(k: usize, r: &str) -> String {
    let split = r.find(|c: char| c.is_ascii_digit()).unwrap_or(r.len());
    let (pre, num) = r.split_at(split);
    let n: usize = num.parse().unwrap_or(0);
    format!("{pre}{}", (k + 1) * 100 + n)
}

pub fn tile_net(k: usize, n: &str) -> String {
    if SHARED.contains(&n) {
        n.to_string()
    } else {
        format!("{n}_{}", k + 1)
    }
}

/// A board-level part (band, posts).
pub struct BoardPart {
    pub reference: &'static str,
    pub part: &'static str,
    pub value: &'static str,
    pub lcsc: &'static str,
    pub x: f64,
    pub y: f64,
    pub rot: f64,
    pub bottom: bool,
}

pub fn board_parts() -> Vec<BoardPart> {
    let bp = |reference, part, value, lcsc, x, y, rot, bottom| BoardPart { reference, part, value, lcsc, x, y, rot, bottom };
    vec![
        bp("P1", "HKC_POST_M3", "VM POST", "", POSTS[0].2, POSTS[0].3, 0.0, false),
        bp("P2", "HKC_POST_M3", "GND POST", "", POSTS[1].2, POSTS[1].3, 0.0, false),
        bp("J1", "HK_PADS_BUS6", "BUS IN", "", X0 + W, 22.0, 0.0, true),
        bp("J2", "HK_PADS_BUS6", "BUS OUT", "", X0 + 2.0 * W, 22.0, 0.0, true),
        bp("R1", R4, "120R", "C25079", X0 + 32.0, 22.0, 0.0, true),
        bp("JP1", "HK_SJ2", "TERM", "", X0 + 34.4, 22.0, 0.0, true),
    ]
}

pub fn board_nets() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    vec![
        ("VM", vec![("P1", "1")]),
        ("GND", vec![("P2", "1"), ("J1", "2"), ("J1", "6"), ("J2", "2"), ("J2", "6")]),
        ("5V", vec![("J1", "1"), ("J2", "1")]),
        ("BUS_A", vec![("J1", "3"), ("J2", "3"), ("R1", "1")]),
        ("BUS_B", vec![("J1", "4"), ("J2", "4"), ("JP1", "2")]),
        ("TERM", vec![("R1", "2"), ("JP1", "1")]),
        ("RUN_BUS", vec![("J1", "5"), ("J2", "5")]),
    ]
}

/// Every placed part on the board: (reference, part, value, lcsc, x, y, rot, bottom, tile).
#[derive(Clone)]
pub struct Item {
    pub reference: String,
    pub part: &'static str,
    pub value: &'static str,
    pub lcsc: &'static str,
    pub x: f64,
    pub y: f64,
    pub rot: f64,
    pub bottom: bool,
    pub tile: Option<usize>,
}

pub fn items() -> Vec<Item> {
    let mut v = vec![];
    for k in 0..TILES {
        let (_, r180) = tile_origin(k);
        for p in tile() {
            let (x, y) = to_board(k, p.x, p.y);
            let rot = if r180 { (p.rot + 180.0) % 360.0 } else { p.rot };
            v.push(Item { reference: tile_ref(k, p.reference), part: p.part, value: p.value, lcsc: p.lcsc, x, y, rot, bottom: p.bottom, tile: Some(k) });
        }
    }
    for p in board_parts() {
        v.push(Item { reference: p.reference.to_string(), part: p.part, value: p.value, lcsc: p.lcsc, x: p.x, y: p.y, rot: p.rot, bottom: p.bottom, tile: None });
    }
    v
}

fn id_of(v: &Value) -> u64 {
    v["result"]["id"].as_u64().expect("created id")
}

fn poly(pts: &[(f64, f64)]) -> Value {
    Value::Array(pts.iter().map(|(x, y)| json!({"x": x, "y": y})).collect())
}

/// Copper layers. Four (SIG, GND, VM, SIG with an In2.Cu routing window) did not route the
/// channel tile: the RP2354A, the DRV8300 and the analog front end share 21 x 21 mm. Six
/// layers (SIG, GND, SIG, SIG, VM, SIG) give two whole inner signal layers and keep both
/// planes solid.
pub const COPPER: usize = 6;

/// Plane layers: GND, VM.
pub fn plane_layers() -> (&'static str, &'static str) {
    if COPPER == 6 { ("In1.Cu", "In4.Cu") } else { ("In1.Cu", "In2.Cu") }
}

/// Layers the router uses.
pub fn route_layers() -> Vec<&'static str> {
    if COPPER == 6 { vec!["F.Cu", "In2.Cu", "In3.Cu", "B.Cu"] } else { vec!["F.Cu", "In2.Cu", "B.Cu"] }
}

fn rules(s: &mut Session) -> Result<()> {
    // JLCPCB multilayer limits (1 oz outer): 0.09 mm track/space allowed, 0.127 used; 0.3 mm
    // via drill in a 0.6 mm pad (0.15 annular ring).
    s.call("rules.set", &json!({"clearance": 0.13, "track_width": 0.15, "min_track_width": 0.127, "via_diameter": 0.6, "via_drill": 0.3, "edge_clearance": 0.3, "route_grid": 0.05, "min_annular_ring": 0.13, "min_drill": 0.3, "hole_to_hole": 0.25, "antipad": 0.25}))?;
    s.call("board.stackup.set", &json!({"layers": COPPER, "thickness": 1.6, "outer_oz": 1, "inner_oz": 1, "finish": "ENIG"}))?;
    Ok(())
}

fn library(s: &mut Session) -> Result<()> {
    for p in md_parts::all().into_iter().chain(extra_parts()) {
        s.call("library.symbol.upsert", &json!({"definition": p.symbol_json(), "notice": "Original ViaForm HandKit part"}))?;
        s.call("library.footprint.upsert", &json!({"definition": p.footprint_json()}))?;
    }
    s.call("library.symbol.upsert", &json!({"definition": {"name": "HK_PWR_FLAG", "reference": "#FLG", "power": true, "pins": [{"number": "1", "name": "pwr", "position": {"x": 0, "y": -2.54}, "electrical_type": "power_out"}]}, "notice": "power source flag"}))?;
    Ok(())
}

/// Places parts, makes nets, flags and no-connects. `parts`: (ref, part, value, x, y, rot,
/// bottom); `nets`: (name, members by ref).
#[allow(clippy::type_complexity)]
fn populate(s: &mut Session, parts: &[(String, &'static str, &'static str, f64, f64, f64, bool)], nets: &[(String, Vec<(String, String)>)], flags: &[&str], nc: &[(String, String)]) -> Result<()> {
    let mut ids: Vec<(String, u64)> = vec![];
    for (i, (r, part, value, ..)) in parts.iter().enumerate() {
        let at = json!({"x": (i % 20) as f64 * 25.4, "y": (i / 20) as f64 * 25.4});
        let id = id_of(&s.call("component.place_custom", &json!({"name": part, "position": at, "reference": r, "value": value}))?);
        s.call("footprint.assign_custom", &json!({"id": id, "name": part}))?;
        ids.push((r.clone(), id));
    }
    let mut all: Vec<(String, Vec<(String, String)>)> = nets.to_vec();
    for (i, net) in flags.iter().enumerate() {
        let r = format!("#FLG{}", i + 1);
        let id = id_of(&s.call("component.place_custom", &json!({"name": "HK_PWR_FLAG", "position": {"x": 600.0 + 10.0 * i as f64, "y": 0}, "reference": r, "value": net}))?);
        ids.push((r.clone(), id));
        all.iter_mut().find(|e| e.0 == *net).unwrap_or_else(|| panic!("flag net {net}")).1.push((r, "1".into()));
    }
    let cid = |r: &str| ids.iter().find(|x| x.0 == r).unwrap_or_else(|| panic!("no component {r}")).1;
    for (name, members) in all {
        if members.is_empty() {
            continue;
        }
        let id = match s.project.nets.iter().find(|n| n.name == name) {
            Some(n) => n.id,
            None => id_of(&s.call("net.create", &json!({"name": name}))?),
        };
        let pins: Vec<Value> = members.iter().map(|(r, pin)| json!({"component": cid(r), "pin": pin})).collect();
        s.call("net.connect", &json!({"net": id, "pins": pins}))?;
    }
    for (r, pin) in nc {
        s.call("component.no_connect", &json!({"component": cid(r), "pin": pin}))?;
    }
    s.call("board.sync", &json!({}))?;
    for (r, _, _, x, y, rot, bottom) in parts {
        let c = cid(r);
        let f = s.project.board.footprints.iter().find(|f| f.component == c).unwrap().id;
        s.call("footprint.move", &json!({"id": f, "position": {"x": x, "y": y}}))?;
        if *bottom {
            s.call("footprint.flip", &json!({"id": f}))?;
        }
        if *rot != 0.0 {
            s.call("footprint.rotate", &json!({"id": f, "degrees": rot}))?;
        }
    }
    Ok(())
}

/// Tile outline (the tile session's board).
pub fn tile_outline() -> Vec<(f64, f64)> {
    vec![(0.0, 0.0), (W, 0.0), (W, H), (0.0, H)]
}

/// Board outline: the 64 x 44 body and the two post ears.
pub fn board_outline() -> Vec<(f64, f64)> {
    let (ew, eh) = EAR;
    let (y0, y1) = (22.0 - eh / 2.0, 22.0 + eh / 2.0);
    let (a, b) = (X0, X0 + BW);
    vec![(a, 0.0), (b, 0.0), (b, y0), (b + ew, y0), (b + ew, y1), (b, y1), (b, BH), (a, BH), (a, y1), (a - ew, y1), (a - ew, y0), (a, y0)]
}

/// Fixed vias of a tile (tile coordinates): VM stitching along the motor edge into the In2
/// plane, GND stitching at the phase C low side and the shunt returns into In1.
pub fn tile_vias() -> Vec<(&'static str, f64, f64)> {
    let mut v = vec![];
    for x in [4.6, 5.6, 6.6] {
        v.push(("VM", x, 0.85));
    }
    v
}

/// Power zones of a tile on F.Cu (tile coordinates), laid after routing.
pub fn tile_zones() -> Vec<(&'static str, Vec<(f64, f64)>)> {
    let r = |x0: f64, y0: f64, x1: f64, y1: f64| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let mut z = vec![("VM", r(0.4, 0.35, W - 0.4, 3.8))];
    for (ph, x, px) in COLS {
        z.push((match ph { "A" => "PHA", "B" => "PHB", _ => "PHC" }, r(px - 1.3, 4.0, x + 0.6, 7.6)));
    }
    let (a, b, c) = (col("A").0, col("B").0, col("C").0);
    z.push(("ISA_P", r(a - 1.5, 7.7, a + 0.55, 9.75)));
    z.push(("ISB_P", r(b - 3.2, 7.7, b + 0.55, 9.75)));
    z.push(("GND", r(c - 1.5, 7.7, c + 0.55, 9.8)));
    z
}

fn zone(s: &mut Session, net: &str, layer: &str, pts: &[(f64, f64)], gap: f64, spoke: f64) -> Result<()> {
    let n = md::net_id(s, net);
    s.call("zone.add", &json!({"net": n, "layer": layer, "points": poly(pts), "clearance": 0.2, "thermal_gap": gap, "spoke_width": spoke, "min_width": 0.2}))?;
    Ok(())
}

/// Hand copper before the autorouter (tile session, tile references): the DVDD ring inside
/// the RP2354A pad ring, the clock, IOVDD pin 20 and the encoder vias, as on HK-MD-L.
fn tile_preroute(s: &mut Session) -> Result<()> {
    let (cx, cy) = U1_AT;
    let t = |s: &mut Session, net: &str, layer: &str, pts: &[(f64, f64)]| -> Result<()> {
        let n = md::net_id(s, net);
        for w in pts.windows(2) {
            s.call("track.add", &json!({"net": n, "layer": layer, "width": 0.15, "start": {"x": w[0].0, "y": w[0].1}, "end": {"x": w[1].0, "y": w[1].1}}))?;
        }
        Ok(())
    };
    let inner = |s: &Session, pin: &str| -> (f64, f64) {
        let (x, y) = md::pad_at(s, "U1", pin);
        let (dx, dy) = (cx - x, cy - y);
        if dx.abs() > dy.abs() { (x + 0.4 * dx.signum(), y) } else { (x, y + 0.4 * dy.signum()) }
    };
    // DVDD ring inside the pad ring, open on the north side where the PWM high-side vias and
    // the ADC pins go in. Pins 50 (east), 23 (west) and 6 (south) join it; the autorouter
    // brings pin 39 (north) in.
    let (lo_x, hi_x, lo_y, hi_y) = (cx - 2.6, cx + 2.6, cy - 2.6, cy + 2.6);
    let (p50, p23, p6) = (inner(s, "50"), inner(s, "23"), inner(s, "6"));
    for (a, b) in [
        ((hi_x, lo_y + 0.8), (hi_x, hi_y)),
        ((hi_x, p50.1), p50),
        ((lo_x, lo_y + 0.76), (lo_x, hi_y)),
        ((lo_x, p23.1), p23),
        ((lo_x, hi_y), (hi_x, hi_y)),
        ((p6.0, hi_y), p6),
    ] {
        t(s, "DVDD", "B.Cu", &[a, b])?;
    }
    // PWM fan. High sides: from each RP2354A pin inward to a via inside the pad ring, across
    // In2.Cu at 45 degrees to a via column in the gap between the phase B low-side MOSFET and
    // the phase C pad, then on B.Cu into the DRV8300 pin from its inner side. Low sides: three
    // stacked B.Cu lanes in the gap between the two packages.
    let via = |s: &mut Session, net: &str, at: (f64, f64)| -> Result<()> {
        let n = md::net_id(s, net);
        s.call("via.add", &json!({"net": n, "at": {"x": at.0, "y": at.1}}))?;
        Ok(())
    };
    let vy = md::pad_at(s, "U1", "32").1 + 1.1;
    let col_x = 14.1;
    for (k, (net, upin, dpin)) in [("INHA", "32", "3"), ("INHB", "34", "2"), ("INHC", "36", "1")].into_iter().enumerate() {
        let u = md::pad_at(s, "U1", upin);
        let d = md::pad_at(s, "U2", dpin);
        let a = (u.0, vy);
        let b = (col_x, 4.6 + k as f64);
        via(s, net, a)?;
        via(s, net, b)?;
        t(s, net, "B.Cu", &[u, a])?;
        let turn = b.1 + (col_x - u.0);
        t(s, net, "In2.Cu", &[a, (u.0, turn), b])?;
        t(s, net, "B.Cu", &[b, (d.0, b.1 + 0.4), d])?;
    }
    for (k, (net, upin, dpin)) in [("INLA", "33", "6"), ("INLB", "35", "5"), ("INLC", "37", "4")].into_iter().enumerate() {
        let u = md::pad_at(s, "U1", upin);
        let d = md::pad_at(s, "U2", dpin);
        let lane = d.1 + 0.97 + 0.28 * k as f64;
        t(s, net, "B.Cu", &[u, (u.0, lane), (d.0, lane), d])?;
    }
    // North-row pins east of the PWM group. DVDD pin 39 runs in and west under the high-side
    // vias to the open end of the ring. IA, VSENSE and TEMP go in to vias (they leave on
    // In2.Cu or the top); IB goes up to a via clear of the DRV8300's east end; IOVDD pin 38
    // runs a lane under the DRV8300 to pins 44 and 45 (3V3).
    let p39 = md::pad_at(s, "U1", "39");
    let yd = lo_y + 0.76;
    t(s, "DVDD", "B.Cu", &[p39, (p39.0, yd), (lo_x, yd)])?;
    for (net, pin, dx) in [("IA", "40", 0.2), ("VSENSE", "42", 0.2), ("TEMP", "43", 0.6)] {
        let u = md::pad_at(s, "U1", pin);
        let v = (u.0 + dx, vy);
        via(s, net, v)?;
        t(s, net, "B.Cu", &[u, (u.0, u.1 + 0.45), v])?;
    }
    let p41 = md::pad_at(s, "U1", "41");
    let p44 = md::pad_at(s, "U1", "44");
    let vib = (p44.0 - 0.16, p41.1 - 0.85);
    via(s, "IB", vib)?;
    t(s, "IB", "B.Cu", &[p41, (p41.0, vib.1), vib])?;
    let p38 = md::pad_at(s, "U1", "38");
    let p45 = md::pad_at(s, "U1", "45");
    let lane = md::pad_at(s, "U2", "1").1 + 0.97;
    t(s, "3V3", "B.Cu", &[p38, (p38.0, lane), (p45.0, lane), p45])?;
    t(s, "3V3", "B.Cu", &[p44, p45])?;
    // Encoder: J9 is a plated row in pin order (DO, GND, CLK, CSN west to east, as GPIO6, 5,
    // 4 on the QFN's south row), so the three lines run on B.Cu without crossing.
    let pin = |s: &Session, p: &str| md::pad_at(s, "U1", p);
    let (p9, p8, p7) = (pin(s, "9"), pin(s, "8"), pin(s, "7"));
    let (j2, j4, j5) = (md::pad_at(s, "J9", "2"), md::pad_at(s, "J9", "4"), md::pad_at(s, "J9", "5"));
    t(s, "ENC_DO", "B.Cu", &[p9, (p9.0, 18.5), j2])?;
    t(s, "ENC_CLK", "B.Cu", &[p8, (p8.0, 18.55), (j4.0, 19.185), j4])?;
    t(s, "ENC_CS", "B.Cu", &[p7, (p7.0, 18.5), (12.3, 19.4), j5])?;
    // Clock and IOVDD pin 20 (offsets from HK-MD-L).
    let o = |x: f64, y: f64| (x + MDL.0, y + MDL.1);
    let p20 = md::pad_at(s, "U1", "20");
    let v20 = o(10.75, 16.25);
    t(s, "3V3", "B.Cu", &[p20, v20])?;
    let n3 = md::net_id(s, "3V3");
    s.call("via.add", &json!({"net": n3, "at": {"x": v20.0, "y": v20.1}}))?;
    let p21 = md::pad_at(s, "U1", "21");
    let y1 = md::pad_at(s, "Y1", "1");
    let c20 = md::pad_at(s, "C20", "1");
    let (a, b) = (o(11.0, 15.7), o(10.2, 15.7));
    t(s, "XIN", "B.Cu", &[p21, a, b, (b.0, y1.1), y1])?;
    t(s, "XIN", "B.Cu", &[(b.0, y1.1), c20])?;
    let p22 = md::pad_at(s, "U1", "22");
    let r20 = md::pad_at(s, "R20", "1");
    t(s, "XOUT", "B.Cu", &[p22, r20])?;
    // SWD and RUN to the west test pads: three nested B.Cu lanes, the lowest pin to the lowest
    // pad, so they never cross.
    for (net, upin, tpr, turn) in [("RUN", "26", "TP3", 2.45), ("SWDIO", "25", "TP2", 2.05), ("SWCLK", "24", "TP1", 1.65)] {
        let u = pin(s, upin);
        let tpp = md::pad_at(s, tpr, "1");
        if turn > 1.7 {
            t(s, net, "B.Cu", &[u, (turn, u.1), (turn, tpp.1), tpp])?;
        } else {
            t(s, net, "B.Cu", &[u, (turn, u.1), tpp])?;
        }
    }
    // RS-485 lines to U4 (top). RXD and TXD drop to vias just south of the QFN and cross on
    // F.Cu; DE (GPIO12, west column) crosses under the QFN on In2.Cu.
    let (p3, p2, p16) = (pin(s, "3"), pin(s, "2"), pin(s, "16"));
    let (u41, u43, u44) = (md::pad_at(s, "U4", "1"), md::pad_at(s, "U4", "3"), md::pad_at(s, "U4", "4"));
    let rx = (13.0, 18.65);
    via(s, "RXD", rx)?;
    t(s, "RXD", "B.Cu", &[p3, rx])?;
    t(s, "RXD", "F.Cu", &[rx, (13.45, 18.2), (15.0, 18.2), u41])?;
    let tx = (13.8, 18.8);
    via(s, "TXD", tx)?;
    t(s, "TXD", "B.Cu", &[p2, (p2.0, 18.3), tx])?;
    t(s, "TXD", "F.Cu", &[tx, (13.8, 19.8), (14.3, u44.1), u44])?;
    let de = (14.5, 19.6);
    let dw = (7.35, 17.65);
    via(s, "DE", de)?;
    via(s, "DE", dw)?;
    t(s, "DE", "F.Cu", &[de, (15.0, u43.1), u43])?;
    t(s, "DE", "In2.Cu", &[de, (de.0, 17.4), (7.6, 17.4), dw])?;
    t(s, "DE", "B.Cu", &[p16, dw])?;
    // VSENSE: R6 / R5 pair on top, north between U7 and R21 to the pin 42 via.
    let (r61, r52, r51) = (md::pad_at(s, "R6", "1"), md::pad_at(s, "R5", "2"), md::pad_at(s, "R5", "1"));
    t(s, "VSENSE", "F.Cu", &[r61, r52, (16.35, r52.1), (16.35, 13.45), (14.0, 13.45), (13.3, 12.75), (12.8, 12.75), (12.8, vy)])?;
    // VREF: U6 and U7 joined south of the amplifiers, then up the gap east of U7 to R21.
    let (u65, u75, r212) = (md::pad_at(s, "U6", "5"), md::pad_at(s, "U7", "5"), md::pad_at(s, "R21", "2"));
    t(s, "VREF", "F.Cu", &[u65, (u65.0, 16.6), (u75.0, 16.6), u75])?;
    t(s, "VREF", "F.Cu", &[(u75.0, 16.6), (13.27, 16.6), (13.27, r212.1), r212])?;
    t(s, "VREF", "F.Cu", &[r212, md::pad_at(s, "R22", "1"), md::pad_at(s, "C32", "1")])?;
    let (u76, r211) = (md::pad_at(s, "U7", "6"), md::pad_at(s, "R21", "1"));
    t(s, "3V3", "F.Cu", &[u76, (u76.0, u76.1 - 0.45), (13.2, r211.1), r211])?;
    // West between U7's pad rows to C31 (the rest of 3V3).
    let c311 = md::pad_at(s, "C31", "1");
    t(s, "3V3", "F.Cu", &[(13.2, r211.1), (12.95, 14.85), (10.2, 14.85), (9.8, c311.1), c311])?;
    // On to U6, C30 and, west of the VREF line, down to the encoder cable's 3V3 pad.
    let (u66, c301, j91) = (md::pad_at(s, "U6", "6"), md::pad_at(s, "C30", "1"), md::pad_at(s, "J9", "1"));
    t(s, "3V3", "F.Cu", &[c311, (8.7, c311.1), (6.3, 14.6), (u66.0, 15.2), u66])?;
    t(s, "3V3", "F.Cu", &[(u66.0, 15.2), (5.2, 14.6), (3.1, 14.6), (2.6, c301.1), c301])?;
    t(s, "3V3", "F.Cu", &[(2.6, c301.1), (2.6, 18.7), (3.2, 19.3), (7.0, 19.3), j91])?;
    t(s, "3V3", "F.Cu", &[u76, (u76.0, 14.85)])?;
    // Shunt sense lines (Kelvin from the shunt pad to the amplifier input).
    let (rs11, u63) = (md::pad_at(s, "RS1", "1"), md::pad_at(s, "U6", "3"));
    t(s, "ISA_P", "F.Cu", &[rs11, (rs11.0, 12.6), (u63.0, 13.1), u63])?;
    let (rs21, u73) = (md::pad_at(s, "RS2", "1"), md::pad_at(s, "U7", "3"));
    t(s, "ISB_P", "F.Cu", &[rs21, (rs21.0, 10.55), (10.0, 11.3), (11.1, 11.3), (11.1, 11.95), (u73.0, 12.4), u73])?;
    // Amplifier and decoupling grounds straight down to the QFN exposed pad.
    for (at, pads) in [((11.8, 14.2), vec![("U7", "2")]), ((10.12, 15.45), vec![("C31", "2"), ("U7", "4")])] {
        via(s, "GND", at)?;
        for (r, p) in pads {
            t(s, "GND", "F.Cu", &[md::pad_at(s, r, p), at])?;
        }
    }
    // R5's VM end to the bulk capacitor's VM pad.
    let c81 = md::pad_at(s, "C8", "1");
    t(s, "VM", "F.Cu", &[r51, (15.3, r51.1), (c81.0 - 0.8, c81.1 + 1.0)])?;
    // BOOT to its test pad beside the east column.
    let (p60, tp4) = (pin(s, "60"), md::pad_at(s, "TP4", "1"));
    t(s, "BOOT", "B.Cu", &[p60, (15.0, p60.1), tp4])?;
    // GND fan-outs the router could not place: R22 / C32, C30 and TP5.
    let g = (15.7, 14.0);
    via(s, "GND", g)?;
    t(s, "GND", "F.Cu", &[md::pad_at(s, "R22", "2"), g, md::pad_at(s, "C32", "2")])?;
    let g = (1.2, 14.55);
    via(s, "GND", g)?;
    t(s, "GND", "F.Cu", &[md::pad_at(s, "C30", "2"), g])?;
    let tp5 = md::pad_at(s, "TP5", "1");
    let g = (tp5.0, tp5.1 + 0.95);
    via(s, "GND", g)?;
    t(s, "GND", "B.Cu", &[tp5, g])?;
    // Crystal: R20 to C21 west of Y1.
    t(s, "XO_Y", "B.Cu", &[md::pad_at(s, "R20", "2"), (2.4, 15.3), (2.4, 16.85), md::pad_at(s, "C21", "1")])?;
    // DVDD from L1 down the east side to C29, then on In3.Cu to C24.
    // DVDD from L1 down the east side to C29; C24 sits east of L1 on the same node.
    let (l12, c291, c241, c242) = (md::pad_at(s, "L1", "2"), md::pad_at(s, "C29", "1"), md::pad_at(s, "C24", "1"), md::pad_at(s, "C24", "2"));
    t(s, "DVDD", "B.Cu", &[l12, (16.45, l12.1 + 0.55), (16.45, c291.1 - 0.17)])?;
    t(s, "DVDD", "B.Cu", &[l12, c241])?;
    let g = (c242.0 + 0.72, c242.1);
    via(s, "GND", g)?;
    t(s, "GND", "B.Cu", &[c242, g])?;
    // U4, C22 and C29 grounds to one via inside the U4 outline; C22's 3V3 west to pin 1.
    let g = (17.25, 19.3);
    via(s, "GND", g)?;
    t(s, "GND", "F.Cu", &[md::pad_at(s, "U4", "2"), g])?;
    let (c221, c222, c292) = (md::pad_at(s, "C22", "1"), md::pad_at(s, "C22", "2"), md::pad_at(s, "C29", "2"));
    t(s, "GND", "B.Cu", &[c292, c222, (16.75, c222.1), g])?;
    t(s, "3V3", "B.Cu", &[c221, (14.2, 18.2), pin(s, "1")])?;
    // 3V3: encoder cable pad 1 to its decoupling capacitor.
    t(s, "3V3", "B.Cu", &[md::pad_at(s, "J9", "1"), md::pad_at(s, "C23", "1")])?;
    // ... and from QFN pin 11 to that pad, which joins the amplifier side of 3V3 to the rest.
    let (p49, p53) = (pin(s, "49"), pin(s, "53"));
    t(s, "3V3", "B.Cu", &[p53, (15.1, p53.1), (15.1, p49.1), p49])?;
    let p11 = pin(s, "11");
    t(s, "3V3", "B.Cu", &[p11, (p11.0, 18.4), md::pad_at(s, "J9", "1")])?;
    // GHC: U2 pin 19 north between C6 and C7 to a via at the motor edge, across on In3.Cu,
    // up beside the phase C high-side gate.
    let (u219, q5g) = (md::pad_at(s, "U2", "19"), md::pad_at(s, "Q5", "G"));
    let v1 = (11.75, 0.95);
    let v2 = (20.6, 4.45);
    via(s, "GHC", v1)?;
    via(s, "GHC", v2)?;
    t(s, "GHC", "B.Cu", &[u219, (u219.0, 1.5), v1])?;
    t(s, "GHC", "In3.Cu", &[v1, (16.0, v1.1), (19.5, v2.1), v2])?;
    t(s, "GHC", "F.Cu", &[q5g, v2])?;
    // Regulator switch node: pin 48 straight east under C28 to L1 (short, wide).
    let p48 = md::pad_at(s, "U1", "48");
    let l1 = md::pad_at(s, "L1", "1");
    let n = md::net_id(s, "VREG_LX");
    for (a, b) in [(p48, (l1.0 - 0.45, p48.1)), ((l1.0 - 0.45, p48.1), l1)] {
        s.call("track.add", &json!({"net": n, "layer": "B.Cu", "width": 0.25, "start": {"x": a.0, "y": a.1}, "end": {"x": b.0, "y": b.1}}))?;
    }
    Ok(())
}

/// Planes: GND on In1, VM on In2 (wide spokes for the posts).
/// In2.Cu routing window per tile (tile coordinates): the VM plane leaves it open so the gate
/// driver to RP2354A fan and the long low-side gate track get a third routing layer.
pub const WIN: (f64, f64, f64, f64) = (6.5, 4.0, W, 18.6);

/// VM plane pieces of one tile (tile coordinates), around the window.
pub fn tile_vm_rects() -> Vec<Vec<(f64, f64)>> {
    let (x0, y0, x1, y1) = WIN;
    let r = |a: f64, b: f64, c: f64, d: f64| vec![(a, b), (c, b), (c, d), (a, d)];
    let _ = x1;
    vec![r(0.0, 0.0, W, y0), r(0.0, y0, x0, y1), r(0.0, y1, W, H)]
}

/// VM plane pieces of the whole board: per row a strip on the motor edge, the gaps between
/// the windows, and one middle piece over the band and both ears.
pub fn board_vm_polys() -> Vec<Vec<(f64, f64)>> {
    let (wx0, wy0, wx1, wy1) = WIN;
    let r = |a: f64, b: f64, c: f64, d: f64| vec![(a, b), (c, b), (c, d), (a, d)];
    let mut v = vec![r(X0, 0.0, X0 + BW, wy0), r(X0, BH - wy0, X0 + BW, BH)];
    // Upper row gaps (y wy0..wy1) and lower row gaps (y BH-wy1..BH-wy0).
    let mut up = vec![X0];
    let mut lo = vec![X0];
    for t in 0..3 {
        let x = X0 + t as f64 * W;
        up.extend([x + wx0, x + wx1]);
        lo.extend([x + W - wx1, x + W - wx0]);
    }
    up.push(X0 + BW);
    lo.push(X0 + BW);
    for i in (0..up.len()).step_by(2) {
        if up[i + 1] - up[i] > 1.0 {
            v.push(r(up[i], wy0, up[i + 1], wy1));
        }
        if lo[i + 1] - lo[i] > 1.0 {
            v.push(r(lo[i], BH - wy1, lo[i + 1], BH - wy0));
        }
    }
    let e0 = (BAND.0 + BAND.1) / 2.0 - EAR.1 / 2.0;
    let e1 = e0 + EAR.1;
    v.push(vec![(X0, wy1), (X0 + BW, wy1), (X0 + BW, e0), (OW, e0), (OW, e1), (X0 + BW, e1), (X0 + BW, BH - wy1), (X0, BH - wy1), (X0, e1), (0.0, e1), (0.0, e0), (X0, e0)]);
    v
}

/// Six layers: In4.Cu of a tile (tile coordinates) is split. VM under the power stage
/// (y < `Y_SPLIT`) and down a 1 mm strip on the tile's west edge to the band; the tile's own
/// 3V3 under the logic. The 3V3 plane takes the RP2354A's eleven supply pins, the decoupling
/// and the sensors by vias, which frees the U1 corner for signals.
pub const Y_SPLIT: f64 = 10.0;
/// VM strip width on the tile's west edge and the gap between the two In4 nets.
pub const VM_STRIP: f64 = 1.0;
pub const IN4_GAP: f64 = 0.4;

pub fn tile_in4() -> Vec<(&'static str, Vec<(f64, f64)>)> {
    let g = IN4_GAP;
    vec![
        ("VM", vec![(0.0, 0.0), (W, 0.0), (W, Y_SPLIT), (VM_STRIP, Y_SPLIT), (VM_STRIP, H), (0.0, H)]),
        ("3V3", vec![(VM_STRIP + g, Y_SPLIT + g), (W, Y_SPLIT + g), (W, H - g), (VM_STRIP + g, H - g)]),
    ]
}

/// In4.Cu of the whole board: every tile's split, plus VM over the band and both ears.
pub fn board_in4() -> Vec<(String, Vec<(f64, f64)>)> {
    let mut v = vec![];
    for k in 0..TILES {
        for (net, pts) in tile_in4() {
            v.push((tile_net(k, net), pts.iter().map(|(x, y)| to_board(k, *x, *y)).collect()));
        }
    }
    let e0 = (BAND.0 + BAND.1) / 2.0 - EAR.1 / 2.0;
    let e1 = e0 + EAR.1;
    v.push(("VM".to_string(), vec![(0.0, e0), (X0, e0), (X0, BAND.0), (X0 + BW, BAND.0), (X0 + BW, e0), (OW, e0), (OW, e1), (X0 + BW, e1), (X0 + BW, BAND.1), (X0, BAND.1), (X0, e1), (0.0, e1)]));
    v
}

fn planes(s: &mut Session, vm: &[Vec<(f64, f64)>], in4: &[(String, Vec<(f64, f64)>)]) -> Result<()> {
    let gnd = md::net_id(s, "GND");
    let vmn = md::net_id(s, "VM");
    let (lg, lv) = plane_layers();
    s.call("plane.add", &json!({"net": gnd, "layer": lg, "thermal_gap": 0.3, "spoke_width": 1.2}))?;
    if COPPER == 6 {
        for (net, pts) in in4 {
            let n = md::net_id(s, net);
            s.call("plane.add", &json!({"net": n, "layer": lv, "points": poly(pts), "thermal_gap": 0.3, "spoke_width": 0.8}))?;
        }
        return Ok(());
    }
    for p in vm {
        s.call("plane.add", &json!({"net": vmn, "layer": lv, "points": poly(p), "thermal_gap": 0.3, "spoke_width": 1.2}))?;
    }
    Ok(())
}

pub struct TileCopper {
    pub tracks: Vec<(String, String, f64, (f64, f64), (f64, f64))>,
    pub vias: Vec<(String, (f64, f64))>,
    pub report: Value,
    pub seconds: f64,
}

/// The tile session before the autorouter: parts, nets, planes, fixed vias, hand copper.
pub fn tile_session() -> Result<Session> {
    let mut s = Session::new();
    s.call("project.rename", &json!({"name": "HandKit HK-CAP channel tile"}))?;
    rules(&mut s)?;
    library(&mut s)?;
    let parts: Vec<_> = tile().iter().map(|p| (p.reference.to_string(), p.part, p.value, p.x, p.y, p.rot, p.bottom)).collect();
    let nets: Vec<(String, Vec<(String, String)>)> = tile_nets().into_iter().map(|(n, m)| (n.to_string(), m.into_iter().map(|(r, p)| (r.to_string(), p.to_string())).collect())).collect();
    let nc: Vec<(String, String)> = tile_no_connect().into_iter().map(|(r, p)| (r.to_string(), p.to_string())).collect();
    populate(&mut s, &parts, &nets, &["VM", "GND", "5V", "BUS_A", "BUS_B", "RUN_BUS", "DVDD"], &nc)?;
    s.call("board.outline.set", &json!({"points": poly(&tile_outline())}))?;
    let in4: Vec<(String, Vec<(f64, f64)>)> = tile_in4().into_iter().map(|(n, p)| (n.to_string(), p)).collect();
    planes(&mut s, &tile_vm_rects(), &in4)?;
    for (net, x, y) in tile_vias() {
        let n = md::net_id(&s, net);
        s.call("via.add", &json!({"net": n, "at": {"x": x, "y": y}}))?;
    }
    tile_preroute(&mut s)?;
    // In2.Cu carries signals only inside the window; the rest stays solid VM plane.
    if COPPER == 4 {
        for r in tile_vm_rects() {
            s.call("keepout.add", &json!({"points": poly(&r), "layers": ["In2.Cu"], "tracks": true, "vias": false}))?;
        }
    }
    Ok(s)
}

/// Routes one tile alone and returns its copper in tile coordinates.
pub fn route_tile() -> Result<(Session, TileCopper)> {
    let mut s = tile_session()?;
    let t0 = std::time::Instant::now();
    let mut r = s.call("route.auto", &json!({"width": 0.15, "layers": route_layers()}))?;
    // Further passes route what is left around the copper already laid.
    for _ in 0..3 {
        if r["result"]["failed"].as_array().map_or(true, |a| a.is_empty()) {
            break;
        }
        md::dedupe_vias(&mut s)?;
        let first = r["result"].clone();
        let again = s.call("route.auto", &json!({"width": 0.15, "layers": route_layers()}))?;
        eprintln!("pass: {}", again["result"]);
        r = json!({"result": {"connections": first["connections"], "routed": first["routed"].as_u64().unwrap_or(0) + again["result"]["routed"].as_u64().unwrap_or(0), "failed": again["result"]["failed"], "ripups": first["ripups"].as_u64().unwrap_or(0) + again["result"]["ripups"].as_u64().unwrap_or(0), "vias": first["vias"].as_u64().unwrap_or(0) + again["result"]["vias"].as_u64().unwrap_or(0)}});
    }
    let seconds = t0.elapsed().as_secs_f64();
    md::dedupe_vias(&mut s)?;
    let name = |s: &Session, n: u64| s.project.nets.iter().find(|x| x.id == n).map(|x| x.name.clone()).unwrap_or_default();
    let mm = |v: i64| v as f64 / 1e6;
    let tracks = s.project.board.tracks.iter().map(|t| (name(&s, t.net), t.layer.clone(), mm(t.width), (mm(t.start.x), mm(t.start.y)), (mm(t.end.x), mm(t.end.y)))).collect();
    let vias = s.project.board.vias.iter().map(|v| (name(&s, v.net), (mm(v.at.x), mm(v.at.y)))).collect();
    Ok((s, TileCopper { tracks, vias, report: r["result"].clone(), seconds }))
}

pub struct Built {
    pub session: Session,
    pub tile_report: Value,
    pub tile_seconds: f64,
    pub route_report: Value,
    pub route_seconds: f64,
}

/// The full board: six tiles with the tile copper copied, shared nets routed, power zones and
/// pours.
pub fn build() -> Result<Built> {
    let (_, tc) = route_tile()?;
    let mut s = Session::new();
    s.call("project.rename", &json!({"name": "HandKit HK-CAP elbow cap driver (option B)"}))?;
    rules(&mut s)?;
    library(&mut s)?;
    let it = items();
    let parts: Vec<_> = it.iter().map(|p| (p.reference.clone(), p.part, p.value, p.x, p.y, p.rot, p.bottom)).collect();
    let mut nets: Vec<(String, Vec<(String, String)>)> = vec![];
    let add = |nets: &mut Vec<(String, Vec<(String, String)>)>, name: String, r: String, p: String| match nets.iter_mut().find(|e| e.0 == name) {
        Some(e) => e.1.push((r, p)),
        None => nets.push((name, vec![(r, p)])),
    };
    for k in 0..TILES {
        for (n, m) in tile_nets() {
            for (r, p) in m {
                add(&mut nets, tile_net(k, n), tile_ref(k, r), p.to_string());
            }
        }
    }
    for (n, m) in board_nets() {
        for (r, p) in m {
            add(&mut nets, n.to_string(), r.to_string(), p.to_string());
        }
    }
    let mut nc = vec![];
    for k in 0..TILES {
        for (r, p) in tile_no_connect() {
            nc.push((tile_ref(k, r), p.to_string()));
        }
    }
    // Each tile's DVDD comes from its RP2354A's own core regulator (not modelled as a source).
    let dvdd: Vec<String> = (0..TILES).map(|k| tile_net(k, "DVDD")).collect();
    let mut flags: Vec<&str> = vec!["VM", "GND", "5V"];
    flags.extend(dvdd.iter().map(|x| x.as_str()));
    populate(&mut s, &parts, &nets, &flags, &nc)?;
    let outline = board_outline();
    s.call("board.outline.set", &json!({"points": poly(&outline)}))?;
    planes(&mut s, &board_vm_polys(), &board_in4())?;
    // Copy the tile copper to the six places.
    for k in 0..TILES {
        for (net, layer, w, a, b) in &tc.tracks {
            let n = md::net_id(&s, &tile_net(k, net));
            let (a, b) = (to_board(k, a.0, a.1), to_board(k, b.0, b.1));
            s.call("track.add", &json!({"net": n, "layer": layer, "width": w, "start": {"x": a.0, "y": a.1}, "end": {"x": b.0, "y": b.1}}))?;
        }
        for (net, at) in &tc.vias {
            let n = md::net_id(&s, &tile_net(k, net));
            let at = to_board(k, at.0, at.1);
            s.call("via.add", &json!({"net": n, "at": {"x": at.0, "y": at.1}}))?;
        }
    }
    let t0 = std::time::Instant::now();
    let r = s.call("route.auto", &json!({"width": 0.15, "layers": route_layers()}))?;
    let route_seconds = t0.elapsed().as_secs_f64();
    md::dedupe_vias(&mut s)?;
    // Power zones per tile, then the GND pours on both outer layers.
    for k in 0..TILES {
        for (net, pts) in tile_zones() {
            let b: Vec<(f64, f64)> = pts.iter().map(|(x, y)| to_board(k, *x, *y)).collect();
            zone(&mut s, &tile_net(k, net), "F.Cu", &b, 0.15, 1.0)?;
        }
    }
    for layer in ["F.Cu", "B.Cu"] {
        zone(&mut s, "GND", layer, &outline, 0.25, 0.3)?;
    }
    Ok(Built { session: s, tile_report: tc.report, tile_seconds: tc.seconds, route_report: r["result"].clone(), route_seconds })
}

/// Body boxes (courtyard: body and pads) in board coordinates: (ref, cx, cy, w, h, bottom).
pub fn bodies_of(list: &[(String, &'static str, f64, f64, f64, bool)]) -> Vec<(String, f64, f64, f64, f64, bool)> {
    list.iter()
        .map(|(r, part, x, y, rot, bottom)| {
            let pt = part_by_name(part);
            let mut x0 = pt.body_c.0 - pt.body.0 / 2.0;
            let mut x1 = pt.body_c.0 + pt.body.0 / 2.0;
            let mut y0 = pt.body_c.1 - pt.body.1 / 2.0;
            let mut y1 = pt.body_c.1 + pt.body.1 / 2.0;
            for q in &pt.pads {
                x0 = x0.min(q.x - q.w / 2.0);
                x1 = x1.max(q.x + q.w / 2.0);
                y0 = y0.min(q.y - q.h / 2.0);
                y1 = y1.max(q.y + q.h / 2.0);
            }
            let (w, h) = (x1 - x0, y1 - y0);
            let (mut cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            if *bottom {
                cx = -cx;
            }
            let quarter = (rot / 90.0).round() as i64 % 2 != 0;
            let a = rot.to_radians();
            let (c, sn) = (a.cos().round(), a.sin().round());
            let ox = cx * c + cy * sn;
            let oy = -cx * sn + cy * c;
            let (w, h) = if quarter { (h, w) } else { (w, h) };
            (r.clone(), x + ox, y + oy, w, h, *bottom)
        })
        .collect()
}

pub fn bodies() -> Vec<(String, f64, f64, f64, f64, bool)> {
    let l: Vec<_> = items().iter().map(|p| (p.reference.clone(), p.part, p.x, p.y, p.rot, p.bottom)).collect();
    bodies_of(&l)
}

fn tile_bodies() -> Vec<(String, f64, f64, f64, f64, bool)> {
    let l: Vec<_> = tile().iter().map(|p| (p.reference.to_string(), p.part, p.x, p.y, p.rot, p.bottom)).collect();
    bodies_of(&l)
}

/// Courtyard overlaps (0.1 mm margin, same side; through-hole parts on both), parts closer
/// than 0.3 mm to the tile outline (and its notches), board parts against tile parts.
pub fn placement_problems() -> Vec<String> {
    let mut out = vec![];
    let parts: Vec<(String, &'static str)> = items().into_iter().map(|i| (i.reference, i.part)).collect();
    let th = |r: &str| parts.iter().find(|p| p.0 == r).is_some_and(|p| part_by_name(p.1).pads.iter().any(|q| q.drill.is_some()));
    let tb = tile_bodies();
    for a in &tb {
        let (x0, y0, x1, y1) = (a.1 - a.3 / 2.0, a.2 - a.4 / 2.0, a.1 + a.3 / 2.0, a.2 + a.4 / 2.0);
        if x0 < 0.3 || y0 < 0.3 || x1 > W - 0.3 || y1 > H - 0.1 {
            out.push(format!("tile {} ({x0:.2},{y0:.2})-({x1:.2},{y1:.2}) outside the tile", a.0));
        }
    }
    let bs = bodies();
    for i in 0..bs.len() {
        let a = &bs[i];
        for c in bs.iter().skip(i + 1) {
            let both = th(&a.0) || th(&c.0);
            if a.5 != c.5 && !both {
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

/// SVG render of one copper layer of a w x h mm area (bottom layer drawn as seen from the top),
/// with part bodies and references when `bodies` is given.
pub fn svg(p: &viaform_pcb::model::Project, w: f64, h: f64, layer: &str, title: &str, bodies: &[(String, f64, f64, f64, f64, bool)]) -> String {
    use std::fmt::Write as _;
    use viaform_pcb::model::PadShape;
    let mm = |v: i64| v as f64 / 1e6;
    let sc = 30.0;
    let m = 1.0;
    let (pw, ph) = ((w + 2.0 * m) * sc, (h + 2.0 * m) * sc);
    let bottom = layer == "B.Cu";
    let mut o = String::new();
    let _ = writeln!(o, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{pw:.0}" height="{:.0}" viewBox="0 0 {pw:.0} {:.0}">"#, ph + 36.0, ph + 36.0);
    let _ = writeln!(o, r##"<rect width="100%" height="100%" fill="#f4f4f2"/><text x="10" y="{:.0}" font-family="Helvetica" font-size="18" fill="#333">{title}</text>"##, ph + 26.0);
    let _ = writeln!(o, r#"<g transform="translate({:.1},{:.1}) scale({sc})">"#, m * sc, m * sc);
    let mut d = String::new();
    for (i, q) in p.board.outline.iter().enumerate() {
        let _ = write!(d, "{}{:.3},{:.3} ", if i == 0 { "M" } else { "L" }, mm(q.x), mm(q.y));
    }
    let _ = writeln!(o, r##"<path d="{d}Z" fill="#1d5a32"/>"##);
    let cu = if bottom { "#3d7fd6" } else { "#d65a3d" };
    for z in p.board.zones.iter().filter(|z| z.layer == layer) {
        for sh in &z.filled {
            let mut d = String::new();
            for r in sh {
                for (i, q) in r.iter().enumerate() {
                    let _ = write!(d, "{}{:.3},{:.3} ", if i == 0 { "M" } else { "L" }, mm(q.x), mm(q.y));
                }
                d.push_str("Z ");
            }
            let _ = writeln!(o, r#"<path d="{d}" fill="{cu}" fill-opacity="0.5" fill-rule="evenodd"/>"#);
        }
    }
    for t in p.board.tracks.iter().filter(|t| t.layer == layer) {
        let _ = writeln!(o, r#"<line x1="{:.3}" y1="{:.3}" x2="{:.3}" y2="{:.3}" stroke="{cu}" stroke-width="{:.3}" stroke-linecap="round"/>"#, mm(t.start.x), mm(t.start.y), mm(t.end.x), mm(t.end.y), mm(t.width));
    }
    for f in &p.board.footprints {
        for q in &f.pads {
            if !f.pad_layers(q).contains(&layer) {
                continue;
            }
            let at = f.pad_position(q);
            let (x, y) = (mm(at.x), mm(at.y));
            let rot = viaform_pcb::geom::to_deg(f.pad_rotation(q));
            let (qw, qh) = (mm(q.size.x), mm(q.size.y));
            if q.shape == PadShape::Circle {
                let _ = writeln!(o, r##"<circle cx="{x:.3}" cy="{y:.3}" r="{:.3}" fill="#d8b25a"/>"##, qw / 2.0);
            } else {
                let _ = writeln!(o, r##"<rect x="{:.3}" y="{:.3}" width="{qw:.3}" height="{qh:.3}" fill="#d8b25a" transform="rotate({:.1} {x:.3} {y:.3})"/>"##, x - qw / 2.0, y - qh / 2.0, -rot);
            }
        }
    }
    for v in &p.board.vias {
        let _ = writeln!(o, r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#d8b25a"/><circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#111"/>"##, mm(v.at.x), mm(v.at.y), mm(v.diameter) / 2.0, mm(v.at.x), mm(v.at.y), mm(v.drill) / 2.0);
    }
    for (r, cx, cy, bw, bh, b) in bodies {
        if *b != bottom {
            continue;
        }
        let _ = writeln!(o, r##"<rect x="{:.3}" y="{:.3}" width="{bw:.3}" height="{bh:.3}" fill="none" stroke="#fff" stroke-width="0.04"/>"##, cx - bw / 2.0, cy - bh / 2.0);
        let fs = if bw.min(*bh) < 1.2 { 0.3 } else { 0.5 };
        let _ = writeln!(o, r##"<text x="{cx:.3}" y="{cy:.3}" font-family="Helvetica" font-size="{fs}" text-anchor="middle" dominant-baseline="middle" fill="#fff" stroke="#000" stroke-width="0.02">{r}</text>"##);
    }
    o.push_str("</g>\n</svg>\n");
    o
}

pub fn tile_bodies_pub() -> Vec<(String, f64, f64, f64, f64, bool)> {
    tile_bodies()
}

/// Outputs (filled in below).
/// Writes the fabrication set, the checks and the renders of the routed board into `out`:
/// Gerbers and drills with Protel names (inner layers G1 to G4), JLCPCB BOM and CPL, KiCad and
/// ViaForm files, netlist, `checks.json` and SVG / PNG renders of both outer layers.
pub fn export(s: &mut Session, tile: &Value, ts: f64, route: &Value, rs: f64, out: &std::path::Path) -> Value {
    use std::fmt::Write as _;
    use viaform_pcb::fab;
    let wr = |path: &std::path::Path, body: &[u8]| {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).expect("create dir");
        }
        std::fs::write(path, body).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    };
    let base = "HandKit_CAP";
    let n = "handkit-cap";
    let checks = s.call("check.all", &json!({})).unwrap()["result"].clone();
    wr(&out.join(format!("{n}.kicad_pcb")), viaform_pcb::kicad::export_pcb(&s.project).as_bytes());
    wr(&out.join(format!("{n}.vfpcb")), viaform_pcb::to_vfpcb(&s.project).as_bytes());
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    let ext = [("F_Cu", "GTL"), ("In1_Cu", "G1"), ("In2_Cu", "G2"), ("In3_Cu", "G3"), ("In4_Cu", "G4"), ("B_Cu", "GBL"), ("F_Mask", "GTS"), ("B_Mask", "GBS"), ("F_Paste", "GTP"), ("B_Paste", "GBP"), ("F_SilkS", "GTO"), ("B_SilkS", "GBO"), ("Edge_Cuts", "GKO")];
    for (name, body) in fab::gerbers(&s.project) {
        let e = ext.iter().find(|(k, _)| name.ends_with(&format!("-{k}.gbr"))).map(|x| x.1).unwrap_or("gbr");
        files.push((format!("{base}.{e}"), body.into_bytes()));
    }
    for (name, body) in fab::drills(&s.project) {
        let kind = if name.ends_with("-NPTH.drl") { "NPTH" } else { "PTH" };
        files.push((format!("{base}-{kind}.drl"), body.into_bytes()));
    }
    files.sort();
    for (name, body) in &files {
        wr(&out.join("gerbers").join(name), body);
    }
    wr(&out.join(format!("{n}-gerbers.zip")), &crate::zipw::zip(&files));
    let gerber_report: Vec<Value> = files.iter().map(|(f, b)| json!({"file": f, "check": crate::gcheck::check(f, &String::from_utf8_lossy(b))})).collect();
    // JLCPCB BOM and CPL (board frame, y up).
    let it = items();
    let mut groups: Vec<(&str, &str, &str, Vec<String>)> = vec![];
    for p in it.iter().filter(|p| !p.lcsc.is_empty()) {
        match groups.iter_mut().find(|g| g.0 == p.value && g.2 == p.lcsc) {
            Some(g) => g.3.push(p.reference.clone()),
            None => groups.push((p.value, p.part, p.lcsc, vec![p.reference.clone()])),
        }
    }
    let mut bom = String::from("Comment,Designator,Footprint,LCSC Part #\n");
    for (v, f, l, r) in &groups {
        let _ = writeln!(bom, "\"{v}\",\"{}\",{f},{l}", r.join(","));
    }
    wr(&out.join(format!("{n}-bom-jlcpcb.csv")), bom.as_bytes());
    let mut cpl = String::from("Designator,Mid X,Mid Y,Layer,Rotation\n");
    for p in it.iter().filter(|p| !p.lcsc.is_empty()) {
        let c = s.project.components.iter().find(|c| c.reference == p.reference).unwrap();
        let f = s.project.board.footprints.iter().find(|f| f.component == c.id).unwrap();
        let side = if f.side == viaform_pcb::model::Side::Front { "Top" } else { "Bottom" };
        let _ = writeln!(cpl, "{},{:.3}mm,{:.3}mm,{side},{:.0}", p.reference, f.position.x as f64 / 1e6, -(f.position.y as f64) / 1e6, viaform_pcb::geom::to_deg(f.rotation));
    }
    wr(&out.join(format!("{n}-cpl-jlcpcb.csv")), cpl.as_bytes());
    wr(&out.join(format!("{n}-bom.csv")), fab::bom_csv(&s.project).as_bytes());
    let nl = s.call("netlist.get", &json!({})).unwrap();
    let mut csv = String::from("net,members\n");
    for x in nl["result"]["nets"].as_array().unwrap() {
        let mut m: Vec<String> = x["pins"].as_array().unwrap().iter().map(|p| format!("{}.{}", p["reference"].as_str().unwrap(), p["pin"].as_str().unwrap())).collect();
        m.sort_by_key(|x| fab::ref_key(x));
        let _ = writeln!(csv, "{},{}", x["name"].as_str().unwrap(), m.join(" "));
    }
    wr(&out.join("netlist.csv"), csv.as_bytes());
    let r = out.join("render");
    let b = bodies();
    for (layer, f, t) in [("F.Cu", "top", "HK-CAP top (F.Cu): power stage, phase pads, encoder pads"), ("B.Cu", "bottom", "HK-CAP bottom (B.Cu), seen through the board from the top")] {
        let p = r.join(format!("{f}.svg"));
        wr(&p, svg(&s.project, OW, BH, layer, t, &b).as_bytes());
        let ok = std::process::Command::new("qlmanage").args(["-t", "-s", "1600", "-o"]).arg(&r).arg(&p).output().map(|o| o.status.success()).unwrap_or(false);
        if ok {
            let _ = std::fs::rename(r.join(format!("{f}.svg.png")), r.join(format!("{f}.png")));
        }
    }
    let pads: usize = s.project.board.footprints.iter().map(|f| f.pads.len()).sum();
    let len: f64 = s.project.board.tracks.iter().map(|t| t.start.dist(t.end) / 1e6).sum();
    let summary = json!({
        "date": "2026-11-27",
        "board": format!("HK-CAP {OW} x {BH} mm (64 x 44 mm body plus two 6 x 8 mm post ears), {COPPER} layers, 1.6 mm, 1 oz"),
        "tile_route": tile, "tile_route_seconds": (ts * 10.0).round() / 10.0,
        "board_route": route, "board_route_seconds": (rs * 10.0).round() / 10.0,
        "erc": checks["erc"], "drc": checks["drc"], "airwires_left": checks["airwires"].as_array().map(|a| a.len()).unwrap_or(0),
        "placement_problems": placement_problems(),
        "stats": {"components": it.len(), "assembled_parts": it.iter().filter(|p| !p.lcsc.is_empty()).count(), "nets": s.project.nets.len(), "pads": pads,
                  "tracks": s.project.board.tracks.len(), "track_length_mm": (len * 10.0).round() / 10.0, "vias": s.project.board.vias.len(), "zones": s.project.board.zones.len()},
        "gerbers": gerber_report,
    });
    wr(&out.join("checks.json"), (serde_json::to_string_pretty(&summary).unwrap() + "\n").as_bytes());
    summary
}
