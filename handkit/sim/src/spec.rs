//! HandKit numbers from `handkit/SPEC.md` (sections 2 to 4), in SI units, plus the optional
//! override from `handkit/spec.json` (written by the CAD workstream). Which source was used is
//! recorded in [`HandSpec::source`] and printed in every report.

use serde::Serialize;
use serde_json::Value;

pub const DEG: f64 = std::f64::consts::PI / 180.0;

/// Digit order used everywhere: index, middle, ring, little (the four fingers), thumb last.
pub const FINGERS: [&str; 4] = ["index", "middle", "ring", "little"];

/// Servo masses, kg: STS3215 55 g (SPEC 4R), SC09 13.2 g (Feetech sheet).
pub const STS_MASS: f64 = 0.055;
pub const SC09_MASS: f64 = 0.0132;
/// R2 servo set: 13 STS3215 + 5 SC09 = 0.781 kg.
pub const R2_SERVO_MASS: f64 = 13.0 * STS_MASS + 5.0 * SC09_MASS;
/// R1 servo set: 16 SC09 + 2 STS3215 = 0.321 kg.
pub const R1_SERVO_MASS: f64 = 16.0 * SC09_MASS + 2.0 * STS_MASS;
/// Extra printed forearm to house 13 STS3215 instead of 16 SC09 (our estimate: the spine and
/// covers grow by about a third, solid PETG).
pub const R2_FOREARM_GROWTH: f64 = 0.10;
/// Forearm mass without a CAD file: R2 servos + 0.35 kg printed forearm, spools and board.
pub const R2_FOREARM_MASS_SPEC: f64 = R2_SERVO_MASS + 0.35;

/// One finger.
#[derive(Clone, Debug, Serialize)]
pub struct FingerSpec {
    pub name: &'static str,
    /// Joint-centre lengths, m: metacarpal (wrist line to MCP), proximal, middle, distal (joint
    /// to tip, pad included).
    pub mc: f64,
    pub pp: f64,
    pub mp: f64,
    pub dp: f64,
    /// Width at the PIP, m.
    pub width: f64,
    /// MCP centre across the palm (+X radial), m.
    pub x_mcp: f64,
    /// Abduction range, rad (+ away from the middle finger; middle: + radial).
    pub abd: (f64, f64),
    /// Link masses, kg: proximal, middle, distal.
    pub mass: [f64; 3],
}

/// The thumb.
#[derive(Clone, Debug, Serialize)]
pub struct ThumbSpec {
    pub mc: f64,
    pub pp: f64,
    pub dp: f64,
    pub width: f64,
    /// CMC centre in the palm frame, m.
    pub cmc: [f64; 3],
    /// Metacarpal elevation out of the palm plane at rest (SPEC: 40 deg), rad.
    pub elevation: f64,
    /// Radial splay of the metacarpal in the palm plane at rest, rad (our choice: 25 deg, from
    /// the opposition grid in the sim README).
    pub splay: f64,
    /// Palmar component of the flexion direction (ulnar component -1), our choice.
    pub flex_palmar: f64,
    pub mass: [f64; 3],
}

