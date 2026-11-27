//! Files: previews (GLB), per-part STL and 3MF, plates, assembly GLB/OBJ/STEP/JSON, spec.json.
use std::collections::BTreeMap;
use std::path::Path;

use rayon::prelude::*;
use serde_json::{Value, json};

use crate::build::{Bought, Hand};
use crate::geom::*;
use crate::grow::GrowSpec;
use crate::io::{self, Mat, Node};
use crate::mesh::TriMesh;
use crate::model::*;
use crate::parts::Look;

pub fn materials() -> Vec<Mat> {
    vec![
        Mat { name: "shell_petg_black".into(), rgb: [0.028, 0.030, 0.034], metallic: 0.0, roughness: 0.55 },
        Mat { name: "core_petg_graphite".into(), rgb: [0.075, 0.078, 0.085], metallic: 0.0, roughness: 0.6 },
        Mat { name: "pad_tpu_grey".into(), rgb: [0.085, 0.088, 0.094], metallic: 0.0, roughness: 0.9 },
        Mat { name: "servo_black".into(), rgb: [0.012, 0.012, 0.014], metallic: 0.0, roughness: 0.4 },
        Mat { name: "steel".into(), rgb: [0.6, 0.6, 0.62], metallic: 1.0, roughness: 0.3 },
        Mat { name: "board_green".into(), rgb: [0.02, 0.12, 0.05], metallic: 0.0, roughness: 0.5 },
        Mat { name: "mech_petg_dark".into(), rgb: [0.05, 0.052, 0.058], metallic: 0.0, roughness: 0.55 },
    ]
}

pub fn look_mat(l: Look) -> usize {
    match l {
        Look::Shell => 0,
        Look::Core => 1,
        Look::Pad => 2,
        Look::Mech => 6,
    }
}

pub fn scene<'a>(hand: &Hand, meshes: &'a BTreeMap<String, TriMesh>, bought: &'a [(Bought, TriMesh)], angles: &Angles) -> Vec<Node<'a>> {
    let poses = hand.model.poses(angles);
    let mut nodes = Vec::new();
    for p in &hand.parts {
        let mut m = &meshes[&p.name];
        if p.name == "wrist_bellows" {
            // The bellows bends with the wrist: a small leak per posed export.
            m = Box::leak(Box::new(skin_bellows(hand, m, angles)));
        }
        for (i, place) in hand.places[&p.name].iter().enumerate() {
            let name = if hand.places[&p.name].len() > 1 { format!("{}_{:02}", p.name, i + 1) } else { p.name.clone() };
            nodes.push(Node { name, mesh: m, mat: look_mat(p.look), pose: poses[&p.link].then(place) });
        }
    }
    for (b, m) in bought {
        nodes.push(Node { name: b.name.clone(), mesh: m, mat: b.mat, pose: poses[&b.link] });
    }
    nodes
}

/// The wrist bellows at wrist angles `angles`: every point follows `bellows_weight(z)` of the
/// flexion and of the deviation (forearm frame).
pub fn skin_bellows(hand: &Hand, m: &TriMesh, angles: &Angles) -> TriMesh {
    let a = hand.model.resolve(angles);
    let (qf, qd) = (a["wrist_flex"].to_radians(), a["wrist_dev"].to_radians());
    let jf = hand.model.joint("wrist_flex");
    let jd = hand.model.joint("wrist_dev");
    let mut out = m.clone();
    for v in out.v.iter_mut() {
        let w = crate::forearm::bellows_weight(v[2]);
        let pose = jf.origin.then(&Pose::rot(jf.axis, w * qf)).then(&jd.origin).then(&Pose::rot(jd.axis, w * qd)).then(&jd.origin.inverse());
        *v = pose.point(*v);
    }
    out
}

/// Lighter copies of every mesh: each decimated to `max_err` mm, and further, in proportion,
/// so the whole set stays under `budget` triangles (0: no budget).
pub fn lod(meshes: &BTreeMap<String, TriMesh>, max_err: f64, budget: usize) -> BTreeMap<String, TriMesh> {
    let total: usize = meshes.values().map(|m| m.f.len()).sum();
    let frac = if budget == 0 { 1.0 } else { (budget as f64 / total.max(1) as f64).min(1.0) };
    meshes
        .par_iter()
        .map(|(n, m)| {
            let target = if budget == 0 { 0 } else { ((m.f.len() as f64 * frac) as usize).max(600) };
            (n.clone(), crate::decimate::decimate(m, max_err, target))
        })
        .collect()
}

/// The light set: each printed part to about 6 % of its triangles, at least 4 k, at most
/// 25 k (60 k for the Voronoi shells and covers, whose holes make the silhouette).
pub fn lod_light(meshes: &BTreeMap<String, TriMesh>) -> BTreeMap<String, TriMesh> {
    meshes
        .par_iter()
        .map(|(n, m)| {
            let cap = if n.contains("cover") || n.ends_with("_shell") { 60_000 } else { 25_000 };
            let target = ((m.f.len() as f64 * 0.06) as usize).clamp(4_000, cap);
            (n.clone(), crate::decimate::to_budget(m, LIGHT_ERR, target))
        })
        .collect()
}

/// Bought parts for the light set: 5 k triangles each at most (the board's STL included).
fn lod_bought_light(bought: &[(Bought, TriMesh)]) -> Vec<(Bought, TriMesh)> {
    bought
        .par_iter()
        .map(|(b, m)| {
            let d = crate::decimate::to_budget(m, LIGHT_ERR, 5_000.min(m.f.len()));
            (Bought { name: b.name.clone(), link: b.link.clone(), shape: b.shape.clone(), mat: b.mat, res: b.res, mesh: None }, d)
        })
        .collect()
}

fn lod_bought(bought: &[(Bought, TriMesh)], max_err: f64) -> Vec<(Bought, TriMesh)> {
    bought
        .iter()
        .map(|(b, m)| {
            // A model that is not a closed manifold (the board's STL) is kept as it is.
            let d = if m.check_manifold().0 { crate::decimate::decimate(m, max_err, 0) } else { m.clone() };
            let d = if d.f.is_empty() { m.clone() } else { d };
            (Bought { name: b.name.clone(), link: b.link.clone(), shape: b.shape.clone(), mat: b.mat, res: b.res, mesh: None }, d)
        })
        .collect()
}

/// The light set's error cap: generous, the triangle budget is what stops it.
pub const LIGHT_ERR: f64 = 1.5;

pub fn previews(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(Bought, TriMesh)], out: &Path) {
    let mats = materials();
    let light = lod_light(meshes);
    let lb = lod_bought_light(bought);
    for (name, a) in [("home", zero()), ("power_grasp", power_grasp())] {
        let nodes = scene(hand, &light, &lb, &a);
        io::write(&out.join(format!("assembly_{name}_light.glb")), &io::glb(&nodes, &mats));
    }
}


/// A part placed on the bed: its mesh in print orientation with its lowest corner at the
/// origin, and the link-frame to that frame.
pub struct Printed {
    pub mesh: TriMesh,
    pub to_bed: Pose,
    pub size: V3,
}

pub fn printed(p: &crate::parts::PartDef, m: &TriMesh) -> Printed {
    let r = m.transformed(&p.print);
    let b = r.bounds();
    let to_bed = Pose::trans(scale(b.min, -1.0)).then(&p.print);
    Printed { mesh: m.transformed(&to_bed), to_bed, size: b.size() }
}

