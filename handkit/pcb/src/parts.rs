//! HandKit library parts: one footprint and one symbol per part type, drawn here (original
//! ViaForm drawings, from the public datasheet dimensions of each package), plus the body box
//! used by the renders, the 3D export and the courtyard check.

use serde_json::{json, Value};

/// Electrical type of a symbol pin, as the engine names it.
#[derive(Clone, Copy)]
pub enum Et {
    Passive,
    Input,
    Output,
    Bidir,
    Tri,
    PowerIn,
    PowerOut,
}

impl Et {
    fn name(self) -> &'static str {
        match self {
            Et::Passive => "passive",
            Et::Input => "input",
            Et::Output => "output",
            Et::Bidir => "bidirectional",
            Et::Tri => "tri_state",
            Et::PowerIn => "power_in",
            Et::PowerOut => "power_out",
        }
    }
}

#[derive(Clone)]
pub struct PadSpec {
    pub number: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// None for an SMD pad.
    pub drill: Option<f64>,
    pub shape: &'static str,
}

/// One part type: footprint, symbol pins, body.
#[derive(Clone)]
pub struct PartType {
    /// Footprint and symbol name in the project library.
    pub name: &'static str,
    pub description: &'static str,
    pub prefix: &'static str,
    pub pads: Vec<PadSpec>,
    pub pins: Vec<(String, String, Et)>,
    /// Body box in footprint coordinates: centre, size (mm), height above the board (mm).
    pub body_c: (f64, f64),
    pub body: (f64, f64),
    pub height: f64,
    /// Round body (drawn as a circle in the renders).
    pub round: bool,
    pub color: &'static str,
}

fn tht(n: impl ToString, x: f64, y: f64, d: f64, drill: f64, first: bool) -> PadSpec {
    PadSpec { number: n.to_string(), x, y, w: d, h: d, drill: Some(drill), shape: if first { "rect" } else { "circle" } }
}

impl PartType {
    pub fn footprint_json(&self) -> Value {
        let pads: Vec<Value> = self
            .pads
            .iter()
            .map(|p| {
                let mut v = json!({"number": p.number, "pad_type": if p.drill.is_some() { "thru_hole" } else { "smd" }, "shape": p.shape,
                                   "position": {"x": p.x, "y": p.y}, "rotation": 0, "size": {"x": p.w, "y": p.h}});
                if let Some(d) = p.drill {
                    v["drill"] = json!({"size": {"x": d, "y": d}});
                }
                v
            })
            .collect();
        json!({"name": self.name, "description": self.description, "pads": pads})
    }

    pub fn symbol_json(&self) -> Value {
        let n = self.pins.len();
        let per = n.div_ceil(2).max(1);
        let pins: Vec<Value> = self
            .pins
            .iter()
            .enumerate()
            .map(|(i, (num, name, et))| {
                let right = n > 2 && i >= per;
                let row = if right { i - per } else { i };
                let x = if n <= 2 { if i == 0 { -5.08 } else { 5.08 } } else if right { 10.16 } else { -10.16 };
                let y = if n <= 2 { 0.0 } else { -(row as f64) * 2.54 };
                json!({"number": num, "name": name, "position": {"x": x, "y": y}, "angle": if x > 0.0 { 180 } else { 0 },
                       "length": 2.54, "electrical_type": et.name()})
            })
            .collect();
        json!({"name": self.name, "reference": self.prefix, "value": self.name, "description": self.description,
               "footprint": self.name, "pins": pins})
    }
}

fn pins(list: &[(&str, &str, Et)]) -> Vec<(String, String, Et)> {
    list.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), *c)).collect()
}

/// Raspberry Pi Pico 2 pin names, pin 1 to 40.
pub const PICO_PINS: [&str; 40] = [
    "GP0", "GP1", "GND", "GP2", "GP3", "GP4", "GP5", "GND", "GP6", "GP7", "GP8", "GP9", "GND", "GP10", "GP11", "GP12", "GP13", "GND", "GP14", "GP15",
    "GP16", "GP17", "GND", "GP18", "GP19", "GP20", "GP21", "GND", "GP22", "RUN", "GP26_ADC0", "GP27_ADC1", "AGND", "GP28_ADC2", "ADC_VREF", "3V3_OUT",
    "3V3_EN", "GND", "VSYS", "VBUS",
];

