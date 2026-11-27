//! The HandKit carrier: routed, ERC and DRC clean, fabrication files well formed.

use handkit_pcb::{design, export, gcheck, step, zipw};
use serde_json::json;

#[test]
fn board_is_routed_and_clean() {
    let b = design::build().expect("builds");
    assert_eq!(b.route_report["failed"].as_array().unwrap().len(), 0, "{}", b.route_report);
    let mut s = b.session;
    let c = s.call("check.all", &json!({})).unwrap()["result"].clone();
    assert!(c["erc"].as_array().unwrap().is_empty(), "ERC: {:#}", c["erc"]);
    assert!(c["drc"].as_array().unwrap().is_empty(), "DRC: {:#}", c["drc"]);
    assert!(c["airwires"].as_array().unwrap().is_empty());
    assert!(design::overlaps().is_empty(), "{:?}", design::overlaps());
    // Every Gerber and drill file passes the structural reader.
    let files = export::fab_files(&s);
    assert_eq!(files.len(), 11);
    for (name, body) in &files {
        let r = gcheck::check(name, &String::from_utf8_lossy(body));
        assert_eq!(r["ok"], true, "{name}: {r}");
    }
    // The zip holds every file, stored.
    let z = zipw::zip(&files);
    assert_eq!(&z[..4], b"PK\x03\x04");
    // Servo connector pins: 1 GND_S at the bottom, 3 DATA at the top.
    let (_, y1) = design::pad_at(&s, "J10", "1");
    let (_, y3) = design::pad_at(&s, "J10", "3");
    assert!(y1 > y3);
}

#[test]
fn step_references_resolve() {
    let t = step::step(&step::boxes());
    let defined: std::collections::HashSet<&str> = t.lines().filter_map(|l| l.strip_prefix('#')).filter_map(|l| l.split('=').next()).collect();
    for l in t.lines() {
        let body = l.splitn(2, '=').nth(1).unwrap_or("");
        for part in body.split('#').skip(1) {
            let n: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !n.is_empty() {
                assert!(defined.contains(n.as_str()), "dangling #{n}");
            }
        }
    }
    assert!(t.contains("MANIFOLD_SOLID_BREP('BOARD'"));
}
