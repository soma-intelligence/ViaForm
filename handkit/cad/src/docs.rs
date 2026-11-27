//! The assembly plan (docs/handkit/assembly/steps.json and steps.md) with the hardware list,
//! and the CAD README (docs/handkit/cad/README.md), both from the built hand and the checks.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use crate::build::Hand;
use crate::forearm::*;
use crate::geom::*;
use crate::grow::GrowSpec;
use crate::mesh::TriMesh;
use crate::model::*;
use crate::parts::Look;

struct Step {
    title: String,
    text: Vec<String>,
    parts: Vec<String>,
    tools: Vec<&'static str>,
    hardware: Vec<String>,
    moving: Vec<String>,
    /// Exploded offsets: (part or bought name, offset mm in the hand frame at home).
    explode: Vec<(String, V3)>,
}

fn step(title: &str) -> Step {
    Step { title: title.into(), text: vec![], parts: vec![], tools: vec![], hardware: vec![], moving: vec![], explode: vec![] }
}

/// Line name to (joint, groove): flexor, radial pull on groove 1 (next to the horn).
fn line_joint(name: &str) -> (String, usize) {
    let (j, side) = name.rsplit_once('_').unwrap_or((name, ""));
    (j.to_string(), if side == "flexor" || side == "radial" { 0 } else { 1 })
}

/// Screws from the parts' free-text lists: "M2x8 self-tapping: 32 SC09 ears, 10 stop bar" or
/// "M2x8 self-tapping (cover) x4" or a single screw.
fn screw_counts(hand: &Hand) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for p in &hand.parts {
        let copies = hand.places[&p.name].len().max(p.qty);
        for s in &p.screws {
            let (kind, n) = if let Some((k, rest)) = s.split_once(':') {
                let n: usize = rest.split(',').filter_map(|i| i.trim().split(' ').next().and_then(|x| x.parse::<usize>().ok())).sum();
                (k.trim().to_string(), n.max(1))
            } else if let Some((k, n)) = s.rsplit_once(" x").and_then(|(k, n)| n.parse::<usize>().ok().map(|n| (k, n))) {
                (k.trim().to_string(), n)
            } else {
                (s.trim().to_string(), 1)
            };
            let kind = kind.split(" (").next().unwrap_or(&kind).to_string();
            *out.entry(kind).or_default() += n * copies;
        }
    }
    out
}

