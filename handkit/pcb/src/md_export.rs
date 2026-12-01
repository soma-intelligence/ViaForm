//! Outputs of the HK-MD board: Gerbers and drills (Protel names), JLCPCB BOM and CPL with LCSC
//! numbers, KiCad and ViaForm files, SVG renders, checks.json, board.json.

use crate::md::{self, Board, C, D};
use crate::silk::{self, Stroke};
use crate::{gcheck, md_parts, zipw};
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::Path;
use viaform_pcb::model::{PadShape, Project, Side};
use viaform_pcb::{fab, Session};

fn base(b: Board) -> &'static str {
    match b {
        Board::Logic => "HandKit_MD_L",
        Board::Power => "HandKit_MD_P",
        Board::Enc => "HandKit_ENC",
    }
}

fn w(path: &Path, body: impl AsRef<[u8]>) {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).expect("create dir");
    }
    std::fs::write(path, body).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

/// Silkscreen: part outlines, pin-1 dots, the board name. References are on the assembly
/// drawing (the parts sit 0.2 mm apart, there is no room for legible text).
pub fn strokes(b: Board) -> Vec<Stroke> {
    let mut out = vec![];
    for (r, cx, cy, bw, bh, bottom) in md::bodies(b) {
        if r.starts_with("TP") || r.starts_with('J') || r.starts_with("JP") {
            continue;
        }
        let (x0, y0, x1, y1) = (cx - bw / 2.0 - 0.15, cy - bh / 2.0 - 0.15, cx + bw / 2.0 + 0.15, cy + bh / 2.0 + 0.15);
        // Corner ticks only, so the lines never cross a pad.
        let k = 0.5f64.min(bw / 3.0).min(bh / 3.0);
        for (x, y, sx, sy) in [(x0, y0, 1.0, 1.0), (x1, y0, -1.0, 1.0), (x0, y1, 1.0, -1.0), (x1, y1, -1.0, -1.0)] {
            out.push(Stroke { pts: vec![(x + sx * k, y), (x, y), (x, y + sy * k)], width: 0.12, bottom });
        }
    }
    match b {
        Board::Logic => {
            out.extend(silk::text("HK-MD-L R5", C, 10.2, 0.8, 0.0, false));
            out.extend(silk::text("VIAFORM 2026-11", C, 19.8, 0.6, 0.0, false));
        }
        Board::Power => {
            out.extend(silk::text("HK-MD-P R5", C, 22.0, 0.8, 0.0, true));
            for (s, x, y) in [("A", 28.9, 12.4), ("B", 1.1, 12.4), ("C", 17.6, 28.4)] {
                out.extend(silk::text(s, x, y, 0.7, 0.0, true));
            }
        }
        Board::Enc => {
            out.extend(silk::text("HK-ENC R5", C, 20.4, 0.8, 0.0, false));
        }
    }
    out
}

pub fn fab_files(s: &Session, b: Board) -> Vec<(String, Vec<u8>)> {
    let p = &s.project;
    let mut files = vec![];
    for (name, body) in fab::gerbers(p) {
        // The engine's own silk layers (since 2026-11-27) are replaced by the silk drawn here.
        if name.contains("_SilkS") {
            continue;
        }
        let ext = [("F_Cu", "GTL"), ("B_Cu", "GBL"), ("F_Mask", "GTS"), ("B_Mask", "GBS"), ("F_Paste", "GTP"), ("B_Paste", "GBP"), ("Edge_Cuts", "GKO")]
            .iter()
            .find(|(k, _)| name.ends_with(&format!("-{k}.gbr")))
            .map(|x| x.1)
            .unwrap_or("gbr");
        files.push((format!("{}.{ext}", base(b)), body.into_bytes()));
    }
    let ss = strokes(b);
    let top: Vec<Stroke> = ss.iter().filter(|s| !s.bottom).cloned().collect();
    let bot: Vec<Stroke> = ss.iter().filter(|s| s.bottom).cloned().collect();
    files.push((format!("{}.GTO", base(b)), silk::gerber_from(&top, false).into_bytes()));
    files.push((format!("{}.GBO", base(b)), silk::gerber_from(&bot, true).into_bytes()));
    for (name, body) in fab::drills(p) {
        let kind = if name.ends_with("-NPTH.drl") { "NPTH" } else { "PTH" };
        files.push((format!("{}-{kind}.drl", base(b)), body.into_bytes()));
    }
    files.sort();
    files
}