#[derive(Clone, Debug, Serialize)]
pub struct HandSpec {
    /// "SPEC.md" or "spec.json (...)".
    pub source: String,
    pub hand_length: f64,
    pub breadth: f64,
    pub palm_thickness: f64,
    /// Distance from the wrist joint centre to the base of the metacarpals along +Z, m, so that
    /// wrist to middle fingertip equals the hand length.
    pub carpal: f64,
    pub fingers: [FingerSpec; 4],
    pub thumb: ThumbSpec,
    pub palm_mass: f64,
    pub wrist_link_mass: f64,
    /// Joint ranges, rad.
    pub wrist_flex: (f64, f64),
    pub wrist_dev: (f64, f64),
    pub mcp: (f64, f64),
    pub pip: (f64, f64),
    pub dip: (f64, f64),
    pub thumb_cmc_flex: (f64, f64),
    pub thumb_cmc_abd: (f64, f64),
    pub thumb_mcp: (f64, f64),
    pub thumb_ip: (f64, f64),
    /// DIP = ratio * PIP.
    pub dip_ratio: f64,
    /// Spool radius, m (SPEC 4R: 7.5 mm on the STS3215 horn).
    pub spool_radius: f64,
    /// Joint pulley radii, m (SPEC 4R): MCP 7 mm, PIP 6 mm, DIP coupling 4.5 mm; abductions keep
    /// 5 mm (SC09 axes). Same numbers as `handkit_fw_core::mapping`.
    pub pulley_mcp: f64,
    pub pulley_pip: f64,
    pub pulley_dip: f64,
    pub pulley_abd: f64,
    /// Firmware tendon pull cap, N (SPEC 4R: 110 N on 0.5 mm UHMWPE), antagonist pretension, N.
    pub tendon_cap: f64,
    pub pretension: f64,
    /// Forearm mass carried by the arm's last link, kg (servos, spools, printed forearm, board).
    pub forearm_mass: f64,
}

impl HandSpec {
    /// Pulled-tendon torque cap on the spool, N m (110 N x 7.5 mm = 0.825 N m).
    pub fn spool_torque_cap(&self) -> f64 {
        self.tendon_cap * self.spool_radius
    }

    /// The SPEC.md numbers (50th percentile adult male, Buchholz 1992 ratios).
    pub fn from_spec_md() -> Self {
        let r = |a: f64, b: f64| (a * DEG, b * DEG);
        let mm = 1e-3;
        let finger = |name, mc: f64, pp: f64, mp: f64, dp: f64, w: f64, x: f64, abd: f64, mass| FingerSpec {
            name,
            mc: mc * mm,
            pp: pp * mm,
            mp: mp * mm,
            dp: dp * mm,
            width: w * mm,
            x_mcp: x * mm,
            abd: (-abd * DEG, abd * DEG),
            mass,
        };
        // Wrist to middle fingertip = 190 mm; middle MC + PP + MP + DP = 180.3 mm.
        let carpal = (190.0 - (70.9 + 52.6 + 32.3 + 24.5)) * mm;
        HandSpec {
            source: "handkit/SPEC.md".into(),
            hand_length: 0.190,
            breadth: 0.086,
            palm_thickness: 0.028,
            carpal,
            fingers: [
                finger("index", 71.1, 50.4, 27.2, 22.4, 20.0, 29.0, 15.0, [0.012, 0.006, 0.005]),
                finger("middle", 70.9, 52.6, 32.3, 24.5, 20.0, 8.0, 10.0, [0.013, 0.007, 0.0055]),
                finger("ring", 63.8, 49.2, 31.4, 23.3, 19.0, -12.0, 15.0, [0.012, 0.0065, 0.005]),
                finger("little", 56.1, 39.1, 22.2, 20.7, 17.0, -30.5, 15.0, [0.009, 0.005, 0.004]),
            ],
            thumb: ThumbSpec {
                mc: 47.7 * mm,
                pp: 37.2 * mm,
                dp: 30.0 * mm,
                width: 22.0 * mm,
                // Radial base of the palm, 25 mm palmar of the palm mid-plane (SPEC 2).
                cmc: [0.030, -0.025, 0.022],
                elevation: 40.0 * DEG,
                splay: 25.0 * DEG,
                flex_palmar: 0.0,
                mass: [0.016, 0.010, 0.007],
            },
            palm_mass: 0.110,
            wrist_link_mass: 0.012,
            wrist_flex: r(-60.0, 70.0),
            wrist_dev: r(-20.0, 30.0),
            mcp: r(-10.0, 90.0),
            pip: r(0.0, 105.0),
            dip: r(0.0, 80.0),
            thumb_cmc_flex: r(-15.0, 50.0),
            thumb_cmc_abd: r(0.0, 70.0),
            thumb_mcp: r(-10.0, 60.0),
            thumb_ip: r(-10.0, 80.0),
            dip_ratio: 0.75,
            spool_radius: 0.0075,
            pulley_mcp: 0.007,
            pulley_pip: 0.006,
            pulley_dip: 0.0045,
            pulley_abd: 0.005,
            tendon_cap: 110.0,
            pretension: 10.0,
            forearm_mass: R2_FOREARM_MASS_SPEC,
        }
    }

