//! Files: per-part STL and 3MF, print plates, assembly GLB (light) at home and grasp, STEP,
//! assembly.json (joints, links, masses, inertias, mates, fasteners, tendons, order hints),
//! tendons.json and handkit/spec.json.
use std::collections::BTreeMap;
use std::path::Path;

use rayon::prelude::*;
use serde_json::{Value, json};

use crate::bought::{Bought, Kind};
use crate::geom::*;
use crate::io::{self, Mat, Node};
use crate::layout::*;
use crate::mesh::TriMesh;
use crate::model::*;
use crate::parts::*;

pub fn materials() -> Vec<Mat> {
    vec![
        Mat { name: "shell_petg_black".into(), rgb: [0.028, 0.030, 0.034], metallic: 0.0, roughness: 0.55 },
        Mat { name: "pad_tpu_grey".into(), rgb: [0.085, 0.088, 0.094], metallic: 0.0, roughness: 0.9 },
        Mat { name: "mech_petg_dark".into(), rgb: [0.05, 0.052, 0.058], metallic: 0.0, roughness: 0.55 },
        Mat { name: "skin_tpu_grey".into(), rgb: [0.06, 0.062, 0.068], metallic: 0.0, roughness: 0.85 },
        Mat { name: "steel".into(), rgb: [0.6, 0.6, 0.62], metallic: 1.0, roughness: 0.3 },
        Mat { name: "actuator_black".into(), rgb: [0.012, 0.012, 0.014], metallic: 0.2, roughness: 0.4 },
        Mat { name: "board_green".into(), rgb: [0.02, 0.12, 0.05], metallic: 0.0, roughness: 0.5 },
        Mat { name: "tendon_dyneema".into(), rgb: [0.8, 0.78, 0.7], metallic: 0.0, roughness: 0.7 },
    ]
}

pub fn look_mat(l: Look) -> usize {
    match l {
        Look::Shell => 0,
        Look::Pad => 1,
        Look::Mech => 2,
        Look::Skin => 3,
    }
}

fn bought_mat(k: Kind) -> usize {
    match k {
        Kind::Actuator => 5,
        Kind::Board => 6,
        Kind::Gland => 5,
        _ => 4,
    }
}

pub fn density(material: &str) -> f64 {
    if material.starts_with("TPU") { TPU_DENSITY } else { PETG_DENSITY }
}

/// Printed mass (g): the outer skin (3 walls, 1.2 mm) solid, the inside at the slicer's sparse
/// infill (15 % PETG, 20 % TPU; 100 % for the spools), at the filament's density.
pub fn printed_mass_g(name: &str, material: &str, vol: f64, area: f64) -> f64 {
    let infill = if name.starts_with("spool") { 1.0 } else if material.starts_with("TPU") { 0.20 } else { 0.15 };
    let skin = (area * 1.2).min(vol).max(0.0);
    density(material) * (skin + infill * (vol - skin).max(0.0))
}

fn hex(rgb: [f64; 3]) -> String {
    let c = |v: f64| ((v.clamp(0.0, 1.0).powf(1.0 / 2.2)) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", c(rgb[0]), c(rgb[1]), c(rgb[2]))
}

pub struct Printed {
    pub mesh: TriMesh,
    pub size: V3,
}

pub fn printed(p: &PartDef, m: &TriMesh) -> Printed {
    let r = m.transformed(&p.print);
    let b = r.bounds();
    let to_bed = Pose::trans(scale(b.min, -1.0)).then(&p.print);
    Printed { mesh: m.transformed(&to_bed), size: b.size() }
}

/// Light copy of a mesh for the GLB and STEP.
pub fn light(m: &TriMesh, frac: f64, lo: usize, hi: usize) -> TriMesh {
    let target = ((m.f.len() as f64 * frac) as usize).clamp(lo, hi);
    if m.f.len() <= target { m.clone() } else { crate::decimate::to_budget_quadric(m, 0.03, target) }
}

/// Light copy for the GLB (the photos and viaform-report's checks read it): the collapse error
/// stays at most 0.12 mm, so the triangle budget is a target, not a limit.
pub fn light_glb(m: &TriMesh, frac: f64, lo: usize, hi: usize) -> TriMesh {
    let target = ((m.f.len() as f64 * frac) as usize).clamp(lo, hi);
    if m.f.len() <= target { m.clone() } else { crate::decimate::to_budget_quadric_capped(m, 0.03, target, 0.12) }
}

/// Scene nodes at `angles`: printed parts, bought parts, and the tendons as thin tubes.
pub fn scene<'a>(h: &Hand, meshes: &'a BTreeMap<String, TriMesh>, bought: &'a [(Bought, TriMesh)], tendon_meshes: &'a [(String, TriMesh)], angles: &Angles) -> Vec<Node<'a>> {
    let poses = h.model.poses(angles);
    let mut nodes = Vec::new();
    for p in h.parts.iter().filter(|p| p.assembled) {
        for (i, pl) in p.places.iter().enumerate() {
            let name = if p.places.len() > 1 { format!("{}_{:02}", p.name, i + 1) } else { p.name.clone() };
            nodes.push(Node { name, mesh: &meshes[&p.name], mat: look_mat(p.look), pose: poses[&p.link].then(pl) });
        }
    }
    for (b, m) in bought {
        nodes.push(Node { name: b.name.clone(), mesh: m, mat: bought_mat(b.kind), pose: poses[&b.link] });
    }
    for (n, m) in tendon_meshes {
        nodes.push(Node { name: format!("tendon_{n}"), mesh: m, mat: 7, pose: Pose::ID });
    }
    nodes
}