/// JLCPCB BOM: Comment, Designator, Footprint, LCSC Part #. Pads, jumpers and test points are
/// copper only and left out.
pub fn jlc_bom(b: Board) -> String {
    let mut groups: Vec<(String, String, String, Vec<String>)> = vec![];
    for p in md::placement(b) {
        if p.lcsc.is_empty() {
            continue;
        }
        match groups.iter_mut().find(|g| g.0 == p.value && g.2 == p.lcsc) {
            Some(g) => g.3.push(p.reference.to_string()),
            None => groups.push((p.value.to_string(), p.part.to_string(), p.lcsc.to_string(), vec![p.reference.to_string()])),
        }
    }
    let mut o = String::from("Comment,Designator,Footprint,LCSC Part #\n");
    for (v, f, l, r) in groups {
        let _ = writeln!(o, "\"{v}\",\"{}\",{f},{l}", r.join(","));
    }
    o
}

/// JLCPCB CPL: Designator, Mid X, Mid Y, Layer, Rotation (board frame, y up). Rotations follow
/// the footprint drawing; JLCPCB's own part models may need an offset per package, to check on
/// the order preview (docs/handkit/pcb/md/README.md).
pub fn jlc_cpl(s: &Session, b: Board) -> String {
    let p = &s.project;
    let mut o = String::from("Designator,Mid X,Mid Y,Layer,Rotation\n");
    for pl in md::placement(b) {
        if pl.lcsc.is_empty() {
            continue;
        }
        let c = p.components.iter().find(|c| c.reference == pl.reference).unwrap();
        let f = p.board.footprints.iter().find(|f| f.component == c.id).unwrap();
        let _ = writeln!(
            o,
            "{},{:.3}mm,{:.3}mm,{},{:.0}",
            pl.reference,
            f.position.x as f64 / 1e6,
            -(f.position.y as f64) / 1e6,
            if f.side == Side::Front { "Top" } else { "Bottom" },
            viaform_pcb::geom::to_deg(f.rotation)
        );
    }
    o
}

fn mm(v: i64) -> f64 {
    v as f64 / 1e6
}

