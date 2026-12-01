//! HandKit CAD R5: `cargo run --release -p handkit-cad [-- options]` regenerates every part,
//! the tendon routes, checks, exports and docs from the model (nothing is edited by hand).

mod bought;
mod checks;
mod decimate;
mod docs;
mod export;
mod geom;
mod io;
mod layout;
mod mesh;
mod model;
mod parts;
mod sdf;
mod tendons;
mod voronoi;

use std::collections::BTreeMap;
use std::path::PathBuf;

use rayon::prelude::*;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

pub fn out_dir() -> PathBuf {
    // HK_OUT (debug): write somewhere else than docs/handkit/cad.
    if let Ok(d) = std::env::var("HK_OUT") {
        return PathBuf::from(d);
    }
    root().join("docs/handkit/cad")
}

/// Surfacing and cleaning one shape: marching tetrahedra, then a 0.02 mm decimation.
pub fn surface(shape: &sdf::Shape, res: f64) -> mesh::TriMesh {
    surface_open(shape, res, 0.0)
}

/// As `surface`, the part opened by a ball of radius `open` mm first (see PartDef::open).
pub fn surface_open(shape: &sdf::Shape, res: f64, open: f64) -> mesh::TriMesh {
    let m = mesh::surface_open(shape, res, open);
    let mut m = decimate::decimate(&m, 0.02, 0);
    m.drop_crumbs(80.0);
    m
}

