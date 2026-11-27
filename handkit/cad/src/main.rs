//! HandKit CAD: `cargo run --release -p handkit-cad [-- options]` regenerates every part, the
//! grown cores, the Voronoi texture, plates, assembly files, checks and the assembly plan.
//!
//! Options: `--grow` runs the generative studies missing from the cache (slow; cached runs
//! are reused without it), `--only <name,...>` limits the studies, `--grow-only` stops after
//! them, `--preview` writes only the assembly previews, `--slice` runs the Bambu Studio CLI on
//! every plate (scripts/slice.py) before the README is written.

mod bigstudies;
mod board;
mod build;
mod checks;
mod decimate;
mod docs;
mod export;
mod forearm;
mod geom;
mod grow;
mod hinge;
mod io;
mod linkage;
mod mesh;
mod model;
mod palm;
mod parts;
mod sdf;
mod studies;
mod voronoi;

use std::collections::BTreeMap;
use std::path::PathBuf;

use rayon::prelude::*;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

pub fn out_dir() -> PathBuf {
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
    let allow_grow = args.iter().any(|a| a == "--grow" || a == "--grow-only");
    let only: Option<Vec<String>> = args.iter().position(|a| a == "--only").map(|i| args[i + 1].split(',').map(String::from).collect());
    let preview_only = args.iter().any(|a| a == "--preview");
    let out = out_dir();
    std::fs::create_dir_all(&out).unwrap();
    let grown = studies::grow_all(&out, allow_grow, only.as_deref());
    if args.iter().any(|a| a == "--grow-only") {
        return;
    }
    let hand = build::build(&grown);
    if let Ok(pj) = std::env::var("HK_PROBE") {
        let (part, joint) = pj.split_once(':').expect("part:joint");
        checks::probe(&hand, part, joint);
        return;
    }
    if let Ok(q) = std::env::var("HK_SDF") {
        // Debug: signed distance of parts at hand points, home pose. "a,b;x,y,z;x,y,z".
        let mut it = q.split(';');
        let names: Vec<&str> = it.next().unwrap().split(',').collect();
        let pts: Vec<[f64; 3]> = it.map(|t| { let v: Vec<f64> = t.split(',').map(|x| x.trim().parse().unwrap()).collect(); [v[0], v[1], v[2]] }).collect();
        let home = hand.model.poses(&model::zero());
        for p in hand.parts.iter().filter(|p| names.contains(&p.name.as_str())) {
            let pose = if std::env::var("HK_SDF_LOCAL").is_ok() { geom::Pose::ID } else { home[&p.link].then(&hand.places[&p.name][0]).inverse() };
            for q in &pts {
                let l = pose.point(*q);
                eprintln!("{} at {:?} local {:?} d {:.3}", p.name, q, l.map(|x| (x * 100.0).round() / 100.0), p.shape.d(l));
            }
        }
        return;
    }
    if let Ok(names) = std::env::var("HK_PARTS") {
        // Debug: surface only these parts and list their pieces.
        let names: Vec<&str> = names.split(',').collect();
        hand.parts.par_iter().filter(|p| names.contains(&p.name.as_str())).for_each(|d| {
            let m = surface(&d.shape, d.res);
            if let Ok(e) = std::env::var("HK_LOD") {
                let e: f64 = e.parse().unwrap();
                let l = decimate::decimate(&m, e, m.f.len() / 20);
                eprintln!("{} lod {} -> {} tris at {e}", d.name, m.f.len(), l.f.len());
            }
            eprintln!("{} bodies {} pieces {:?}", d.name, m.bodies(), m.pieces().iter().map(|(v, c)| format!("{v:.1}@{:.1},{:.1},{:.1}", c[0], c[1], c[2])).collect::<Vec<_>>());
        });
        return;
    }
    eprintln!("built {} parts in {:.1}s; surfacing ...", hand.parts.len(), t.elapsed().as_secs_f64());
    let meshes: Vec<mesh::TriMesh> = hand
        .parts
        .par_iter()
        .map(|d| {
            let t0 = std::time::Instant::now();
            let m = surface(&d.shape, d.res);
            let (ok, be, bv) = m.check_manifold();
            eprintln!("{:<32} {:>7} tris  vol {:>9.1} mm3  manifold {ok} ({be},{bv}) bodies {} {:.1}s", d.name, m.f.len(), m.volume(), m.bodies(), t0.elapsed().as_secs_f64());
            m
        })
        .collect();
    let meshes: BTreeMap<String, mesh::TriMesh> = hand.parts.iter().map(|p| p.name.clone()).zip(meshes).collect();
    let bought: Vec<(build::Bought, mesh::TriMesh)> = build::bought(&hand)
        .into_par_iter()
        .map(|b| {
            // No crumb drop here: a 3 x 8 mm dowel (57 mm3), a magnet or an FSR is smaller
            // than the printed parts' 80 mm3 crumb limit and vanished from the exports.
            let m = b.mesh.clone().unwrap_or_else(|| {
                let m = mesh::surface(&b.shape, b.res);
                decimate::decimate(&m, 0.02, 0)
            });
            (b, m)
        })
        .collect();
    eprintln!("surfaced in {:.1}s", t.elapsed().as_secs_f64());
    export::previews(&hand, &meshes, &bought, &out);
    if preview_only {
        return;
    }
    let checks = checks::run(&hand, &meshes, &bought, &out);
    if args.iter().any(|a| a == "--checks-only") {
        // Fast loop: checks.json only (no exports, no slicing).
        return;
    }
    let exported = export::all(&hand, &meshes, &bought, &grown, &checks, &out);
    // K22: the fit coupon must sit on the first PETG plate.
    let checks = {
        let mut c = checks;
        c["mass_properties"] = exported["mass_check"].clone();
        c["summary"]["mass_pass"] = exported["mass_check"]["pass"].clone();
        let first = exported["plates"].as_array().and_then(|a| a.first()).cloned().unwrap_or_default();
        let on_first = first["objects"].as_array().is_some_and(|o| o.iter().any(|x| x == "fit_coupon"));
        if let Some(items) = c["dfm"]["items"].as_array_mut() {
            for it in items.iter_mut() {
                if it["id"] == "K22" {
                    it["measured"] = serde_json::json!({"first_plate": first["file"], "coupon_on_it": on_first});
                    it["status"] = serde_json::json!(if on_first { "pass" } else { "red" });
                }
            }
        }
        io::json_pretty(&out.join("checks.json"), &c);
        c
    };
    if args.iter().any(|a| a == "--slice") {
        let t1 = std::time::Instant::now();
        let st = std::process::Command::new("python3").arg(root().join("handkit/cad/scripts/slice.py")).arg(&out).status();
        eprintln!("slice: {st:?} {:.0}s", t1.elapsed().as_secs_f64());
    }
    // DFM checklist: the slicer's support volume into checks.json.
    let checks = {
        let mut c = checks;
        let slice: Option<serde_json::Value> = std::fs::read(out.join("slice.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if let Some(s) = slice {
            c["dfm"]["support_mm3"] = s["support_mm3_total"].clone();
            if let Some(items) = c["dfm"]["items"].as_array_mut() {
                for it in items.iter_mut() {
                    if it["id"] == "K10" {
                        it["measured"]["slicer_support_mm3"] = s["support_mm3_total"].clone();
                    }
                }
            }
            c["dfm"]["support_by_plate"] = serde_json::Value::Array(s["plates"].as_array().cloned().unwrap_or_default().iter().map(|p| serde_json::json!({"plate": p["plate"], "support_mm3": p["support_mm3"]})).collect());
            io::json_pretty(&out.join("checks.json"), &c);
        }
        c
    };
    docs::write(&hand, &meshes, &grown, &checks, &exported, &out);
    eprintln!("done {:.1}s", t.elapsed().as_secs_f64());
}