/// One side (or one copper layer) as SVG, 40 px/mm, with part outlines and references.
pub fn svg(p: &Project, b: Board, layer: &str, title: &str, labels: bool) -> String {
    let sc = 40.0;
    let m = 1.5;
    let size = (D + 2.0 * m) * sc;
    let bottom = layer == "B.Cu";
    let mut o = String::new();
    let _ = writeln!(o, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size:.0}" height="{:.0}" viewBox="0 0 {size:.0} {:.0}">"#, size + 40.0, size + 40.0);
    let _ = writeln!(o, r##"<rect width="100%" height="100%" fill="#f4f4f2"/><text x="10" y="{:.0}" font-family="Helvetica" font-size="20" fill="#333">{title}</text>"##, size + 28.0);
    let _ = writeln!(o, r#"<g transform="translate({:.1},{:.1}) scale({sc})">"#, m * sc, m * sc);
    let _ = writeln!(o, r##"<circle cx="{C}" cy="{C}" r="{:.2}" fill="#1d5a32"/>"##, D / 2.0);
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
            let _ = writeln!(o, r#"<path d="{d}" fill="{cu}" fill-opacity="0.55" fill-rule="evenodd"/>"#);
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
            let (pw, ph) = (mm(q.size.x), mm(q.size.y));
            if q.shape == PadShape::Circle {
                let _ = writeln!(o, r##"<circle cx="{x:.3}" cy="{y:.3}" r="{:.3}" fill="#d8b25a"/>"##, pw / 2.0);
            } else {
                let _ = writeln!(o, r##"<rect x="{:.3}" y="{:.3}" width="{pw:.3}" height="{ph:.3}" fill="#d8b25a" transform="rotate({:.1} {x:.3} {y:.3})"/>"##, x - pw / 2.0, y - ph / 2.0, -rot);
            }
        }
    }
    for v in &p.board.vias {
        let _ = writeln!(o, r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#d8b25a"/><circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#111"/>"##, mm(v.at.x), mm(v.at.y), mm(v.diameter) / 2.0, mm(v.at.x), mm(v.at.y), mm(v.drill) / 2.0);
    }
    for c in &p.board.cutouts {
        let _ = writeln!(o, r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="#f4f4f2"/>"##, mm(c.center.x), mm(c.center.y), mm(c.radius));
    }
    if labels {
        for (r, cx, cy, bw, bh, b) in md::bodies(b) {
            if b != bottom {
                continue;
            }
            let _ = writeln!(o, r##"<rect x="{:.3}" y="{:.3}" width="{bw:.3}" height="{bh:.3}" fill="none" stroke="#fff" stroke-width="0.04"/>"##, cx - bw / 2.0, cy - bh / 2.0);
            let fs = if bw.min(bh) < 1.2 { 0.35 } else { 0.55 };
            let _ = writeln!(o, r##"<text x="{cx:.3}" y="{cy:.3}" font-family="Helvetica" font-size="{fs}" text-anchor="middle" dominant-baseline="middle" fill="#fff" stroke="#000" stroke-width="0.02">{r}</text>"##);
        }
    }
    o.push_str("</g>\n</svg>\n");
    o
}

fn stats(s: &Session, b: Board) -> Value {
    let p = &s.project;
    let pads: usize = p.board.footprints.iter().map(|f| f.pads.len()).sum();
    let len: f64 = p.board.tracks.iter().map(|t| t.start.dist(t.end) / 1e6).sum();
    let parts_top = md::placement(b).iter().filter(|x| !x.bottom && !x.lcsc.is_empty()).count();
    let parts_bottom = md::placement(b).iter().filter(|x| x.bottom && !x.lcsc.is_empty()).count();
    json!({
        "board": if b == Board::Enc { "round 30 mm, 2 layers, 0.8 mm, 1 oz copper (order note: 0.8 mm thickness)" } else { "round 30 mm, 2 layers, 1.6 mm, 2 oz outer copper (order note)" },
        "components": md::placement(b).len(), "assembled_parts_top": parts_top, "assembled_parts_bottom": parts_bottom,
        "nets": p.nets.len(), "pads": pads, "tracks": p.board.tracks.len(), "track_length_mm": (len * 10.0).round() / 10.0,
        "vias": p.board.vias.len(), "zones": p.board.zones.len(),
    })
}

pub fn board_json(b: Board) -> Value {
    let pads: Vec<Value> = md::placement(b)
        .iter()
        .filter(|p| p.reference.starts_with('J'))
        .map(|p| json!({"ref": p.reference, "what": p.value, "x": p.x, "y": p.y, "side": if p.bottom { "bottom" } else { "top" }}))
        .collect();
    let tall: f64 = md::placement(b).iter().filter(|p| !p.bottom).map(|p| md_parts::by_name(p.part).height).fold(0.0, f64::max);
    let tall_b: f64 = md::placement(b).iter().filter(|p| p.bottom).map(|p| md_parts::by_name(p.part).height).fold(0.0, f64::max);
    let enc = b == Board::Enc;
    let t = if enc { 0.8 } else { 1.6 };
    let (name, holes, chip) = if enc {
        (
            "HK-ENC encoder board (one per muscle unit, on the motor base, 12 per hand)",
            "M3 x 8 through the board and the 2.25 mm housing motor plate into the motor base (the motor's own 16 x 16 mounting screws: the plate is clamped between motor and HK-ENC, a 12 mm hole on the axis leaves the magnet and chip face to face)",
            json!({"x": C, "y": C, "side": "top", "note": "MT6701 sensing element at the SOP-8 centre; magnet 6 x 1.5 mm diametric glued 0.75 mm deep in the shaft's circlip recess, 1.25 mm air gap to the chip top; board top 2.25 mm below the motor base plane"}),
        )
    } else {
        (
            "HK-MD muscle driver stack half (12 stacks per hand, in the elbow cap)",
            "M2.5 or M3 through both discs onto the cap's driver rail (stack of HK-MD-L and HK-MD-P, 12.5 mm)",
            Value::Null,
        )
    };
    json!({
        "name": name,
        "units": "mm", "frame": "board top view, origin at the bounding box corner, +x right, +y down; the circle centre is (15, 15)",
        "outline": {"shape": "circle", "diameter": D, "thickness": t},
        "mounting_holes": md::HOLES.iter().map(|(x, y)| json!({"x": x, "y": y, "drill": 2.0 * md::HOLE_R, "screw": holes, "standoff_on_top_mm": if enc { 2.25 } else { 0.0 }})).collect::<Vec<_>>(),
        "encoder_chip_centre": chip,
        "max_part_height_top": tall, "max_part_height_bottom": tall_b,
        "stack_height_mm": t + tall + tall_b,
        "solder_pads": pads,
        "mass_g_estimate": if enc { 1.2 } else { 3.0 },
    })
}

pub fn all(s: &mut Session, b: Board, route: &Value, route_seconds: f64, out: &Path) -> Value {
    let n = format!("handkit-md-{}", b.slug());
    let title = b.name();
    let checks = s.call("check.all", &json!({})).unwrap()["result"].clone();
    w(&out.join(format!("{n}.kicad_pcb")), viaform_pcb::kicad::export_pcb(&s.project));
    w(&out.join(format!("{n}.vfpcb")), viaform_pcb::to_vfpcb(&s.project));
    let files = fab_files(s, b);
    for (name, body) in &files {
        w(&out.join("gerbers").join(name), body);
    }
    w(&out.join(format!("{n}-gerbers.zip")), zipw::zip(&files));
    let gerber_report: Vec<Value> = files.iter().map(|(n, b)| json!({"file": n, "check": gcheck::check(n, &String::from_utf8_lossy(b))})).collect();
    w(&out.join(format!("{n}-bom-jlcpcb.csv")), jlc_bom(b));
    w(&out.join(format!("{n}-cpl-jlcpcb.csv")), jlc_cpl(s, b));
    w(&out.join(format!("{n}-bom.csv")), fab::bom_csv(&s.project));
    let nl = s.call("netlist.get", &json!({})).unwrap();
    let mut csv = String::from("net,members\n");
    for n in nl["result"]["nets"].as_array().unwrap() {
        let mut m: Vec<String> = n["pins"].as_array().unwrap().iter().map(|p| format!("{}.{}", p["reference"].as_str().unwrap(), p["pin"].as_str().unwrap())).collect();
        m.sort_by_key(|x| fab::ref_key(x));
        let _ = writeln!(csv, "{},{}", n["name"].as_str().unwrap(), m.join(" "));
    }
    w(&out.join("netlist.csv"), csv);
    let r = out.join("render");
    w(&r.join("top.svg"), svg(&s.project, b, "F.Cu", &format!("{title} top (motor side): copper, pads, parts"), true));
    w(&r.join("bottom.svg"), svg(&s.project, b, "B.Cu", &format!("{title} bottom, seen through the board from the top"), true));
    w(&r.join("copper-top.svg"), svg(&s.project, b, "F.Cu", &format!("{title} F.Cu"), false));
    w(&r.join("copper-bottom.svg"), svg(&s.project, b, "B.Cu", &format!("{title} B.Cu (top view)"), false));
    w(&out.join("board.json"), serde_json::to_string_pretty(&board_json(b)).unwrap() + "\n");
    let summary = json!({
        "date": "2026-11-27",
        "route": route, "route_seconds": (route_seconds * 10.0).round() / 10.0,
        "erc": checks["erc"], "drc": checks["drc"], "airwires_left": checks["airwires"].as_array().map(|a| a.len()).unwrap_or(0),
        "placement_problems": md::placement_problems(b),
        "stats": stats(s, b), "gerbers": gerber_report,
    });
    w(&out.join("checks.json"), serde_json::to_string_pretty(&summary).unwrap() + "\n");
    for f in ["top", "bottom", "copper-top", "copper-bottom"] {
        let svgp = r.join(format!("{f}.svg"));
        let ok = std::process::Command::new("qlmanage").args(["-t", "-s", "1300", "-o"]).arg(&r).arg(&svgp).output().map(|o| o.status.success()).unwrap_or(false);
        if ok {
            let _ = std::fs::rename(r.join(format!("{f}.svg.png")), r.join(format!("{f}.png")));
        }
    }
    summary
}
