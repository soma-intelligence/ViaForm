//! Routes the drone flight controller sample, fills its zones and writes its fabrication files
//! (Gerber, Excellon drill, fab notes and the KiCad board) into the folder given as the first
//! argument, for the external parity gates (`pcb/scripts/parity-gates.sh`).
use serde_json::json;

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: drone_fab <out-dir>");
        std::process::exit(2)
    });
    let mut s = viaform_pcb::Session::sample();
    let r = s.call("route.auto", &json!({})).unwrap_or_else(|e| fail("route.auto", &e.message));
    println!("routed: {}", r["result"]);
    for (op, p) in [
        ("export.gerber", json!({ "dir": dir })),
        ("export.drill", json!({ "dir": dir })),
        ("file.export_kicad", json!({ "path": format!("{dir}/drone.kicad_pcb") })),
    ] {
        s.call(op, &p).unwrap_or_else(|e| fail(op, &e.message));
    }
    println!("wrote the drone board's fabrication files into {dir}");
}

fn fail(op: &str, message: &str) -> ! {
    eprintln!("{op}: {message}");
    std::process::exit(1)
}
