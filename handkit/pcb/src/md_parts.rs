//! SMD library parts of the HK-MD muscle driver (R5). Original ViaForm drawings from the public
//! package dimensions (JEDEC and vendor land patterns as published); each part records where the
//! numbers come from and what is not checked yet.

use crate::parts::{Et, PadSpec, PartType};

fn smd(n: impl ToString, x: f64, y: f64, w: f64, h: f64) -> PadSpec {
    PadSpec { number: n.to_string(), x, y, w, h, drill: None, shape: "rect" }
}

fn rsmd(n: impl ToString, x: f64, y: f64, w: f64, h: f64) -> PadSpec {
    PadSpec { number: n.to_string(), x, y, w, h, drill: None, shape: "roundrect" }
}

fn pins(list: &[(&str, &str, Et)]) -> Vec<(String, String, Et)> {
    list.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), *c)).collect()
}

#[allow(clippy::too_many_arguments)]
fn part(name: &'static str, description: &'static str, prefix: &'static str, pads: Vec<PadSpec>, pn: Vec<(String, String, Et)>, body: (f64, f64), height: f64, color: &'static str) -> PartType {
    PartType { name, description, prefix, pads, pins: pn, body_c: (0.0, 0.0), body, height, round: false, color }
}

/// RP2350A / RP2354A QFN-60 pin names, pin 1..60, 61 = exposed pad (GND). Cross-checked
/// against two third-party tables (tscircuit RP2350A import, Tom's Hardware pin list); the
/// official datasheet PDF is over the fetch limit and was not read.
pub const RP2350A_PINS: [&str; 61] = [
    "IOVDD", "GPIO0", "GPIO1", "GPIO2", "GPIO3", "DVDD", "GPIO4", "GPIO5", "GPIO6", "GPIO7", "IOVDD", "GPIO8", "GPIO9", "GPIO10", "GPIO11", "GPIO12", "GPIO13",
    "GPIO14", "GPIO15", "IOVDD", "XIN", "XOUT", "DVDD", "SWCLK", "SWDIO", "RUN", "GPIO16", "GPIO17", "GPIO18", "IOVDD", "GPIO19", "GPIO20", "GPIO21", "GPIO22",
    "GPIO23", "GPIO24", "GPIO25", "IOVDD", "DVDD", "GPIO26_ADC0", "GPIO27_ADC1", "GPIO28_ADC2", "GPIO29_ADC3", "ADC_AVDD", "IOVDD", "VREG_AVDD", "VREG_PGND",
    "VREG_LX", "VREG_VIN", "VREG_FB", "USB_DM", "USB_DP", "USB_OTP_VDD", "QSPI_IOVDD", "QSPI_SD3", "QSPI_SCLK", "QSPI_SD0", "QSPI_SD2", "QSPI_SD1", "QSPI_SS", "GND",
];

/// GPIO name -> QFN-60 pin number.
pub fn rp_pin(name: &str) -> &'static str {
    const NUM: [&str; 61] = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29",
        "30", "31", "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49", "50", "51", "52", "53", "54", "55", "56",
        "57", "58", "59", "60", "61",
    ];
    let i = RP2350A_PINS.iter().position(|p| *p == name || p.split('_').next() == Some(name)).unwrap_or_else(|| panic!("no RP pin {name}"));
    NUM[i]
}