/// Pico 2 on two 1 x 20 female sockets, USB toward -x (the footprint is drawn already turned):
/// pins 1..20 along the +y row from -x to +x, pins 21..40 along the -y row from +x to -x.
fn pico() -> PartType {
    let mut pads = vec![];
    let mut pn = vec![];
    for n in 1..=40usize {
        let (x, y) = if n <= 20 { (-24.13 + (n - 1) as f64 * 2.54, 8.89) } else { (24.13 - (n - 21) as f64 * 2.54, -8.89) };
        pads.push(tht(n, x, y, 1.7, 1.0, n == 1));
        let name = PICO_PINS[n - 1];
        let et = match name {
            "GND" | "AGND" => Et::PowerIn,
            "3V3_OUT" => Et::PowerOut,
            "VSYS" | "VBUS" | "ADC_VREF" | "3V3_EN" | "RUN" => Et::Passive,
            n if n.contains("ADC") => Et::Input,
            _ => Et::Bidir,
        };
        pn.push((n.to_string(), name.to_string(), et));
    }
    PartType {
        name: "HK_PICO2_SOCKET",
        description: "Raspberry Pi Pico 2 (RP2350) on two 1x20 2.54 mm female sockets, rows 17.78 mm apart",
        prefix: "U",
        pads,
        pins: pn,
        body_c: (0.0, 0.0),
        body: (51.0, 21.0),
        height: 13.0,
        round: false,
        color: "#1f6f3f",
    }
}

/// A DIP drawn horizontally: pins 1..n/2 on the +y row left to right, the rest on the -y row
/// right to left (notch at -x).
fn dip(name: &'static str, description: &'static str, names: &[(&str, Et)]) -> PartType {
    let n = names.len();
    let half = n / 2;
    let mut pads = vec![];
    for i in 0..n {
        let (x, y) = if i < half {
            (-((half - 1) as f64) * 1.27 + i as f64 * 2.54, 3.81)
        } else {
            (((half - 1) as f64) * 1.27 - (i - half) as f64 * 2.54, -3.81)
        };
        pads.push(PadSpec { number: (i + 1).to_string(), x, y, w: 1.6, h: 1.6, drill: Some(0.8), shape: if i == 0 { "rect" } else { "oval" } });
    }
    PartType {
        name,
        description,
        prefix: "U",
        pads,
        pins: names.iter().enumerate().map(|(i, (nm, et))| ((i + 1).to_string(), nm.to_string(), *et)).collect(),
        body_c: (0.0, 0.0),
        body: (match n { 8 => 9.8, 14 => 19.3, _ => 19.8 }, 6.4),
        height: 4.6,
        round: false,
        color: "#222222",
    }
}

fn two(name: &'static str, description: &'static str, prefix: &'static str, pitch: f64, d: f64, drill: f64, first_rect: bool, names: [&str; 2], body: (f64, f64), height: f64, round: bool, color: &'static str) -> PartType {
    PartType {
        name,
        description,
        prefix,
        pads: vec![tht(1, -pitch / 2.0, 0.0, d, drill, first_rect), tht(2, pitch / 2.0, 0.0, d, drill, false)],
        pins: vec![("1".into(), names[0].into(), Et::Passive), ("2".into(), names[1].into(), Et::Passive)],
        body_c: (0.0, 0.0),
        body,
        height,
        round,
        color,
    }
}