pub fn write(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, grown: &BTreeMap<String, GrowSpec>, checks: &Value, exported: &Value, out: &Path) {
    let m = &hand.model;
    let home = m.poses(&zero());
    let adir = crate::root().join("docs/handkit/assembly");
    std::fs::create_dir_all(&adir).unwrap();
    let link_vec = |link: &str, v: V3| home[link].vector(v);
    let parts_of = |link: &str| -> Vec<String> { hand.parts.iter().filter(|p| p.link == link).map(|p| p.name.clone()).collect() };
    let pin_len = |j: &str| -> f64 { hand.parts.iter().flat_map(|p| p.pins.iter()).find(|(n, _)| n == j).map(|x| x.1).unwrap_or(0.0) };
    let pin_fit: BTreeMap<String, Vec<String>> = checks["pin_fits_by_joint"]
        .as_array()
        .map(|a| a.iter().map(|r| (r["joint"].as_str().unwrap_or("").to_string(), r["parts"].as_array().map(|p| p.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default())).collect())
        .unwrap_or_default();
    let fit_text = |j: &str| -> String { pin_fit.get(j).map(|v| v.join(", ")).unwrap_or_else(|| "see checks.json".into()) };
    // Pins by length.
    let mut pins: BTreeMap<String, usize> = BTreeMap::new();
    for j in &m.joints {
        let l = pin_len(&j.name);
        if l > 0.0 {
            *pins.entry(format!("3 mm x {l:.0} mm dowel pin")).or_default() += 1;
        }
    }
    // Sheaths: palm exit hole to the stop bar seat, at home, plus 25 mm for the wrist's travel.
    let mut sheaths = Vec::new();
    let mut sheath_total = 0.0;
    for (name, hole, _) in &hand.palm_lines {
        let (j, g) = line_joint(name);
        let Some(id) = m.joints.iter().find(|x| x.name == j).and_then(|x| x.servo) else { continue };
        let Some(seat) = hand.seats.iter().find(|s| s.0 == id && s.1 == g).map(|s| s.2) else { continue };
        let h = home["palm"].point(*hole);
        let l = (norm(sub(seat, h)) * 1.12 + 25.0).round();
        sheath_total += l;
        sheaths.push(json!({"line": name, "servo_id": id, "groove": g + 1, "length_mm": l}));
    }
    let tendon_total = sheath_total + 16.0 * 2.0 * 320.0;
    let screws = screw_counts(hand);
    let mut hardware: Vec<Value> = Vec::new();
    for (k, n) in &pins {
        hardware.push(json!({"item": k, "qty": n, "bom": "dowels (304 stainless dowel pin assortment, 3 mm)"}));
    }
    for (k, n) in &screws {
        hardware.push(json!({"item": k, "qty": n, "bom": "screws_inserts kit (ISO M2 and M3 only)"}));
    }
    hardware.extend([
        json!({"item": "PTFE tube 1 mm ID x 2 mm OD", "qty": format!("{:.1} m in {} pieces", sheath_total / 1000.0, sheaths.len()), "bom": "ptfe"}),
        json!({"item": "Braided UHMWPE (Dyneema) line 0.5 mm (100 lb)", "qty": format!("{:.0} m with knot tails", (tendon_total / 1000.0).ceil()), "bom": "pe_line"}),
        json!({"item": "Feetech SCS0009 (Waveshare SC09), abduction ids 1, 4, 7, 10, 14", "qty": 5, "bom": "sc09"}),
        json!({"item": "Feetech STS3215 7.4 V (Waveshare ST3215), flexion ids 2, 3, 5, 6, 8, 9, 11, 12, 13, 15, 16 and wrist 17, 18", "qty": 13, "bom": "st3215"}),
        json!({"item": "M3 ball stud + ball link pair (pushrod ends)", "qty": 4, "bom": "not in docs/handkit/bom: RC ball link set, M3, 2 rods"}),
        json!({"item": "M3 threaded rod for the pushrods", "qty": "2 pieces, cut to length", "bom": "not in docs/handkit/bom"}),
        json!({"item": "HandKit carrier board with Pico 2", "qty": 1, "bom": "pcb + pico2"}),
        json!({"item": "Interlink FSR 400 in the fingertip cores", "qty": 5, "bom": "fsr400"}),
        json!({"item": "N52 disc magnet 4 x 2 mm (finger shells)", "qty": 2 * hand.segs.iter().filter(|s| s.screw.is_some()).count(), "bom": "not in docs/handkit/bom: magnets"}),
        json!({"item": "Bronze sleeve 3 x 5 x 4 mm (MCP running side, B6)", "qty": 5, "bom": "not in docs/handkit/bom: oilite sleeves"}),
        json!({"item": "3 mm dowel pins for the tendon terminations (C3)", "qty": hand.segs.iter().map(|s| crate::parts::knot_pins(s).len()).sum::<usize>(), "bom": "dowels"}),
        json!({"item": "Fan 40 x 40 x 10 mm, 5 V", "qty": 2, "bom": "not in docs/handkit/bom: fans"}),
        json!({"item": "Steel spring sheath 2 x 3.2 mm (C5)", "qty": format!("{:.1} m", sheath_total / 1000.0), "bom": "not in docs/handkit/bom: spring sheath"}),
        json!({"item": "Heat-set inserts M2 x 3 and M3 x 5.7 (CNC Kitchen)", "qty": "see the parts' screw lists", "bom": "screws_inserts kit"}),
    ]);
    let rods = crate::linkage::report(m);
    let rod = |w: usize| rods[w]["rod_length_mm_between_ball_centres"].as_f64().unwrap_or(0.0);
    let horn_home = |w: usize| rods[w]["horn_deg_at_home"].as_f64().unwrap_or(0.0);
    // ---------------- Steps: top-down, by module (digit modules, palm, servo cartridge, wrist),
    // fewest steps, no glue anywhere.
    let mut steps: Vec<Step> = Vec::new();
    let knot_pins: usize = hand.segs.iter().map(|s| crate::parts::knot_pins(s).len()).sum();
    let magnets = 2 * hand.segs.iter().filter(|s| s.screw.is_some()).count();
    // 1. Print.
    let mut s = step("Print, calibrate the fits, prepare the parts");
    s.text.push("Print `fit_coupon` first (on plate_petg_01) with the filament and profile you will use. Push a 3 mm dowel pin into its two rows of holes (2.80 to 3.40 mm, notch at 3.00): the smallest hole the pin presses into with a vise is your press size, the smallest it turns freely in is your slip size. Write the two offsets from 3.00 into handkit/cad/fits.json and rerun handkit-cad: every pin bore in the kit is regenerated (B1). Check the M2 and M3 insert holes and clearance holes on the coupon too.".into());
    s.text.push("Then print every plate in docs/handkit/cad/plates on a 256 x 256 bed (Bambu Lab A1 class), 0.4 mm nozzle, 0.20 mm layers. PETG: 3 walls, 15 % gyroid (spools, hubs and horn arms 100 %), textured PEI. TPU 95A: 3 walls, 20 % gyroid, slow. Each part is turned so that pin bores print vertical and round and supports touch only hidden faces.".into());
    s.text.push("Prepare: remove supports; run a 2.9 mm drill through press bores and a 3.1 mm drill through running bores by hand (B2); press the bronze sleeves into the four finger MCP bores and the thumb MCP bore; set every heat-set insert with a soldering iron and insert tip (CNC Kitchen M2 x 3, M3 x 5.7); press the magnets into the shell bosses and the core sockets (mind the polarity: mark one face of each magnet pair).".into());
    if let Some(pl) = exported["plates"].as_array() {
        for p in pl {
            s.text.push(format!("{}: {} ({} parts).", p["file"].as_str().unwrap_or(""), p["material"].as_str().unwrap_or(""), p["objects"].as_array().map(|a| a.len()).unwrap_or(0)));
        }
    }
    s.tools = vec!["3D printer, 256 x 256 bed", "flush cutters", "2.9 and 3.1 mm drills in a pin vise", "soldering iron with M2 and M3 insert tips", "small bench vise with soft jaws"];
    s.hardware = vec!["M2 x 3 and M3 x 5.7 heat-set inserts (see the hardware list)".into(), format!("{magnets} x N52 disc magnet 4 x 2 mm"), "5 x bronze sleeve 3 x 5 x 4 mm".into()];
    s.parts = hand.parts.iter().map(|p| p.name.clone()).collect();
    steps.push(s);
    // 2. Servo ids.
    let mut s = step("Set the servo ids");
    s.text.push("Connect each servo alone to the bus adapter (or the carrier board), write its id with the Feetech or Waveshare tool and label it (SPEC section 6):".into());
    for j in m.servo_order() {
        let id = j.servo.unwrap();
        let place = if id <= 16 {
            let b = bay_of(id);
            let slot = bays().iter().filter(|x| x.row == b.row && x.z > b.z).count();
            format!("{}, {} row, bay {} from the wrist", if b.kind == Kind::Sts { "STS3215" } else { "SC09" }, if b.row > 0.0 { "radial" } else { "ulnar" }, slot + 1)
        } else if id == 17 {
            "radial ST3215 bay (W1, wrist flexion)".to_string()
        } else {
            "ulnar ST3215 bay (W2, wrist deviation)".to_string()
        };
        s.text.push(format!("id {id}: {} ({place}).", j.name));
    }
    s.tools = vec!["USB bus adapter or the carrier board", "Feetech FD software or the Waveshare tool", "label tape"];
    s.hardware = vec!["13 x STS3215 (11 flexion, 2 wrist)".into(), "5 x SC09 (abduction)".into()];
    steps.push(s);
    // 3. Digit modules.
    let mut s = step("Build the five digit modules");
    s.text.push(format!("Each finger is one module: knuckle block, three phalanges, their pads and shells, its pins and its tendons; the thumb module is the CMC yoke and three links. Per phalanx: press the FSR 400 into its pocket on the distal cores (tail along its channel), press the TPU pad's pegs into the core, then drop the dark shell's boss into its socket: the magnets hold it (G2, no screw, nothing on the back). Pin the joints distal to proximal: each 3 mm dowel goes in through the running side and presses into the press side until flush. Then wrap each knotted line three turns round its steel termination pin ({knot_pins} pins in all, pressed across the phalanx) and tie the knot in its pocket (C3, no glue). Leave the free ends long (800 mm)."));
    for d in FINGERS.iter().map(|d| d.name).chain(std::iter::once("thumb")) {
        let segs: Vec<&crate::parts::Seg> = hand.segs.iter().filter(|s| s.link.starts_with(&format!("{d}_"))).collect();
        let mut pins_txt = Vec::new();
        for sg in segs.iter().rev() {
            if let Some(j) = &sg.joints[1] {
                let jj = m.joint(j);
                pins_txt.push(format!("{j} 3 x {:.0} mm ({})", pin_len(j), fit_text(j)));
                s.hardware.push(format!("3 x {:.0} mm dowel ({j})", pin_len(j)));
                s.moving.push(j.clone());
                let _ = jj;
            }
        }
        s.text.push(format!("{d}: {}.", pins_txt.join("; ")));
        for sg in &segs {
            for p in parts_of(&sg.link) {
                let off = match hand.parts.iter().find(|q| q.name == p).map(|q| q.look) {
                    Some(Look::Shell) => link_vec(&sg.link, [0.0, 18.0, 0.0]),
                    Some(Look::Pad) => link_vec(&sg.link, [0.0, -14.0, 0.0]),
                    _ => [0.0; 3],
                };
                s.explode.push((p.clone(), off));
                s.parts.push(p);
            }
        }
    }
    for b in &hand.blocks {
        let jc = &b.joints[1];
        s.text.push(format!("{}: pin the {} to the block ({}, 3 x {:.0} mm: {}).", b.name, m.joint(jc).child, jc, pin_len(jc), fit_text(jc)));
        s.parts.push(b.name.clone());
        s.moving.push(jc.clone());
    }
    s.tools = vec!["small bench vise with soft jaws", "3 mm pin punch", "scissors", "fine tweezers"];
    s.hardware.push(format!("{knot_pins} x 3 mm dowel (tendon termination pins, 6 to 12 mm)"));
    s.hardware.push("5 x Interlink FSR 400".into());
    steps.push(s);
    // 4. Palm.
    let mut s = step("Plug the digit modules into the palm");
    for b in &hand.blocks {
        let jp = &b.joints[0];
        let jpp = m.joint(jp);
        s.text.push(format!("{}: set the block in its cap on the palm chassis and push the {} pin in from the dorsal side (3 x {:.0} mm: {}); range {:.0}..{:.0} deg.", b.name, jp, pin_len(jp), fit_text(jp), jpp.limits[0], jpp.limits[1]));
        s.moving.push(jp.clone());
        s.explode.push((b.name.clone(), link_vec(&b.link, [0.0, 0.0, 15.0])));
        if pin_len(jp) > 0.0 {
            s.hardware.push(format!("3 x {:.0} mm dowel ({jp})", pin_len(jp)));
        }
    }
    s.text.push("Feed each digit's lines through the palm's guides to its hole in the sheath exit plate (holes below). A digit comes out again by pushing its one pin out and unhooking its lines at the spools.".into());
    for (name, hole, _) in &hand.palm_lines {
        s.text.push(format!("{name}: exit hole at ({:.1}, {:.1}, {:.1}) mm, palm frame.", hole[0], hole[1], hole[2]));
    }
    s.parts = vec!["palm_chassis".into()];
    s.tools = vec!["bench vise with soft jaws", "3 mm pin punch", "a 0.3 mm wire loop as a threader"];
    steps.push(s);
    // 5. Servo cartridge.
    let mut s = step("Build the forearm servo cartridge");
    s.text.push("Bolt the two spine halves through the bulkhead (four ISO 4762 M3x10 from the wrist half into the M3 nuts in the elbow half's traps). Slide each STS3215 into its bay by id, shaft outward, four ISO 4762 M2x6 through the bay ribs into the case. Drop each SC09 into its bay, ears on the seats, two ISO 4762 M2x8 into the inserts. Fit the two wrist ST3215 in the cradle (ISO 4762 M2x10, four each): W1 (id 17) radial, shaft up (dorsal), W2 (id 18) ulnar, shaft down (palmar).".into());
    s.text.push(format!("Spools: power the bus and set each row servo to the middle of its travel (STS3215 2048, SC09 512). STS3215: screw a spool_sts3215_hub to the horn disc (four ISO 10642 M2x6), stack the two drums on its boss with their zero marks facing the stop bar, and clamp the stack with the ISO 4762 M3x12 and washer. SC09: press a spool_sc09 on the spline and fit the horn screw. Groove 1 (next to the horn) takes the flexor or radial line, groove 2 the extensor or ulnar. 1 deg of spool is {:.3} mm of tendon; one spline tooth is {:.2} mm.", SPOOL_R * std::f64::consts::PI / 180.0, std::f64::consts::TAU * SPOOL_R / crate::forearm::SPLINE_TEETH));
    s.text.push("Screw the two stop bars on (ISO 4762 M2x8 into the inserts) and the two fans to the palmar elbow cover (ISO 4762 M3x8 into its inserts). The servo bank is now one cartridge: it comes out of the covers as a unit.".into());
    for b in bays() {
        let n = if b.kind == Kind::Sts { format!("sts3215_{:02}", b.id) } else { format!("sc09_{:02}", b.id) };
        s.explode.push((n, [b.row * 50.0, 0.0, 0.0]));
    }
    s.explode.push(("st3215_17".into(), [0.0, 40.0, 0.0]));
    s.explode.push(("st3215_18".into(), [0.0, -40.0, 0.0]));
    s.explode.push(("forearm_spine_elbow".into(), [0.0, 0.0, -40.0]));
    s.parts = vec!["forearm_spine_wrist".into(), "forearm_spine_elbow".into(), "spool_sts3215_hub".into(), "spool_sts3215_drum".into(), "spool_sc09".into(), "stop_bar_radial".into(), "stop_bar_ulnar".into()];
    s.moving = (1..=16u32).map(|i| format!("servo {i}")).collect();
    s.tools = vec!["2.0 and 2.5 mm hex keys (M2 and M3 ISO 4762), 1.3 mm for the ISO 10642 M2", "laptop with the bring-up tool"];
    steps.push(s);
    // 6. Wrist.
    let mut s = step("Join hand and forearm at the wrist");
    s.text.push(format!("Pin the wrist cross into the wrist half's fork (wrist_flex, 3 x {:.0} mm: {}), then the palm's lugs onto the cross (wrist_dev, 3 x {:.0} mm: {}). Screw the horn arms to the wrist servos' horn discs (ISO 10642 M2x6, four each). With id 17 at {:.1} deg and id 18 at {:.1} deg (wrist straight), fit the two pushrods (M3 rod, a ball link at each end, {:.1} mm (W1) and {:.1} mm (W2) between ball centres) on the ball studs, each held by an ISO 10511 M3 nyloc nut.", pin_len("wrist_flex"), fit_text("wrist_flex"), pin_len("wrist_dev"), fit_text("wrist_dev"), horn_home(0), horn_home(1), rod(0), rod(1)));
    s.parts = vec!["wrist_cross".into(), "horn_arm_w1".into(), "horn_arm_w2".into()];
    s.moving = vec!["wrist_flex".into(), "wrist_dev".into()];
    s.explode = vec![("wrist_cross".into(), [0.0, 0.0, 20.0]), ("palm_chassis".into(), [0.0, 0.0, 45.0]), ("pin wrist_flex".into(), [30.0, 0.0, 0.0]), ("pin wrist_dev".into(), [0.0, 30.0, 0.0]), ("horn_arm_w1".into(), [0.0, 20.0, 0.0]), ("horn_arm_w2".into(), [0.0, -20.0, 0.0])];
    s.hardware = vec![format!("3 x {:.0} mm dowel", pin_len("wrist_flex")), format!("3 x {:.0} mm dowel", pin_len("wrist_dev")), "4 x M3 ball stud + ball link, 4 x ISO 10511 M3 nyloc".into(), "2 x M3 rod".into(), "8 x ISO 10642 M2x6".into()];
    s.tools = vec!["bench vise with soft jaws", "3 mm pin punch", "5.5 mm wrench", "calipers"];
    steps.push(s);
    // 7. Sheaths and tendons.
    let mut s = step("Sheaths and tendons");
    s.text.push("Cut each sheath (PTFE liner inside a steel spring, C5) square to its length below. Seat one end in the palm's exit plate, run it through the wrist beside the cross and seat the other end in its stop bar seat (spring in the 3.4 mm counterbore, liner in the 2.1 mm one). Thread each tendon through its sheath.".into());
    for sh in &sheaths {
        s.text.push(format!("{}: id {}, groove {}, {} mm.", sh["line"].as_str().unwrap_or(""), sh["servo_id"], sh["groove"], sh["length_mm"]));
    }
    s.text.push("Tension (glue-free, C3, C13): with the joint held straight and the servo at its zero, wrap the flexor three turns in groove 1 and tie it through the drum's anchor hole, the knot in the spline-side pocket; the extensor in groove 2 the opposite way. Loosen the M3 that clamps the stack, turn each drum tooth by tooth until the line is taut (about 10 N: the line deflects 5 mm under a 0.5 kg pull at mid span over 100 mm, or read it from the servo's load), and tighten. Order: thumb, index, middle, ring, little. Recheck after the first hour; the line settles.".into());
    s.moving = m.servo_order().iter().filter(|j| j.servo.unwrap_or(0) <= 16).map(|j| j.name.clone()).collect();
    s.tools = vec!["sharp blade or tube cutter", "ruler", "scissors", "2.5 mm hex key"];
    s.hardware = vec![format!("PTFE 1 x 2 mm and 2 x 3.2 mm steel spring, {:.1} m of each", sheath_total / 1000.0), format!("UHMWPE line 0.5 mm, about {:.0} m", (tendon_total / 1000.0).ceil())];
    steps.push(s);
    // 8. Board.
    let b = crate::board::board();
    let mut s = step("Carrier board and wiring");
    s.text.push(format!("Fix the {:.0} x {:.0} mm carrier board to the four standoffs under the elbow half (ISO 4762 M3x8 into the inserts), parts facing palmar, USB toward the elbow. Run the servo buses: fingers (ids 1..12), thumb (13..16), wrist (17, 18), daisy-chained along each row with the short leads; the fans on their header; supply leads 16 AWG to the screw terminal (6 V 20 A).", b.width, b.height));
    s.parts = vec!["forearm_spine_elbow".into()];
    s.hardware = vec!["4 x ISO 4762 M3x8".into(), "servo leads (Waveshare 5264 for the SC09, the STS3215's own leads)".into(), "16 AWG supply leads".into()];
    s.explode = vec![("carrier_board".into(), [0.0, -40.0, 0.0])];
    s.tools = vec!["2.5 mm hex key", "wire strippers"];
    steps.push(s);
    // 9. Covers and bellows.
    let mut s = step("Covers and wrist bellows");
    s.text.push("Slide the wrist bellows over the forearm end first (forearm cuff bead into the forearm covers' groove later, palm cuff over the palm collar until its bead clicks into the groove). Clip the four forearm covers on (tabs at the elbow, mid and wrist ends), fixed with ISO 4762 M2 screws into inserts from the palmar side. Fit the palm cover over the chassis (four ISO 4762 M2x6 from the palm side into its inserts), then press the palm pad's pegs home. Nothing shows on the back of the hand.".into());
    let mut covers: Vec<String> = hand.parts.iter().filter(|p| p.name.starts_with("forearm_cover") || p.name == "palm_cover" || p.name == "palm_pad").map(|p| p.name.clone()).collect();
    for c in &covers {
        let p = hand.parts.iter().find(|q| &q.name == c).unwrap();
        let mesh = &meshes[c];
        let ctr = home[&p.link].point(mesh.bounds().centre());
        let dir = if c == "palm_pad" { [0.0, -1.0, 0.0] } else if c == "palm_cover" { [0.0, 1.0, 0.0] } else { unit([ctr[0], ctr[1], 0.0]) };
        s.explode.push((c.clone(), scale(dir, 40.0)));
    }
    s.explode.push(("wrist_bellows".into(), [0.0, 0.0, -30.0]));
    covers.push("wrist_bellows".into());
    s.parts = covers;
    s.hardware = vec!["ISO 4762 M2 screws (see the hardware list)".into()];
    s.tools = vec!["2.0 mm hex key"];
    steps.push(s);
    // 10. Check.
    let mut s = step("First power-up");
    s.text.push("With the current limit on (firmware default: 110 N for 2 s, 55 N sustained, derating from 60 C), sweep each joint alone from the bring-up tool over its range at low speed and listen for rubbing. Then run the power grasp pose and a pinch of the thumb against each fingertip; check each FSR reads.".into());
    s.moving = m.joints.iter().map(|j| j.name.clone()).collect();
    steps.push(s);
    // ---------------- Write.
    let js: Vec<Value> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            json!({
                "step": i + 1,
                "title": s.title,
                "text": s.text,
                "parts": s.parts,
                "tools": s.tools,
                "hardware": s.hardware,
                "moving_parts": s.moving,
                "exploded_offsets_mm_hand_frame": s.explode.iter().map(|(n, v)| json!({"name": n, "offset": v})).collect::<Vec<_>>(),
            })
        })
        .collect();
    let doc = json!({
        "title": "HandKit assembly plan",
        "frame": "exploded offsets in the hand frame at home, mm: +Z distal, +Y dorsal, +X radial",
        "hardware": hardware,
        "sheaths": sheaths,
        "pushrods_mm_between_ball_centres": {"w1": rod(0), "w2": rod(1)},
        "steps": js,
    });
    crate::io::json_pretty(&adir.join("steps.json"), &doc);
    let mut md = String::new();
    let _ = writeln!(md, "# HandKit assembly plan\n\nGenerated by `handkit-cad` (handkit/cad/src/docs.rs) from the built parts; steps.json carries the same steps with exploded offsets for each part. Hand frame: +Z distal, +Y dorsal, +X radial, right hand.\n");
    let _ = writeln!(md, "## Hardware\n\n| Item | Qty | BOM line |\n|---|---|---|");
    for h in &hardware {
        let _ = writeln!(md, "| {} | {} | {} |", h["item"].as_str().unwrap_or(""), match &h["qty"] { Value::String(s) => s.clone(), v => v.to_string() }, h["bom"].as_str().unwrap_or(""));
    }
    let _ = writeln!(md, "\nPrinted parts: see docs/handkit/cad/README.md and the plates in docs/handkit/cad/plates.\n");
    for (i, s) in steps.iter().enumerate() {
        let _ = writeln!(md, "## {}. {}\n", i + 1, s.title);
        for t in &s.text {
            if t.contains(": ") && (t.starts_with("id ") || t.contains(" mm.") || t.starts_with("plates/")) {
                let _ = writeln!(md, "- {t}");
            } else {
                let _ = writeln!(md, "{t}\n");
            }
        }
        if !s.parts.is_empty() && s.parts.len() < 30 {
            let _ = writeln!(md, "\nParts: {}.", s.parts.join(", "));
        } else if !s.parts.is_empty() {
            let _ = writeln!(md, "\nParts: all {} printed parts.", s.parts.len());
        }
        if !s.tools.is_empty() {
            let _ = writeln!(md, "Tools: {}.", s.tools.join(", "));
        }
        if !s.hardware.is_empty() {
            let _ = writeln!(md, "Hardware: {}.", s.hardware.join(", "));
        }
        if !s.moving.is_empty() {
            let _ = writeln!(md, "Moving: {}.", s.moving.join(", "));
        }
        let _ = writeln!(md);
    }
    crate::io::write(&adir.join("steps.md"), md.as_bytes());
    readme(hand, meshes, grown, checks, exported, out);
}

