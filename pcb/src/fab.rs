//! Fabrication outputs: Gerber RS-274X with X2 attributes (Ucamco specification), Excellon
//! drill files, bill of materials and pick and place CSV.
//!
//! Gerber and drill coordinates use the Gerber frame: x right, y up, so board y is negated.
//! Format 4.6 in millimetres, so a coordinate is the nanometre count itself.

use crate::copper::pad_prim;
use crate::font::{text_strokes, SILK_PEN, SILK_TEXT_HEIGHT};
use crate::geom::*;
use crate::model::*;
use crate::sexpr::n as mmstr;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Solder mask opening around each pad.
pub const MASK_MARGIN: Nm = 50_000;

fn xy(p: Pt) -> String {
    format!("X{}Y{}", p.x, -p.y)
}

/// Splits a polygon with holes into hole-free rings that cover it (pieces may share edges),
/// by cutting through each hole with a vertical line. Gerber regions cannot hold holes.
pub fn fracture(shape: &Shape) -> Vec<Vec<Pt>> {
    if shape.is_empty() {
        return vec![];
    }
    if shape.len() == 1 {
        return vec![shape[0].clone()];
    }
    let hb = Aabb::of(&shape[1]);
    let x = (hb.min.x + hb.max.x) / 2;
    let ob = Aabb::of(&shape[0]).grow(1);
    let left = vec![vec![Pt::new(ob.min.x, ob.min.y), Pt::new(x, ob.min.y), Pt::new(x, ob.max.y), Pt::new(ob.min.x, ob.max.y)]];
    let right = vec![vec![Pt::new(x, ob.min.y), Pt::new(ob.max.x, ob.min.y), Pt::new(ob.max.x, ob.max.y), Pt::new(x, ob.max.y)]];
    let mut out = vec![];
    for half in [left, right] {
        for piece in intersection(&[shape.clone()], &[half]) {
            out.extend(fracture(&piece));
        }
    }
    out
}

struct Gerber {
    body: String,
    apertures: BTreeMap<(String, String), u32>,
    defs: String,
    current: Option<u32>,
}

impl Gerber {
    fn new() -> Self {
        Gerber { body: String::new(), apertures: BTreeMap::new(), defs: String::new(), current: None }
    }
    /// Aperture number for a template (C, R, O with mm parameters) and function attribute.
    fn aperture(&mut self, template: String, function: &str) -> u32 {
        let key = (function.to_string(), template.clone());
        if let Some(d) = self.apertures.get(&key) {
            return *d;
        }
        let d = 10 + self.apertures.len() as u32;
        self.apertures.insert(key, d);
        let _ = write!(self.defs, "%TA.AperFunction,{function}*%\n%ADD{d}{template}*%\n");
        d
    }
    fn select(&mut self, d: u32) {
        if self.current != Some(d) {
            let _ = writeln!(self.body, "D{d}*");
            self.current = Some(d);
        }
    }
    fn attr(&mut self, a: &str) {
        let _ = writeln!(self.body, "%{a}*%");
    }
    fn flash(&mut self, d: u32, at: Pt) {
        self.select(d);
        let _ = writeln!(self.body, "{}D03*", xy(at));
    }
    fn draw(&mut self, d: u32, a: Pt, b: Pt) {
        self.select(d);
        let _ = writeln!(self.body, "{}D02*", xy(a));
        let _ = writeln!(self.body, "{}D01*", xy(b));
    }
    fn polyline(&mut self, d: u32, pts: &[Pt]) {
        if pts.len() < 2 {
            return;
        }
        self.select(d);
        let _ = writeln!(self.body, "{}D02*", xy(pts[0]));
        for p in &pts[1..] {
            let _ = writeln!(self.body, "{}D01*", xy(*p));
        }
    }
    fn region(&mut self, ring: &[Pt]) {
        if ring.len() < 3 {
            return;
        }
        let _ = writeln!(self.body, "G36*");
        let _ = writeln!(self.body, "{}D02*", xy(ring[0]));
        for p in &ring[1..] {
            let _ = writeln!(self.body, "{}D01*", xy(*p));
        }
        let _ = writeln!(self.body, "{}D01*", xy(ring[0]));
        let _ = writeln!(self.body, "G37*");
    }
    fn finish(self, project: &str, function: &str, polarity: &str) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "%TF.GenerationSoftware,ViaForm,viaform-pcb,{}*%", env!("CARGO_PKG_VERSION"));
        let _ = writeln!(o, "%TF.ProjectId,{},00000000-0000-4000-8000-000000000000,1*%", sanitize(project));
        let _ = writeln!(o, "%TF.SameCoordinates,Original*%");
        let _ = writeln!(o, "%TF.FileFunction,{function}*%");
        let _ = writeln!(o, "%TF.FilePolarity,{polarity}*%");
        let _ = writeln!(o, "%FSLAX46Y46*%");
        let _ = writeln!(o, "%MOMM*%");
        let _ = writeln!(o, "G04 Made by ViaForm viaform-pcb*");
        let _ = writeln!(o, "%LPD*%");
        let _ = writeln!(o, "G01*");
        o.push_str(&self.defs);
        let _ = writeln!(o, "%TD*%");
        o.push_str(&self.body);
        let _ = writeln!(o, "M02*");
        o
    }
}

