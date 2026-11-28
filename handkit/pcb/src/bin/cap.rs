//! Rebuilds HK-CAP (option B: two 64 x 44 mm four-layer boards, six HK-MD channels each) and
//! writes every output into `docs/handkit/pcb/cap`. `handkit-cap place` prints the placement
//! check only; `handkit-cap tile` routes one tile and prints its checks.

use handkit_pcb::{cap, md};
use std::path::PathBuf;

fn drc(s: &mut viaform_pcb::Session) -> usize {
    let c = s.call("check.all", &serde_json::json!({})).unwrap()["result"].clone();
    for k in ["erc", "drc"] {
        for f in c[k].as_array().unwrap().iter().take(40) {
            let objs: Vec<String> = f["objects"].as_array().map(|a| a.iter().filter_map(|o| o.as_u64()).map(|o| md::describe(s, o)).collect()).unwrap_or_default();
            println!("{k} {} {}: {}", f["code"], f["message"], objs.join(" | "));
        }
        println!("{k} findings: {}", c[k].as_array().unwrap().len());
    }
    let air = c["airwires"].as_array().unwrap();
    for a in air.iter().take(20) {
        println!("airwire {a}");
    }
    println!("airwires left: {}", air.len());
    c["erc"].as_array().unwrap().len() + c["drc"].as_array().unwrap().len() + air.len()
}

fn main() {
    let mode = std::env::args().nth(1);
    for p in cap::placement_problems() {
        println!("placement: {p}");
    }
    match mode.as_deref() {
        Some("place") => {}
        Some("heights") => {
            // Part heights per side, tallest first (for the CAD envelope).
            let mut v: Vec<(f64, bool, String, &str)> = cap::items().iter().filter(|p| p.tile.map_or(true, |k| k == 0)).map(|p| (cap::part_by_name(p.part).height, p.bottom, p.reference.clone(), p.part)).collect();
            v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            for (h, bottom, r, part) in v.iter().take(30) {
                println!("{h:.2} {} {r} {part}", if *bottom { "bottom" } else { "top" });
            }
        }
        Some("pads") => {
            // Pad map of the tile (tile coordinates): reference, pad, net, x, y, size.
            let s = cap::tile_session().expect("tile session");
            let p = &s.project;
            let want: Vec<String> = std::env::args().skip(2).collect();
            for f in &p.board.footprints {
                let c = p.components.iter().find(|c| c.id == f.component).unwrap();
                if !want.is_empty() && !want.contains(&c.reference) {
                    continue;
                }
                for q in &f.pads {
                    let at = f.pad_position(q);
                    let net = q.net.and_then(|n| p.nets.iter().find(|x| x.id == n)).map(|x| x.name.as_str()).unwrap_or("-");
                    println!("{} {} {} {:.3} {:.3} {:.2}x{:.2} {}", c.reference, q.number, net, at.x as f64 / 1e6, at.y as f64 / 1e6, q.size.x as f64 / 1e6, q.size.y as f64 / 1e6, f.pad_layers(q).join(","));
                }
            }
        }
        Some("tile") => {
            let (mut s, tc) = cap::route_tile().expect("tile routes");
            println!("tile route {} in {:.1} s", tc.report, tc.seconds);
            drc(&mut s);
            if let Ok(net) = std::env::var("HK_ISLANDS") {
                // Debug: the pads of each copper island of one net.
                let items = viaform_pcb::copper::collect(&s.project);
                let id = md::net_id(&s, &net);
                for (n, groups) in viaform_pcb::checks::islands(&items) {
                    if n != id {
                        continue;
                    }
                    for g in groups {
                        let pads: Vec<String> = g.iter().filter_map(|i| match items[*i].what {
                            viaform_pcb::copper::ItemRef::Pad(f, p) => Some(format!("{}.{}", md::describe(&s, s.project.board.footprints[f].id), s.project.board.footprints[f].pads[p].number)),
                            _ => None,
                        }).collect();
                        println!("island {net}: {}", pads.join(" "));
                    }
                }
            }
            let dir = std::env::var("HK_TILE_SVG").unwrap_or_else(|_| "target/hk-pcb/tile".into());
            std::fs::create_dir_all(&dir).unwrap();
            let b = cap::tile_bodies_pub();
            for (l, f) in [("F.Cu", "tile-top"), ("B.Cu", "tile-bottom"), ("In2.Cu", "tile-in2")] {
                let path = format!("{dir}/{f}.svg");
                std::fs::write(&path, cap::svg(&s.project, cap::W, cap::H, l, f, &b)).unwrap();
                let _ = std::process::Command::new("qlmanage").args(["-t", "-s", "1400", "-o", &dir, &path]).output();
            }
        }
        _ => {
            let b = cap::build().expect("board builds");
            println!("tile route {} in {:.1} s; board route {} in {:.1} s", b.tile_report, b.tile_seconds, b.route_report, b.route_seconds);
            let mut s = b.session;
            drc(&mut s);
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/handkit/pcb/cap");
            let summary = cap::export(&mut s, &b.tile_report, b.tile_seconds, &b.route_report, b.route_seconds, &out);
            println!("stats: {}", summary["stats"]);
            println!("written to {}", out.display());
        }
    }
}
