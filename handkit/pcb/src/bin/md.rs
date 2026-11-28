//! Rebuilds the HK-MD muscle driver (two stacked discs, HK-MD-L and HK-MD-P) and the HK-ENC
//! encoder board, and writes every output into `docs/handkit/pcb/md/{logic,power,enc}`.
//! `handkit-md logic`, `handkit-md power` or `handkit-md enc` builds one board only.

use handkit_pcb::md::{self, Board};
use std::path::PathBuf;

fn main() {
    let only = std::env::args().nth(1);
    if only.as_deref() == Some("pins") {
        let mut s = viaform_pcb::Session::new();
        md::draw(&mut s, Board::Logic).unwrap();
        for p in ["1", "8", "15", "16", "23", "30", "31", "38", "45", "46", "53", "60"] {
            println!("U1.{p} {:?}", md::pad_at(&s, "U1", p));
        }
        return;
    }
    for board in Board::ALL {
        if only.as_deref().is_some_and(|o| o != board.slug()) {
            continue;
        }
        let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/handkit/pcb/md").join(board.slug());
        println!("==== {} ====", board.name());
        for p in md::placement_problems(board) {
            println!("placement: {p}");
        }
        let b = md::build(board).expect("board builds");
        let mut s = b.session;
        let c = s.call("check.drc", &serde_json::json!({})).unwrap()["result"].clone();
        for f in c.as_array().unwrap() {
            if f["code"] == "unrouted" {
                continue;
            }
            let objs: Vec<String> = f["objects"].as_array().unwrap().iter().map(|o| md::describe(&s, o.as_u64().unwrap())).collect();
            println!("drc {} {}: {}", f["code"], f["message"], objs.join(" | "));
        }
        let summary = handkit_pcb::md_export::all(&mut s, board, &b.route_report, b.route_seconds, &out);
        println!("route: {} in {} s", summary["route"], summary["route_seconds"]);
        for k in ["erc", "drc"] {
            let a = summary[k].as_array().unwrap();
            println!("{k} findings: {}", a.len());
            for f in a.iter().filter(|f| f["code"] != "unrouted").take(10) {
                println!("  {k}: {} {} {}", f["severity"], f["code"], f["message"]);
            }
        }
        println!("airwires left: {}", summary["airwires_left"]);
        println!("stats: {}", summary["stats"]);
        println!("written to {}", out.display());
    }
}