fn f(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(f64::NAN)
}

fn readme(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, grown: &BTreeMap<String, GrowSpec>, checks: &Value, exported: &Value, out: &Path) {
    let mut r = String::new();
    let sum = &checks["summary"];
    let _ = writeln!(r, "# HandKit CAD\n");
    let _ = writeln!(r, "Every printed part of the HandKit hand and forearm at 50th percentile adult male size (SPEC section 2), with the ranges of motion of SPEC section 3. Structural cores are grown by `viaform-generative`, dorsal shells and covers carry a graded Voronoi lattice, pads are TPU 95A. Written by the `handkit-cad` crate (handkit/cad).\n");
    let _ = writeln!(r, "![home](preview/home_back.png)\n");
    let _ = writeln!(r, "## Rebuild\n\n```sh\nexport CARGO_TARGET_DIR=$PWD/target/hk-cad\ncargo run --release -p handkit-cad -- --grow      # studies (cached in target/hk-cad/grow-cache), parts, checks, exports\npython3 handkit/cad/scripts/slice.py docs/handkit/cad   # Bambu Studio CLI: time and grams per plate\n/Applications/Blender.app/Contents/MacOS/Blender -b -P handkit/cad/scripts/preview.py   # preview PNGs\n```\n\nWithout `--grow` the cached study results are reused; a part whose study is not cached is built from its full design space. `--only a,b` limits the studies, `--grow-only` stops after them.\n");
    let _ = writeln!(r, "## Files\n");
    let _ = writeln!(r, "- `parts/<part>.stl`, `parts/<part>.3mf`: each part in print orientation, centred on a 256 x 256 bed.");
    let _ = writeln!(r, "- `plates/plate_petg_NN.3mf`, `plates/plate_tpu_NN.3mf`: packed 256 x 256 plates; `*.gcode.3mf` are the sliced projects; `plates/presets` the flattened Bambu presets.");
    let _ = writeln!(r, "- `assembly_home.glb`, `assembly_power_grasp.glb`, `assembly_*.obj` + `.mtl`: the full assembly (every mesh decimated to 0.03 mm) with the bought parts (servos, fans, board, steel pins, FSRs), in the hand frame (mm). `assembly_*_light.glb`: the light set for the ViaForm apps and the simulation (GLB only), 4 k to 25 k triangles a printed part (60 k for the Voronoi shells), 5 k a bought part, under 50 MB; `handkit_assembly.step` holds its own quadric copy of each printed part (1.5 k to 6 k triangles) as planar B-rep faces. The wrist bellows is bent with the wrist in every posed file (rule in assembly.json, `skinned`).");
    if let Some(a) = exported["assemblies"].as_array() {
        for x in a {
            let _ = writeln!(r, "  - `{}`: {} triangles, GLB {:.1} MB, OBJ {:.1} MB.", x["file"].as_str().unwrap_or(""), x["triangles"], f(x, "glb_bytes") / 1e6, f(x, "obj_bytes") / 1e6);
        }
    }
    let _ = writeln!(r, "- `handkit_assembly.step`: STEP of the printed parts at home (MANIFOLD_SOLID_BREP of planar ADVANCED_FACEs, written by handkit-cad); `handkit.sc`: the SolidCraft design with every joint (revolute, with limits).");
    let _ = writeln!(r, "- `assembly.json`: parts, masses, inertias, occurrences at both poses, joints, links, plates. `handkit/spec.json`: SPEC sections 2 to 6 as numbers plus masses, SI inertias about each COM and joint origins. Link masses: printed parts as walls plus infill (1.2 mm skin solid, 15 % PETG or 20 % TPU inside) plus bought parts at catalogue mass (assembly.json `bought`); checks.json `mass_properties` fails if a link differs from the sum of its parts by more than 10 %, if a tensor is not finite or valid, or if a pin mesh is empty.");
    let _ = writeln!(r, "- `studies/*.json`: each generative study as run; `grown/*.stl`: the engine's own surface of each result.");
    let _ = writeln!(r, "- `voronoi/voronoi_pattern.svg`, `voronoi_mask.png`, `voronoi_height.png`: the flat tileable pattern (120 mm, cells 6 to 10 mm, 1.8 mm struts); `voronoi/lattices.json`: cells per surface.");
    let _ = writeln!(r, "- `checks.json`, `slice.json`: verification records. `preview/*.png`: Blender renders.\n");
    // Parts table.
    let _ = writeln!(r, "## Parts\n\n| Part | Material | Copies | Solid mass g | Print size mm | Walls p1 mm | Bodies |\n|---|---|---|---|---|---|---|");
    let prow: BTreeMap<String, &Value> = checks["parts"].as_array().map(|a| a.iter().map(|p| (p["part"].as_str().unwrap_or("").to_string(), p)).collect()).unwrap_or_default();
    let mut total = 0.0;
    for p in &hand.parts {
        let mass = meshes[&p.name].volume() * crate::export::density(p.material);
        let n = hand.places[&p.name].len().max(p.qty);
        total += mass * n as f64;
        let c = prow.get(&p.name);
        let size = c.and_then(|c| c["print_size_mm"].as_array()).map(|a| a.iter().map(|x| format!("{:.0}", x.as_f64().unwrap_or(0.0))).collect::<Vec<_>>().join(" x ")).unwrap_or_default();
        let _ = writeln!(r, "| {} | {} | {} | {:.1} | {} | {:.2} | {} |", p.name, p.material, n, mass, size, c.map(|c| f(c, "wall_p1_mm")).unwrap_or(f64::NAN), c.map(|c| c["bodies"].to_string()).unwrap_or_default());
    }
    let _ = writeln!(r, "\nAll printed parts, solid: {:.0} g. Sliced (walls and infill), see below.\n", total);
    // Generative.
    let _ = writeln!(r, "## Generative design\n\nLeast mass at a safety factor of 2 on PETG knocked down for FDM (45 MPa x 0.6 = 27 MPa allowable, E = 2.0 GPa x 0.9, 1.27 g/cm3), 45 deg overhang limit along each part's build direction, deflection capped at 0.35 mm. Loads (SPEC 4R and R3 C2): the STS3215 tendon cap of 110 N with 10 N pretension on the antagonist (the firmware's 2 s peak; 55 N sustained), 10 N grip at the pad, 5 N side push, 20 N power grasp on the palm, the wrist carrying 1 kg at the palm, and a 1 m drop as a 100 g body deceleration (4.43 m/s stopped over 10 mm of pad, shell and arm give).\n");
    let _ = writeln!(r, "| Part | Grown mass g | Max stress MPa | Limit MPa | SF on 27 MPa | Max deflection mm | Feasible | Time s |\n|---|---|---|---|---|---|---|---|");
    for (n, g) in grown {
        match g.result.as_ref() {
            Some(res) => {
                let s = &res.summary;
                let _ = writeln!(r, "| {} | {:.1} | {:.2} | {:.1} | {:.2} | {:.3} | {} | {:.0} |", n, f(s, "mass_g_as_built_voxels"), f(s, "max_stress_mpa"), f(s, "stress_limit_mpa"), f(s, "safety_factor_on_knocked_down_yield"), f(s, "max_displacement_mm"), s["feasible"], f(s, "seconds"));
            }
            None => {
                let _ = writeln!(r, "| {n} | not grown (full design space used) | | | | | | |");
            }
        }
    }
    let _ = writeln!(r);
    // Checks.
    let _ = writeln!(r, "## Verification\n");
    let _ = writeln!(r, "- Meshes: {} parts, all manifold: {}, all single body: {}, all fit the 256 bed: {}.", sum["parts"], sum["all_manifold"], sum["all_single_body"], sum["all_fit_256_bed"]);
    let thin: Vec<String> = checks["parts"].as_array().map(|a| a.iter().filter(|p| f(p, "wall_p1_mm") < 0.8).map(|p| format!("{} ({:.2} mm)", p["part"].as_str().unwrap_or(""), f(p, "wall_p1_mm"))).collect()).unwrap_or_default();
    let _ = writeln!(r, "- Walls: inward ray march from about 4000 surface points per part; 1st percentile under 0.8 mm (two 0.4 mm lines): {}.", if thin.is_empty() { "none".into() } else { thin.join(", ") });
    let _ = writeln!(r, "- Pins: bores measured on the model by 16 rays every 0.5 mm along each pin line: all within 0.02 mm of {:.2} (press) or {:.2} (slip) as set by fits.json: {}; every joint has one press part and at least one slip part: {}.", crate::parts::press_bore(), crate::parts::slip_bore(), sum["pins_pass"], sum["every_joint_has_press_and_slip"]);
    let _ = writeln!(r, "- Range of motion: joint pairs swept over grids of their ranges (surface points of one link against the other's exact shape, both ways); pass at {} mm (surfacing tolerance): {}.", sum["mesh_tolerance_mm"], sum["rom_pass"]);
    if let Some(a) = checks["rom_sweeps"].as_array() {
        for s in a {
            let _ = writeln!(r, "  - {}: {} poses, worst penetration {:.2} mm ({} / {}).", s["sweep"].as_str().unwrap_or(""), s["poses"], f(s, "max_penetration_mm"), s["worst_parts"][0].as_str().unwrap_or("-"), s["worst_parts"][1].as_str().unwrap_or("-"));
        }
    }
    if let Some(a) = checks["abduction_clearance"].as_array() {
        for s in a {
            let res: Vec<String> = s["results"].as_array().map(|x| x.iter().map(|y| format!("{:.1} deg each at MCP {:.0}", f(y, "free_toward_each_other_deg_each"), f(y, "mcp_deg"))).collect()).unwrap_or_default();
            let _ = writeln!(r, "  - {} and {} abducted toward each other: free to {}.", s["pair"][0].as_str().unwrap_or(""), s["pair"][1].as_str().unwrap_or(""), res.join(", "));
        }
    }
    let _ = writeln!(r, "- Thumb opposition (pad to pad, joint search within the limits): {}.", sum["opposition_pass"]);
    let st = &checks["static_clearance"];
    let _ = writeln!(r, "- Static clearance at home (every printed occurrence against every other and against every bought part, {} pairs whose boxes meet, sampled points against exact shapes, both ways, {} mm tolerance): {}.", st["pairs_tested"], f(st, "tolerance_mm"), st["pass"]);
    for (k, label) in [("printed_vs_printed", "printed"), ("bought_vs_printed", "bought")] {
        if let Some(a) = st[k].as_array() {
            for x in a.iter().take(25) {
                let _ = writeln!(r, "  - {label}: {} / {}: {:.2} mm.", x["a"].as_str().unwrap_or(""), x["b"].as_str().unwrap_or(""), f(x, "depth_mm"));
            }
            if a.len() > 25 {
                let _ = writeln!(r, "  - and {} more {label} pairs (checks.json).", a.len() - 25);
            }
        }
    }
    if let Some(a) = checks["thumb_opposition"].as_array() {
        for s in a {
            let _ = writeln!(r, "  - {}: gap {:.2} mm, digit penetration {:.2} mm.", s["finger"].as_str().unwrap_or(""), f(s, "pad_gap_mm"), f(s, "digit_penetration_mm"));
        }
    }
    let dfm = &checks["dfm"];
    let _ = writeln!(r, "- DFA / DFM / ID checklist (docs/handkit/research/dfa-dfm-id.md 5.1): {} red, {} not computed yet.", dfm["red"], dfm["not_computed"]);
    if let Some(a) = dfm["items"].as_array() {
        for it in a {
            let _ = writeln!(r, "  - {} {}: {} (target: {}).", it["id"].as_str().unwrap_or(""), it["check"].as_str().unwrap_or(""), it["status"].as_str().unwrap_or(""), it["target"].as_str().unwrap_or(""));
        }
    }
    let sc = &exported["solidcraft"];
    let _ = writeln!(r, "- SolidCraft: assembly {}; .sc round trip (reopened, components and joints compared): {}. SolidCraft's own STEP export {}; `handkit_assembly.step` is written by handkit-cad as planar-face B-reps ({} parts, {} triangles). Details in solidcraft.json.", sc["assemble"], sc["round_trip"], if sc.get("step").is_some() { "worked".to_string() } else { format!("refused: {}", sc["step_error"]) }, sc["step_faceted"]["breps"], sc["step_faceted"]["triangles"]);
    let slice: Option<Value> = std::fs::read(out.join("slice.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    match slice {
        Some(s) => {
            let _ = writeln!(r, "- Slicing ({}): {} h, {} g in all (PETG {} g, TPU {} g).\n", s["printer"].as_str().unwrap_or(""), s["total_hours"], s["total_grams"], s["petg_grams"], s["tpu_grams"]);
            let _ = writeln!(r, "| Plate | Material | Time h | Grams | Support features |\n|---|---|---|---|---|");
            if let Some(a) = s["plates"].as_array() {
                for p in a {
                    let _ = writeln!(r, "| {} | {} | {} | {} | {} |", p["plate"].as_str().unwrap_or(""), p["material"].as_str().unwrap_or(""), p["time_h"], p["grams"], p["support_features"]);
                }
            }
        }
        None => {
            let _ = writeln!(r, "- Slicing: not run yet (scripts/slice.py).");
        }
    }
    let _ = writeln!(r, "\n## Design notes\n");
    for n in [
        "Joints are pin hinges: the parent's rounded cap turns in the child's scoop with a 0.6 mm gap, the child's tongue (drum plus neck) runs in the parent's slot, so neighbours nest at every angle. Each part's cuts include its neighbours swept over their ranges; the ROM check then measures the surfaced meshes.",
        "Actuation (SPEC 4R): 11 STS3215 flexors in two rows in the forearm turning two-drum splined spools (7.5 mm groove radius), 5 SC09 abductions in the same rows, 2 STS3215 at the wrist end driving the wrist through pushrods (W1 to a lever on the cross, W2 to a lever on the palm). Pulleys: MCP 7, PIP and thumb IP 6, DIP crossed loop 6 / 4.5, abduction 5, thumb CMC 3.3 mm. Sheaths: PTFE liner in a steel spring, seated in the stop bars over the spools and in the palm's exit plate. The carrier board (docs/handkit/pcb) sits on the palmar tray, USB toward the elbow; two 40 x 10 mm fans blow through the palmar elbow cover.",
        "Look (Figure-like, iterated on preview renders): dark matte PETG shells with a graded Voronoi lattice on the dorsal faces only, grey TPU 95A pads; phalanges taper with a rounded section and a dorsal crown (the crown grows the outline only, so no core feature moves); a thick thumb metacarpal and a broad distal pad; the palm 86 mm across the knuckles with a rounded dorsal crown, a flat palmar face, thenar and hypothenar eminences and a palmar pad under the MCP heads; the forearm is an oval (superellipse exponent 3.2 over the servo rows easing to 2.2 at the wrist, about 116 x 104 mm over the rows, it cannot be the 95 x 75 mm of a human forearm with 18 servos in two rows inside) that tapers to 64 mm at the wrist and ends in a soft dome at the elbow, with solid bands round the cover screw bosses; a TPU bellows covers the whole wrist mechanism from the forearm's end to a collar on the palm.",
        "Wrist bellows: 1.0 mm TPU 95A wall, 6 mm convolutions 0.9 mm deep (flanks under 45 deg, prints upright without supports), a bead at each cuff snapped into a groove in the forearm covers and in the palm collar. It is flexible: it is left out of the rigid ROM sweeps, and the posed exports bend it with the wrist.",
        "Clearance pass (R4): finger skins sit 0.4 mm off their cores (the 0.4 +/- 0.1 mm seam of dfa-dfm-id.md), the palm keeps 0.25 mm and its cover and pad are cut by the chassis itself; the forearm covers are opened at the wrist end and no longer wrap the palm's sweep, the spine halves stay 0.6 mm inside them, the wrist fork's tines are back in the spine (the palm envelope carve had removed them), a low palmar blister clears the W2 horn arm, horn arms are flat on the horn face, the fans have 0.3 mm air, and the knuckles and palm chassis are cleared of the proximal tongues', the thumb metacarpal's and the cross's sweeps. The palm pad is dimpled where the closed fist lands.",
        "Fit test coupon (`fit_coupon`, plate 1): print it first. It carries 13 vertical and 13 horizontal holes from 2.80 to 3.40 mm (notch at 3.00), the M2 and M3 insert holes and the M2 and M3 clearance holes. Write the measured press and slip offsets into `handkit/cad/fits.json`; every pin bore in the kit is regenerated from them.",
    ] {
        let _ = writeln!(r, "- {n}");
    }
    let _ = writeln!(r, "\n## Standards and research rules applied\n\nRule ids from `docs/handkit/research/design-rules.md` (R3, SPEC 4S).\n");
    for n in [
        "A1: hand length 190 mm and breadth 86 mm (the palm now measures 86 across the knuckles).",
        "A3: two separate MCP axes, abduction 15 mm proximal of flexion.",
        "A6: thumb CMC on two skewed axes, 70 deg apart and 9 mm along the metacarpal, not one orthogonal yoke.",
        "A7: thumb IP pin tilted 7 deg, so the pad rolls toward the fingers as it flexes.",
        "B1: pin fits from the printed coupon, through `fits.json` (press 0.00, slip +0.30 until measured).",
        "B2: holes then drilled 2.9 mm (press) and 3.1 mm (running); noted on each part.",
        "B3: pin axes vertical on the phalanges and knuckles (each part's print orientation).",
        "B4: lug and boss minimums for 3 mm pins; spools and hubs at 100 % infill.",
        "B6: bronze sleeves (3 x 5 x 4 mm) pressed into the running side of every MCP.",
        "C2: two tension caps, 110 N for up to 2 s and 55 N sustained (firmware); the parts are grown for 110 N + 10 N.",
        "C3: no knot alone: each line wraps three turns round a steel pin before its knot pocket.",
        "C4: pulley D/d of 13 or more for the 0.5 mm line; the smallest groove is the 3.3 mm CMC pulley.",
        "C5: sheaths are a PTFE liner inside a steel spring (compression members), seated in spring and liner counterbores.",
        "C6: tendons run on steel pins and in PTFE, never on bare printed plastic at a joint.",
        "C12: the PIP pair crosses the MCP on equal 3.5 mm idler grooves, palmar and dorsal.",
        "C13: STS3215 spool as a hub and two splined drums: loosen the M3, turn a drum one tooth (0.98 mm of tendon), tighten.",
        "C14: DIP as a closed crossed loop on 6 mm (distal) and 4.5 mm (PIP) drums: DIP = 0.75 PIP.",
        "D1, D3: the 13 STS3215 stay in a ventilated forearm bay with two fans; derate at 60 and 65 C in firmware (spec.json).",
        "D4: STS3215 hub on the horn disc by four ISO 10642 M2 countersunk screws (pattern to check on your disc).",
        "E1: metric ISO parts only: ISO 4762 socket heads, ISO 10642 countersunk, ISO 4032 nuts, ISO 7089 washers, ISO 8734 dowel pins.",
        "E2: heat-set inserts in CNC Kitchen hole sizes (M2 3.2 x 3.0, M3 4.0 x 5.7), one hole size per insert across the kit.",
        "E3: no screws on the back of the hand: the shells' screws come from the palm side, the palm cover's from below into inserts.",
        "F1: an FSR 400 on each fingertip core in a 0.45 mm pocket with a tail channel, pressed by a TPU dome on the pad's inside.",
        "Hole compensation: modelled sizes are nominal plus the coupon offset; insert holes are not compensated (the insert maker's sizes are for printed holes).",
        "Walls: 0.8 mm minimum (two 0.4 mm lines) checked on every part; layer orientation chosen per part so tendon and pin loads run along the strands.",
    ] {
        let _ = writeln!(r, "- {n}");
    }
    let _ = writeln!(r, "\n## R3 items not applied, and why\n");
    for n in [
        "D6 (SC09 abductions in the palm with ball-link pushrods, AmazingHand style): not applied. The palm at human size is 27 mm thick and its interior carries the 22 tendon paths from the sheath plate to the knuckles; four SC09 (23.2 x 12 x 25.5 mm) need 25.5 mm along their shafts or two stacked layers, and the levers need the shafts along x or y. The SC09 stay in the forearm rows. No AmazingHand geometry is used, so no attribution is needed.",
        "Hollow 22 mm gimbal wrist on 693ZZ: not done; the wrist is still the two-pin cross with pushrods, now covered by the bellows.",
        "Barrel adjusters at the sheath stops (C13 fine adjust): no room for 32 adjusters on the stop bars; the splined spool's 0.98 mm steps are the only adjustment.",
        "C7, C8 (sheaths fixed at a forearm plate and a palm plate, 15 mm bend radius, 20 mm in the wrist): the sheaths end in the stop bars over the spools, with a 90 deg turn into each seat that is tighter than 15 mm. A plate needs a different forearm layout (all spools on one face, D2).",
        "B7 (MCP pop-out on overload) and moving the C14 pulleys: not done.",
    ] {
        let _ = writeln!(r, "- {n}");
    }
    let _ = writeln!(r, "\n## Assembly and manufacturing (DFA / DFM)\n");
    for n in [
        "Applied: each digit is a module (knuckle, phalanges, pads, shells, pins, tendons) that goes into the palm on one abduction pin; the forearm's servos, spools and stop bars form one cartridge on the two spine halves; fasteners are ISO M2 and M3 only (ISO 4762, ISO 10642, ISO 4032, ISO 10511), into heat-set inserts or nuts, no thread-forming screws; one hex-key set (1.3, 2.0, 2.5 mm); finger shells held by magnet pairs on a locating boss, no screw on the back of the hand; tendon ends wrapped on steel pins then knotted in pockets, spools tensioned by splined drums: no glue anywhere (checks.json, dfm.glue_count); a printed fit coupon; assembly steps top-down by module.",
        "Not yet applied: the digit modules still hang on a pressed dowel, not one or two screws with a keyed seat; part numbers are not embossed; horizontal holes are round (drilled to size, B2), not teardrops; no chamfers on bed faces; the cosmetic forearm and palm covers still use M2 screws into inserts (on the palmar side), not snaps; no keyed one-way features beyond the hinge geometry; no assembly jigs (tendon tension gauge, spool zeroing jig) yet. Against docs/handkit/research/dfa-dfm-id.md: the kit uses ISO M2 and M3 (the SC09 ears and the STS3215 case and horn holes are M2), not the M2.5 ISO 4762 plus M3 ISO 7380 pair; the screw count, dowel lengths, part count, termination drum (3 mm pin, not a 4 mm grooved drum with a lidded loop pin), seams, G2 blends, finger module dovetail and sheath block, captive-screw cartridge and print-pause magnets are open. The checklist in checks.json (dfm.items) marks each one.",
    ] {
        let _ = writeln!(r, "- {n}");
    }
    let _ = writeln!(r, "\n## Not verified\n\n- Nothing has been printed or assembled; fits, friction, tendon routing and pretension are from the model only.\n- The FEA is the generative engine's voxel solution on each part alone with idealised loads; contact between parts, pin bending, layer adhesion beyond the 0.6 knockdown, creep and fatigue are not modelled.\n- Masses in the parts table are solid; the sliced grams are what the printer lays down.\n- The servo and fan models are from published outline sizes (the STS3215 case holes and horn pattern are assumed); the carrier board is the PCB workstream's own model.\n- The bellows is checked at home only; at the wrist extremes it is assumed to fold over the levers.\n- Sheaths, tendons and servo leads are not modelled as routed parts yet.\n");
    crate::io::write(&out.join("README.md"), r.as_bytes());
}