fn main() {
    let t = std::time::Instant::now();
    let args: Vec<String> = std::env::args().collect();
    if std::env::var("HK_THUMB_PADS").is_ok() {
        let m = model::model();
        for ab in [-65.0, -30.0, 0.0, 20.0] {
            for fl in [-15.0, 20.0, 60.0] {
                for sh in [0.0] {
                    let mut a = model::zero();
                    a.insert("thumb_cmc_abd".into(), ab);
                    a.insert("thumb_cmc_flex".into(), fl);
                    a.insert("thumb_mcp".into(), sh * fl);
                    a.insert("thumb_ip".into(), sh * fl);
                    let (p, n) = checks::pad_point(&m.poses(&a), &model::THUMB);
                    eprintln!("abd {ab:>5} flex {fl:>5} share {sh}: pad {:?} normal {:?}", p.map(|x| (x * 10.0).round() / 10.0), n.map(|x| (x * 100.0).round() / 100.0));
                }
            }
        }
        return;
    }
    if std::env::var("HK_THUMB_SEARCH").is_ok() {
        thumb_search();
        return;
    }
    let hand = parts::build();
    eprintln!("built {} parts in {:.1}s", hand.parts.len(), t.elapsed().as_secs_f64());
    for tn in hand.tendons.iter().filter(|_| std::env::var("HK_TENDONS").is_ok()) {
        let l0 = tn.length(&hand.model, &model::zero());
        let l1 = tn.length(&hand.model, &model::power_grasp());
        eprintln!("{:<22} home {:>7.1} grasp {:>7.1} d {:>6.1}", tn.name, l0, l1, l1 - l0);
    }
    if let Ok(q) = std::env::var("HK_ARM") {
        // Debug (sim item 20): "tendon;joint;a0,a1,n": each branch's path length over a joint
        // sweep and its polyline points on the joint's child link side.
        let v: Vec<&str> = q.split(';').collect();
        let r: Vec<f64> = v[2].split(',').map(|x| x.trim().parse().unwrap()).collect();
        let tn = hand.tendons.iter().find(|t| t.name == v[0]).unwrap();
        for i in 0..=(r[2] as usize) {
            let ang = r[0] + (r[1] - r[0]) * i as f64 / r[2];
            let a = model::angles(&[(v[1], ang)]);
            let ps = hand.model.poses(&a);
            let ls: Vec<String> = tn.branches.iter().map(|b| format!("{:.3}", tendons::branch_path(b, &ps).1)).collect();
            eprintln!("{:>7.2} {}", ang, ls.join(" "));
        }
        // HK_ARM_AT: the joint angle for the polyline (default home).
        let at: f64 = std::env::var("HK_ARM_AT").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let ps = hand.model.poses(&model::angles(&[(v[1], at)]));
        for (bi, b) in tn.branches.iter().enumerate().skip(std::env::var("HK_ARM_B").ok().and_then(|s| s.parse().ok()).unwrap_or(0)).take(1) {
            let (pts, _, segs) = tendons::branch_path(b, &ps);
            for (k, p) in pts.iter().enumerate() {
                eprintln!("b{bi} p{k} {:.2} {:.2} {:.2}", p[0], p[1], p[2]);
            }
            for (n, l) in segs {
                eprintln!("b{bi} seg {n} {l:.3}");
            }
        }
        return;
    }
    if std::env::var("HK_TLEN").is_ok() {
        // Debug: every tendon's length (mm) at home, power grasp, the catch pre-shape and
        // every joint at its flexion limit (the tendons.json poses), and the FPL over the
        // thumb MCP and IP ranges, without an export.
        let m = &hand.model;
        let zero = model::zero;
        let catch_open = { let mut q = zero(); q.insert("thumb_cmc_abd".into(), model::CMC_ABD[0]); q.insert("thumb_cmc_flex".into(), model::CMC_FLEX[0]); q };
        let flex_max = { let mut q = zero(); for j in &m.joints { if j.coupled.is_none() && j.passive.is_none() { q.insert(j.name.clone(), j.limits[1]); } } q };
        let named = [("home", zero()), ("power_grasp", model::power_grasp()), ("catch_open", catch_open), ("flex_max", flex_max)];
        for t in &hand.tendons {
            let v: Vec<String> = named.iter().map(|(n, q)| format!("{n} {:.3}", t.length(m, q))).collect();
            eprintln!("{:<18} {}", t.name, v.join("  "));
        }
        let fpl = hand.tendons.iter().find(|t| t.name == "fpl").unwrap();
        for j in ["thumb_mcp", "thumb_ip"] {
            let lim = m.joints.iter().find(|x| x.name == j).unwrap().limits;
            let v: Vec<String> = (0..=8).map(|k| { let a = lim[0] + (lim[1] - lim[0]) * k as f64 / 8.0; let mut q = zero(); q.insert(j.into(), a); format!("{a:.0}:{:.2}", fpl.length(m, &q)) }).collect();
            eprintln!("fpl over {j}: {}", v.join(" "));
        }
        return;
    }
    if let Ok(q) = std::env::var("HK_SDFTOP") {
        // Debug: "part;x0,x1,dx;z0,z1,dz;y0,y1[;dy]" prints the palmar-most inside y (link
        // frame) on an x-z grid (scan from y0 toward y1 in dy steps, 0.5 mm by default), "-"
        // where none.
        let v: Vec<&str> = q.split(';').collect();
        let tr = |s: &str| -> Vec<f64> { s.split(',').map(|x| x.trim().parse().unwrap()).collect() };
        let (xs, zs, ys) = (tr(v[1]), tr(v[2]), tr(v[3]));
        let d = hand.parts.iter().find(|p| p.name == v[0]).unwrap();
        let mut z = zs[0];
        while z <= zs[1] + 1e-9 {
            let mut line = format!("z{:>6.1}:", z);
            let mut x = xs[0];
            while x <= xs[1] + 1e-9 {
                let mut y = ys[0];
                let mut hit = None;
                let dy = v.get(4).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.5);
                while y <= ys[1] { if d.shape.d([x, y, z]) < 0.0 { hit = Some(y); break; } y += dy; }
                line += &match hit { Some(y) => format!(" {:>6.2}", y), None => "      -".into() };
                x += xs[2];
            }
            eprintln!("{line}");
            z += zs[2];
        }
        return;
    }
    if let Ok(q) = std::env::var("HK_SDF") {
        // Debug: "part;x0,y0,z0;x1,y1,z1;n" samples the part's field (link frame) on a line.
        let v: Vec<&str> = q.split(';').collect();
        let pt = |s: &str| -> [f64; 3] { let w: Vec<f64> = s.split(',').map(|x| x.trim().parse().unwrap()).collect(); [w[0], w[1], w[2]] };
        let (a, b, n) = (pt(v[1]), pt(v[2]), v[3].parse::<usize>().unwrap());
        let d = hand.parts.iter().find(|p| p.name == v[0]).unwrap();
        for i in 0..=n {
            let p = geom::lerp3(a, b, i as f64 / n as f64);
            eprintln!("{:>7.2} {:>7.2} {:>7.2}  {:>7.3}", p[0], p[1], p[2], d.shape.d(p));
        }
        return;
    }
    if std::env::var("HK_EXTSTOP").is_ok() {
        // Debug: the wrist extension stop angles (export.rs ext_stop_report) without an export.
        let b = bought::bought(&hand);
        let ring = b.iter().find(|x| x.name == "wrist_ext_stop_oring").unwrap();
        eprintln!("{}", serde_json::to_string_pretty(&export::ext_stop_report(&hand, ring)).unwrap());
        return;
    }
    if let Ok(q) = std::env::var("HK_STOPSEARCH") {
        // Debug (extension stop): "a,b": vertices of part a (on the moving side) whose distance
        // to part b falls fastest with wrist extension, gap at -55/-60/-62/-66 (mm).
        let v: Vec<&str> = q.split(',').collect();
        let pa = hand.parts.iter().find(|p| p.name == v[0]).unwrap();
        let pb = hand.parts.iter().find(|p| p.name == v[1]).unwrap();
        let m = surface_open(&pa.shape, pa.res, pa.open);
        let angs = [-55.0, -60.0, -62.0, -66.0];
        let tr: Vec<_> = angs.iter().map(|&w| { let ps = hand.model.poses(&model::angles(&[("wrist_flex", w)])); ps[&pb.link].inverse().then(&ps[&pa.link]) }).collect();
        let mut rows: Vec<(f64, [f64; 3], Vec<f64>, [f64; 3])> = m.v.iter().step_by(3).map(|p| {
            let g: Vec<f64> = tr.iter().map(|t| pb.shape.d(t.point(*p))).collect();
            ((g[0] - g[2]) / 7.0, *p, g, tr[2].point(*p))
        }).filter(|r| r.2[2] > 0.3 && r.2[2] < 4.0 && r.2[0] > r.2[1] && r.2[1] > r.2[2]).collect();
        // HK_STOP_X="x0,x1": keep vertices of a with x in that range (link a frame).
        if let Ok(xr) = std::env::var("HK_STOP_X") {
            let w: Vec<f64> = xr.split(',').map(|x| x.parse().unwrap()).collect();
            rows.retain(|r| r.1[0] >= w[0] && r.1[0] <= w[1]);
        }
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        for r in rows.iter().take(25) {
            eprintln!("rate {:.3} mm/deg  a {:>7.2} {:>7.2} {:>7.2}  gaps {:>6.2} {:>6.2} {:>6.2} {:>6.2}  b@-62 {:>7.2} {:>7.2} {:>7.2}", r.0, r.1[0], r.1[1], r.1[2], r.2[0], r.2[1], r.2[2], r.2[3], r.3[0], r.3[1], r.3[2]);
        }
        return;
    }
    if let Ok(q) = std::env::var("HK_PAIR") {
        // Debug: "a,b,pose" puts part a's mesh vertices in part b's field at that ROM pose and
        // prints the deepest ones (link a and link b frames).
        let v: Vec<&str> = q.split(',').collect();
        let pa = hand.parts.iter().find(|p| p.name == v[0]).unwrap();
        let pb = hand.parts.iter().find(|p| p.name == v[1]).unwrap();
        let ang = if v[2].contains('=') {
            let mut a = model::zero();
            for kv in v[2].split(';') { let w: Vec<&str> = kv.split('=').collect(); a.insert(w[0].to_string(), w[1].parse::<f64>().unwrap()); }
            a
        } else { checks::rom_poses(&hand.model).into_iter().find(|(n, _)| n == v[2]).unwrap().1 };
        eprintln!("{:?}", ang.iter().filter(|(_, x)| x.abs() > 1e-9).collect::<Vec<_>>());
        let ps = hand.model.poses(&ang);
        let m = surface_open(&pa.shape, pa.res, pa.open);
        let to_b = ps[&pb.link].inverse().then(&ps[&pa.link]);
        let mut hits: Vec<(f64, [f64; 3], [f64; 3])> = m.v.iter().map(|p| { let q = to_b.point(*p); (pb.shape.d(q), *p, q) }).filter(|h| h.0 < std::env::var("HK_PAIR_MAX").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0)).collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        for h in hits.iter().take(12) {
            eprintln!("{:>7.3}  a {:>7.2} {:>7.2} {:>7.2}  b {:>7.2} {:>7.2} {:>7.2}", h.0, h.1[0], h.1[1], h.1[2], h.2[0], h.2[1], h.2[2]);
        }
        return;
    }
    if std::env::var("HK_EDGES").is_ok() {
        // Debug (FEA cord edges): every plain tendon site on a PETG part, home and power
        // grasp, as viaform-fea reads it: the gap from the site along the resultant to the
        // part's surface and the drum radius it gives (gap / (1 / sin(a / 2) - 1)).
        if let Ok(q) = std::env::var("HK_EDGE_DBG") {
            let v: Vec<&str> = q.split(';').collect();
            let d = hand.parts.iter().find(|p| p.name == v[0]).unwrap();
            for (t, n, b) in parts::bends(&hand.model, &hand.tendons, &d.link, geom::Pose::ID) {
                if t == v[1] && n == v[2] {
                    let r = geom::unit(geom::add(b.u1, b.u2));
                    eprintln!("p {:?} d {:?} turn {:.1}", b.p, r, b.turn_deg());
                    for i in 0..=24 {
                        let x = geom::add(b.p, geom::scale(r, 0.25 * i as f64));
                        eprint!("{:.2}:{:.2} ", 0.25 * i as f64, d.shape.d(x));
                    }
                    eprintln!();
                }
            }
        }
        for e in checks::cord_edges(&hand) {
            eprintln!("{:<24} {:<16} {:<22} {:<11} turn {:>5.1} gap {:>5.2} R {:>5.2}", e.part, e.tendon, e.site, e.pose, e.turn_deg, e.gap, e.r);
        }
        return;
    }
    if std::env::var("HK_PARTS").is_ok() {
        debug_parts(&hand);
        return;
    }
    let out = out_dir();
    if std::env::var("HK_THENAR").is_ok() {
        // Debug (sim item 17): the palmar-most y (palm link frame) of the thenar pad and the
        // thumb metacarpal at rest poses, against the seat rim.
        for name in ["thenar_pad", "thumb_metacarpal"] {
            let d = hand.parts.iter().find(|p| p.name == name).unwrap();
            for (ab, fl) in [(-65.0, -15.0), (-40.0, -15.0), (-20.0, -15.0), (0.0, -15.0), (3.0, -15.0), (0.0, 0.0)] {
                let q = model::angles(&[("thumb_cmc_abd", ab), ("thumb_cmc_flex", fl)]);
                let ps = hand.model.poses(&q);
                let tr = ps["palm"].inverse().then(&ps[&d.link]);
                let b = d.shape.b;
                let mut best = (f64::MAX, [0.0; 3]);
                let n = 40;
                for i in 0..=n { for j in 0..=n { for k in 0..=n {
                    let l = [b.min[0] + (b.max[0] - b.min[0]) * i as f64 / n as f64, b.min[1] + (b.max[1] - b.min[1]) * j as f64 / n as f64, b.min[2] + (b.max[2] - b.min[2]) * k as f64 / n as f64];
                    if d.shape.d(l) < 0.0 { let p = tr.point(l); if p[1] < best.0 { best = (p[1], p); } }
                }}}
                println!("{name} abd {ab} flex {fl}: palmar-most y {:.1} at {:?}", best.0, best.1.map(|v| (v * 10.0).round() / 10.0));
            }
        }
        return;
    }
    if let Ok(s) = std::env::var("HK_WRIST_DENSE") {
        // HK_WRIST_DENSE=tendon,dev: length of one tendon over wrist_flex at the power grasp.
        let v: Vec<&str> = s.split(',').collect();
        let t = hand.tendons.iter().find(|t| t.name == v[0]).unwrap();
        for k in 0..=26 {
            let w = -60.0 + 5.0 * k as f64;
            let mut q = model::power_grasp();
            q.insert("wrist_flex".into(), w);
            q.insert("wrist_dev".into(), v[1].parse().unwrap());
            println!("{w} {:.3}", t.length(&hand.model, &q));
        }
        return;
    }
    if std::env::var("HK_WRIST").is_ok() {
        println!("{}", serde_json::to_string_pretty(&export::wrist_report(&hand)).unwrap());
        return;
    }
    let meshes: BTreeMap<String, mesh::TriMesh> = hand
        .parts
        .par_iter()
        .map(|d| {
            let t0 = std::time::Instant::now();
            let mut m = surface_open(&d.shape, d.res * res_scale(), d.open);
            // TPU pads: islands the finger sweeps cut off are dropped (a pad prints as one
            // piece; no glue).
            if d.name.ends_with("pad") {
                let v = m.volume();
                m.drop_crumbs(0.1 * v);
            }
            // The frame split (FRAME_SPLIT_Z) passes the row A lead plane: rib chips under
            // 500 mm3 left loose by the lead cuts are dropped (they print as nothing).
            if d.name.starts_with("forearm_frame") {
                m.drop_crumbs(500.0);
            }
            eprintln!("{:<24} {:>7} tris vol {:>9.1} bodies {} {:.1}s", d.name, m.f.len(), m.volume(), m.bodies(), t0.elapsed().as_secs_f64());
            (d.name.clone(), m)
        })
        .collect();
    let bought: Vec<(bought::Bought, mesh::TriMesh)> = bought::bought(&hand)
        .into_par_iter()
        .map(|b| {
            let m = mesh::surface(&b.shape, b.res);
            let m = decimate::decimate(&m, 0.02, 0);
            (b, m)
        })
        .collect();
    eprintln!("surfaced in {:.1}s", t.elapsed().as_secs_f64());
    if std::env::var("HK_GRASP_SEARCH").is_ok() {
        checks::grasp_search(&hand, &meshes, &bought);
        return;
    }
    let checks = checks::run(&hand, &meshes, &bought);
    eprintln!("summary {}", checks["summary"]);
    if args.iter().any(|a| a == "--checks-only") {
        // Never into docs/handkit/cad piecemeal: --checks-only writes only under HK_OUT.
        let dst = if std::env::var("HK_OUT").is_ok() { out.clone() } else { std::env::temp_dir().join("handkit-checks") };
        std::fs::create_dir_all(&dst).unwrap();
        io::json_pretty(&dst.join("checks.json"), &checks);
        eprintln!("checks.json in {}", dst.display());
        return;
    }
    // The whole export (checks.json, parts, plates, GLBs, STEP, json, README) is written to a
    // temporary folder next to the output, which takes the output's place in one swap once it
    // is complete and every check is green. A killed or red run leaves the output untouched.
    let name = out.file_name().unwrap().to_string_lossy().to_string();
    let work = out.with_file_name(format!(".{name}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    if let Ok(rd) = std::fs::read_dir(&out) {
        // Files the export does not write (CANDIDATE, FROZEN) carry over.
        for e in rd.flatten() {
            if e.file_type().map(|f| f.is_file()).unwrap_or(false) {
                let _ = std::fs::copy(e.path(), work.join(e.file_name()));
            }
        }
    }
    io::json_pretty(&work.join("checks.json"), &checks);
    let exported = export::all(&hand, &meshes, &bought, &checks, &work);
    if args.iter().any(|a| a == "--slice") {
        let t1 = std::time::Instant::now();
        let st = std::process::Command::new("python3").arg(root().join("handkit/cad/scripts/slice.py")).arg(&work).status();
        eprintln!("slice: {st:?} {:.0}s", t1.elapsed().as_secs_f64());
    }
    docs::write(&hand, &meshes, &bought, &checks, &exported, &work);
    let green = checks["summary"].as_object().map(|m| m.values().all(|v| v == true)).unwrap_or(false);
    if !green && std::env::var("HK_ALLOW_RED").is_err() {
        eprintln!("checks not green: export left in {} (HK_ALLOW_RED=1 publishes it anyway)", work.display());
        std::process::exit(2);
    }
    export::swap_dir(&work, &out);
    eprintln!("done {:.1}s", t.elapsed().as_secs_f64());
}