/// Tendon polylines at a pose as 0.5 mm radius tubes (hand frame).
pub fn tendon_meshes(h: &Hand, a: &Angles) -> Vec<(String, TriMesh)> {
    h.tendons
        .par_iter()
        .map(|t| {
            let mut caps = Vec::new();
            for pl in t.polylines(&h.model, a) {
                for w in pl.windows(2) {
                    if norm(sub(w[1], w[0])) > 1e-6 {
                        caps.push(crate::sdf::capsule(w[0], w[1], 0.5));
                    }
                }
            }
            let m = crate::mesh::surface(&crate::sdf::union(caps), 0.3);
            (t.name.clone(), light(&m, 0.15, 400, 6000))
        })
        .collect()
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// Shelf packing of rectangles (w, h, id) on 256 x 256 plates; each may turn 90 deg.
/// Returns plates of (id, x, y, turned).
pub fn pack(items: &[(f64, f64, usize)]) -> Vec<Vec<(usize, f64, f64, bool)>> {
    const SIDE: f64 = 256.0;
    const MARGIN: f64 = 6.0;
    // 12 mm: tree supports branch past a part's footprint (Bambu flagged path conflicts at 5,
    // and at 8 between a wrist spool and a proximal phalanx in R5).
    const GAP: f64 = 12.0;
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
        // The forearm spine halves (about a fifth of the bed) met the palm cover's supports too,
        // and in R5 the frame met the elbow cap's (an eighth of the bed each).
        if w * h > usable * usable / 8.0 {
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
pub fn combine(items: &[(f64, V3, [f64; 6])]) -> (f64, V3, [f64; 6]) {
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
pub fn rotate_inertia(r: &[[f64; 3]; 3], i: [f64; 6]) -> [f64; 6] {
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

/// Replace `dst` by the finished folder `tmp`: the old folder is renamed aside first, then
/// `tmp` takes its name (one rename each, so `dst` is missing only between the two renames),
/// then the old copy is deleted.
pub fn swap_dir(tmp: &Path, dst: &Path) {
    let old = dst.with_file_name(format!(".{}.old-{}", dst.file_name().unwrap().to_string_lossy(), std::process::id()));
    let _ = std::fs::remove_dir_all(&old);
    let had = dst.exists();
    if had {
        std::fs::rename(dst, &old).unwrap();
    }
    std::fs::rename(tmp, dst).unwrap();
    if had {
        let _ = std::fs::remove_dir_all(&old);
    }
}

fn rot_rows(p: &Pose) -> Value {
    json!(p.r.map(|row| row.map(r3)))
}

fn tensor(i: [f64; 6]) -> Value {
    json!({"ixx": i[0], "iyy": i[1], "izz": i[2], "ixy": i[3], "ixz": i[4], "iyz": i[5]})
}

/// Every export. Returns a summary (plates, files, masses) for the README.
pub fn all(h: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(Bought, TriMesh)], checks: &Value, out: &Path) -> Value {
    let t = std::time::Instant::now();
    let mats = materials();
    // parts/ and plates/ are built in a temporary folder next to them and swapped in with a
    // rename, so a reader (the FEA run) never sees a half-written or missing folder.
    let final_parts = out.join("parts");
    let parts_dir = out.join(format!(".parts.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parts_dir);
    std::fs::create_dir_all(&parts_dir).unwrap();
    let m = &h.model;
    let home = m.poses(&zero());
    // 1. Per part: STL and 3MF on the bed (centred on the 256 plate).
    let printed: BTreeMap<String, Printed> = h.parts.par_iter().map(|p| (p.name.clone(), printed(p, &meshes[&p.name]))).collect();
    h.parts.par_iter().for_each(|p| {
        let pr = &printed[&p.name];
        let centre = Pose::trans([128.0 - 0.5 * pr.size[0], 128.0 - 0.5 * pr.size[1], 0.0]);
        let mm = pr.mesh.transformed(&centre);
        io::write(&parts_dir.join(format!("{}.stl", p.name)), &io::stl(&mm, &p.name));
        let obj = [io::Object3mf { name: p.name.clone(), mesh: &mm, color: Some(hex(mats[look_mat(p.look)].rgb)), transform: None }];
        io::write(&parts_dir.join(format!("{}.3mf", p.name)), &io::three_mf(&obj, &p.name));
    });
    // The palm seat check ran on the in-memory meshes: re-read the palm pad and palm STLs
    // just written, bring them back to the palm link frame and measure again. A difference
    // means the published files are not what was checked, and the export stops here (the old
    // parts/ folder stays).
    {
        let back = |name: &str| -> TriMesh {
            let p = h.parts.iter().find(|p| p.name == name).unwrap();
            let pr = &printed[name];
            let r = meshes[name].transformed(&p.print);
            let to_bed = Pose::trans(scale(r.bounds().min, -1.0)).then(&p.print);
            let centre = Pose::trans([128.0 - 0.5 * pr.size[0], 128.0 - 0.5 * pr.size[1], 0.0]);
            let file = io::read_stl(&std::fs::read(parts_dir.join(format!("{name}.stl"))).unwrap());
            file.transformed(&centre.then(&to_bed).inverse())
        };
        let again = crate::checks::seat_metrics(&back("palm_pad"), &back("palm"));
        let was = &checks["ball_contact"]["seat_mesh"];
        let num = |v: &Value, k: &str| v[k].as_f64().unwrap_or(f64::NAN);
        let mut diffs = vec![(num(&again, "cone_max_error_mm") - num(was, "cone_max_error_mm")).abs()];
        for i in 0..3 {
            diffs.push((num(&again["rest"][i], "offset_from_seat_axis_mm") - num(&was["rest"][i], "offset_from_seat_axis_mm")).abs());
        }
        let worst = diffs.iter().cloned().fold(0.0, f64::max);
        if !(worst <= 0.1) || again["pass"] != was["pass"] {
            let _ = std::fs::remove_dir_all(&parts_dir);
            panic!("export: parts/palm_pad.stl differs from the checked mesh (seat metrics off by {worst:.3} mm, pass {} against {}); nothing published", again["pass"], was["pass"]);
        }
        eprintln!("  export: seat re-measured on the written STLs (within {worst:.3} mm)");
    }
    swap_dir(&parts_dir, &final_parts);
    eprintln!("  export: parts {:.1}s", t.elapsed().as_secs_f64());
    // 2. Plates: PETG and TPU, every copy, shelf packed; the fit coupon on the first PETG plate.
    let final_plates = out.join("plates");
    let plates_dir = out.join(format!(".plates.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&plates_dir);
    std::fs::create_dir_all(&plates_dir).unwrap();
    let mut plate_rows = Vec::new();
    for (fam, tpu) in [("petg", false), ("tpu", true)] {
        let mut copies: Vec<(String, usize)> = Vec::new();
        for p in h.parts.iter().filter(|p| p.material.starts_with("TPU") == tpu) {
            for k in 0..p.places.len().max(1) {
                copies.push((p.name.clone(), k));
            }
        }
        // The coupon first so it lands on plate 1.
        copies.sort_by_key(|c| if c.0 == "fit_coupon" { 0 } else { 1 });
        // A part over 120 mm tall prints alone (R5: the frame's tree supports met the spools').
        let items: Vec<(f64, f64, usize)> = copies.iter().enumerate().map(|(i, (n, _))| {
            let sz = printed[n].size;
            if sz[2] > 120.0 { (244.0, 244.0, i) } else { (sz[0], sz[1], i) }
        }).collect();
        let mut plates = pack(&items);
        if let Some(pi) = plates.iter().position(|pl| pl.iter().any(|x| copies[x.0].0 == "fit_coupon")) {
            plates.swap(0, pi);
        }
        for (pi, plate) in plates.iter().enumerate() {
            let objs: Vec<io::Object3mf> = plate
                .iter()
                .map(|&(id, x, y, turned)| {
                    let (name, k) = &copies[id];
                    let pr = &printed[name];
                    let place = if turned { Pose::trans([x + pr.size[1], y, 0.0]).then(&Pose::rot([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2)) } else { Pose::trans([x, y, 0.0]) };
                    let p = h.parts.iter().find(|q| &q.name == name).unwrap();
                    let label = if p.places.len() > 1 { format!("{name}_{:02}", k + 1) } else { name.clone() };
                    io::Object3mf { name: label, mesh: &pr.mesh, color: Some(hex(mats[look_mat(p.look)].rgb)), transform: Some(place) }
                })
                .collect();
            let file = format!("plate_{fam}_{:02}.3mf", pi + 1);
            io::write(&plates_dir.join(&file), &io::three_mf(&objs, &file));
            plate_rows.push(json!({"file": format!("plates/{file}"), "material": if tpu { "TPU 95A" } else { "PETG" }, "objects": objs.iter().map(|o| o.name.clone()).collect::<Vec<_>>()}));
        }
    }
    swap_dir(&plates_dir, &final_plates);
    eprintln!("  export: {} plates {:.1}s", plate_rows.len(), t.elapsed().as_secs_f64());
    // 3. Light GLB at home and at the power grasp (printed + bought + tendons).
    // The forearm skins (sleeve halves, elbow cap, wrist skin) are large thin shells with the
    // Voronoi panel and the split lap: at the 40k budget the quadric collapse tore their edges
    // in the photos (VF-4 review), so they keep up to 400k triangles each.
    let skin_part = |n: &str| matches!(n, "forearm_sleeve" | "forearm_sleeve_elbow" | "elbow_cap" | "wrist_skin");
    // The forearm frame halves are large thin-walled parts: at 40k triangles the decimation
    // itself left walls under 0.4 mm that viaform-report's DFM (run on the GLB) counted.
    let frame_part = |n: &str| matches!(n, "forearm_frame" | "forearm_frame_elbow");
    let light_parts: BTreeMap<String, TriMesh> = meshes
        .par_iter()
        .map(|(n, mm)| {
            let l = if skin_part(n) {
                light_glb(mm, 0.5, 4_000, 400_000)
            } else if frame_part(n) {
                light_glb(mm, 0.25, 4_000, 120_000)
            } else {
                light_glb(mm, 0.10, 4_000, 40_000)
            };
            (n.clone(), l)
        })
        .collect();
    let light_bought: Vec<(Bought, TriMesh)> = bought.par_iter().map(|(b, mm)| (b.clone(), light_glb(mm, 0.3, 200, 4_000))).collect();
    let mut glb_rows = Vec::new();
    for (name, a) in [("home", zero()), ("power_grasp", power_grasp())] {
        let tm = tendon_meshes(h, &a);
        let nodes = scene(h, &light_parts, &light_bought, &tm, &a);
        let glb = io::glb(&nodes, &mats);
        io::write(&out.join(format!("assembly_{name}.glb")), &glb);
        let tris: usize = nodes.iter().map(|n| n.mesh.f.len()).sum();
        glb_rows.push(json!({"file": format!("assembly_{name}.glb"), "triangles": tris, "bytes": glb.len(), "nodes": nodes.len()}));
    }
    eprintln!("  export: glb {:.1}s", t.elapsed().as_secs_f64());
    // 4. STEP: planar B-rep of printed and bought parts at home.
    let mut nodes: Vec<(String, TriMesh, Pose)> = Vec::new();
    for p in h.parts.iter().filter(|p| p.assembled) {
        // STEP weight (R5 render request): at most 2,500 triangles per part keeps the file
        // near 100 MB and under viaform-drawing's curve budget; the GLB keeps the detail.
        let d = light(&meshes[&p.name], 0.012, 800, 2_500);
        for (k, pl) in p.places.iter().enumerate() {
            let n = if p.places.len() > 1 { format!("{}_{:02}", p.name, k + 1) } else { p.name.clone() };
            nodes.push((n, d.clone(), home[&p.link].then(pl)));
        }
    }
    for (b, mm) in &light_bought {
        nodes.push((b.name.clone(), light(mm, 0.3, 60, 500), home[&b.link]));
    }
    let step = step_brep(&nodes, "handkit_assembly");
    io::write(&out.join("handkit_assembly.step"), step.as_bytes());
    eprintln!("  export: step {:.1}s", t.elapsed().as_secs_f64());
    // 5. Mass properties per part and per link.
    let mut part_rows = Vec::new();
    let mut by_link: BTreeMap<String, Vec<(f64, V3, [f64; 6])>> = BTreeMap::new();
    let mut link_parts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut printed_total = 0.0;
    for p in &h.parts {
        let mesh = &meshes[&p.name];
        let (vol, com, iu) = mesh.mass_properties();
        let mass_g = printed_mass_g(&p.name, p.material, vol, mesh.area());
        let i_part = iu.map(|x| x * (mass_g / vol.max(1e-9)) * 1e-3 * 1e-6);
        if p.assembled {
            for pl in &p.places {
                let i = rotate_inertia(&pl.r, i_part);
                by_link.entry(p.link.clone()).or_default().push((mass_g * 1e-3, scale(pl.point(com), 1e-3), i));
                printed_total += mass_g;
            }
            link_parts.entry(p.link.clone()).or_default().push(p.name.clone());
        }
        part_rows.push(json!({
            "name": p.name, "link": p.link, "material": p.material, "look": format!("{:?}", p.look),
            "copies": p.places.len(), "assembled": p.assembled, "flexible": p.flexible,
            "mass_g": mass_g, "mass_g_solid": vol * density(p.material), "volume_mm3": vol,
            "com_link_mm": com, "inertia_about_com_kg_m2": i_part,
            "places_in_link": p.places.iter().map(|pl| json!({"rotation": rot_rows(pl), "origin_mm": pl.t.map(r3)})).collect::<Vec<_>>(),
            "print_to_bed": rot_rows(&p.print), "print_size_mm": printed[&p.name].size, "print_note": p.print_note,
            "files": {"stl": format!("parts/{}.stl", p.name), "3mf": format!("parts/{}.3mf", p.name)},
            "assembly_order_hint": p.order, "group": p.group,
        }));
    }
    let mut bought_rows = Vec::new();
    let mut bought_total = 0.0;
    for (b, mm) in bought {
        let (vol, com, iu) = mm.mass_properties();
        let i = iu.map(|x| x * (b.mass_g / vol.max(1e-9)) * 1e-3 * 1e-6);
        by_link.entry(b.link.clone()).or_default().push((b.mass_g * 1e-3, scale(com, 1e-3), i));
        link_parts.entry(b.link.clone()).or_default().push(b.name.clone());
        bought_total += b.mass_g;
        bought_rows.push(json!({"name": b.name, "link": b.link, "kind": format!("{:?}", b.kind).to_lowercase(), "spec": b.spec, "count": b.count, "mass_g": b.mass_g, "mass_source": b.source,
            "com_link_mm": com, "axis_link": b.axis, "length_mm": b.length_mm, "assembly_order_hint": b.order}));
    }
    let mut links = Vec::new();
    for l in &m.links {
        let items = by_link.get(l).cloned().unwrap_or_default();
        let (mass, com, inertia) = combine(&items);
        // A link with nothing on it (the knuckles, thumb_cmc) gets a tiny body so simulators load.
        let (mass, inertia) = if mass <= 0.0 { (1e-4, [1e-9, 1e-9, 1e-9, 0.0, 0.0, 0.0]) } else { (mass, inertia) };
        let f = home[l];
        links.push(json!({"name": l, "parent": m.parent_joint(l).map(|j| j.parent.clone()), "mass_kg": mass, "com_m": com, "inertia_about_com_kg_m2": tensor(inertia),
            "frame_at_home_hand_m": {"origin": scale(f.t, 1e-3), "rotation": rot_rows(&f)}, "parts": link_parts.get(l).cloned().unwrap_or_default()}));
    }
    // 6. Joints.
    let joints: Vec<Value> = m
        .joints
        .iter()
        .map(|j| {
            let (o, ax) = m.joint_world(&zero(), &j.name);
            json!({"name": j.name, "parent": j.parent, "child": j.child, "type": "revolute",
                "origin_in_parent_m": scale(j.origin.t, 1e-3), "rotation_in_parent": rot_rows(&j.origin), "axis_in_joint_frame": j.axis,
                "origin_hand_at_home_m": scale(o, 1e-3), "axis_hand_at_home": ax, "limits_deg": j.limits,
                "coupled_to": j.coupled.as_ref().map(|(c, r)| json!({"joint": c, "ratio": r})),
                "passive": j.passive, "stiffness_n_m_per_rad": if j.name.ends_with("_abd") && !j.name.starts_with("thumb") { Some(ABD_STIFFNESS) } else { None },
                "passive_rest_deg": FINGERS.iter().position(|f| j.name == format!("{}_abd", f.name)).map(abd_rest),
                // FEA VF-4: a finger abduction has no pin of its own. The MCP pin rocks in the
                // palm's double-cone bore and carries it, so the palm needs no boss on this axis.
                "carried_by": FINGERS.iter().find(|f| j.name == format!("{}_abd", f.name)).map(|f| json!({"pin": format!("pin_{}_mcp", f.name), "seat": "palm double-cone rocking bore", "note": "the abduction rocks the MCP pin in its bore; no separate abduction pin"})),
                "servo_id": Value::Null})
        })
        .collect();
    // 7. Occurrences (home and grasp), fasteners, mates, tendons.
    let mut occ = Vec::new();
    for (pn, a) in [("home", zero()), ("power_grasp", power_grasp())] {
        let ps = m.poses(&a);
        for p in h.parts.iter().filter(|p| p.assembled) {
            let pr = &printed[&p.name];
            let centre = Pose::trans([128.0 - 0.5 * pr.size[0], 128.0 - 0.5 * pr.size[1], 0.0]);
            let rr = meshes[&p.name].transformed(&p.print).bounds();
            let link_to_bed = centre.then(&Pose::trans(scale(rr.min, -1.0))).then(&p.print);
            for (k, pl) in p.places.iter().enumerate() {
                let name = if p.places.len() > 1 { format!("{}_{:02}", p.name, k + 1) } else { p.name.clone() };
                let part_to_hand = ps[&p.link].then(pl);
                occ.push(json!({"name": name, "part": p.name, "link": p.link, "pose": pn,
                    "link_to_hand": part_to_hand.matrix(), "bed_file_to_hand": part_to_hand.then(&link_to_bed.inverse()).matrix()}));
            }
        }
    }
    let fasteners: Vec<Value> = bought
        .iter()
        .filter(|(b, _)| matches!(b.kind, Kind::Screw | Kind::Pin | Kind::Insert))
        .map(|(b, mm)| {
            let bb = mm.bounds();
            json!({"name": b.name, "kind": format!("{:?}", b.kind).to_lowercase(), "spec": b.spec, "link": b.link, "centre_link_mm": bb.centre().map(r3),
                "insertion_direction_link": b.axis, "length_mm": b.length_mm, "assembly_order_hint": b.order})
        })
        .collect();
    let mut mates = Vec::new();
    for j in &m.joints {
        mates.push(json!({"type": "revolute_pin", "joint": j.name, "parent_link": j.parent, "child_link": j.child}));
    }
    for p in h.parts.iter().filter(|p| p.assembled && (p.look == Look::Pad || p.flexible)) {
        mates.push(json!({"type": "snap_on_pegs", "part": p.name, "onto_link": p.link, "note": "TPU part held by its pegs or loops, no glue"}));
    }
    for (b, _) in bought.iter().filter(|(b, _)| b.kind == Kind::Actuator) {
        mates.push(json!({"type": "cradle", "part": b.name, "link": b.link, "note": "slid into its cradle, locked by one radial M3"}));
    }
    mates.push(json!({"type": "ball_race", "parts": ["elbow_cap", "forearm_frame_elbow"], "balls": N_BALLS, "note": "pronation bearing: 5 mm balls loaded through the M6 plug hole"}));
    mates.push(json!({"type": "spigot", "part": "forearm_frame", "onto": "forearm_frame_elbow", "note": "8 mm spigot at the split (hand z -215) for alignment and a bolted flange, four M3x10 axial"}));
    mates.push(json!({"type": "slide_over", "part": "forearm_sleeve_elbow", "onto": "forearm_frame_elbow", "note": "slid from the elbow end, two M3 under the cap lip"}));
    mates.push(json!({"type": "slide_over", "part": "forearm_sleeve", "onto": "forearm_frame", "note": "slid from the wrist end over the elbow piece's 6 mm lap; the wrist lip hooks the frame's distal flange"}));
    // Named poses for the tendon polylines (render request 2026-11-28): home, the power grasp,
    // the catch pre-shape (thumb open beside the palm), every joint at its flexion limit.
    let catch_open = { let mut q = zero(); q.insert("thumb_cmc_abd".into(), crate::model::CMC_ABD[0]); q.insert("thumb_cmc_flex".into(), crate::model::CMC_FLEX[0]); q };
    let flex_max = { let mut q = zero(); for j in &m.joints { if j.coupled.is_none() && j.passive.is_none() { q.insert(j.name.clone(), j.limits[1]); } } q };
    let named = [("home", zero()), ("power_grasp", power_grasp()), ("catch_open", catch_open), ("flex_max", flex_max)];
    let tendons: Vec<Value> = h.tendons.iter().map(|t| t.to_json(m, &named)).collect();
    let units_json = unit_summary(&h.act);
    let mut order: Vec<(u32, String, String)> = h.parts.iter().filter(|p| p.assembled).map(|p| (p.order, p.name.clone(), p.group.to_string())).collect();
    order.extend(bought.iter().map(|(b, _)| (b.order, b.name.clone(), "bought".to_string())));
    order.sort();
    let rest: BTreeMap<String, f64> = FINGERS.iter().enumerate().filter(|(i, _)| abd_rest(*i) != 0.0).map(|(i, f)| (format!("{}_abd", f.name), abd_rest(i))).collect();
    let poses_deg = json!({"home": {}, "power_grasp": power_grasp(), "catch_open": named[2].1, "flex_max": named[3].1, "rest": rest});
    // Muscle units for the render: GLB objects, tendons, the joints they cross.
    let muscle_units: Vec<Value> = units(&h.act).iter().map(|u| {
        let ts: Vec<&Value> = tendons.iter().filter(|t| t["unit"] == json!(u.name)).collect();
        let mut js: Vec<String> = ts.iter().flat_map(|t| t["crosses_at_home"].as_array().cloned().unwrap_or_default()).filter_map(|c| c["joint"].as_str().map(String::from)).collect();
        if u.name == "PRO" { js.push("forearm_pro".into()); }
        js.sort(); js.dedup();
        let c = add(u.base, scale(u.axis, 0.5 * h.act.length()));
        json!({"name": u.name, "human": u.muscle, "link": u.link, "objects": [format!("actuator_{}", u.name), format!("lead_{}", u.name)], "tendons": ts.iter().map(|t| t["name"].clone()).collect::<Vec<_>>(), "joints": js, "centre_hand_mm": c.map(r3)})
    }).collect();
    // Contacts that are the design (a screw in its thread, a pin in its bore, an insert in its
    // boss, the leads bundled at the loop, a spool on its unit): every other overlap is a fault.
    let mut fits: Vec<Value> = Vec::new();
    for p in &h.parts {
        for (i, f) in p.fasteners.iter().enumerate() {
            let sn = format!("screw_{}_{}", p.name, i + 1);
            let into = f.into.strip_prefix("unit_").map(|u| format!("actuator_{u}")).unwrap_or(f.into.clone());
            fits.push(json!({"a": sn, "b": p.name, "why": "screw in its clearance or tapped hole"}));
            fits.push(json!({"a": sn, "b": into, "why": "screw in its thread"}));
        }
    }
    let adj = |l: &str| -> Vec<String> { let mut v = vec![l.to_string()]; for j in &m.joints { if j.parent == l { v.push(j.child.clone()) } if j.child == l { v.push(j.parent.clone()) } } v };
    for (b, _) in bought {
        match b.kind {
            Kind::Pin => { let ls = adj(&b.link); for p in h.parts.iter().filter(|p| ls.contains(&p.link)) { fits.push(json!({"a": b.name, "b": p.name, "why": "pin pressed in or running in its bore"})); } }
            Kind::Insert => {
                for p in h.parts.iter().filter(|p| p.link == b.link && (b.name.contains("plate") || b.name.contains("loading")) == (p.name == "elbow_cap")) { fits.push(json!({"a": b.name, "b": p.name, "why": "heat-set insert in its boss"})); }
                for (s2, _) in bought.iter().filter(|(s2, _)| matches!(s2.kind, Kind::Screw) && ((b.name.contains("plate") && s2.name.starts_with("screw_elbow_cap")) || (b.name.contains("loading") && s2.name.starts_with("screw_elbow_cap")) || (b.name.contains("sleeve") && s2.name.starts_with("screw_forearm_sleeve")))) { fits.push(json!({"a": s2.name, "b": b.name, "why": "screw in its insert"})); }
            }
            _ => {}
        }
        if b.name.starts_with("lead_") { fits.push(json!({"a": b.name, "b": "lead_*", "why": "unit leads run bundled in one sleeve at the elbow loop"})); }
    }
    for p in h.parts.iter().filter(|p| p.name.starts_with("spool_")) { fits.push(json!({"a": p.name, "b": "actuator_*", "why": "spool on its unit's output"})); }
    // VF-4: the rest of the contacts that are there by design, so viaform-report (which reads
    // names, see docs/handkit/render/forearm-look/report.json) can tell them from real ones.
    fits.push(json!({"a": "screw_spool_", "b": "actuator_*", "why": "spool screw in its unit's output"}));
    if let Some(fe) = h.parts.iter().find(|p| p.name == "forearm_frame_elbow") {
        for (i, _) in fe.fasteners.iter().enumerate().filter(|(_, f)| f.kind.contains("frame joint flange")) {
            for (b, _) in bought.iter().filter(|(b, _)| b.name.starts_with("insert_m3_flange_")) {
                fits.push(json!({"a": format!("screw_forearm_frame_elbow_{}", i + 1), "b": b.name, "why": "screw in its insert"}));
            }
        }
    }
    if let Some(fe) = h.parts.iter().find(|p| p.name == "forearm_frame_elbow") {
        for (i, _) in fe.fasteners.iter().enumerate().filter(|(_, f)| f.kind.contains("unit lock, in a heat-set insert")) {
            fits.push(json!({"a": format!("screw_forearm_frame_elbow_{}", i + 1), "b": "insert_m3_lock_tab", "why": "set screw in its insert"}));
        }
    }
    fits.push(json!({"a": "nut_quarter20_pem", "b": "end_plate_al", "why": "self-clinching nut pressed in the plate"}));
    fits.push(json!({"a": "bearing_race_balls", "b": "elbow_cap", "why": "race balls in their groove"}));
    fits.push(json!({"a": "bearing_race_balls", "b": "forearm_frame_elbow", "why": "race balls in their groove"}));
    fits.push(json!({"a": "mcp_ligament", "b": "palm", "why": "ligament band on the palm"}));
    for p in h.parts.iter().filter(|p| p.name.contains("pad")) {
        for q in h.parts.iter().filter(|q| q.link == p.link && !q.name.contains("pad")) {
            fits.push(json!({"a": p.name, "b": q.name, "why": "TPU pad on its core"}));
        }
    }
    fits.push(json!({"a": "wrist_skin", "b": "*", "why": "soft TPU skin, snug over the wrist mechanism (at most 0.8 mm squeeze in the CAD fields)"}));
    fits.push(json!({"a": "tendon_", "b": "*", "why": "Dyneema cord drawn straight between its sites: it runs in its PTFE channel, wraps and pins (checked by the tendon check, not as a body)"}));
    let asm = json!({
        "schema": "handkit-assembly/r5",
        "frame": "hand frame: +Z distal, +Y dorsal, +X radial for a LEFT hand (right-handed axes); a right hand is its mirror. Wrist crease at z = 0, elbow at z = -317 mm",
        "units": "links and joints in metres (SI), parts and fasteners in mm",
        "note": "generated by handkit/cad (cargo run --release -p handkit-cad); never edit by hand",
        "actuator": h.act,
        "links": links, "joints": joints, "poses_deg": poses_deg,
        "parts": part_rows, "bought": bought_rows, "occurrences": occ,
        "fasteners": fasteners, "mates": mates, "tendons": tendons, "units_muscles": units_json,
        "muscle_units": muscle_units, "intended_fits": fits,
        "assembly_order_hints": order.iter().map(|(o, n, g)| json!({"order": o, "item": n, "group": g})).collect::<Vec<_>>(),
        "plates": plate_rows,
        "wrist_extension_stop": ext_stop_report(h, &bought.iter().find(|(b, _)| b.name == "wrist_ext_stop_oring").unwrap().0),
        "checks_summary": checks["summary"],
    });
    let bytes = serde_json::to_vec_pretty(&asm).unwrap();
    io::write(&out.join("assembly.json"), &bytes);
    let wrist = wrist_report(h);
    io::json_pretty(&out.join("tendons.json"), &json!({"note": "MuJoCo spatial tendons: sites and cylinder wraps in link frames (mm), branches with divisors (EDC whiffletree); ORL = equality q_dip = 0.7 q_pip; crosses_at_home: dL/dq of the whole tendon about each driven joint with the coupled DIP following (PIP arm = own + 0.7 x DIP), over the divisors; joint_arms_at_home: each joint alone with every other joint held, DIP included (a simulator tendon Jacobian), with one-sided values and per_branch_dL_dq_mm_per_rad (one EDC slip, not over its divisor)", "tendons": tendons, "wrist": wrist}));
    {
        // The palm ball seat for the sim (MJCF primitives) and the render: palm link frame
        // (hand frame at home minus the palm origin), mm and deg.
        let st = &crate::parts::SEAT;
        let po = crate::model::palm_origin();
        io::json_pretty(&out.join("palm_seat.json"), &json!({
            "note": "Palm ball seat (R5): a soft TPU cushion of rim_t over the palmar face of the palm core, a conical seat (slope, radius, apex rounding) carved in it, a rounded heel lip; palm link frame, mm. y is dorsal, so the pad faces -y.",
            "frame": "palm link",
            "centre_mm": [st.c[0] - po[0], st.surface_y(0.0) - po[1], st.c[1] - po[2]],
            "axis": [0.0, -1.0, 0.0],
            "core_face_y_mm": st.core_y - po[1],
            "rim_y_mm": st.rim_y() - po[1],
            "rim_t_mm": st.rim_t,
            "seat_radius_mm": st.r,
            "slope_deg": st.slope_deg,
            "apex_round_mm": st.apex_r,
            "apex_depth_mm": st.depth(),
            "eminences": crate::parts::EMINENCES.iter().map(|(c, r)| json!({"centre_mm": [c[0] - po[0], st.rim_y() + r[1] - crate::parts::EMINENCE_H - po[1], c[1] - po[2]], "radii_mm": r, "proud_of_rim_mm": crate::parts::EMINENCE_H})).collect::<Vec<_>>(),
            "pad_left_at_apex_mm": st.rim_t - st.depth(),
            "lip": {"x_mm": [st.lip_x[0] - po[0], st.lip_x[1] - po[0]], "z_mm": st.lip_z - po[2], "radius_mm": st.lip_r, "proud_mm": st.lip_proud, "centre_y_mm": st.rim_y() + st.lip_r - st.lip_proud - po[1]},
            "material": {"palm_pad": "TPU 95A, 12 % gyroid (or foaming varioShore TPU)", "finger_pads": "TPU 95A, 20 % gyroid"},
        }));
    }
    // 8. handkit/spec.json: the numbers other workstreams read.
    let spec = json!({
        "revision": "R5", "source": "handkit/cad", "assembly_sha256": io::sha256_hex(&bytes),
        "hand_length_mm": HAND_LENGTH, "forearm_length_mm": FOREARM_LENGTH,
        "printed_mass_g": printed_total, "bought_mass_g": bought_total, "total_mass_g": printed_total + bought_total,
        "joints": m.joints.iter().map(|j| json!({"name": j.name, "limits_deg": j.limits, "coupled_to": j.coupled.as_ref().map(|c| &c.0), "passive": j.passive})).collect::<Vec<_>>(),
        "muscle_units": units_json, "actuator": h.act,
        "tendon_peak_n": TENDON_PEAK_N, "series_elastic_n_per_mm": SEA_K_N_PER_MM, "series_elastic": {"applies_to": ["fdp_index", "fdp_middle", "fdp_ring", "fdp_little", "fpl"], "k_n_per_mm": SEA_K_N_PER_MM, "preload_n": SEA_PRELOAD_N, "travel_to_stop_mm": SEA_TRAVEL_MM, "stop_n": SEA_STOP_N, "law": "F = 0 until the preload, then preload + k s up to the stop; past the stop only the line (about 80 N/mm) is in series"},
        "tendon": {"material": "UHMWPE 12-strand braid, 200 lb class", "diameter_mm": TENDON_D, "line_break_n": TENDON_BREAK_N, "termination": "spliced eye or 3+ turns round a 3 mm pin, no bare knots", "termination_efficiency": TENDON_TERMINATION_EFF, "break_at_termination_n": TENDON_BREAK_N * TENDON_TERMINATION_EFF, "impact_design_n": TENDON_IMPACT_N, "safety_factor_impact": TENDON_BREAK_N * TENDON_TERMINATION_EFF / TENDON_IMPACT_N},
        "checks": checks["summary"],
    });
    io::json_pretty(&crate::root().join("handkit/spec.json"), &spec);
    eprintln!("  export: json {:.1}s", t.elapsed().as_secs_f64());
    json!({"plates": plate_rows, "glb": glb_rows, "step_bytes": step.len(), "printed_mass_g": printed_total, "bought_mass_g": bought_total, "assembly_sha256": io::sha256_hex(&bytes)})
}

/// Wrist balance (sim item 16): every flexor's and extensor's moment arm about wrist_flex
/// (finite difference of its length, positive = shortens in flexion) at the named poses and
/// over the wrist range with the fingers at the power grasp, and the WFX capacity.
/// Wrist extension stop (carpus lug on the frame boss O-ring): the angle the lug meets the
/// O-ring and the boss face, the lever, and the bumper law the sim uses as a soft limit.
pub fn ext_stop_report(h: &crate::parts::Hand, ring: &Bought) -> Value {
    use crate::parts::{rel, EXT_STOP_C, EXT_STOP_H, STOP_N, STOP_ORING};
    let carpus = h.parts.iter().find(|p| p.name == "carpus").unwrap();
    let frame = h.parts.iter().find(|p| p.name == "forearm_frame").unwrap();
    // Carpus surface points round the lug (lug box plus 1.5 mm: fillet and body nearby).
    let mut pts = Vec::new();
    let (lo, hi) = (sub(EXT_STOP_C, add(EXT_STOP_H, [1.5; 3])), add(EXT_STOP_C, add(EXT_STOP_H, [1.5; 3])));
    let mut x = lo[0];
    while x <= hi[0] {
        let mut y = lo[1];
        while y <= hi[1] {
            let mut z = lo[2];
            while z <= hi[2] {
                if carpus.shape.d([x, y, z]).abs() < 0.1 { pts.push([x, y, z]); }
                z += 0.1;
            }
            y += 0.1;
        }
        x += 0.15;
    }
    let gap = |w: f64, s: &crate::sdf::Shape| -> f64 {
        let r = rel(&h.model, "radius", "carpus", &angles(&[("wrist_flex", w)]));
        pts.iter().map(|p| s.d(r.point(*p))).fold(f64::MAX, f64::min)
    };
    let first = |s: &crate::sdf::Shape| -> Option<f64> {
        let mut w = -58.0;
        while w >= -70.0 { if gap(w, s) < 0.0 { return Some(w); } w -= 0.05; }
        None
    };
    let contact = first(&ring.shape);
    if std::env::var("HK_EXTSTOP").is_ok() {
        if let Some(c) = contact {
            let r = rel(&h.model, "radius", "carpus", &angles(&[("wrist_flex", c)]));
            let mut v: Vec<(f64, [f64; 3])> = pts.iter().map(|p| (ring.shape.d(r.point(*p)), *p)).collect();
            v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            for x in v.iter().take(6) { eprintln!("contact pt {:.3} {:?}", x.0, x.1); }
        }
    }
    let bottom = first(&frame.shape);
    // Normal lever: how fast the lug closes on the ring per radian, from the gap 2 and 1 deg
    // before contact.
    let lever = contact.map(|c| (gap(c + 2.0, &ring.shape) - gap(c + 1.0, &ring.shape)) / 1f64.to_radians());
    // O-ring AS568-104 NBR 90 Shore A, axial squeeze: load per mm of mean circumference read
    // off generic compression-load curves for a 0.103 in section at 90 Shore A (estimate, to
    // be measured; the 0.070 in curve, 0.96 / 2.45 / 5.6 N/mm, scaled by the section ratio
    // 2.62 / 1.78, load per length at a given squeeze growing about with the section):
    // 10 % 1.41 N/mm, 20 % 3.60, 30 % 8.24.
    let (id, cs) = STOP_ORING;
    let circ = std::f64::consts::PI * (id + cs);
    let table: Vec<Value> = [(0.0, 0.0), (0.1, 1.41), (0.2, 3.60), (0.3, 8.24)].iter().map(|&(sq, q)| {
        // Rings in series: the same load, STOP_N times the deflection.
        let d = sq * cs * STOP_N as f64;
        let f = q * circ;
        json!({"squeeze": sq, "deflection_mm": (d * 1000.0).round() / 1000.0, "force_n": (f * 10.0).round() / 10.0,
               "deg_past_contact": lever.map(|l| ((d / l).to_degrees() * 100.0).round() / 100.0), "torque_n_m": lever.map(|l| (f * l / 1000.0 * 1000.0).round() / 1000.0)})
    }).collect();
    json!({"bumper": "2 x O-ring AS568-104, NBR 90 Shore A (ID 1.78 x CS 2.62 mm, OD 7.02), stacked in series on the forearm_frame boss post, 1.57 mm proud; struck by the carpus lug ulnar of the extensor lanes", "squeeze_law_estimated": true, "squeeze_law_source": "generic NBR 90 Shore A compression-load curve for a 0.103 in section (0.070 in curve scaled by the section ratio), not measured",
           "contact_deg": contact.map(|c| (c * 100.0).round() / 100.0), "bottom_deg": bottom.map(|c| (c * 100.0).round() / 100.0),
           "lever_mm_per_rad": lever.map(|l| (l * 100.0).round() / 100.0), "squeeze_law": table,
           "note": "past bottom_deg the lug sits on the PETG boss face (hard stop); the joint limit stays -60 deg in the firmware (WFX braking before it is the second layer). Load law is an estimate from generic O-ring curves, to be measured"})
}

pub fn wrist_report(h: &crate::parts::Hand) -> Value {
    let m = &h.model;
    let catch_open = { let mut q = zero(); q.insert("thumb_cmc_abd".into(), crate::model::CMC_ABD[0]); q.insert("thumb_cmc_flex".into(), crate::model::CMC_FLEX[0]); q };
    let flex_max = { let mut q = zero(); for j in &m.joints { if j.coupled.is_none() && j.passive.is_none() { q.insert(j.name.clone(), j.limits[1]); } } q };
    let named = [("home", zero()), ("power_grasp", power_grasp()), ("catch_open", catch_open), ("flex_max", flex_max)];
        let arm = |t: &crate::tendons::Tendon, q: &Angles| -> f64 {
            let h = 0.5;
            let base = q.get("wrist_flex").copied().unwrap_or(0.0);
            let (mut ap, mut am) = (q.clone(), q.clone());
            ap.insert("wrist_flex".into(), base + h);
            am.insert("wrist_flex".into(), base - h);
            -(t.length(m, &ap) - t.length(m, &am)) / (2.0 * h.to_radians())
        };
        let angles: Vec<f64> = (-6..=7).map(|k| k as f64 * 10.0).collect();
        let rows: Vec<Value> = h.tendons.iter().filter(|t| t.name.starts_with("fdp_") || t.name == "fpl" || t.name.starts_with("wfx_") || t.name == "edc" || t.name == "epl").map(|t| {
            let at_named: serde_json::Map<String, Value> = named.iter().map(|(n, q)| (n.to_string(), json!((arm(t, q) * 100.0).round() / 100.0))).collect();
            let sweep: Vec<Value> = angles.iter().map(|&w| { let mut q = power_grasp(); q.insert("wrist_flex".into(), w); json!({"wrist_flex_deg": w, "moment_arm_mm": (arm(t, &q) * 100.0).round() / 100.0}) }).collect();
            json!({"tendon": t.name, "moment_arm_mm_at": at_named, "over_wrist_range_at_power_grasp": sweep})
        }).collect();
        let sr = units(&h.act).into_iter().find(|u| u.name == "WFX").map(|u| u.spool_r(&h.act)).unwrap_or(h.act.spool_r_wrist);
        let pull = h.act.peak_nm * h.act.ratio * 0.85 / (sr * 1e-3);
        let cap: Vec<Value> = ["wfx_extensor", "wfx_flexor"].iter().filter_map(|n| h.tendons.iter().find(|t| t.name == *n)).map(|t| {
            let a0 = arm(t, &zero()).abs();
            json!({"tendon": t.name, "peak_pull_n": (pull * 10.0).round() / 10.0, "moment_arm_mm_home": (a0 * 100.0).round() / 100.0, "capacity_n_m_home": (pull * a0 * 1e-3 * 1000.0).round() / 1000.0})
        }).collect();
        let devs: Vec<Value> = h.tendons.iter().filter(|t| t.name.starts_with("fdp_") || t.name == "fpl").map(|t| {
            let v: Vec<Value> = [-20.0, 0.0, 30.0].iter().flat_map(|&dv| [-60.0, 0.0, 40.0, 60.0, 70.0].iter().map(move |&w| (dv, w))).map(|(dv, w)| { let mut q = power_grasp(); q.insert("wrist_flex".into(), w); q.insert("wrist_dev".into(), dv); json!({"wrist_dev_deg": dv, "wrist_flex_deg": w, "moment_arm_mm": (arm(t, &q) * 100.0).round() / 100.0}) }).collect();
            json!({"tendon": t.name, "with_deviation": v})
        }).collect();
        json!({"with_deviation_at_power_grasp": devs, "note": "moment arm about wrist_flex in mm, positive = the tendon flexes the wrist when pulled; peak pull = peak motor torque x ratio x 0.85 / spool radius (the same rule as checks.json)", "flexors_and_extensors": rows, "wfx_capacity": cap})
}