/// QFN-60 7 x 7 mm, 0.4 mm pitch: pins 1-15 down the left side, 16-30 along the bottom, 31-45
/// up the right side, 46-60 along the top; land 0.2 x 0.8 mm centred 3.45 mm out. Exposed pad
/// drawn 3.2 mm square (RP2350 package drawing not read: check before ordering).
fn qfn60() -> PartType {
    let mut pads = vec![];
    for i in 0..15 {
        let o = -2.8 + 0.4 * i as f64;
        pads.push(smd(i + 1, -3.45, o, 0.8, 0.2));
        pads.push(smd(i + 16, o, 3.45, 0.2, 0.8));
        pads.push(smd(i + 31, 3.45, -o, 0.8, 0.2));
        pads.push(smd(i + 46, -o, -3.45, 0.2, 0.8));
    }
    pads.push(smd(61, 0.0, 0.0, 3.2, 3.2));
    pads.sort_by_key(|p| p.number.parse::<u32>().unwrap());
    let pn = RP2350A_PINS
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let et = match *n {
                "IOVDD" | "DVDD" | "ADC_AVDD" | "VREG_AVDD" | "VREG_VIN" | "USB_OTP_VDD" | "QSPI_IOVDD" | "GND" | "VREG_PGND" | "VREG_FB" => Et::PowerIn,
                "VREG_LX" => Et::PowerOut,
                "XIN" | "RUN" | "SWCLK" => Et::Input,
                "XOUT" => Et::Output,
                _ => Et::Bidir,
            };
            ((i + 1).to_string(), n.to_string(), et)
        })
        .collect();
    part("HK_QFN60_7X7_RP2354A", "Raspberry Pi RP2354A (RP2350 + 2 MB stacked flash), QFN-60 7 x 7 mm, 0.4 mm pitch", "U", pads, pn, (7.0, 7.0), 0.9, "#2a2a2a")
}

/// TSSOP-20 4.4 mm body, 0.65 mm pitch, land 0.4 x 1.5 mm at +-2.85 mm (JEDEC MO-153).
fn tssop20(name: &'static str, description: &'static str, names: &[(&str, Et)]) -> PartType {
    let mut pads = vec![];
    for i in 0..10 {
        let y = -2.925 + 0.65 * i as f64;
        pads.push(smd(i + 1, -2.85, y, 1.5, 0.4));
        pads.push(smd(20 - i, 2.85, y, 1.5, 0.4));
    }
    pads.sort_by_key(|p| p.number.parse::<u32>().unwrap());
    let pn = names.iter().enumerate().map(|(i, (n, e))| ((i + 1).to_string(), n.to_string(), *e)).collect();
    part(name, description, "U", pads, pn, (4.4, 6.5), 1.2, "#2a2a2a")
}

/// SOIC/SOP-8 3.9 mm body, 1.27 mm pitch, land 1.55 x 0.6 mm at +-2.7 mm.
fn sop8(name: &'static str, description: &'static str, names: &[(&str, Et)]) -> PartType {
    let mut pads = vec![];
    for i in 0..4 {
        let y = -1.905 + 1.27 * i as f64;
        pads.push(smd(i + 1, -2.7, y, 1.55, 0.6));
        pads.push(smd(8 - i, 2.7, y, 1.55, 0.6));
    }
    pads.sort_by_key(|p| p.number.parse::<u32>().unwrap());
    let pn = names.iter().enumerate().map(|(i, (n, e))| ((i + 1).to_string(), n.to_string(), *e)).collect();
    part(name, description, "U", pads, pn, (3.9, 4.9), 1.5, "#2a2a2a")
}

/// VSON-8 3 x 3 mm (TI DRB), 0.65 mm pitch, land 0.3 x 0.8 mm at +-1.45 mm, exposed pad 1.6 x 2.4.
fn vson8(name: &'static str, description: &'static str, names: &[(&str, Et)]) -> PartType {
    let mut pads = vec![];
    for i in 0..4 {
        let y = -0.975 + 0.65 * i as f64;
        pads.push(smd(i + 1, -1.45, y, 0.8, 0.3));
        pads.push(smd(8 - i, 1.45, y, 0.8, 0.3));
    }
    pads.push(smd(9, 0.0, 0.0, 1.5, 2.3));
    pads.sort_by_key(|p| p.number.parse::<u32>().unwrap());
    let mut pn: Vec<(String, String, Et)> = names.iter().enumerate().map(|(i, (n, e))| ((i + 1).to_string(), n.to_string(), *e)).collect();
    pn.push(("9".into(), "PAD".into(), Et::PowerIn));
    part(name, description, "U", pads, pn, (3.0, 3.0), 1.0, "#2a2a2a")
}

