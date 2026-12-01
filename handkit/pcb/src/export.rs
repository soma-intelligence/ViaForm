//! Writes every output of the board into `docs/handkit/pcb`.

use crate::{design, gcheck, render, silk, step, wiring, zipw};
use serde_json::{json, Value};
use std::path::Path;
use viaform_pcb::{fab, Session};

fn w(path: &Path, body: impl AsRef<[u8]>) {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).expect("create dir");
    }
    std::fs::write(path, body).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

/// Fabrication files with the names JLCPCB and PCBWay recognise (Protel extensions).
pub fn fab_files(s: &Session) -> Vec<(String, Vec<u8>)> {
    let p = &s.project;
    let base = "HandKit_Carrier";
    let mut files = vec![];
    for (name, body) in fab::gerbers(p) {
        // The engine's own silk layers (since 2026-11-27) are replaced by silk.rs below.
        if name.contains("_SilkS") {
            continue;
        }
        let ext = [("F_Cu", "GTL"), ("B_Cu", "GBL"), ("F_Mask", "GTS"), ("B_Mask", "GBS"), ("F_Paste", "GTP"), ("B_Paste", "GBP"), ("Edge_Cuts", "GKO")]
            .iter()
            .find(|(k, _)| name.ends_with(&format!("-{k}.gbr")))
            .map(|x| x.1)
            .unwrap_or("gbr");
        files.push((format!("{base}.{ext}"), body.into_bytes()));
    }
    files.push((format!("{base}.GTO"), silk::gerber(p, false).into_bytes()));
    files.push((format!("{base}.GBO"), silk::gerber(p, true).into_bytes()));
    for (name, body) in fab::drills(p) {
        let kind = if name.ends_with("-NPTH.drl") { "NPTH" } else { "PTH" };
        files.push((format!("{base}-{kind}.drl"), body.into_bytes()));
    }
    files.sort();
    files
}

fn stats(s: &mut Session) -> Value {
    let p = &s.project;
    let pads: usize = p.board.footprints.iter().map(|f| f.pads.len()).sum();
    let tht = p.board.footprints.iter().flat_map(|f| f.pads.iter()).filter(|q| q.drill.is_some()).count();
    let len: f64 = p.board.tracks.iter().map(|t| t.start.dist(t.end) / 1e6).sum();
    let zone_area: f64 = p.board.zones.iter().flat_map(|z| z.filled.iter()).map(|sh| viaform_pcb::geom::shape_area(sh) / 1e12).sum();
    json!({
        "board_mm": [design::BOARD_W, design::BOARD_H], "layers": 2, "thickness_mm": step::THICKNESS,
        "components": p.components.len(), "nets": p.nets.len(), "pads": pads, "tht_pads": tht, "smd_pads": pads - tht,
        "tracks": p.board.tracks.len(), "track_length_mm": (len * 10.0).round() / 10.0, "vias": p.board.vias.len(),
        "zones": p.board.zones.len(), "zone_fill_area_mm2": zone_area.round(),
        "holes_mounting": p.board.cutouts.len(),
    })
}