pub fn all() -> Vec<PartType> {
    use Et::*;
    let mut v = vec![pico()];
    v.push(dip(
        "HK_74HC126_DIP14",
        "74HC126 quad 3-state buffer, active-high OE, DIP-14 (run at 3.3 V)",
        &[("1OE", Input), ("1A", Input), ("1Y", Tri), ("2OE", Input), ("2A", Input), ("2Y", Tri), ("GND", PowerIn), ("3Y", Tri), ("3A", Input), ("3OE", Input), ("4Y", Tri), ("4A", Input), ("4OE", Input), ("VCC", PowerIn)],
    ));
    v.push(dip(
        "HK_CD4051_DIP16",
        "CD4051B 8-channel analog multiplexer, DIP-16 (run at 3.3 V)",
        &[("X4", Passive), ("X6", Passive), ("X", Passive), ("X7", Passive), ("X5", Passive), ("INH", Input), ("VEE", PowerIn), ("VSS", PowerIn), ("C", Input), ("B", Input), ("A", Input), ("X3", Passive), ("X0", Passive), ("X1", Passive), ("X2", Passive), ("VDD", PowerIn)],
    ));
    v.push(dip(
        "HK_MCP6002_DIP8",
        "MCP6002 dual rail-to-rail op-amp, DIP-8 (run at 3.3 V)",
        &[("OUTA", Output), ("INA-", Input), ("INA+", Input), ("VSS", PowerIn), ("INB+", Input), ("INB-", Input), ("OUTB", Output), ("VDD", PowerIn)],
    ));
    // 5 V buck module (MP1584EN class) on a 1x4 2.54 mm header; the module lies flat beside it.
    v.push(PartType {
        name: "HK_BUCK_HDR4",
        description: "5 V buck module (MP1584EN class, set to 5.1 V) wired to a 1x4 2.54 mm header: VIN, GND, GND, VOUT",
        prefix: "U",
        pads: (0..4).map(|i| tht(i + 1, -3.81 + i as f64 * 2.54, 0.0, 1.7, 1.0, i == 0)).collect(),
        pins: pins(&[("1", "VIN", Passive), ("2", "GND", PowerIn), ("3", "GND", PowerIn), ("4", "VOUT", PowerOut)]),
        body_c: (0.0, 0.0),
        body: (10.2, 2.5),
        height: 8.5,
        round: false,
        color: "#222222",
    });
    v.push(PartType {
        name: "HK_TO220_V",
        description: "P-MOSFET TO-220 upright (SQP120P06-07L or IRF4905 pinout: 1 G, 2 D, 3 S), tab toward +y with a clip-on heatsink (body box includes it)",
        prefix: "Q",
        pads: (0..3).map(|i| PadSpec { number: (i + 1).to_string(), x: -2.54 + i as f64 * 2.54, y: 0.0, w: 1.8, h: 2.6, drill: Some(1.2), shape: if i == 0 { "rect" } else { "oval" } }).collect(),
        pins: pins(&[("1", "G", Input), ("2", "D", Passive), ("3", "S", Passive)]),
        body_c: (0.0, 5.0),
        body: (10.4, 13.0),
        height: 21.0,
        round: false,
        color: "#333333",
    });
    v.push(PartType {
        name: "HK_FUSE_5x20_BLXA",
        description: "5x20 mm PCB fuse holder with cover (BLX-A class), pins 22.6 mm apart: measure the bought part before ordering the board",
        prefix: "F",
        pads: vec![tht(1, 0.0, -11.3, 3.0, 1.5, false), tht(2, 0.0, 11.3, 3.0, 1.5, false)],
        pins: pins(&[("1", "1", Passive), ("2", "2", Passive)]),
        body_c: (0.0, 0.0),
        body: (10.0, 31.0),
        height: 12.0,
        round: false,
        color: "#2b2b2b",
    });
    v.push(PartType {
        name: "HK_FAN4",
        description: "4-pin PC fan header 2.54 mm (Molex 47053 class, polarising wall): 1 GND, 2 +5 V, 3 tach, 4 PWM",
        prefix: "J",
        pads: (0..4).map(|i| tht(i + 1, -3.81 + i as f64 * 2.54, 0.0, 1.7, 1.0, i == 0)).collect(),
        pins: pins(&[("1", "GND", Passive), ("2", "+5V", Passive), ("3", "TACH", Passive), ("4", "PWM", Passive)]),
        body_c: (0.0, 0.0),
        body: (10.2, 6.4),
        height: 11.5,
        round: false,
        color: "#f2f2f2",
    });
    v.push(PartType {
        name: "HK_WIRE2_12AWG",
        description: "Two solder holes for 12 AWG supply leads (2.6 mm drill, 10 mm apart): pin 1 +, pin 2 -; XT60 pigtail on the wire end",
        prefix: "J",
        pads: vec![tht(1, 0.0, -5.0, 4.6, 2.6, true), tht(2, 0.0, 5.0, 4.6, 2.6, false)],
        pins: pins(&[("1", "1", PowerOut), ("2", "2", PowerOut)]),
        body_c: (0.0, 0.0),
        body: (5.4, 15.0),
        height: 4.0,
        round: false,
        color: "#c0392b",
    });
    v.push(PartType {
        name: "HK_TB2_P5.08",
        description: "2-pole PCB screw terminal, 5.08 mm, wires enter from +x",
        prefix: "J",
        pads: vec![PadSpec { number: "1".into(), x: 0.0, y: -2.54, w: 2.6, h: 2.6, drill: Some(1.3), shape: "rect" }, tht(2, 0.0, 2.54, 2.6, 1.3, false)],
        pins: pins(&[("1", "1", PowerOut), ("2", "2", PowerOut)]),
        body_c: (0.3, 0.0),
        body: (8.2, 10.2),
        height: 10.0,
        round: false,
        color: "#2f7fd0",
    });
    v.push(PartType {
        name: "HK_SERVO_5267_3",
        description: "Servo bus header 3-pin 2.50 mm (Molex 5267 class, mates the 5264 housing on Feetech servo leads): 1 GND, 2 V+, 3 DATA",
        prefix: "J",
        pads: vec![tht(1, 0.0, 2.5, 1.7, 1.0, true), tht(2, 0.0, 0.0, 1.7, 1.0, false), tht(3, 0.0, -2.5, 1.7, 1.0, false)],
        pins: pins(&[("1", "GND", Passive), ("2", "V+", Passive), ("3", "DATA", Passive)]),
        body_c: (0.0, 0.0),
        body: (4.9, 7.5),
        height: 8.0,
        round: false,
        color: "#f2f2f2",
    });
    v.push(PartType {
        name: "HK_JST_XH_2",
        description: "JST XH 2-pin 2.50 mm header",
        prefix: "J",
        pads: vec![tht(1, -1.25, 0.0, 1.7, 1.0, true), tht(2, 1.25, 0.0, 1.7, 1.0, false)],
        pins: pins(&[("1", "1", Passive), ("2", "2", Passive)]),
        body_c: (0.0, 0.0),
        body: (7.4, 5.75),
        height: 7.0,
        round: false,
        color: "#f2f2f2",
    });
    v.push(two("HK_R_AX_P10.16", "Resistor 1/4 W axial, 10.16 mm", "R", 10.16, 1.6, 0.8, false, ["1", "2"], (6.6, 2.6), 2.6, false, "#c8a77a"));
    v.push(two("HK_C_P5.08", "Ceramic capacitor, 5.08 mm leads", "C", 5.08, 1.6, 0.8, false, ["1", "2"], (5.0, 3.0), 6.0, false, "#d9a520"));
    v.push(two("HK_CP_D10_P5", "Electrolytic capacitor 10 mm diameter, 5.0 mm pitch, pin 1 is +", "C", 5.0, 2.0, 1.0, true, ["+", "-"], (10.0, 10.0), 21.0, true, "#1c3f8a"));
    v.push(two("HK_D_DO41_P10.16", "Diode DO-41, 10.16 mm, pin 1 is the cathode (band)", "D", 10.16, 1.8, 1.0, true, ["K", "A"], (5.2, 2.7), 2.7, false, "#111111"));
    v.push(two("HK_LED_3MM", "LED 3 mm, pin 1 is the cathode (flat side, short leg)", "D", 2.54, 1.6, 0.8, true, ["K", "A"], (3.8, 3.8), 5.5, true, "#e04040"));
    v.push(PartType {
        name: "HK_R2512_SHUNT",
        description: "Current shunt 2512, 5 milliohm 2 W (SMD, large pads, hand-solderable)",
        prefix: "R",
        pads: vec![
            PadSpec { number: "1".into(), x: -3.0, y: 0.0, w: 2.2, h: 3.4, drill: None, shape: "rect" },
            PadSpec { number: "2".into(), x: 3.0, y: 0.0, w: 2.2, h: 3.4, drill: None, shape: "rect" },
        ],
        pins: pins(&[("1", "1", Passive), ("2", "2", Passive)]),
        body_c: (0.0, 0.0),
        body: (6.4, 3.2),
        height: 0.7,
        round: false,
        color: "#202020",
    });
    v.push(PartType {
        name: "HK_TESTPOINT",
        description: "Test point, 1 mm hole for a wire loop or a probe",
        prefix: "TP",
        pads: vec![tht(1, 0.0, 0.0, 2.0, 1.0, false)],
        pins: pins(&[("1", "1", Passive)]),
        body_c: (0.0, 0.0),
        body: (2.0, 2.0),
        height: 3.0,
        round: true,
        color: "#d0d0d0",
    });
    v
}

pub fn by_name(name: &str) -> PartType {
    all().into_iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no part type {name}"))
}