/// Gerber attribute values may not hold commas or asterisks.
fn sanitize(s: &str) -> String {
    let t: String = s.chars().map(|c| if matches!(c, ',' | '*' | '%' | '\n' | '\r') { '_' } else { c }).collect();
    if t.is_empty() { "board".into() } else { t }
}

fn pad_aperture(g: &mut Gerber, shape: PadShape, size: Pt, rot: MilliDeg, function: &str) -> Option<u32> {
    let quarter = rot % 90_000 == 0;
    let (w, h) = if (rot / 90_000) % 2 == 1 { (size.y, size.x) } else { (size.x, size.y) };
    match shape {
        PadShape::Circle => Some(g.aperture(format!("C,{}", mmstr(size.x.min(size.y))), function)),
        PadShape::Rect if quarter => Some(g.aperture(format!("R,{}X{}", mmstr(w), mmstr(h)), function)),
        PadShape::Oval if quarter => Some(g.aperture(format!("O,{}X{}", mmstr(w), mmstr(h)), function)),
        _ => None,
    }
}

fn pads_layer(p: &Project, g: &mut Gerber, layer: &str, grow: Nm, smd_only: bool) {
    for f in &p.board.footprints {
        let reference = p.component(f.component).map(|c| c.reference.clone()).unwrap_or_default();
        for pad in &f.pads {
            if pad.kind == PadKind::Npth && grow == 0 {
                continue;
            }
            if smd_only && pad.kind != PadKind::Smd {
                continue;
            }
            let on = match pad.kind {
                PadKind::Smd => f.pad_layers(pad).contains(&layer.replace("Mask", "Cu").replace("Paste", "Cu").as_str()),
                _ => true,
            };
            if !on {
                continue;
            }
            let at = f.pad_position(pad);
            let rot = f.pad_rotation(pad);
            let size = Pt::new(pad.size.x + 2 * grow, pad.size.y + 2 * grow);
            let function = match pad.kind {
                PadKind::Smd => "SMDPad,CuDef",
                PadKind::Npth => "ComponentPad",
                PadKind::Tht => "ComponentPad",
            };
            g.attr(&format!("TO.P,{},{}", sanitize(&reference), sanitize(&pad.number)));
            if let Some(net) = pad.net {
                g.attr(&format!("TO.N,{}", sanitize(&p.net_name(net))));
            }
            match pad_aperture(g, pad.shape, size, rot, function) {
                Some(d) => g.flash(d, at),
                None => {
                    for ring in pad_prim(pad.shape, at, size, rot).to_polygon(0) {
                        g.region(&ring);
                    }
                }
            }
            g.attr("TD");
        }
    }
}

/// File name base: the project name with Gerber-unsafe characters replaced.
pub fn file_base(p: &Project) -> String {
    sanitize(&p.name).replace(' ', "_")
}