/// VSSOP-8 (TI DGK), 3 x 3 mm body, 0.65 mm pitch, land 1.45 x 0.45 mm at +-2.2 mm (generic
/// IPC-7351 nominal, not read from the TI land drawing).
fn vssop8(name: &'static str, description: &'static str, names: &[(&str, Et)]) -> PartType {
    let mut pads = vec![];
    for i in 0..4 {
        let y = -0.975 + 0.65 * i as f64;
        pads.push(smd(i + 1, -2.2, y, 1.45, 0.45));
        pads.push(smd(8 - i, 2.2, y, 1.45, 0.45));
    }
    pads.sort_by_key(|p| p.number.parse::<u32>().unwrap());
    let pn = names.iter().enumerate().map(|(i, (n, e))| ((i + 1).to_string(), n.to_string(), *e)).collect();
    part(name, description, "U", pads, pn, (3.0, 3.0), 1.1, "#2a2a2a")
}

/// SOT-23 (3 pins) and SOT-23-5 / SOT-23-6: 0.95 mm pitch, land 0.6 x 1.0 mm at +-1.1 mm.
fn sot23(name: &'static str, description: &'static str, prefix: &'static str, names: &[(&str, Et)]) -> PartType {
    let n = names.len();
    let pads = match n {
        3 => vec![smd(1, -0.95, 1.1, 0.6, 1.0), smd(2, 0.95, 1.1, 0.6, 1.0), smd(3, 0.0, -1.1, 0.6, 1.0)],
        5 => vec![smd(1, -0.95, 1.1, 0.6, 1.0), smd(2, 0.0, 1.1, 0.6, 1.0), smd(3, 0.95, 1.1, 0.6, 1.0), smd(4, 0.95, -1.1, 0.6, 1.0), smd(5, -0.95, -1.1, 0.6, 1.0)],
        _ => vec![
            smd(1, -0.95, 1.1, 0.6, 1.0),
            smd(2, 0.0, 1.1, 0.6, 1.0),
            smd(3, 0.95, 1.1, 0.6, 1.0),
            smd(4, 0.95, -1.1, 0.6, 1.0),
            smd(5, 0.0, -1.1, 0.6, 1.0),
            smd(6, -0.95, -1.1, 0.6, 1.0),
        ],
    };
    let pn = names.iter().enumerate().map(|(i, (nm, e))| ((i + 1).to_string(), nm.to_string(), *e)).collect();
    part(name, description, prefix, pads, pn, (2.9, 1.6), 1.1, "#2a2a2a")
}

/// PowerDI3333-8 / PDFN 3.3 x 3.3 N-MOSFET: pins 1-3 source, 4 gate on one side (0.65 pitch),
/// drain pad over pins 5-8 and the tab (one land, number D).
fn pdfn33(name: &'static str, description: &'static str) -> PartType {
    let mut pads = vec![];
    for i in 0..3 {
        pads.push(smd(format!("S{}", i + 1), -0.975 + 0.65 * i as f64, 1.4, 0.42, 0.75));
    }
    pads.push(smd("G", 0.975, 1.4, 0.42, 0.75));
    pads.push(smd("D", 0.0, -0.4, 2.5, 2.25));
    let pn = vec![
        ("S1".into(), "S".into(), Et::Passive),
        ("S2".into(), "S".into(), Et::Passive),
        ("S3".into(), "S".into(), Et::Passive),
        ("G".into(), "G".into(), Et::Input),
        ("D".into(), "D".into(), Et::Passive),
    ];
    part(name, description, "Q", pads, pn, (3.3, 3.3), 0.8, "#333333")
}