/// Printed mass (g) of a part: the outer skin (3 walls, 1.2 mm) solid, the inside at the
/// slicer's sparse infill (15 % PETG, 20 % TPU), at the filament's density.
pub fn printed_mass_g(material: &str, vol: f64, area: f64) -> f64 {
    let infill = if material.starts_with("TPU") { 0.20 } else { 0.15 };
    let skin = (area * 1.2).min(vol).max(0.0);
    density(material) * (skin + infill * (vol - skin).max(0.0))
}

/// Catalogue mass (g) of a bought part and where it comes from.
pub fn bought_mass_g(name: &str, vol: f64) -> (f64, &'static str) {
    if name.starts_with("sc09") {
        (SC09.mass_g, "Waveshare SC09 datasheet")
    } else if name.starts_with("sts3215") || name.starts_with("st3215") {
        (ST3215.mass_g, "Waveshare ST3215 datasheet")
    } else if name.starts_with("pin_") || name.starts_with("knot_pin_") {
        (7.85e-3 * vol.max(0.0), "ISO 8734 steel dowel, 7.85 g/cm3 times its volume")
    } else if name.starts_with("magnet_") {
        (7.5e-3 * std::f64::consts::PI * 0.25 * crate::parts::MAG_D * crate::parts::MAG_D * crate::parts::MAG_T, "N52 NdFeB disc 4 x 2 mm, 7.5 g/cm3")
    } else if name.starts_with("fsr400") {
        (0.5, "Interlink FSR 400 short tail, about 0.5 g")
    } else if name.starts_with("fan_40x10") {
        (15.0, "40 x 40 x 10 mm 5 V fan, typical 15 g")
    } else if name.starts_with("carrier_board") {
        (25.0, "carrier board estimate (1.6 mm FR4 plus parts)")
    } else {
        (7.85e-3 * vol.max(0.0), "unknown bought part: steel by volume")
    }
}

pub fn density(material: &str) -> f64 {
    if material.starts_with("TPU") { crate::grow::TPU_DENSITY } else { crate::grow::PETG_DENSITY }
}

fn hex(rgb: [f64; 3]) -> String {
    let c = |v: f64| ((v.clamp(0.0, 1.0).powf(1.0 / 2.2)) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", c(rgb[0]), c(rgb[1]), c(rgb[2]))
}

/// Shelf packing of rectangles (w, h, id) on 256 x 256 plates; each may turn 90 deg.
/// Returns plates of (id, x, y, turned).
fn pack(items: &[(f64, f64, usize)]) -> Vec<Vec<(usize, f64, f64, bool)>> {
    const SIDE: f64 = 256.0;
    const MARGIN: f64 = 6.0;
    // 8 mm: tree supports branch past a part's footprint (Bambu flags path conflicts at 5).
    const GAP: f64 = 8.0;
    let usable = SIDE - 2.0 * MARGIN;
    // Longest side along x, tallest first.
    let mut v: Vec<(f64, f64, usize, bool)> = items
        .iter()
        .map(|&(w, h, id)| if h > w && h <= usable { (h, w, id, true) } else { (w, h, id, false) })
        .collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap().then(b.0.partial_cmp(&a.0).unwrap()));
    let mut plates: Vec<Vec<(usize, f64, f64, bool)>> = Vec::new();
    // Per plate: shelves (y, height, x used).
    let mut shelves: Vec<Vec<(f64, f64, f64)>> = Vec::new();
    for (w, h, id, turned) in v {
        // A big part (a third of the bed or more) prints alone: two elbow covers side by side
        // made Bambu stop on "gcode path conflicts" (their tree supports met).
        // The forearm spine halves (about a fifth of the bed) met the palm cover's supports too.
        if w * h > usable * usable / 5.0 {
            shelves.push(vec![(0.0, usable, usable + GAP)]);
            plates.push(vec![(id, MARGIN, MARGIN, turned)]);
            continue;
        }
        let mut placed = false;
        'outer: for (pi, sh) in shelves.iter_mut().enumerate() {
            for s in sh.iter_mut() {
                if h <= s.1 + 1e-9 && s.2 + w <= usable + 1e-9 {
                    plates[pi].push((id, MARGIN + s.2, MARGIN + s.0, turned));
                    s.2 += w + GAP;
                    placed = true;
                    break 'outer;
                }
            }
            let top = sh.last().map(|s| s.0 + s.1 + GAP).unwrap_or(0.0);
            if top + h <= usable + 1e-9 {
                sh.push((top, h, w + GAP));
                plates[pi].push((id, MARGIN, MARGIN + top, turned));
                placed = true;
                break;
            }
        }
        if !placed {
            shelves.push(vec![(0.0, h, w + GAP)]);
            plates.push(vec![(id, MARGIN, MARGIN, turned)]);
        }
    }
    plates
}

/// Mass properties of a link in SI: (kg, COM m, inertia kg m2 about the COM [xx yy zz xy xz yz]).
fn combine(items: &[(f64, V3, [f64; 6])]) -> (f64, V3, [f64; 6]) {
    let m: f64 = items.iter().map(|i| i.0).sum();
    if m <= 0.0 {
        return (0.0, [0.0; 3], [0.0; 6]);
    }
    let mut c = [0.0; 3];
    for (mi, ci, _) in items {
        c = add(c, scale(*ci, *mi / m));
    }
    let mut out = [0.0; 6];
    for (mi, ci, ii) in items {
        let d = sub(*ci, c);
        out[0] += ii[0] + mi * (d[1] * d[1] + d[2] * d[2]);
        out[1] += ii[1] + mi * (d[0] * d[0] + d[2] * d[2]);
        out[2] += ii[2] + mi * (d[0] * d[0] + d[1] * d[1]);
        out[3] += ii[3] - mi * d[0] * d[1];
        out[4] += ii[4] - mi * d[0] * d[2];
        out[5] += ii[5] - mi * d[1] * d[2];
    }
    (m, c, out)
}

/// Inertia tensor [xx yy zz xy xz yz] turned by a rotation.
fn rotate_inertia(r: &[[f64; 3]; 3], i: [f64; 6]) -> [f64; 6] {
    let t = [[i[0], i[3], i[4]], [i[3], i[1], i[5]], [i[4], i[5], i[2]]];
    let mut o = [[0.0; 3]; 3];
    for a in 0..3 {
        for b in 0..3 {
            let mut s = 0.0;
            for k in 0..3 {
                for l in 0..3 {
                    s += r[a][k] * t[k][l] * r[b][l];
                }
            }
            o[a][b] = s;
        }
    }
    [o[0][0], o[1][1], o[2][2], o[0][1], o[0][2], o[1][2]]
}

fn box_inertia(m: f64, s: V3) -> [f64; 6] {
    [m * (s[1] * s[1] + s[2] * s[2]) / 12.0, m * (s[0] * s[0] + s[2] * s[2]) / 12.0, m * (s[0] * s[0] + s[1] * s[1]) / 12.0, 0.0, 0.0, 0.0]
}