/// Copper layers as Gerber files, top to bottom: (layer, file key, X2 file function). File keys
/// follow KiCad (`F_Cu`, `In1_Cu`, `B_Cu`), which fabs such as JLCPCB recognise. A two-layer
/// board keeps the plain functions (`Copper,L1,Top`); a multilayer board adds the layer type
/// (`Copper,L2,Inr,Plane`).
pub fn copper_files(p: &Project) -> Vec<(String, String, String)> {
    let st = &p.board.stackup;
    let n = st.count();
    st.copper
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let pos = if i == 0 { "Top" } else if i + 1 == n { "Bot" } else { "Inr" };
            let mut function = format!("Copper,L{},{pos}", i + 1);
            if n > 2 {
                function.push_str(match c.role {
                    LayerRole::Signal => ",Signal",
                    LayerRole::Plane => ",Plane",
                    LayerRole::Mixed => ",Mixed",
                });
            }
            (c.name.clone(), c.name.replace('.', "_"), function)
        })
        .collect()
}

/// Protel style extension for a Gerber file key, the other naming fabs accept: GTL and GBL
/// for the outer copper, G1.. G4 for the inner layers, GTS, GBS, GTP, GBP, GTO, GBO, GKO.
pub fn protel_ext(key: &str) -> Option<&'static str> {
    Some(match key {
        "F_Cu" => "GTL",
        "B_Cu" => "GBL",
        "In1_Cu" => "G1",
        "In2_Cu" => "G2",
        "In3_Cu" => "G3",
        "In4_Cu" => "G4",
        "F_Mask" => "GTS",
        "B_Mask" => "GBS",
        "F_Paste" => "GTP",
        "B_Paste" => "GBP",
        "F_SilkS" => "GTO",
        "B_SilkS" => "GBO",
        "Edge_Cuts" => "GKO",
        _ => return None,
    })
}

/// One Gerber file per layer, keyed by file name: every copper layer of the stackup, then
/// mask, paste, silkscreen and the board profile.
pub fn gerbers(p: &Project) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let base = file_base(p);
    for (layer, file, function) in copper_files(p) {
        let layer = layer.as_str();
        let mut g = Gerber::new();
        // Zone fills first, as hole-free regions.
        for z in p.board.zones.iter().filter(|z| z.layer == layer) {
            g.attr(&format!("TO.N,{}", sanitize(&p.net_name(z.net))));
            for s in &z.filled {
                for ring in fracture(s) {
                    g.region(&ring);
                }
            }
            g.attr("TD");
        }
        pads_layer(p, &mut g, layer, 0, false);
        for t in p.board.tracks.iter().filter(|t| t.layer == layer) {
            let d = g.aperture(format!("C,{}", mmstr(t.width)), "Conductor");
            g.attr(&format!("TO.N,{}", sanitize(&p.net_name(t.net))));
            g.draw(d, t.start, t.end);
            g.attr("TD");
        }
        for v in &p.board.vias {
            let d = g.aperture(format!("C,{}", mmstr(v.diameter)), "ViaPad");
            g.attr(&format!("TO.N,{}", sanitize(&p.net_name(v.net))));
            g.flash(d, v.at);
            g.attr("TD");
        }
        out.insert(format!("{base}-{file}.gbr"), g.finish(&p.name, &function, "Positive"));
    }
    for (layer, file, function) in [("F.Mask", "F_Mask", "Soldermask,Top"), ("B.Mask", "B_Mask", "Soldermask,Bot")] {
        let mut g = Gerber::new();
        pads_layer(p, &mut g, layer, MASK_MARGIN, false);
        out.insert(format!("{base}-{file}.gbr"), g.finish(&p.name, function, "Negative"));
    }
    for (layer, file, function) in [("F.Paste", "F_Paste", "Paste,Top"), ("B.Paste", "B_Paste", "Paste,Bot")] {
        let mut g = Gerber::new();
        pads_layer(p, &mut g, layer, 0, true);
        out.insert(format!("{base}-{file}.gbr"), g.finish(&p.name, function, "Positive"));
    }
    for (side, file, function) in [(Side::Front, "F_SilkS", "Legend,Top"), (Side::Back, "B_SilkS", "Legend,Bot")] {
        let mut g = Gerber::new();
        silk_layer(p, &mut g, side);
        out.insert(format!("{base}-{file}.gbr"), g.finish(&p.name, function, "Positive"));
    }
    let mut g = Gerber::new();
    let d = g.aperture("C,0.05".into(), "Profile");
    for (a, b) in ring_edges(&p.board.outline) {
        g.draw(d, a, b);
    }
    for c in &p.board.cutouts {
        g.select(d);
        let start = Pt::new(c.center.x + c.radius, c.center.y);
        let _ = writeln!(g.body, "G75*");
        let _ = writeln!(g.body, "{}D02*", xy(start));
        let _ = writeln!(g.body, "G03{}I{}J0D01*", xy(start), -c.radius);
        let _ = writeln!(g.body, "G01*");
    }
    out.insert(format!("{base}-Edge_Cuts.gbr"), g.finish(&p.name, "Profile,NP", "Positive"));
    out
}