/// board.json for the CAD workstream, written from the placed board.
pub fn board_json(s: &Session) -> Value {
    let bodies = design::bodies();
    let pads = |r: &str| -> Vec<Value> {
        let c = s.project.components.iter().find(|c| c.reference == r).unwrap();
        let f = s.project.board.footprints.iter().find(|f| f.component == c.id).unwrap();
        f.pads.iter().map(|q| { let (x, y) = design::pad_at(s, r, &q.number); json!({"pad": q.number, "x": x, "y": y}) }).collect()
    };
    let conn = |r: &str, what: &str, access: &str| -> Value {
        let b = bodies.iter().find(|b| b.reference == r).unwrap();
        json!({"ref": r, "what": what, "x": b.cx, "y": b.cy, "body_w": b.w, "body_h": b.h, "height": b.part.height, "access": access, "pads": pads(r)})
    };
    let mut connectors = vec![
        conn("U1", "Raspberry Pi Pico 2 on two 1x20 female sockets, USB micro-B facing -x", "USB cable plugs in from the -x edge; the receptacle overhangs the board edge by about 0.3 mm; reset by unplugging"),
        conn("J1", "6 V 20 A input: two solder holes for 12 AWG leads, 2.6 mm drill, 10 mm apart (pad 1 + at y 21, pad 2 - at y 11); XT60 pigtail on the free end", "wires soldered from +z, leave toward +x; zip-tie them to the frame"),
        conn("J25", "e-stop logic input (NC contact to GND), JST XH 2-pin", "plugs from +z"),
    ];
    let servo_what = ["index chain ids 2-3 (STS3215)", "middle chain ids 5-6", "ring chain ids 8-9", "little chain ids 11-12", "thumb id 13 (STS3215)", "thumb chain ids 15-16", "wrist flex id 17", "wrist dev id 18", "palm cable: SC09 ids 1, 4, 7, 10, 14 (thumb bus), one 900 mm 5264 lead through the wrist bore"];
    for (i, r) in design::SERVO_REFS.iter().enumerate() {
        connectors.push(conn(r, &format!("servo bus 3-pin 2.50 mm (1 GND, 2 V+, 3 DATA), {}", servo_what[i]), "5264 housing plugs from +z, cable leaves toward +y (board bottom edge)"));
    }
    for r in ["J26", "J27"] {
        connectors.push(conn(r, "4-pin PC fan header (1 GND, 2 +5 V, 3 tach, 4 PWM), 5 V PWM fan in the servo bay", "fan plug from +z"));
    }
    let fsr = ["thumb", "index", "middle", "ring", "little"];
    for (i, r) in ["J20", "J21", "J22", "J23", "J24"].iter().enumerate() {
        connectors.push(conn(r, &format!("FSR 400 {} fingertip, JST XH 2-pin", fsr[i]), "plugs from +z"));
    }
    let mut tall: Vec<Value> = bodies
        .iter()
        .filter(|b| b.part.height >= 8.0)
        .map(|b| json!({"ref": b.reference, "what": b.part.description, "x": b.cx, "y": b.cy, "height": b.part.height}))
        .collect();
    tall.sort_by(|a, b| b["height"].as_f64().partial_cmp(&a["height"].as_f64()).unwrap());
    let max_top = bodies.iter().filter(|b| !b.bottom).map(|b| b.part.height).fold(0.0, f64::max);
    let holes: Vec<Value> = s
        .project
        .board
        .cutouts
        .iter()
        .map(|c| json!({"x": c.center.x as f64 / 1e6, "y": c.center.y as f64 / 1e6, "drill": 2.0 * c.radius as f64 / 1e6, "screw": "M3", "keepout_diameter": 7.0}))
        .collect();
    json!({
        "name": "HandKit carrier board",
        "status": "routed v3 for SPEC R3, palm connector J18 and two fan headers (2026-11-26), written by `cargo run --release -p handkit-pcb` from the placed board; positions are final unless this file changes",
        "units": "mm",
        "frame": "board top view, origin at the top-left corner of the outline, +x right, +y down (KiCad convention); z = 0 on the top copper face, +z up. The STEP file uses y up (y_step = -y).",
        "outline": {"width": design::BOARD_W, "height": design::BOARD_H, "corner_radius": 0.0, "thickness": step::THICKNESS},
        "mounting_holes": holes,
        "max_component_height_top": max_top + 1.0,
        "max_component_height_bottom": 2.5,
        "bottom_side_parts": "R1 and R25 shunts (2512, 0.7 mm) plus through-hole lead ends clipped to 1.5 mm",
        "recommended_standoff_below": 5.0,
        "clearance_above_for_cables": 12.0,
        "mass_populated_g_estimate": 58,
        "copper": "order with 2 oz (70 um) outer copper: the 6 V and servo return paths carry up to 16 A",
        "mass_note": "board 13 g (FR4 90 x 60 x 1.6 at 1.85 g/cm3 minus holes, plus copper), Pico 2 3 g, sockets 3 g, 12 AWG lead ends 3 g, two 1000 uF caps 5 g, TO-220 2 g, buck module 2 g, connectors 6 g, ICs 3 g, passives and solder 8 g, unverified (not weighed)",
        "connectors": connectors,
        "tallest_parts": tall,
        "buck_module_area": {"x0": design::BUCK_AREA.0, "y0": design::BUCK_AREA.1, "x1": design::BUCK_AREA.2, "y1": design::BUCK_AREA.3, "height": 4.0},
        "files": {"step": "handkit-carrier.step", "stl": "handkit-carrier.stl", "link_geometry": "link-geometry.json"}
    })
}