pub fn all(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(Bought, TriMesh)], grown: &BTreeMap<String, GrowSpec>, checks: &Value, out: &Path) -> Value {
    let t = std::time::Instant::now();
    let mats = materials();
    let parts_dir = out.join("parts");
    std::fs::create_dir_all(&parts_dir).unwrap();
    // 1. Per part: STL and 3MF on the bed (centred on a 256 plate).
    let printed: BTreeMap<String, Printed> = hand.parts.par_iter().map(|p| (p.name.clone(), printed(p, &meshes[&p.name]))).collect();
    hand.parts.par_iter().for_each(|p| {
        let pr = &printed[&p.name];
        let centre = Pose::trans([128.0 - 0.5 * pr.size[0], 128.0 - 0.5 * pr.size[1], 0.0]);
        let m = pr.mesh.transformed(&centre);
        io::write(&parts_dir.join(format!("{}.stl", p.name)), &io::stl(&m, &p.name));
        let obj = [io::Object3mf { name: p.name.clone(), mesh: &m, color: Some(hex(mats[look_mat(p.look)].rgb)), transform: None }];
        io::write(&parts_dir.join(format!("{}.3mf", p.name)), &io::three_mf(&obj, &p.name));
    });
    eprintln!("  export: parts {:.1}s", t.elapsed().as_secs_f64());
    // 2. Plates by material.
    let plates_dir = out.join("plates");
    std::fs::create_dir_all(&plates_dir).unwrap();
    let mut plate_rows = Vec::new();
    for (fam, test) in [("petg", false), ("tpu", true)] {
        let mut copies: Vec<(String, usize)> = Vec::new();
        for p in &hand.parts {
            if p.material.starts_with("TPU") != test {
                continue;
            }
            let n = hand.places[&p.name].len().max(p.qty);
            for k in 0..n {
                copies.push((p.name.clone(), k));
            }
        }
        let items: Vec<(f64, f64, usize)> = copies.iter().enumerate().map(|(i, (n, _))| (printed[n].size[0], printed[n].size[1], i)).collect();
        let mut plates = pack(&items);
        // The fit coupon's plate prints first (K22: fits are checked before the long plates).
        if let Some(i) = plates.iter().position(|pl| pl.iter().any(|&(id, ..)| copies[id].0 == "fit_coupon")) {
            let pl = plates.remove(i);
            plates.insert(0, pl);
        }
        for (pi, plate) in plates.iter().enumerate() {
            let objs: Vec<io::Object3mf> = plate
                .iter()
                .map(|&(id, x, y, turned)| {
                    let (name, k) = &copies[id];
                    let pr = &printed[name];
                    let place = if turned {
                        // Turn 90 deg about z: (x, y) -> (-y, x), then shift back into the slot.
                        Pose::trans([x + pr.size[1], y, 0.0]).then(&Pose::rot([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2))
                    } else {
                        Pose::trans([x, y, 0.0])
                    };
                    let p = hand.parts.iter().find(|q| &q.name == name).unwrap();
                    let label = if copies.iter().filter(|c| &c.0 == name).count() > 1 { format!("{name}_{:02}", k + 1) } else { name.clone() };
                    io::Object3mf { name: label, mesh: &pr.mesh, color: Some(hex(mats[look_mat(p.look)].rgb)), transform: Some(place) }
                })
                .collect();
            let file = format!("plate_{fam}_{:02}.3mf", pi + 1);
            io::write(&plates_dir.join(&file), &io::three_mf(&objs, &file));
            let grams: f64 = plate.iter().map(|&(id, ..)| {
                let n = &copies[id].0;
                let p = hand.parts.iter().find(|q| &q.name == n).unwrap();
                meshes[n].volume() * density(p.material)
            }).sum();
            plate_rows.push(json!({
                "file": format!("plates/{file}"),
                "material": if test { "TPU 95A" } else { "PETG" },
                "objects": objs.iter().map(|o| o.name.clone()).collect::<Vec<_>>(),
                "solid_mass_g": grams,
            }));
        }
    }
    eprintln!("  export: {} plates {:.1}s", plate_rows.len(), t.elapsed().as_secs_f64());
    // 3. GLB + OBJ + MTL at the two poses: full (decimated to 0.03 mm, nothing visible lost)
    // and light (about 0.9 M triangles, under 50 MB as GLB).
    let full = lod(meshes, 0.03, 0);
    let light = lod_light(meshes);
    let fb = lod_bought(bought, 0.03);
    let lb = lod_bought_light(bought);
    let mut lod_rows = Vec::new();
    for (tag, set, bset) in [("", &full, &fb), ("_light", &light, &lb)] {
        for (name, a) in [("home", zero()), ("power_grasp", power_grasp())] {
            let nodes = scene(hand, set, bset, &a);
            let glb = io::glb(&nodes, &mats);
            io::write(&out.join(format!("assembly_{name}{tag}.glb")), &glb);
            // OBJ for the full set only (the light set is GLB, for the apps).
            let mut obj_bytes = 0;
            if tag.is_empty() {
                let mtl = format!("assembly_{name}{tag}.mtl");
                let (o, m) = io::obj(&nodes, &mats, &mtl);
                io::write(&out.join(format!("assembly_{name}{tag}.obj")), o.as_bytes());
                io::write(&out.join(mtl), m.as_bytes());
                obj_bytes = o.len();
            }
            let tris: usize = nodes.iter().map(|n| n.mesh.f.len()).sum();
            lod_rows.push(json!({"file": format!("assembly_{name}{tag}.glb"), "triangles": tris, "glb_bytes": glb.len(), "obj_bytes": obj_bytes}));
        }
    }
    eprintln!("  export: assemblies {:.1}s", t.elapsed().as_secs_f64());
    // 4. Mass properties per part and per link.
    let m = &hand.model;
    let home = m.poses(&zero());
    let mut part_rows = Vec::new();
    let mut by_link: BTreeMap<String, Vec<(f64, V3, [f64; 6])>> = BTreeMap::new();
    let mut part_mass: BTreeMap<String, f64> = BTreeMap::new();
    // What each link should weigh, summed straight from its rows (for the mass check).
    let mut expect: BTreeMap<String, f64> = BTreeMap::new();
    for p in &hand.parts {
        let mesh = &meshes[&p.name];
        let (vol, com, iu) = mesh.mass_properties();
        let rho = density(p.material); // g/mm3
        let solid_g = vol * rho;
        let mass_g = printed_mass_g(p.material, vol, mesh.area());
        part_mass.insert(p.name.clone(), mass_g);
        // Uniform-density tensor scaled to the printed mass (walls and infill spread alike).
        let i_part = iu.map(|x| x * (mass_g / vol.max(1e-9)) * 1e-3 * 1e-6);
        for place in &hand.places[&p.name] {
            let c = place.point(com);
            let i = rotate_inertia(&place.r, i_part);
            by_link.entry(p.link.clone()).or_default().push((mass_g * 1e-3, scale(c, 1e-3), i));
            *expect.entry(p.link.clone()).or_default() += mass_g;
        }
        let g = p.grow.as_ref().and_then(|g| g.result.as_ref()).map(|r| r.summary.clone());
        part_rows.push(json!({
            "name": p.name,
            "link": p.link,
            "material": p.material,
            "look": format!("{:?}", p.look),
            "copies": hand.places[&p.name].len(),
            "mass_g": mass_g,
            "mass_g_solid": solid_g,
            "volume_mm3": vol,
            "com_link_mm": com,
            "inertia_about_com_kg_m2": i_part,
            "print_size_mm": printed[&p.name].size,
            "print_note": p.print_note,
            "pins": p.pins.iter().map(|(j, l)| json!({"joint": j, "length_mm": l})).collect::<Vec<_>>(),
            "screws": p.screws,
            "files": {"stl": format!("parts/{}.stl", p.name), "3mf": format!("parts/{}.3mf", p.name)},
            "grown": g,
        }));
    }
    // Bought parts in their links (servos, fans, board, steel pins, magnets, FSRs) at
    // catalogue mass; the tensor is the mesh's own shape scaled to that mass.
    let mut bought_rows = Vec::new();
    for (b, bm) in bought {
        let (vol, com, iu) = bm.mass_properties();
        let bb = bm.bounds();
        let (mass_g, source) = bought_mass_g(&b.name, vol);
        let ok = vol.is_finite() && vol > 1e-3 && com.iter().all(|x| x.is_finite()) && iu.iter().all(|x| x.is_finite()) && !bm.f.is_empty();
        let (c, i) = if ok {
            (com, iu.map(|x| x * (mass_g / vol) * 1e-3 * 1e-6))
        } else {
            let c = if bm.f.is_empty() { [0.0; 3] } else { scale(add(bb.min, bb.max), 0.5) };
            let size = if bm.f.is_empty() { [1.0; 3] } else { bb.size() };
            (c, box_inertia(mass_g * 1e-3, scale(size, 1e-3)))
        };
        by_link.entry(b.link.clone()).or_default().push((mass_g * 1e-3, scale(c, 1e-3), i));
        *expect.entry(b.link.clone()).or_default() += mass_g;
        bought_rows.push(json!({"name": b.name, "link": b.link, "mass_g": mass_g, "mass_source": source, "triangles": bm.f.len(), "com_link_mm": c}));
    }
    let links: Vec<Value> = m
        .links
        .iter()
        .map(|l| {
            let (mass, com, i) = combine(by_link.get(l).map(|v| v.as_slice()).unwrap_or(&[]));
            json!({
                "parts_sum_g": expect.get(l).copied().unwrap_or(0.0),
                "name": l,
                "mass_kg": mass,
                "com_m": com,
                "inertia_about_com_kg_m2": {"ixx": i[0], "iyy": i[1], "izz": i[2], "ixy": i[3], "ixz": i[4], "iyz": i[5]},
                "frame_at_home_hand_m": {"origin": scale(home[l].t, 1e-3), "rotation": home[l].r},
                "parts": hand.parts.iter().filter(|p| &p.link == l).map(|p| p.name.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    // Mass check: each link's mass against the sum of its rows (10 %), every tensor finite,
    // positive definite on the diagonal and obeying the triangle inequality; every joint pin
    // must have a mesh.
    let mut mass_rows = Vec::new();
    let mut mass_pass = true;
    for l in &links {
        let name = l["name"].as_str().unwrap_or_default().to_string();
        let got = l["mass_kg"].as_f64().unwrap_or(f64::NAN) * 1e3;
        let want = l["parts_sum_g"].as_f64().unwrap_or(0.0);
        let it = &l["inertia_about_com_kg_m2"];
        let d: Vec<f64> = ["ixx", "iyy", "izz", "ixy", "ixz", "iyz"].iter().map(|k| it[*k].as_f64().unwrap_or(f64::NAN)).collect();
        let finite = d.iter().all(|x| x.is_finite());
        let tri = finite && d[0] > 0.0 && d[1] > 0.0 && d[2] > 0.0 && d[0] + d[1] >= d[2] * (1.0 - 1e-6) && d[0] + d[2] >= d[1] * (1.0 - 1e-6) && d[1] + d[2] >= d[0] * (1.0 - 1e-6);
        let rel = if want > 0.0 { (got - want).abs() / want } else { f64::INFINITY };
        let ok = got.is_finite() && got > 0.0 && rel <= 0.10 && tri;
        mass_pass &= ok;
        mass_rows.push(json!({"link": name, "mass_g": got, "parts_sum_g": want, "rel_diff": rel, "inertia_finite": finite, "inertia_valid": tri, "pass": ok}));
    }
    let pin_rows: Vec<Value> = m
        .joints
        .iter()
        .filter(|j| hand.parts.iter().any(|p| p.pins.iter().any(|(n, _)| n == &j.name)))
        .map(|j| {
            let n = format!("pin_{}", j.name);
            let tris = bought.iter().find(|(b, _)| b.name == n).map(|(_, bm)| bm.f.len()).unwrap_or(0);
            json!({"pin": n, "triangles": tris, "pass": tris > 0})
        })
        .collect();
    let empty_bought: Vec<String> = bought.iter().filter(|(_, bm)| bm.f.is_empty()).map(|(b, _)| b.name.clone()).collect();
    let pins_meshed = pin_rows.iter().all(|r| r["pass"] == true) && empty_bought.is_empty();
    let total_g: f64 = mass_rows.iter().map(|r| r["mass_g"].as_f64().unwrap_or(0.0)).sum();
    let mass_check = json!({
        "pass": mass_pass && pins_meshed,
        "rule": "each link mass within 10 % of the sum of its printed parts (walls plus infill) and bought parts (catalogue); every inertia tensor finite with a valid diagonal; every joint pin and every bought part meshed",
        "total_g": total_g,
        "links": mass_rows,
        "pins": pin_rows,
        "empty_bought_meshes": empty_bought,
    });
    eprintln!("  export: mass check pass {} total {:.0} g", mass_check["pass"], total_g);
    let joints: Vec<Value> = m
        .joints
        .iter()
        .map(|j| {
            let (o, a) = m.joint_world(&zero(), &j.name);
            json!({
                "name": j.name,
                "type": "revolute",
                "parent": j.parent,
                "child": j.child,
                "origin_in_parent_m": scale(j.origin.t, 1e-3),
                "rotation_in_parent": j.origin.r,
                "axis_in_joint_frame": j.axis,
                "origin_hand_at_home_m": scale(o, 1e-3),
                "axis_hand_at_home": a,
                "limits_deg": j.limits,
                "servo_id": j.servo,
                "coupled_to": j.coupled.as_ref().map(|c| json!({"joint": c.0, "ratio": c.1})),
            })
        })
        .collect();
    // 5. assembly.json: every occurrence with its pose at both poses.
    let mut occ = Vec::new();
    for (pose_name, a) in [("home", zero()), ("power_grasp", power_grasp())] {
        let poses = m.poses(&a);
        for p in &hand.parts {
            let places = &hand.places[&p.name];
            for (k, place) in places.iter().enumerate() {
                let name = if places.len() > 1 { format!("{}_{:02}", p.name, k + 1) } else { p.name.clone() };
                let world = poses[&p.link].then(place);
                let from_bed = world.then(&printed[&p.name].to_bed.inverse());
                occ.push(json!({"pose": pose_name, "name": name, "part": p.name, "link": p.link, "link_to_hand": world.matrix(), "bed_file_to_hand": from_bed.matrix()}));
            }
        }
    }
    let assembly = json!({
        "units": "mm, deg",
        "frame": "hand frame: origin at the wrist flexion pin, +Z distal along the middle finger, +Y dorsal, +X radial (thumb side), right hand",
        "note": "link_to_hand places the part's link-frame geometry; bed_file_to_hand places the part as written in parts/<part>.stl (print orientation, lowest corner at the origin before centring at (128, 128)); poses are row-major 3 x 4",
        "bed_centre_offset_mm": [128.0, 128.0, 0.0],
        "parts": part_rows,
        "occurrences": occ,
        "joints": joints,
        "links": links,
        "poses_deg": {"home": zero(), "power_grasp": m.resolve(&power_grasp())},
        "bought_in_previews": bought.iter().map(|(b, _)| b.name.clone()).collect::<Vec<_>>(),
        "bought": bought_rows,
        "skinned": [{
            "part": "wrist_bellows",
            "link": "forearm",
            "rule": "flexible TPU: each vertex (hand frame at home, mm) turns by w * wrist_flex about the wrist_flex joint, then by w * wrist_dev about the wrist_dev joint, with w = smoothstep(z, -17, 4) (0 at the forearm cuff, 1 at the palm collar); the GLB/OBJ exports are already bent this way",
            "weight_z_mm": [-17.0, 4.0],
        }],
        "plates": plate_rows,
    });
    io::json_pretty(&out.join("assembly.json"), &assembly);
    eprintln!("  export: assembly.json {:.1}s", t.elapsed().as_secs_f64());
    // 6. Flat Voronoi pattern, tileable: 120 mm square, cells graded 6 to 10 mm.
    let side = 120.0;
    let pat = crate::voronoi::flat_pattern(side, &|x, _y| 6.0 + 4.0 * (0.5 - 0.5 * (std::f64::consts::TAU * x / side).cos()), crate::parts::STRUT, 11);
    io::write(&out.join("voronoi/voronoi_pattern.svg"), pat.svg("HandKit Voronoi, cells 6 to 10 mm graded, struts 1.8 mm, tileable 120 mm").as_bytes());
    let px = 1440;
    let (mask, height) = pat.raster(px, crate::parts::STRUT);
    io::png(&out.join("voronoi/voronoi_mask.png"), px as u32, px as u32, 1, &mask);
    io::png(&out.join("voronoi/voronoi_height.png"), px as u32, px as u32, 1, &height);
    let lat: Vec<Value> = hand.lattices.iter().map(|(n, l)| json!({"surface": n, "cells": l.seeds.len(), "open": l.open.iter().filter(|o| **o).count(), "size_min_mm": l.size.iter().copied().fold(f64::INFINITY, f64::min), "size_max_mm": l.size.iter().copied().fold(0.0, f64::max)})).collect();
    io::json_pretty(&out.join("voronoi/lattices.json"), &json!({"strut_mm": crate::parts::STRUT, "flat_tile_mm": side, "flat_cells": pat.seeds.len(), "pixels_per_mm": px as f64 / side, "surfaces": lat}));
    eprintln!("  export: voronoi {:.1}s", t.elapsed().as_secs_f64());
    // 7. handkit/spec.json.
    let mut ck = checks.clone();
    ck["summary"]["mass_pass"] = mass_check["pass"].clone();
    spec_json(hand, &links, &joints, &part_mass, grown, &ck);
    // 8. SolidCraft design + STEP through viaform-core.
    let mut sc = solidcraft(hand, &printed, out);
    eprintln!("  export: solidcraft {:.1}s", t.elapsed().as_secs_f64());
    // STEP: faceted, written here (see step_faceted), the printed parts at home.
    let home_ref = &home;
    let nodes: Vec<(String, TriMesh, Pose)> = hand
        .parts
        .par_iter()
        .flat_map_iter(|p| {
            let m = &meshes[&p.name];
            let d = crate::decimate::to_budget_quadric(m, LIGHT_ERR, ((m.f.len() as f64 * 0.02) as usize).clamp(1_500, 6_000));
            let places = hand.places[&p.name].clone();
            let n = places.len();
            places.into_iter().enumerate().map(move |(k, pl)| (if n > 1 { format!("{}_{:02}", p.name, k + 1) } else { p.name.clone() }, d.clone(), home_ref[&p.link].then(&pl))).collect::<Vec<_>>()
        })
        .collect();
    let tris: usize = nodes.iter().map(|n| n.1.f.len()).sum();
    // ViaForm's STEP reader takes B-rep solids (MANIFOLD_SOLID_BREP of ADVANCED_FACEs), not
    // FACETED_BREP: each triangle is a planar face bounded by line edges.
    let step = step_brep(&nodes, "handkit_assembly");
    io::write(&out.join("handkit_assembly.step"), step.as_bytes());
    sc["step_faceted"] = json!({"file": "handkit_assembly.step", "breps": nodes.len(), "triangles": tris, "entities": "MANIFOLD_SOLID_BREP of planar ADVANCED_FACEs (SHELL_BASED_SURFACE_MODEL where a light mesh is not closed)", "decimation": "a quadric copy of each part, 1.5 k to 6 k triangles (STEP stays near 100 MB)", "bytes": step.len()});
    io::json_pretty(&out.join("solidcraft.json"), &sc);
    eprintln!("  export: step {:.1}s ({} tris)", t.elapsed().as_secs_f64(), tris);
    json!({"plates": plate_rows, "solidcraft": sc, "assemblies": lod_rows, "mass_check": mass_check})
}

fn spec_json(hand: &Hand, links: &[Value], joints: &[Value], part_mass: &BTreeMap<String, f64>, grown: &BTreeMap<String, GrowSpec>, checks: &Value) {
    let m = &hand.model;
    let digits: Vec<Value> = std::iter::once(&THUMB)
        .chain(FINGERS.iter())
        .map(|d| json!({"name": d.name, "mc_mm": d.mc, "pp_mm": d.pp, "mp_mm": if d.mp > 0.0 { json!(d.mp) } else { Value::Null }, "dp_mm": d.dp, "width_at_pip_mm": d.w_pip}))
        .collect();
    let servos: Vec<Value> = m.servo_order().iter().map(|j| {
        let id = j.servo.unwrap_or(0);
        let model = if id >= 17 || crate::forearm::bay_of(id).kind == crate::forearm::Kind::Sts { "STS3215" } else { "SC09" };
        json!({"id": id, "joint": j.name, "model": model})
    }).collect();
    let grow: Vec<Value> = grown.iter().map(|(n, g)| json!({"part": n, "summary": g.result.as_ref().map(|r| r.summary.clone())})).collect();
    let printed_mass: f64 = hand.parts.iter().map(|p| part_mass[&p.name] * hand.places[&p.name].len() as f64).sum();
    let v = json!({
        "source": "handkit/SPEC.md sections 2 to 6, written by handkit-cad from the constants in handkit/cad/src (model.rs, parts.rs, forearm.rs)",
        "units": {"cad": "mm, deg", "links_and_joints": "m, kg, kg m2 (SI)"},
        "size": {
            "hand_length_mm": HAND_LENGTH,
            "breadth_mm": BREADTH,
            "palm_thickness_mm": PALM_THICKNESS,
            "finger_thickness_mm": [18.0, 20.0],
            "digits": digits,
            "mcp_centres_mm": (0..4).map(|f| json!({"finger": FINGERS[f].name, "centre": mcp_centre(f), "splay_deg": SPLAY[f]})).collect::<Vec<_>>(),
            "thumb_cmc_mm": THUMB_CMC,
            "thumb_axis_from_palm_plane_deg": THUMB_OUT_DEG,
            "thumb_radial_deg": THUMB_RADIAL_DEG,
            "abd_offset_mm": ABD_OFFSET,
            "cmc_abd_offset_mm": CMC_ABD_OFFSET,
            "wrist_dev_offset_mm": DEV_OFFSET,
        },
        "range_of_motion_deg": {
            "wrist_flex": WRIST_FLEX, "wrist_dev": WRIST_DEV,
            "finger_abd": ABD, "middle_abd": ABD_MIDDLE,
            "finger_mcp": MCP, "finger_pip": PIP, "finger_dip": DIP, "dip_to_pip_ratio": DIP_RATIO,
            "thumb_cmc_flex": CMC_FLEX, "thumb_cmc_abd": CMC_ABD, "thumb_mcp": THUMB_MCP, "thumb_ip": THUMB_IP,
        },
        "counts": {"joints": m.joints.len(), "driven": m.joints.iter().filter(|j| j.servo.is_some()).count(), "coupled": m.joints.iter().filter(|j| j.coupled.is_some()).count(), "actuators": 18},
        "actuation": {
            "revision": "R2 (SPEC 4R) with the R3 changes the CAD applies (SPEC 4S): STS3215 on every flexion axis, SC09 on the abductions (still in the forearm, see README)",
            "flexion_servo": {"name": ST3215.name, "body_mm": ST3215.body, "mass_g": ST3215.mass_g, "stall_kg_cm_at_6v": 15.0, "ids": [2, 3, 5, 6, 8, 9, 11, 12, 13, 15, 16], "count": 11},
            "abduction_servo": {"name": SC09.name, "body_mm": SC09.body, "mass_g": SC09.mass_g, "stall_kg_cm": SC09.stall_kgcm, "ids": [1, 4, 7, 10, 14], "count": 5},
            "wrist_servo": {"name": ST3215.name, "body_mm": ST3215.body, "mass_g": ST3215.mass_g, "stall_kg_cm_at_6v": 15.0, "ids": [17, 18], "count": 2},
            "servo_bays": crate::forearm::bays().iter().map(|b| json!({"id": b.id, "kind": format!("{:?}", b.kind), "row": if b.row > 0.0 { "radial" } else { "ulnar" }, "z_mm": b.z, "spool_axis_origin_mm": b.spool_pose().t})).collect::<Vec<_>>(),
            "spool_radius_mm": SPOOL_R,
            "spool_grooves": 2,
            "joint_pulley_radius_mm": {"mcp": MCP_PULLEY_R, "pip": PIP_PULLEY_R, "dip_coupling_on_dip": DIP_PULLEY_R, "dip_coupling_on_pip": DIP_COUPLING_PIP_R, "abduction": PULLEY_R, "thumb_cmc_flex": PULLEY_R, "thumb_cmc_abd": PULLEY_R, "thumb_mcp": MCP_PULLEY_R, "thumb_ip": PIP_PULLEY_R},
            "tendon": {"type": "braided UHMWPE (Dyneema) 100 lb", "diameter_mm": TENDON_D, "pull_cap_n": TENDON_PULL_N, "antagonist_pre_n": TENDON_PRE_N, "peak_cap_n": TENDON_PULL_N, "peak_max_s": 2.0, "sustained_cap_n": 55.0, "termination": "three wraps round a 3 mm steel pin, then the knot (C3)"},
            "sheath": {"type": "PTFE liner inside a steel spring (C5)", "id_mm": SHEATH_ID, "od_mm": SHEATH_OD, "spring_od_mm": 3.2, "seat_spring_d_mm": crate::forearm::SPRING_SEAT_D, "seat_liner_d_mm": crate::forearm::LINER_SEAT_D},
            "thermal": {"fans": crate::forearm::FANS.len(), "fan_mm": [crate::forearm::FAN_SIZE, crate::forearm::FAN_SIZE, crate::forearm::FAN_T], "derate_start_c": 60.0, "cut_c": 65.0},
            "spool_sts3215": {"parts": ["spool_sts3215_hub", "spool_sts3215_drum x2"], "spline_teeth": crate::forearm::SPLINE_TEETH, "tendon_per_tooth_mm": std::f64::consts::TAU * SPOOL_R / crate::forearm::SPLINE_TEETH},
            "fits": {"press_bore_mm": crate::parts::press_bore(), "slip_bore_mm": crate::parts::slip_bore(), "source": "handkit/cad/fits.json, from the printed fit_coupon (B1)"},
            "fingertip_sensor": {"type": "Interlink FSR 400", "diameter_mm": 2.0 * crate::parts::FSR_R, "thickness_mm": crate::parts::FSR_T, "links": ["index_distal", "middle_distal", "ring_distal", "little_distal", "thumb_distal"]},
            "spool_pull_at_stall_n": {"sts3215_6v": 15.0 * 9.81 / (SPOOL_R / 10.0), "sc09": SC09.stall_kgcm * 9.81 / (SPOOL_R / 10.0)},
            "pins": {"diameter_mm": PIN_D, "press_bore_mm": crate::parts::press_bore(), "slip_bore_mm": crate::parts::slip_bore()},
            "wrist_linkage": crate::linkage::report(m),
        },
        "electronics": {
            "controller": "Raspberry Pi Pico 2 (RP2350)",
            "supply": "6 V 20 A (SPEC 4R), firmware total cap 16 A",
            "logic": "5 V buck to VSYS",
            "buses": [{"name": "fingers", "pins": "GP0/GP1/GP2", "servos": "1..12"}, {"name": "thumb", "pins": "GP7/GP8/GP9", "servos": "13..16"}, {"name": "wrist", "pins": "GP10/GP11/GP12", "servos": "17..18"}],
            "bus_baud": 1_000_000,
            "board_mm": [90.0, 60.0, 1.6],
            "fsr_inputs": 5,
        },
        "servo_ids": servos,
        "coordinates": "hand frame: origin at the wrist flexion pin, +Z distal, +Y dorsal, +X radial; right hand",
        "links": links,
        "joints": joints,
        "masses": {
            "printed_parts_g": printed_mass,
            "per_part_g": part_mass,
            "note": "printed masses are walls plus infill: a 1.2 mm skin (3 walls of 0.42 mm) solid, the rest at 15 % (PETG 1.27 g/cm3) or 20 % (TPU 1.21 g/cm3); bought parts at catalogue mass (see links[].parts_sum_g and docs/handkit/cad/assembly.json bought); the sliced masses in docs/handkit/cad/slice.json include supports",
        },
        "generative": grow,
        "checks_summary": checks["summary"],
    });
    io::json_pretty(&crate::root().join("handkit/spec.json"), &v);
}

/// The assembly into a SolidCraft design (one occurrence per printed copy, a revolute joint per
/// hand joint between the links' anchor parts, the other parts of a link rigid to its anchor),
/// saved as .sc, exported as STEP, then reopened to check the round trip.
fn solidcraft(hand: &Hand, printed: &BTreeMap<String, Printed>, out: &Path) -> Value {
    let m = &hand.model;
    let home = m.poses(&zero());
    let parts_dir = out.join("parts");
    let mut parts = Vec::new();
    let mut anchor: BTreeMap<String, String> = BTreeMap::new();
    let mut rigid = Vec::new();
    for p in &hand.parts {
        let places = &hand.places[&p.name];
        for (k, place) in places.iter().enumerate() {
            let name = if places.len() > 1 { format!("{}_{:02}", p.name, k + 1) } else { p.name.clone() };
            let centre = Pose::trans([128.0 - 0.5 * printed[&p.name].size[0], 128.0 - 0.5 * printed[&p.name].size[1], 0.0]);
            let file_to_link = centre.then(&printed[&p.name].to_bed).inverse();
            let pose = home[&p.link].then(place).then(&file_to_link);
            parts.push(json!({"name": name, "file": parts_dir.join(format!("{}.stl", p.name)).to_string_lossy(), "pose": pose.matrix(), "properties": {"material": p.material}}));
            match anchor.get(&p.link) {
                None => {
                    anchor.insert(p.link.clone(), name.clone());
                }
                Some(a) => rigid.push(json!({"name": format!("{name}_fixed"), "type": "rigid", "parent": a, "child": name, "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]})),
            }
        }
    }
    // Joint frames in the child anchor's file coordinates.
    let mut joints = Vec::new();
    for j in &m.joints {
        let (Some(pa), Some(ch)) = (anchor.get(&j.parent), anchor.get(&j.child)) else { continue };
        let cp = hand.parts.iter().find(|p| p.name == *ch || ch.starts_with(&format!("{}_", p.name)) && hand.places[&p.name].len() > 1).unwrap();
        let centre = Pose::trans([128.0 - 0.5 * printed[&cp.name].size[0], 128.0 - 0.5 * printed[&cp.name].size[1], 0.0]);
        let link_to_file = centre.then(&printed[&cp.name].to_bed);
        joints.push(json!({
            "name": j.name, "type": "revolute", "parent": pa, "child": ch,
            "origin": link_to_file.point([0.0; 3]), "axis": link_to_file.vector(j.axis), "limits_deg": j.limits,
        }));
    }
    joints.extend(rigid);
    let spec = json!({"parts": parts, "joints": joints});
    let mut ws = viaform_core::Workspace::new(false);
    let mut rep = serde_json::Map::new();
    let t = std::time::Instant::now();
    match viaform_core::generative::assemble(&mut ws.cad, &spec) {
        Ok(v) => {
            rep.insert("assemble".into(), json!({"parts": v["parts"], "joints": v["joints"], "seconds": t.elapsed().as_secs_f64()}));
        }
        Err(e) => {
            rep.insert("assemble_error".into(), json!(e));
            return Value::Object(rep);
        }
    }
    let sc = out.join("handkit.sc");
    match ws.cad_execute("file.save_as", &json!({"path": sc.to_string_lossy()})) {
        Ok(_) => {
            rep.insert("sc".into(), json!({"file": "handkit.sc", "bytes": std::fs::metadata(&sc).map(|m| m.len()).unwrap_or(0)}));
        }
        Err(e) => {
            rep.insert("sc_error".into(), json!(e));
        }
    }
    let before_c = ws.cad_execute("component.list", &json!({})).ok();
    let before_j = ws.cad_execute("joint.list", &json!({})).ok();
    let t2 = std::time::Instant::now();
    let step = out.join("solidcraft_export_test.step");
    match ws.cad_execute("file.export", &json!({"path": step.to_string_lossy()})) {
        Ok(_) => {
            rep.insert("step".into(), json!({"file": "solidcraft_export_test.step", "bytes": std::fs::metadata(&step).map(|m| m.len()).unwrap_or(0), "seconds": t2.elapsed().as_secs_f64()}));
        }
        Err(e) => {
            rep.insert("step_error".into(), json!(e));
        }
    }
    // Round trip: reopen the .sc in a fresh session and compare.
    let mut ws2 = viaform_core::Workspace::new(false);
    match ws2.cad_execute("doc.open", &json!({"path": sc.to_string_lossy()})) {
        Ok(_) => {
            let after_c = ws2.cad_execute("component.list", &json!({})).ok();
            let after_j = ws2.cad_execute("joint.list", &json!({})).ok();
            let count = |v: &Option<Value>| -> usize {
                v.as_ref().map(|v| match v {
                    Value::Array(a) => a.len(),
                    Value::Object(o) => o.values().find_map(|x| x.as_array().map(|a| a.len())).unwrap_or(0),
                    _ => 0,
                }).unwrap_or(0)
            };
            let (bc, ac, bj, aj) = (count(&before_c), count(&after_c), count(&before_j), count(&after_j));
            rep.insert("round_trip".into(), json!({"components_before": bc, "components_after": ac, "joints_before": bj, "joints_after": aj, "pass": bc == ac && bj == aj && aj > 0}));
        }
        Err(e) => {
            rep.insert("round_trip_error".into(), json!(e));
        }
    }
    Value::Object(rep)
}

/// B-rep STEP (AP214): one MANIFOLD_SOLID_BREP per printed copy (a SHELL_BASED_SURFACE_MODEL
/// when the mesh is not closed), every triangle a planar ADVANCED_FACE with shared line
/// edges, placed at `pose` in the hand frame, mm.
pub fn step_brep(nodes: &[(String, TriMesh, Pose)], title: &str) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(s, "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('ViaForm HandKit assembly, planar B-rep'),'2;1');\nFILE_NAME('{title}.step','2026-11-26T00:00:00',(''),(''),'handkit-cad','ViaForm','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;");
    let id = std::cell::Cell::new(0usize);
    let e = |s: &mut String, body: String| -> usize {
        id.set(id.get() + 1);
        let _ = writeln!(s, "#{}={body};", id.get());
        id.get()
    };
    let app = e(&mut s, "APPLICATION_CONTEXT('core data for automotive mechanical design processes')".into());
    e(&mut s, format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
    let pc = e(&mut s, format!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
    let prod = e(&mut s, format!("PRODUCT('{title}','{title}','HandKit printed parts at home',(#{pc}))"));
    let pdf = e(&mut s, format!("PRODUCT_DEFINITION_FORMATION('','',#{prod})"));
    let pdc = e(&mut s, format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"));
    let pd = e(&mut s, format!("PRODUCT_DEFINITION('design','',#{pdf},#{pdc})"));
    let pds = e(&mut s, format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
    let lu = e(&mut s, "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))".into());
    let au = e(&mut s, "(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))".into());
    let su = e(&mut s, "(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())".into());
    let unc = e(&mut s, format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-03),#{lu},'distance_accuracy_value','')"));
    let ctx = e(&mut s, format!("(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{lu},#{au},#{su}))REPRESENTATION_CONTEXT('',''))"));
    let o = e(&mut s, "CARTESIAN_POINT('',(0.,0.,0.))".into());
    let dz = e(&mut s, "DIRECTION('',(0.,0.,1.))".into());
    let dx = e(&mut s, "DIRECTION('',(1.,0.,0.))".into());
    let ax = e(&mut s, format!("AXIS2_PLACEMENT_3D('',#{o},#{dz},#{dx})"));
    let mut items = vec![ax];
    let f6 = |x: f64| format!("{:.5}", x);
    for (name, m, pose) in nodes {
        let mut m = m.clone();
        m.compact();
        let pts: Vec<V3> = m.v.iter().map(|v| pose.point(*v)).collect();
        // Drop degenerate triangles (no plane).
        let tris: Vec<[u32; 3]> = m
            .f
            .iter()
            .copied()
            .filter(|t| norm(cross(sub(pts[t[1] as usize], pts[t[0] as usize]), sub(pts[t[2] as usize], pts[t[0] as usize]))) > 1e-9)
            .collect();
        if tris.is_empty() {
            continue;
        }
        // Closed and manifold: every edge used once each way.
        let mut used: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
        for t in &tris {
            for k in 0..3 {
                *used.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
            }
        }
        let closed = used.iter().all(|(&(a, b), &n)| n == 1 && used.get(&(b, a)) == Some(&1));
        let vp: Vec<usize> = pts
            .iter()
            .map(|q| {
                let c = e(&mut s, format!("CARTESIAN_POINT('',({},{},{}))", f6(q[0]), f6(q[1]), f6(q[2])));
                e(&mut s, format!("VERTEX_POINT('',#{c})"))
            })
            .collect();
        let mut edges: std::collections::HashMap<(u32, u32), usize> = std::collections::HashMap::new();
        let mut faces = Vec::with_capacity(tris.len());
        for t in &tris {
            let mut oes = Vec::new();
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let key = (a.min(b), a.max(b));
                let ec = match edges.get(&key) {
                    Some(&x) => x,
                    None => {
                        let (pa, pb) = (pts[key.0 as usize], pts[key.1 as usize]);
                        let d = sub(pb, pa);
                        let l = norm(d).max(1e-12);
                        let dir = e(&mut s, format!("DIRECTION('',({},{},{}))", f6(d[0] / l), f6(d[1] / l), f6(d[2] / l)));
                        let vec = e(&mut s, format!("VECTOR('',#{dir},{})", f6(l)));
                        let c0 = e(&mut s, format!("CARTESIAN_POINT('',({},{},{}))", f6(pa[0]), f6(pa[1]), f6(pa[2])));
                        let line = e(&mut s, format!("LINE('',#{c0},#{vec})"));
                        let x = e(&mut s, format!("EDGE_CURVE('',#{},#{},#{line},.T.)", vp[key.0 as usize], vp[key.1 as usize]));
                        edges.insert(key, x);
                        x
                    }
                };
                let fwd = a == key.0;
                oes.push(e(&mut s, format!("ORIENTED_EDGE('',*,*,#{ec},{})", if fwd { ".T." } else { ".F." })));
            }
            let lp = e(&mut s, format!("EDGE_LOOP('',(#{},#{},#{}))", oes[0], oes[1], oes[2]));
            let fb = e(&mut s, format!("FACE_OUTER_BOUND('',#{lp},.T.)"));
            let [p0, p1, p2] = t.map(|i| pts[i as usize]);
            let n = cross(sub(p1, p0), sub(p2, p0));
            let n = scale(n, 1.0 / norm(n));
            let r = sub(p1, p0);
            let r = scale(r, 1.0 / norm(r).max(1e-12));
            let c = e(&mut s, format!("CARTESIAN_POINT('',({},{},{}))", f6(p0[0]), f6(p0[1]), f6(p0[2])));
            let dn = e(&mut s, format!("DIRECTION('',({},{},{}))", f6(n[0]), f6(n[1]), f6(n[2])));
            let dr = e(&mut s, format!("DIRECTION('',({},{},{}))", f6(r[0]), f6(r[1]), f6(r[2])));
            let a2 = e(&mut s, format!("AXIS2_PLACEMENT_3D('',#{c},#{dn},#{dr})"));
            let pl = e(&mut s, format!("PLANE('',#{a2})"));
            faces.push(e(&mut s, format!("ADVANCED_FACE('',(#{fb}),#{pl},.T.)")));
        }
        let list: Vec<String> = faces.iter().map(|f| format!("#{f}")).collect();
        if closed {
            let sh = e(&mut s, format!("CLOSED_SHELL('',({}))", list.join(",")));
            items.push(e(&mut s, format!("MANIFOLD_SOLID_BREP('{name}',#{sh})")));
        } else {
            let sh = e(&mut s, format!("OPEN_SHELL('',({}))", list.join(",")));
            items.push(e(&mut s, format!("SHELL_BASED_SURFACE_MODEL('{name}',(#{sh}))")));
        }
    }
    let list: Vec<String> = items.iter().map(|b| format!("#{b}")).collect();
    let rep = e(&mut s, format!("ADVANCED_BREP_SHAPE_REPRESENTATION('{title}',({}),#{ctx})", list.join(",")));
    e(&mut s, format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
    s.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    s
}

/// Faceted STEP (AP214, one FACETED_BREP per printed copy, placed at `pose` in the hand frame,
/// mm). SolidCraft's STEP export takes only solid (B-rep) bodies, so the mesh parts are
/// written here, decimated to `max_err`.
#[allow(dead_code)]
pub fn step_faceted(nodes: &[(String, TriMesh, Pose)], title: &str) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(s, "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('ViaForm HandKit assembly, faceted'),'2;1');\nFILE_NAME('{title}.step','2026-11-26T00:00:00',(''),(''),'handkit-cad','ViaForm','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;");
    let id = std::cell::Cell::new(0usize);
    let e = |s: &mut String, body: String| -> usize {
        id.set(id.get() + 1);
        let _ = writeln!(s, "#{}={body};", id.get());
        id.get()
    };
    let app = e(&mut s, "APPLICATION_CONTEXT('core data for automotive mechanical design processes')".into());
    e(&mut s, format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
    let pc = e(&mut s, format!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
    let prod = e(&mut s, format!("PRODUCT('{title}','{title}','HandKit printed parts at home',(#{pc}))"));
    let pdf = e(&mut s, format!("PRODUCT_DEFINITION_FORMATION('','',#{prod})"));
    let pdc = e(&mut s, format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"));
    let pd = e(&mut s, format!("PRODUCT_DEFINITION('design','',#{pdf},#{pdc})"));
    let pds = e(&mut s, format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
    let lu = e(&mut s, "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))".into());
    let au = e(&mut s, "(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))".into());
    let su = e(&mut s, "(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())".into());
    let unc = e(&mut s, format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-03),#{lu},'distance_accuracy_value','')"));
    let ctx = e(&mut s, format!("(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{lu},#{au},#{su}))REPRESENTATION_CONTEXT('',''))"));
    let o = e(&mut s, "CARTESIAN_POINT('',(0.,0.,0.))".into());
    let dz = e(&mut s, "DIRECTION('',(0.,0.,1.))".into());
    let dx = e(&mut s, "DIRECTION('',(1.,0.,0.))".into());
    let ax = e(&mut s, format!("AXIS2_PLACEMENT_3D('',#{o},#{dz},#{dx})"));
    let mut breps = Vec::new();
    for (name, m, pose) in nodes {
        let base = id.get() + 1;
        for v in &m.v {
            let q = pose.point(*v);
            e(&mut s, format!("CARTESIAN_POINT('',({:.4},{:.4},{:.4}))", q[0], q[1], q[2]));
        }
        let mut faces = Vec::with_capacity(m.f.len());
        for t in &m.f {
            let pl = e(&mut s, format!("POLY_LOOP('',(#{},#{},#{}))", base + t[0] as usize, base + t[1] as usize, base + t[2] as usize));
            let fb = e(&mut s, format!("FACE_OUTER_BOUND('',#{pl},.T.)"));
            faces.push(e(&mut s, format!("FACE('',(#{fb}))")));
        }
        let list: Vec<String> = faces.iter().map(|f| format!("#{f}")).collect();
        let sh = e(&mut s, format!("CLOSED_SHELL('',({}))", list.join(",")));
        breps.push(e(&mut s, format!("FACETED_BREP('{name}',#{sh})")));
    }
    let items: Vec<String> = std::iter::once(ax).chain(breps).map(|b| format!("#{b}")).collect();
    let rep = e(&mut s, format!("FACETED_BREP_SHAPE_REPRESENTATION('{title}',({}),#{ctx})", items.join(",")));
    e(&mut s, format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
    s.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    s
}
