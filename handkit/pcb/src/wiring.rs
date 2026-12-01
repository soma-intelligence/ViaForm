//! Wiring diagram of the whole hand: supply, switch and e-stop, carrier board, the three servo
//! bus branches with the servo ids of SPEC section 6, the fingertip FSRs and the USB host link.

use std::fmt::Write;

/// Servo ids and joint names, SPEC section 6.
pub const SERVOS: [(u8, &str); 18] = [
    (1, "index_abd"), (2, "index_mcp"), (3, "index_pip"),
    (4, "middle_abd"), (5, "middle_mcp"), (6, "middle_pip"),
    (7, "ring_abd"), (8, "ring_mcp"), (9, "ring_pip"),
    (10, "little_abd"), (11, "little_mcp"), (12, "little_pip"),
    (13, "thumb_cmc_flex"), (14, "thumb_cmc_abd"), (15, "thumb_mcp"), (16, "thumb_ip"),
    (17, "wrist_flex"), (18, "wrist_dev"),
];

fn bx(o: &mut String, x: f64, y: f64, w: f64, h: f64, fill: &str, lines: &[&str]) {
    let _ = writeln!(o, r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="6" fill="{fill}" stroke="#333" stroke-width="1.2"/>"##);
    let n = lines.len() as f64;
    for (i, l) in lines.iter().enumerate() {
        let ty = y + h / 2.0 + (i as f64 - (n - 1.0) / 2.0) * 15.0;
        let weight = if i == 0 { "bold" } else { "normal" };
        let _ = writeln!(o, r##"<text x="{}" y="{ty}" font-size="12" font-weight="{weight}" text-anchor="middle" dominant-baseline="middle" fill="#111">{l}</text>"##, x + w / 2.0);
    }
}

fn wire(o: &mut String, pts: &[(f64, f64)], color: &str, width: f64, label: Option<&str>) {
    let p: Vec<String> = pts.iter().map(|(x, y)| format!("{x},{y}")).collect();
    let _ = writeln!(o, r#"<polyline points="{}" fill="none" stroke="{color}" stroke-width="{width}" stroke-linejoin="round"/>"#, p.join(" "));
    if let Some(l) = label {
        let (a, b) = (pts[0], pts[1]);
        let _ = writeln!(o, r##"<text x="{}" y="{}" font-size="11" text-anchor="middle" fill="#333">{l}</text>"##, (a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0 - 6.0);
    }
}

pub fn svg() -> String {
    let (w, h) = (1500.0, 1500.0); // square, so Quick Look thumbnails keep the whole drawing
    let mut o = String::new();
    let _ = writeln!(o, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="Helvetica, Arial, sans-serif">"#);
    let _ = writeln!(o, r##"<rect width="100%" height="100%" fill="#fafaf8"/>"##);
    let _ = writeln!(o, r##"<text x="30" y="40" font-size="22" font-weight="bold" fill="#111">HandKit wiring: power, servo bus, sensors, host</text>"##);
    let _ = writeln!(o, r##"<text x="30" y="64" font-size="13" fill="#444">Red: 6 V servo power (12 AWG supply, servo leads carry V+ and GND with DATA). Blue: half-duplex bus DATA. Green: FSR. Grey: USB. Servo ids per SPEC section 6.</text>"##);
    // Power chain.
    bx(&mut o, 30.0, 110.0, 150.0, 60.0, "#eee", &["Mains 100-240 V AC", "3-wire cord, earth to PSU"]);
    bx(&mut o, 30.0, 200.0, 150.0, 60.0, "#fff3c4", &["Rocker + e-stop NC #1", "in series, AC live line"]);
    bx(&mut o, 30.0, 290.0, 150.0, 60.0, "#ffe2d6", &["6 V 20 A supply", "120 W, screw terminals"]);
    bx(&mut o, 30.0, 380.0, 150.0, 50.0, "#ffe2d6", &["20 A ATC fuse, XT60", "on the 12 AWG + lead"]);
    wire(&mut o, &[(105.0, 170.0), (105.0, 200.0)], "#777", 2.0, None);
    wire(&mut o, &[(105.0, 260.0), (105.0, 290.0)], "#777", 2.0, None);
    wire(&mut o, &[(105.0, 350.0), (105.0, 380.0)], "#c0392b", 3.0, None);
    // Board.
    let (bx0, by0, bw, bh) = (300.0, 120.0, 360.0, 760.0);
    let _ = writeln!(o, r##"<rect x="{bx0}" y="{by0}" width="{bw}" height="{bh}" rx="10" fill="#dcefe2" stroke="#1d5a32" stroke-width="2.5"/>"##);
    let _ = writeln!(o, r##"<text x="{}" y="{}" font-size="16" font-weight="bold" text-anchor="middle" fill="#1d5a32">HandKit carrier board (90 x 60 mm)</text>"##, bx0 + bw / 2.0, by0 + 24.0);
    let inner = [
        (by0 + 50.0, "J1 6 V 20 A in: 12 AWG solder holes", "#fff"),
        (by0 + 110.0, "Q1 SQP120P06-07L (heatsink) reverse polarity", "#fff"),
        (by0 + 170.0, "C1 C2 2 x 1000 uF, R1 R25 2 x 5 mOhm shunt (back)", "#fff"),
        (by0 + 230.0, "U5 5 V buck -> D1 -> Pico VSYS", "#fff"),
        (by0 + 290.0, "U1 Raspberry Pi Pico 2 (sockets)", "#fff"),
        (by0 + 350.0, "U2 74HC126: 3 half-duplex gates", "#fff"),
        (by0 + 410.0, "U3 CD4051 FSR mux (select GP3-GP5) -> ADC0 (GP26)", "#fff"),
        (by0 + 470.0, "U4 MCP6002 x40 current amp, 0.1 V/A -> ADC2 (GP28)", "#fff"),
        (by0 + 530.0, "R16/R17 22k/10k rail sense -> ADC1 (GP27)", "#fff"),
        (by0 + 590.0, "D2 power LED, D3 status LED (GP15)", "#fff"),
        (by0 + 650.0, "J25 e-stop input (GP6)", "#fff"),
    ];
    for (y, t, f) in inner {
        bx(&mut o, bx0 + 20.0, y, bw - 40.0, 44.0, f, &[t]);
    }
    wire(&mut o, &[(180.0, 405.0), (250.0, 405.0), (250.0, by0 + 72.0), (bx0 + 20.0, by0 + 72.0)], "#c0392b", 3.0, Some("+6 V"));
    wire(&mut o, &[(30.0, 330.0), (15.0, 330.0), (15.0, 450.0), (270.0, 450.0), (270.0, by0 + 82.0), (bx0 + 20.0, by0 + 82.0)], "#222", 3.0, None);
    let _ = writeln!(o, r##"<text x="20" y="444" font-size="11" fill="#333">GND (XT60)</text>"##);
    let _ = writeln!(o, r##"<text x="30" y="485" font-size="12" fill="#444">Rocker and e-stop NC #1 switch the supply's</text>"##);
    let _ = writeln!(o, r##"<text x="30" y="500" font-size="12" fill="#444">AC input, inside a closed box; the 6 V side</text>"##);
    let _ = writeln!(o, r##"<text x="30" y="515" font-size="12" fill="#444">has no switch. Firmware stops on NC #2.</text>"##);
    // E-stop logic contact and USB.
    bx(&mut o, 30.0, 560.0, 180.0, 60.0, "#fff3c4", &["E-stop NC #2", "-> J25 (GP6, 10k pull-up)"]);
    wire(&mut o, &[(210.0, 590.0), (bx0 + 20.0, by0 + 672.0)], "#b7950b", 2.0, None);
    bx(&mut o, 30.0, 700.0, 180.0, 60.0, "#e8e8e8", &["Host computer", "USB, HandKit protocol"]);
    wire(&mut o, &[(210.0, 730.0), (250.0, 730.0), (250.0, by0 + 312.0), (bx0 + 20.0, by0 + 312.0)], "#888", 3.0, Some("USB"));
    // FSRs.
    let fsr = ["J20 thumb", "J21 index", "J22 middle", "J23 ring", "J24 little"];
    for (i, f) in fsr.iter().enumerate() {
        let y = 820.0 + i as f64 * 0.0;
        let x = 30.0 + i as f64 * 52.0;
        let _ = y;
        bx(&mut o, x, 900.0, 48.0, 60.0, "#dff5e1", &["FSR", &f[4..]]);
        wire(&mut o, &[(x + 24.0, 900.0), (x + 24.0, 875.0), (bx0 + 20.0 + i as f64 * 6.0, 875.0), (bx0 + 20.0 + i as f64 * 6.0, by0 + 454.0)], "#27ae60", 1.6, None);
    }
    let _ = writeln!(o, r##"<text x="30" y="980" font-size="12" fill="#444">FSR 400 under each fingertip pad: J20..J24 pin 1 = 3V3, pin 2 = divider node (10k to GND)</text>"##);
    // Bus branches.
    let branches: [(&str, &[u8], f64); 9] = [
        ("J10", &[2, 3], 130.0),
        ("J11", &[5, 6], 215.0),
        ("J12", &[8, 9], 300.0),
        ("J13", &[11, 12], 385.0),
        ("J14", &[13], 490.0),
        ("J15", &[15, 16], 560.0),
        ("J18", &[1, 4, 7, 10, 14], 650.0),
        ("J16", &[17], 760.0),
        ("J17", &[18], 830.0),
    ];
    let titles = [
        ("Fingers bus BUS_F: UART0 TX GP0 RX GP1 DIR GP2 (forearm, 8 x STS3215)", 115.0),
        ("Thumb bus BUS_T: UART1 TX GP8 RX GP9 DIR GP7 (forearm STS3215 + palm SC09)", 478.0),
        ("Palm cable J18 (thumb bus): one 900 mm 5264 lead through the wrist bore, SC09 chained in the palm", 636.0),
        ("Wrist bus BUS_W: PIO UART TX GP10 RX GP11 DIR GP12", 748.0),
    ];
    for (t, y) in titles {
        let _ = writeln!(o, r##"<text x="700" y="{y}" font-size="13" font-weight="bold" fill="#1b417a">{t}</text>"##);
    }
    for (j, ids, y) in branches {
        let _ = writeln!(o, r##"<rect x="{}" y="{}" width="40" height="30" fill="#f2f2f2" stroke="#333"/>"##, bx0 + bw - 20.0, y + 8.0);
        let _ = writeln!(o, r##"<text x="{}" y="{}" font-size="11" text-anchor="middle" dominant-baseline="middle">{j}</text>"##, bx0 + bw, y + 23.0);
        let palm = j == "J18";
        let (bw2, step) = if palm { (140.0, 150.0) } else { (170.0, 190.0) };
        let mut x = if palm { 740.0 } else { 720.0 };
        let mut prev = bx0 + bw + 20.0;
        for id in ids.iter() {
            let name = SERVOS[(*id - 1) as usize].1;
            let kind = if [1u8, 4, 7, 10, 14].contains(id) { "SC09" } else { "STS3215" };
            wire(&mut o, &[(prev, y + 23.0), (x, y + 23.0)], "#2e64b5", 2.5, None);
            bx(&mut o, x, y, bw2, 46.0, if kind == "STS3215" { "#e3ecfb" } else { "#fff" }, &[&format!("id {id} {kind}"), name]);
            prev = x + bw2;
            x += step;
        }
    }
    let _ = writeln!(o, r##"<rect x="{}" y="644" width="{}" height="58" rx="8" fill="none" stroke="#b7950b" stroke-dasharray="6 4"/>"##, 732.0, 756.0);
    bx(&mut o, 700.0, 920.0, 170.0, 50.0, "#e8f4fb", &["J26 fan 1", "PWM GP13, tach GP14"]);
    bx(&mut o, 890.0, 920.0, 170.0, 50.0, "#e8f4fb", &["J27 fan 2", "PWM GP13, tach GP16"]);
    let _ = writeln!(o, r##"<text x="1080" y="940" font-size="12" fill="#444">Two 40 mm 5 V 4-pin PWM fans in the servo bay,</text>"##);
    let _ = writeln!(o, r##"<text x="1080" y="956" font-size="12" fill="#444">powered from the board 5 V (buck), 25 kHz PWM.</text>"##);
    let _ = writeln!(o, r##"<text x="700" y="1000" font-size="12" fill="#444">Each servo lead is a 3-wire 5264 cable (GND, V+, DATA). Chains use the pass-through boards that ship</text>"##);
    let _ = writeln!(o, r##"<text x="700" y="1016" font-size="12" fill="#444">with the servos, or 5264 Y leads. Give every servo its id first, one servo on the bus at a time.</text>"##);
    let _ = writeln!(o, r##"<text x="700" y="1032" font-size="12" fill="#444">At the 110 N tendon cap a finger chain draws 2 x 1.25 A = 2.5 A (5264 rating 3 A); the palm cable about 0.75 A.</text>"##);
    o.push_str("</svg>\n");
    o
}