    /// SPEC.md numbers, overridden by `handkit/spec.json` where it gives them. The file is
    /// owned by the CAD workstream; its schema is read defensively (segment lengths in mm under
    /// `digits.<name>.{mc,pp,mp,dp}` or `segments_mm`, masses in g or kg under
    /// `masses`/`mass_g`). Unknown layouts leave the SPEC numbers in place and say so.
    pub fn load(repo: &std::path::Path) -> Self {
        let mut s = Self::from_spec_md();
        let path = repo.join("handkit/spec.json");
        let Ok(text) = std::fs::read_to_string(&path) else { return s };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            s.source = "handkit/SPEC.md (handkit/spec.json present but not valid JSON)".into();
            return s;
        };
        let mut used = vec![];
        apply_json(&mut s, &v, &mut used);
        s.source = if used.is_empty() { "handkit/SPEC.md (handkit/spec.json present, no recognised fields)".into() } else { format!("handkit/spec.json ({}) over handkit/SPEC.md", used.join(", ")) };
        s
    }
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64()
}

/// Finds `key` anywhere under `v` (depth first), the first match.
fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => {
            if let Some(x) = m.get(key) {
                return Some(x);
            }
            m.values().find_map(|x| find(x, key))
        }
        Value::Array(a) => a.iter().find_map(|x| find(x, key)),
        _ => None,
    }
}