/// Silkscreen for one side: each part's body box outline and its reference centred 0.8 mm
/// above the box (below on the back, where the text is mirrored to read from behind).
fn silk_layer(p: &Project, g: &mut Gerber, side: Side) {
    let d = g.aperture(format!("C,{}", mmstr(SILK_PEN)), "Other,Legend");
    for f in p.board.footprints.iter().filter(|f| f.side == side) {
        let b = f.body_box();
        g.polyline(d, &[b.min, Pt::new(b.max.x, b.min.y), b.max, Pt::new(b.min.x, b.max.y), b.min]);
        let Some(c) = p.component(f.component) else { continue };
        let cx = (b.min.x + b.max.x) / 2;
        let gap = 800_000;
        let (cy, mirror) = if side == Side::Front { (b.min.y - gap, false) } else { (b.max.y + gap, true) };
        for stroke in text_strokes(&c.reference, Pt::new(cx, cy), SILK_TEXT_HEIGHT, 0, mirror) {
            g.polyline(d, &stroke);
        }
    }
}

fn drill_file(holes: &[(Nm, Pt)], plated: bool, layers: usize) -> String {
    let mut tools: BTreeMap<Nm, Vec<Pt>> = BTreeMap::new();
    for (d, at) in holes {
        tools.entry(*d).or_default().push(*at);
    }
    let mut o = String::new();
    let _ = writeln!(o, "M48");
    let _ = writeln!(o, "; DRILL file {{ViaForm viaform-pcb {}}}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(o, "; FORMAT={{-:-/ absolute / metric / decimal}}");
    let _ = writeln!(o, "; #@! TF.FileFunction,{},1,{layers},{}", if plated { "Plated" } else { "NonPlated" }, if plated { "PTH" } else { "NPTH" });
    let _ = writeln!(o, "FMAT,2");
    let _ = writeln!(o, "METRIC");
    for (i, d) in tools.keys().enumerate() {
        let _ = writeln!(o, "T{}C{:.3}", i + 1, *d as f64 / 1e6);
    }
    let _ = writeln!(o, "%");
    let _ = writeln!(o, "G90");
    let _ = writeln!(o, "G05");
    for (i, (_, pts)) in tools.iter().enumerate() {
        let _ = writeln!(o, "T{}", i + 1);
        let mut pts = pts.clone();
        pts.sort();
        for at in pts {
            let _ = writeln!(o, "X{:.3}Y{:.3}", at.x as f64 / 1e6, -(at.y as f64) / 1e6);
        }
    }
    let _ = writeln!(o, "T0");
    let _ = writeln!(o, "M30");
    o
}

/// Plated and non plated holes: (diameter, position).
pub fn holes(p: &Project) -> (Vec<(Nm, Pt)>, Vec<(Nm, Pt)>) {
    let (mut pth, mut npth) = (vec![], vec![]);
    for f in &p.board.footprints {
        for pad in &f.pads {
            if let Some(d) = pad.drill {
                let at = f.pad_position(pad);
                if pad.kind == PadKind::Npth { npth.push((d, at)) } else { pth.push((d, at)) }
            }
        }
    }
    for v in &p.board.vias {
        pth.push((v.drill, v.at));
    }
    (pth, npth)
}

/// Excellon drill files: plated (pads and vias) and non plated. Every hole goes through the
/// whole board (layers 1 to N); blind and buried vias do not exist in this engine.
pub fn drills(p: &Project) -> BTreeMap<String, String> {
    let (pth, npth) = holes(p);
    let n = p.board.stackup.count();
    let base = file_base(p);
    let mut out = BTreeMap::new();
    out.insert(format!("{base}-PTH.drl"), drill_file(&pth, true, n));
    out.insert(format!("{base}-NPTH.drl"), drill_file(&npth, false, n));
    out
}

/// Every Gerber file with its X2 function and polarity, in stackup order (for the job file and
/// the notes): silk, paste, mask and copper of the top, then down to the bottom, then profile.
fn file_table(p: &Project) -> Vec<(String, String, String)> {
    let base = file_base(p);
    let f = |key: &str, function: &str, pol: &str| (format!("{base}-{key}.gbr"), function.to_string(), pol.to_string());
    let mut v = vec![f("F_SilkS", "Legend,Top", "Positive"), f("F_Paste", "Paste,Top", "Positive"), f("F_Mask", "Soldermask,Top", "Negative")];
    for (_, key, function) in copper_files(p) {
        v.push(f(&key, &function, "Positive"));
    }
    v.extend([f("B_Mask", "Soldermask,Bot", "Negative"), f("B_Paste", "Paste,Bot", "Positive"), f("B_SilkS", "Legend,Bot", "Positive"), f("Edge_Cuts", "Profile,NP", "Positive")]);
    v
}

fn mm3(v: Nm) -> String {
    format!("{:.4}", v as f64 / 1e6).trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Fabrication notes: `<base>-fab-readme.txt` (stackup table, layer files with their Protel
/// extensions, drill table, via notes) and `<base>-job.gbrjob`, the Gerber X2 job file that
/// carries the same stackup in machine readable form.
pub fn fab_notes(p: &Project) -> BTreeMap<String, String> {
    let st = &p.board.stackup;
    let base = file_base(p);
    let n = st.count();
    let r = &p.rules;
    let (pth, npth) = holes(p);
    let mut o = String::new();
    let _ = writeln!(o, "{} fabrication notes", p.name);
    let _ = writeln!(o, "Made by ViaForm viaform-pcb {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(o);
    let _ = writeln!(o, "Board: {} x {} mm, {n} copper layers, {} mm thick (copper and dielectric), finish {}.", mm3(p.board.width), mm3(p.board.height), mm3(st.thickness()), st.finish);
    let _ = writeln!(o, "Vias: through vias only (F.Cu to B.Cu); no blind, buried or micro vias. Via {} mm on a {} mm drill.", mm3(r.via_diameter), mm3(r.via_drill));
    let _ = writeln!(o, "Rules: clearance {} mm, track {} mm minimum, drill {} mm minimum, annular ring {} mm, plane antipad {} mm.", mm3(r.clearance), mm3(r.min_track_width), mm3(r.min_drill), mm3(r.min_annular_ring), mm3(r.antipad));
    for (l, c) in &r.layer_clearance {
        let _ = writeln!(o, "Clearance on {l}: {} mm.", mm3(*c));
    }
    let _ = writeln!(o);
    let _ = writeln!(o, "Stackup, top to bottom");
    let _ = writeln!(o, "| # | Layer | Type | Material | Thickness (mm) | Copper | Use |");
    let _ = writeln!(o, "|---|---|---|---|---|---|---|");
    let mut row = 0;
    let mut line = |o: &mut String, name: &str, kind: &str, material: &str, t: Nm, cu: &str, usage: &str| {
        row += 1;
        let _ = writeln!(o, "| {row} | {name} | {kind} | {material} | {} | {cu} | {usage} |", mm3(t));
    };
    line(&mut o, "F.Mask", "solder mask", "", st.mask_thickness, "", "");
    for (i, c) in st.copper.iter().enumerate() {
        let mut nets: Vec<String> = p.board.zones.iter().filter(|z| z.layer == c.name).map(|z| p.net_name(z.net)).collect();
        nets.sort();
        nets.dedup();
        let usage = if nets.is_empty() { c.role.name().to_string() } else { format!("{} ({})", c.role.name(), nets.join(", ")) };
        line(&mut o, &c.name, "copper", "", c.thickness, &format!("{} oz", (c.thickness as f64 / OZ as f64 * 100.0).round() / 100.0), &usage);
        if let Some(d) = st.dielectrics.get(i) {
            line(&mut o, &format!("dielectric {}", i + 1), d.kind.name(), &format!("{} er {}", d.material, d.epsilon_r), d.thickness, "", "");
        }
    }
    line(&mut o, "B.Mask", "solder mask", "", st.mask_thickness, "", "");
    let _ = writeln!(o);
    let _ = writeln!(o, "Layer files");
    let _ = writeln!(o, "| File | Gerber function | Polarity | Protel extension |");
    let _ = writeln!(o, "|---|---|---|---|");
    for (file, function, pol) in file_table(p) {
        let key = file.trim_start_matches(&format!("{base}-")).trim_end_matches(".gbr").to_string();
        let _ = writeln!(o, "| {file} | {function} | {pol} | {} |", protel_ext(&key).unwrap_or(""));
    }
    let _ = writeln!(o);
    let _ = writeln!(o, "Drill files (Excellon, metric, all holes through layers 1 to {n})");
    let _ = writeln!(o, "| File | Plating | Holes | Sizes (mm) |");
    let _ = writeln!(o, "|---|---|---|---|");
    for (file, plating, h) in [(format!("{base}-PTH.drl"), "plated", &pth), (format!("{base}-NPTH.drl"), "non plated", &npth)] {
        let mut sizes: Vec<Nm> = h.iter().map(|x| x.0).collect();
        sizes.sort();
        sizes.dedup();
        let _ = writeln!(o, "| {file} | {plating} | {} | {} |", h.len(), sizes.iter().map(|d| mm3(*d)).collect::<Vec<_>>().join(" "));
    }
    let _ = writeln!(o);
    let _ = writeln!(o, "Notes");
    let _ = writeln!(o, "- Gerber RS-274X with X2 attributes, millimetres, format 4.6. Copper layer order is the table order (L1 is F.Cu).");
    let _ = writeln!(o, "- The job file {base}-job.gbrjob carries the same stackup and file list.");
    let _ = writeln!(o, "- Plane layers are drawn positive (copper is drawn); antipads and thermal reliefs are already in the copper.");
    if n > 2 {
        let _ = writeln!(o, "- Order as a {n}-layer board; keep this layer order and the dielectric thicknesses above (or the fab's nearest standard {n}-layer build of the same total thickness).");
    }
    let mut out = BTreeMap::new();
    out.insert(format!("{base}-fab-readme.txt"), o);
    out.insert(format!("{base}-job.gbrjob"), job_file(p));
    out
}

/// The Gerber X2 job file (JSON): general specs, design rules, the file list and the material
/// stackup, written from the public Ucamco job file description. No creation date, so the same
/// board always gives the same file.
pub fn job_file(p: &Project) -> String {
    use serde_json::json;
    let st = &p.board.stackup;
    let r = &p.rules;
    let mmf = |v: Nm| v as f64 / 1e6;
    let files: Vec<serde_json::Value> = file_table(p).into_iter().map(|(path, f, pol)| json!({"Path": path, "FileFunction": f, "FilePolarity": pol})).collect();
    let mut stack = vec![json!({"Type": "Legend", "Name": "Top Silk Screen"}), json!({"Type": "SolderPaste", "Name": "Top Solder Paste"}),
                         json!({"Type": "SolderMask", "Name": "Top Solder Mask", "Thickness": mmf(st.mask_thickness)})];
    for (i, c) in st.copper.iter().enumerate() {
        stack.push(json!({"Type": "Copper", "Name": c.name, "Thickness": mmf(c.thickness)}));
        if let Some(d) = st.dielectrics.get(i) {
            let name = format!("{}/{}", c.name, st.copper[i + 1].name);
            stack.push(json!({"Type": "Dielectric", "Name": name, "Material": d.material, "DielectricConstant": d.epsilon_r, "LossTangent": d.loss_tangent,
                              "Thickness": mmf(d.thickness), "Notes": d.kind.name()}));
        }
    }
    stack.extend([json!({"Type": "SolderMask", "Name": "Bottom Solder Mask", "Thickness": mmf(st.mask_thickness)}),
                  json!({"Type": "SolderPaste", "Name": "Bottom Solder Paste"}), json!({"Type": "Legend", "Name": "Bottom Silk Screen"})]);
    let inner_clear = st.copper.iter().skip(1).take(st.count().saturating_sub(2)).map(|c| p.layer_clearance(&c.name)).max().unwrap_or(r.clearance);
    let outer_clear = p.layer_clearance(FRONT_CU).max(p.layer_clearance(BACK_CU));
    let mut rules = vec![json!({"Layers": "Outer", "PadToPad": mmf(outer_clear), "PadToTrack": mmf(outer_clear), "TrackToTrack": mmf(outer_clear), "MinLineWidth": mmf(r.min_track_width)})];
    if st.count() > 2 {
        rules.push(json!({"Layers": "Inner", "PadToPad": mmf(inner_clear), "PadToTrack": mmf(inner_clear), "TrackToTrack": mmf(inner_clear), "MinLineWidth": mmf(r.min_track_width)}));
    }
    let job = json!({
        "Header": {"GenerationSoftware": {"Vendor": "ViaForm", "Application": "viaform-pcb", "Version": env!("CARGO_PKG_VERSION")}},
        "GeneralSpecs": {
            "ProjectId": {"Name": sanitize(&p.name), "GUID": "00000000-0000-4000-8000-000000000000", "Revision": "1"},
            "Size": {"X": mmf(p.board.width), "Y": mmf(p.board.height)},
            "LayerNumber": st.count(),
            "BoardThickness": mmf(st.thickness()),
            "Finish": st.finish,
        },
        "DesignRules": rules,
        "FilesAttributes": files,
        "MaterialStackup": stack,
    });
    let mut s = serde_json::to_string_pretty(&job).expect("job file serialises");
    s.push('\n');
    s
}

fn csv(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// Natural order for references: R2 before R10.
pub fn ref_key(r: &str) -> (String, u64, String) {
    let pre: String = r.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let rest = &r[pre.len()..];
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (pre, num.parse().unwrap_or(0), rest[num.len()..].to_string())
}

/// Bill of materials: one line per value and footprint, references in natural order.
pub fn bom_csv(p: &Project) -> String {
    let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for c in &p.components {
        if p.symbol_of(c).map(|s| s.power).unwrap_or(false) {
            continue;
        }
        groups.entry((c.value.clone(), c.footprint.clone().unwrap_or_default())).or_default().push(c.reference.clone());
    }
    let mut rows: Vec<(Vec<String>, String, String)> = groups
        .into_iter()
        .map(|((v, f), mut r)| {
            r.sort_by_key(|x| ref_key(x));
            (r, v, f)
        })
        .collect();
    rows.sort_by_key(|(r, _, _)| ref_key(&r[0]));
    let mut o = String::from("Item,Quantity,References,Value,Footprint\n");
    for (i, (r, v, f)) in rows.iter().enumerate() {
        let _ = writeln!(o, "{},{},{},{},{}", i + 1, r.len(), csv(&r.join(" ")), csv(v), csv(f));
    }
    o
}

/// Pick and place: position in millimetres in the Gerber frame (y up), rotation in degrees.
pub fn pnp_csv(p: &Project) -> String {
    let mut rows: Vec<(String, String)> = vec![];
    for f in &p.board.footprints {
        let Some(c) = p.component(f.component) else { continue };
        let line = format!(
            "{},{},{},{},{},{},{}",
            csv(&c.reference),
            csv(&c.value),
            csv(&f.name),
            mmstr(f.position.x),
            mmstr(-f.position.y),
            to_deg(f.rotation),
            if f.side == Side::Front { "top" } else { "bottom" }
        );
        rows.push((c.reference.clone(), line));
    }
    rows.sort_by_key(|(r, _)| ref_key(r));
    let mut o = String::from("Ref,Val,Package,PosX,PosY,Rot,Side\n");
    for (_, l) in rows {
        o.push_str(&l);
        o.push('\n');
    }
    o
}