/// Two-terminal chip parts: 0402, 0603, 0805, 1206 (IPC nominal lands).
fn chip(name: &'static str, description: &'static str, prefix: &'static str, size: &str, color: &'static str) -> PartType {
    let (dx, w, h, body, height) = match size {
        "0402" => (0.48, 0.56, 0.62, (1.0, 0.5), 0.5),
        "0603" => (0.8, 0.8, 0.95, (1.6, 0.8), 0.8),
        "0805" => (0.95, 1.0, 1.3, (2.0, 1.25), 1.0),
        "1206" => (1.45, 1.1, 1.75, (3.2, 1.6), 1.6),
        _ => panic!("size {size}"),
    };
    let pads = vec![rsmd(1, -dx, 0.0, w, h), rsmd(2, dx, 0.0, w, h)];
    part(name, description, prefix, pads, pins(&[("1", "1", Et::Passive), ("2", "2", Et::Passive)]), body, height, color)
}

pub fn all() -> Vec<PartType> {
    use Et::*;
    let mut v = vec![qfn60()];
    v.push(tssop20(
        "HK_TSSOP20_DRV8300D",
        "TI DRV8300DPWR 3-phase 100 V gate driver, integrated bootstrap diodes, non-inverted, fixed dead time, TSSOP-20 (pinout read from the TI datasheet SLVSFG5D table 6-2)",
        &[
            ("INHA", Input), ("INHB", Input), ("INHC", Input), ("INLA", Input), ("INLB", Input), ("INLC", Input), ("GVDD", PowerIn), ("GND", PowerIn), ("GLC", Output), ("GLB", Output),
            ("GLA", Output), ("SHC", Passive), ("GHC", Output), ("BSTC", Passive), ("SHB", Passive), ("GHB", Output), ("BSTB", Passive), ("SHA", Passive), ("GHA", Output), ("BSTA", Passive),
        ],
    ));
    v.push(sop8(
        "HK_SOP8_MT6701",
        "MagnTek MT6701CT-STD 14-bit magnetic angle sensor, SOP-8 (pins from third-party tables: 1 VDD, 2 MODE, 3 OUT, 4 GND, 5 NC, 6 DO, 7 CLK, 8 CSN)",
        &[("VDD", PowerIn), ("MODE", Input), ("OUT", Output), ("GND", PowerIn), ("NC", Passive), ("DO", Output), ("CLK", Input), ("CSN", Input)],
    ));
    v.push(vson8(
        "HK_VSON8_THVD1450",
        "TI THVD1450DRBR RS-485 transceiver 3.3 V, 50 Mbit/s, VSON-8 3 x 3 (standard 485 pinout 1 R, 2 /RE, 3 DE, 4 D, 5 GND, 6 A, 7 B, 8 VCC)",
        &[("R", Output), ("RE_N", Input), ("DE", Input), ("D", Input), ("GND", PowerIn), ("A", Bidir), ("B", Bidir), ("VCC", PowerIn)],
    ));
    v.push(vssop8(
        "HK_VSSOP8_THVD1450",
        "TI THVD1450DGKR RS-485 transceiver 3.3 V, 50 Mbit/s, VSSOP-8 (1 R, 2 /RE, 3 DE, 4 D, 5 GND, 6 A, 7 B, 8 VCC); replaces the DRB part, out of stock at LCSC on 2026-11-27",
        &[("R", Output), ("RE_N", Input), ("DE", Input), ("D", Input), ("GND", PowerIn), ("A", Bidir), ("B", Bidir), ("VCC", PowerIn)],
    ));
    v.push(sot23("HK_SOT235_ME6211", "Microne ME6211C33M5G 3.3 V 500 mA LDO, SOT-23-5 (1 VIN, 2 GND, 3 EN, 4 NC, 5 VOUT)", "U", &[("VIN", PowerIn), ("GND", PowerIn), ("EN", Input), ("NC", Passive), ("VOUT", PowerOut)]));
    v.push(sot23(
        "HK_SOT236_INA181A1",
        "TI INA181A1IDBVR current sense amplifier gain 20, SOT-23-6 (1 OUT, 2 GND, 3 IN+, 4 IN-, 5 REF, 6 VS)",
        "U",
        &[("OUT", Output), ("GND", PowerIn), ("IN+", Input), ("IN-", Input), ("REF", Input), ("VS", PowerIn)],
    ));
    v.push(sot23("HK_SOT23_AO3401A", "AO3401A P-MOSFET -30 V, SOT-23 (1 G, 2 S, 3 D)", "Q", &[("G", Input), ("S", Passive), ("D", Passive)]));
    v.push(sot23("HK_SOT23_2N7002", "2N7002 N-MOSFET 60 V, SOT-23 (1 G, 2 S, 3 D)", "Q", &[("G", Input), ("S", Passive), ("D", Passive)]));
    v.push(pdfn33("HK_PDFN33_NMOS", "N-MOSFET 30 V 5 mOhm class, PowerDI3333-8 / PDFN 3.3 x 3.3 (1-3 S, 4 G, 5-8 + tab D)"));
    v.push(part(
        "HK_XTAL_3225",
        "12 MHz crystal, 3.2 x 2.5 mm 4-pad (1 XIN side, 2 GND, 3 XOUT side, 4 GND)",
        "Y",
        vec![smd(1, -1.1, 0.8, 1.4, 1.15), smd(2, 1.1, 0.8, 1.4, 1.15), smd(3, 1.1, -0.8, 1.4, 1.15), smd(4, -1.1, -0.8, 1.4, 1.15)],
        pins(&[("1", "X1", Passive), ("2", "GND", Passive), ("3", "X2", Passive), ("4", "GND", Passive)]),
        (3.2, 2.5),
        0.8,
        "#bbbbbb",
    ));
    v.push(part(
        "HK_IND_2016",
        "3.3 uH power inductor 2.0 x 1.6 mm (RP2350 core regulator, as on the Pico 2)",
        "L",
        vec![rsmd(1, -0.75, 0.0, 0.7, 1.6), rsmd(2, 0.75, 0.0, 0.7, 1.6)],
        pins(&[("1", "1", Passive), ("2", "2", Passive)]),
        (2.0, 1.6),
        1.0,
        "#444444",
    ));
    v.push(part(
        "HK_SMA_TVS",
        "SMAJ15A TVS 400 W, SMA (DO-214AC), 1 K cathode band, 2 A",
        "D",
        vec![smd(1, -2.0, 0.0, 1.5, 1.7), smd(2, 2.0, 0.0, 1.5, 1.7)],
        pins(&[("1", "K", Passive), ("2", "A", Passive)]),
        (4.3, 2.6),
        2.3,
        "#2a2a2a",
    ));
    for (n, d, p, s, c) in [
        ("HK_R0402", "resistor 0402", "R", "0402", "#222222"),
        ("HK_C0402", "capacitor 0402 X7R/X5R", "C", "0402", "#c8a77a"),
        ("HK_C0603", "capacitor 0603 X7R", "C", "0603", "#c8a77a"),
        ("HK_C0805", "capacitor 0805 X5R 25 V", "C", "0805", "#c8a77a"),
        ("HK_C1206", "capacitor 1206 X5R 25 V", "C", "1206", "#c8a77a"),
        ("HK_R1206_SHUNT", "current shunt 2 mOhm 1206 1 W", "R", "1206", "#222222"),
        ("HK_LED0603", "LED 0603 green (1 K, 2 A)", "D", "0603", "#2ecc71"),
    ] {
        v.push(chip(n, d, p, s, c));
    }
    // Solder pads: motor phases, 12 V power, bus rows, test points, termination jumper.
    v.push(part("HK_PAD_PWR", "12 V solder pad for an 18 AWG lead, 3.0 x 2.2 mm", "J", vec![smd(1, 0.0, 0.0, 3.0, 2.2)], pins(&[("1", "1", Passive)]), (3.0, 2.2), 0.1, "#d8b25a"));
    v.push(part("HK_PAD_PHASE", "motor phase solder pad for a 22 AWG lead, 2.4 x 2.0 mm", "J", vec![smd(1, 0.0, 0.0, 2.4, 2.0)], pins(&[("1", "1", Passive)]), (2.4, 2.0), 0.1, "#d8b25a"));
    v.push(part(
        "HK_PADS_BUS6",
        "bus solder row, 6 pads 0.8 x 1.6 mm at 1.27 mm (1 +5V, 2 GND, 3 A, 4 B, 5 RUN, 6 GND), 28 AWG ribbon",
        "J",
        (0..6).map(|i| smd(i + 1, -3.175 + 1.27 * i as f64, 0.0, 0.8, 1.6)).collect(),
        pins(&[("1", "5V", Passive), ("2", "GND", Passive), ("3", "A", Passive), ("4", "B", Passive), ("5", "RUN", Passive), ("6", "GND", Passive)]),
        (7.6, 1.6),
        0.1,
        "#d8b25a",
    ));
    // Board-to-board: 1 x 13 at 1.27 mm, through hole (0.6 mm drill, 0.95 mm pad), a male header
    // on HK-MD-P and a socket on HK-MD-L (about 3 mm between the discs). One row, so every pin
    // escapes toward the board centre.
    v.push(part(
        "HK_HDR_1X13_127",
        "board-to-board header 1 x 13, 1.27 mm pitch, through hole 0.6 mm",
        "J",
        (0..13)
            .map(|i| PadSpec { number: (i + 1).to_string(), x: -7.62 + 1.27 * i as f64, y: 0.0, w: 0.95, h: 0.95, drill: Some(0.6), shape: if i == 0 { "rect" } else { "circle" } })
            .collect(),
        (1..=13).map(|i| (i.to_string(), i.to_string(), Passive)).collect(),
        (16.2, 1.0),
        3.0,
        "#222222",
    ));
    // Encoder cable solder row (HK-MD-L to HK-ENC, 6-way 1.27 mm flat ribbon, about 1.2 m):
    // the clock sits between two grounds.
    v.push(part(
        "HK_PADS_ENC6",
        "encoder cable solder row, 6 pads 0.8 x 1.6 mm at 1.27 mm (1 3V3, 2 DO, 3 GND, 4 CLK, 5 GND, 6 CSN), 28 AWG 1.27 mm ribbon",
        "J",
        (0..6).map(|i| smd(i + 1, -3.175 + 1.27 * i as f64, 0.0, 0.8, 1.6)).collect(),
        pins(&[("1", "3V3", Passive), ("2", "DO", Passive), ("3", "GND", Passive), ("4", "CLK", Passive), ("5", "GND", Passive), ("6", "CSN", Passive)]),
        (7.6, 1.6),
        0.1,
        "#d8b25a",
    ));
    v.push(part("HK_TP1", "test point, 1.0 mm round SMD pad (pogo pin)", "TP", vec![PadSpec { number: "1".into(), x: 0.0, y: 0.0, w: 1.0, h: 1.0, drill: None, shape: "circle" }], pins(&[("1", "1", Passive)]), (1.0, 1.0), 0.0, "#d8b25a"));
    v.push(part(
        "HK_SJ2",
        "solder jumper, two 0.6 x 1.0 mm pads 0.3 mm apart, open by default",
        "JP",
        vec![smd(1, -0.45, 0.0, 0.6, 1.0), smd(2, 0.45, 0.0, 0.6, 1.0)],
        pins(&[("1", "1", Passive), ("2", "2", Passive)]),
        (1.5, 1.0),
        0.0,
        "#d8b25a",
    ));
    v
}

pub fn by_name(name: &str) -> PartType {
    all().into_iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no md part {name}"))
}
