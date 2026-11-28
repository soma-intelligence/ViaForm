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
    let m = mesh::surface(shape, res);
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
    if std::env::var("HK_PARTS").is_ok() {
        debug_parts(&hand);
        return;
    }
    let out = out_dir();
    std::fs::create_dir_all(&out).unwrap();
    let meshes: BTreeMap<String, mesh::TriMesh> = hand
        .parts
        .par_iter()
        .map(|d| {
            let t0 = std::time::Instant::now();
            let mut m = surface(&d.shape, d.res * res_scale());
            // TPU pads: islands the finger sweeps cut off are dropped (a pad prints as one
            // piece; no glue).
            if d.name.ends_with("pad") {
                let v = m.volume();
                m.drop_crumbs(0.1 * v);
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
    io::json_pretty(&out.join("checks.json"), &checks);
    eprintln!("summary {}", checks["summary"]);
    if args.iter().any(|a| a == "--checks-only") {
        return;
    }
    let exported = export::all(&hand, &meshes, &bought, &checks, &out);
    if args.iter().any(|a| a == "--slice") {
        let t1 = std::time::Instant::now();
        let st = std::process::Command::new("python3").arg(root().join("handkit/cad/scripts/slice.py")).arg(&out).status();
        eprintln!("slice: {st:?} {:.0}s", t1.elapsed().as_secs_f64());
    }
    docs::write(&hand, &meshes, &bought, &checks, &exported, &out);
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
            let m = surface(&d.shape, d.res * res_scale());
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