pub fn netlist_csv(s: &mut Session) -> String {
    let nl = s.call("netlist.get", &json!({})).unwrap();
    let mut o = String::from("net,members\n");
    for n in nl["result"]["nets"].as_array().unwrap() {
        let mut m: Vec<String> = n["pins"].as_array().unwrap().iter().map(|p| format!("{}.{}", p["reference"].as_str().unwrap(), p["pin"].as_str().unwrap())).collect();
        m.sort_by_key(|x| fab::ref_key(x));
        o.push_str(&format!("{},{}\n", n["name"].as_str().unwrap(), m.join(" ")));
    }
    o
}

/// Writes everything; returns the summary also saved as `checks.json`.
pub fn all(s: &mut Session, route: &Value, route_seconds: f64, out: &Path) -> Value {
    let checks = s.call("check.all", &json!({})).unwrap()["result"].clone();
    w(&out.join("handkit-carrier.kicad_pcb"), viaform_pcb::kicad::export_pcb(&s.project));
    w(&out.join("handkit-carrier.vfpcb"), viaform_pcb::to_vfpcb(&s.project));
    let files = fab_files(s);
    for (name, body) in &files {
        w(&out.join("gerbers").join(name), body);
    }
    w(&out.join("handkit-carrier-gerbers.zip"), zipw::zip(&files));
    let gerber_report: Vec<Value> = files.iter().map(|(n, b)| json!({"file": n, "check": gcheck::check(n, &String::from_utf8_lossy(b))})).collect();
    w(&out.join("handkit-carrier-bom.csv"), fab::bom_csv(&s.project));
    w(&out.join("handkit-carrier-pos.csv"), fab::pnp_csv(&s.project));
    w(&out.join("netlist.csv"), netlist_csv(s));
    w(&out.join("link-geometry.json"), serde_json::to_string_pretty(&s.call("link.geometry", &json!({})).unwrap()["result"]).unwrap());
    let boxes = step::boxes();
    w(&out.join("handkit-carrier.step"), step::step(&boxes));
    w(&out.join("handkit-carrier.stl"), step::stl(&boxes));
    let renders = out.join("render");
    w(&renders.join("top.svg"), render::side(&s.project, false));
    w(&renders.join("bottom.svg"), render::side(&s.project, true));
    w(&renders.join("populated.svg"), render::populated(&s.project));
    w(&renders.join("copper-top.svg"), render::layer(&s.project, "F.Cu"));
    w(&renders.join("copper-bottom.svg"), render::layer(&s.project, "B.Cu"));
    w(&renders.join("wiring.svg"), wiring::svg());
    w(&out.join("board.json"), serde_json::to_string_pretty(&board_json(s)).unwrap() + "\n");
    let (_, misplaced) = silk::layout(&s.project);
    let summary = json!({
        "date": "2026-11-26",
        "route": route, "route_seconds": (route_seconds * 10.0).round() / 10.0,
        "erc": checks["erc"], "drc": checks["drc"], "airwires_left": checks["airwires"].as_array().map(|a| a.len()).unwrap_or(0),
        "courtyard_overlaps": design::overlaps(), "silk_refs_without_free_spot": misplaced,
        "stats": stats(s), "gerbers": gerber_report,
    });
    w(&out.join("checks.json"), serde_json::to_string_pretty(&summary).unwrap() + "\n");
    // PNG copies of the renders through Quick Look when it exists (macOS); optional.
    for f in ["top", "bottom", "populated", "copper-top", "copper-bottom", "wiring"] {
        let svg = renders.join(format!("{f}.svg"));
        let ok = std::process::Command::new("qlmanage").args(["-t", "-s", "1600", "-o"]).arg(&renders).arg(&svg).output().map(|o| o.status.success()).unwrap_or(false);
        if ok {
            let _ = std::fs::rename(renders.join(format!("{f}.svg.png")), renders.join(format!("{f}.png")));
        }
    }
    summary
}