fn apply_json(s: &mut HandSpec, v: &Value, used: &mut Vec<String>) {
    // Segment lengths, mm.
    for f in s.fingers.iter_mut() {
        let names = [f.name.to_string(), if f.name == "little" { "pinky".into() } else { f.name.to_string() }];
        for n in &names {
            if let Some(d) = find(v, n).filter(|d| d.is_object()) {
                let seg = d.get("segments_mm").or(d.get("lengths_mm")).unwrap_or(d);
                let mut any = false;
                for (k, slot) in [("mc", &mut f.mc), ("pp", &mut f.pp), ("mp", &mut f.mp), ("dp", &mut f.dp)] {
                    if let Some(x) = seg.get(k).and_then(num).or(seg.get(k.to_uppercase()).and_then(num)) {
                        *slot = x * 1e-3;
                        any = true;
                    }
                }
                if let Some(m) = d.get("mass_g").or(d.get("masses_g")).and_then(|m| m.as_array()) {
                    for (i, x) in m.iter().take(3).enumerate() {
                        if let Some(x) = num(x) {
                            f.mass[i] = x * 1e-3;
                            any = true;
                        }
                    }
                }
                if any {
                    used.push(format!("{} segments", f.name));
                }
                break;
            }
        }
    }
    if let Some(d) = find(v, "thumb").filter(|d| d.is_object()) {
        let seg = d.get("segments_mm").or(d.get("lengths_mm")).unwrap_or(d);
        let mut any = false;
        for (k, slot) in [("mc", &mut s.thumb.mc), ("pp", &mut s.thumb.pp), ("dp", &mut s.thumb.dp)] {
            if let Some(x) = seg.get(k).and_then(num) {
                *slot = x * 1e-3;
                any = true;
            }
        }
        if let Some(c) = d.get("cmc_mm").and_then(|c| c.as_array()).filter(|c| c.len() == 3) {
            for i in 0..3 {
                if let Some(x) = num(&c[i]) {
                    s.thumb.cmc[i] = x * 1e-3;
                    any = true;
                }
            }
        }
        if any {
            used.push("thumb".into());
        }
    }
    // CAD layout (handkit-cad, 2026-11-26): size.digits[] with *_mm lengths, links[] with
    // mass_kg, servo_ids[].model.
    if let Some(digits) = v.get("size").and_then(|z| z.get("digits")).and_then(|d| d.as_array()) {
        let mut n = 0;
        for d in digits {
            let name = d.get("name").and_then(|x| x.as_str()).unwrap_or("");
            let g = |k: &str| d.get(k).and_then(num).map(|x| x * 1e-3);
            if name == "thumb" {
                if let (Some(mc), Some(pp), Some(dp)) = (g("mc_mm"), g("pp_mm"), g("dp_mm")) {
                    (s.thumb.mc, s.thumb.pp, s.thumb.dp) = (mc, pp, dp);
                    n += 1;
                }
            } else if let Some(f) = s.fingers.iter_mut().find(|f| f.name == name) {
                if let (Some(mc), Some(pp), Some(mp), Some(dp)) = (g("mc_mm"), g("pp_mm"), g("mp_mm"), g("dp_mm")) {
                    (f.mc, f.pp, f.mp, f.dp) = (mc, pp, mp, dp);
                    if let Some(w) = g("width_at_pip_mm") {
                        f.width = w;
                    }
                    n += 1;
                }
            }
        }
        if n > 0 {
            used.push(format!("size.digits ({n})"));
        }
    }
    if let Some(links) = v.get("links").and_then(|l| l.as_array()) {
        let mass = |name: &str| links.iter().find(|l| l.get("name").and_then(|x| x.as_str()) == Some(name)).and_then(|l| l.get("mass_kg")).and_then(num);
        let mut n = 0;
        for f in s.fingers.iter_mut() {
            for (k, seg) in ["proximal", "middle", "distal"].iter().enumerate() {
                if let Some(m) = mass(&format!("{}_{seg}", f.name)) {
                    // The knuckle (abduction) link rides on the proximal one in the sim.
                    let extra = if k == 0 { mass(&format!("{}_knuckle", f.name)).unwrap_or(0.0) } else { 0.0 };
                    f.mass[k] = m + extra;
                    n += 1;
                }
            }
        }
        for (k, seg) in ["thumb_metacarpal", "thumb_proximal", "thumb_distal"].iter().enumerate() {
            if let Some(m) = mass(seg) {
                s.thumb.mass[k] = m + if k == 0 { mass("thumb_cmc").unwrap_or(0.0) } else { 0.0 };
                n += 1;
            }
        }
        if let Some(m) = mass("palm") {
            s.palm_mass = m;
            n += 1;
        }
        if let Some(m) = mass("wrist_cross") {
            s.wrist_link_mass = m;
            n += 1;
        }
        if let Some(m) = mass("forearm") {
            // The CAD forearm link includes its servos. An R1 file (SC09 flexors) is converted to
            // R2: R1 servos out, R2 servos in, plus the bigger printed forearm.
            let sts = v.get("servo_ids").and_then(|x| x.as_array()).map(|a| a.iter().filter(|e| e.get("model").and_then(|m| m.as_str()).is_some_and(|m| m.contains("STS") || m.contains("ST3215"))).count()).unwrap_or(0);
            if sts >= 13 {
                s.forearm_mass = m;
                used.push(format!("forearm {:.3} kg (R2 file)", m));
            } else {
                s.forearm_mass = m - R1_SERVO_MASS + R2_SERVO_MASS + R2_FOREARM_GROWTH;
                used.push(format!("forearm {:.3} kg R1 file converted to R2 = {:.3} kg", m, s.forearm_mass));
            }
        }
        if n > 0 {
            used.push(format!("link masses ({n})"));
        }
    }
    if let Some(m) = find(v, "palm_mass_g").and_then(num) {
        s.palm_mass = m * 1e-3;
        used.push("palm mass".into());
    }
}
