//! Rebuilds the HandKit carrier board and writes every output into `docs/handkit/pcb`.

use std::path::PathBuf;

fn main() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/handkit/pcb");
    let b = handkit_pcb::design::build().expect("board builds");
    let mut s = b.session;
    let summary = handkit_pcb::export::all(&mut s, &b.route_report, b.route_seconds, &out);
    println!("route: {} in {} s", summary["route"], summary["route_seconds"]);
    println!("erc findings: {}", summary["erc"].as_array().unwrap().len());
    println!("drc findings: {}", summary["drc"].as_array().unwrap().len());
    for k in ["erc", "drc"] {
        for f in summary[k].as_array().unwrap() {
            println!("  {k}: {} {} {}", f["severity"], f["code"], f["message"]);
        }
    }
    println!("airwires left: {}", summary["airwires_left"]);
    println!("courtyard overlaps: {}", summary["courtyard_overlaps"]);
    println!("silk refs without a free spot: {}", summary["silk_refs_without_free_spot"]);
    println!("stats: {}", summary["stats"]);
    for g in summary["gerbers"].as_array().unwrap() {
        println!("  {} ok={} {}", g["file"], g["check"]["ok"], g["check"]["errors"]);
    }
    println!("written to {}", out.display());
}