/// HK_RES_SCALE coarsens every part for quick loops (1.0 by default).
fn res_scale() -> f64 {
    std::env::var("HK_RES_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0)
}

fn debug_parts(hand: &parts::Hand) {
    let names = std::env::var("HK_PARTS").unwrap();
    let names: Vec<&str> = names.split(',').collect();
    let sel: Vec<&parts::PartDef> = hand.parts.iter().filter(|p| names.contains(&p.name.as_str()) || names.contains(&"all")).collect();
    let meshes: Vec<mesh::TriMesh> = sel
        .par_iter()
        .map(|d| {
            let t0 = std::time::Instant::now();
            let m = surface_open(&d.shape, d.res * res_scale(), d.open);
            eprintln!("{:<24} {:>7} tris vol {:>9.1} bodies {} {:?} {:.1}s", d.name, m.f.len(), m.volume(), m.bodies(), m.pieces().iter().map(|(v, c)| format!("{v:.0}@{:.0},{:.0},{:.0}", c[0], c[1], c[2])).collect::<Vec<_>>(), t0.elapsed().as_secs_f64());
            let bad = m.bad_edge_points();
            if !bad.is_empty() {
                let mut seen: Vec<[f64; 3]> = Vec::new();
                for p in &bad {
                    if seen.iter().all(|q| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt() > 3.0) {
                        seen.push(*p);
                    }
                }
                eprintln!("{} bad edges {} at {:?}", d.name, bad.len(), seen.iter().take(12).map(|p| format!("{:.1},{:.1},{:.1}", p[0], p[1], p[2])).collect::<Vec<_>>());
            }
            m
        })
        .collect();
    if let Ok(dir) = std::env::var("HK_STL") {
        // Debug: each selected part's mesh in its link frame (for wall and FEA probes).
        for (d, m) in sel.iter().zip(&meshes) {
            io::write(&std::path::Path::new(&dir).join(format!("{}.stl", d.name)), &io::stl(m, &d.name));
        }
    }
    if let Ok(dir) = std::env::var("HK_DUMP") {
        let a = if std::env::var("HK_POSE").as_deref() == Ok("grasp") { model::power_grasp() } else { model::zero() };
        let poses = hand.model.poses(&a);
        let mats = export::materials();
        let mut nodes = Vec::new();
        for (d, m) in sel.iter().zip(&meshes) {
            for (i, pl) in d.places.iter().enumerate() {
                let pose = if d.link == "none" { *pl } else { poses[&d.link].then(pl) };
                nodes.push(io::Node { name: format!("{}_{i}", d.name), mesh: m, mat: export::look_mat(d.look), pose });
            }
        }
        io::write(&std::path::Path::new(&dir).join("debug.glb"), &io::glb(&nodes, &mats));
    }
}

/// Thumb placement search: CMC centre, rest direction and CMC pin direction that bring the
/// thumb pad onto every fingertip pad (kinematics only; collisions are checked after).
fn thumb_search() {
    use geom::*;
    let base = model::thumb_params();
    let score = |p: (V3, V3, V3)| -> (f64, Vec<f64>) {
        *model::THUMB_OVERRIDE.write().unwrap() = Some(p);
        let m = model::model();
        let mut v = Vec::new();
        for d in model::FINGERS.iter() {
            let (dist, face, _) = checks::best_opposition(&m, d, 1200);
            v.push(dist + 20.0 * (face + 0.6).max(0.0));
        }
        let dev = norm(sub(p.0, base.0)) * 0.05;
        (v.iter().cloned().fold(0.0, f64::max) + 0.1 * v.iter().sum::<f64>() + dev, v)
    };
    let mut best = (base, score(base));
    eprintln!("start {:?} {:?}", best.0, best.1);
    let mut rng = voronoi::Rng(77);
    for i in 0..400 {
        let k = if i < 200 { 1.0 } else { 0.4 };
        let c = add(best.0.0, [k * 8.0 * (rng.next() - 0.5), k * 8.0 * (rng.next() - 0.5), k * 12.0 * (rng.next() - 0.5)]);
        let r = unit(add(best.0.1, [k * 0.5 * (rng.next() - 0.5), k * 0.5 * (rng.next() - 0.5), k * 0.5 * (rng.next() - 0.5)]));
        let pn = unit(add(best.0.2, [k * 0.8 * (rng.next() - 0.5), k * 0.8 * (rng.next() - 0.5), k * 0.8 * (rng.next() - 0.5)]));
        let s = score((c, r, pn));
        if s.0 < best.1.0 {
            best = ((c, r, pn), s);
            eprintln!("{i} {:?} {:?}", best.0, best.1);
        }
    }
    let f = |v: V3| v.map(|x| (x * 1000.0).round() / 1000.0);
    eprintln!("BEST cmc {:?} rest {:?} pin {:?} -> {:?}", f(best.0.0), f(best.0.1), f(best.0.2), best.1.1);
}
