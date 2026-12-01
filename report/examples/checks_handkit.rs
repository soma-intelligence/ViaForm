//! Runs every generic check and the assembly planner on HandKit and prints results and timings.
//! cargo run -j 4 --offline --release -p viaform-report --example checks_handkit [only]

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;
use viaform_report::checks::{self, CheckResult, DfmRules};
use viaform_report::math::M4;
use viaform_report::model;

fn show(r: &CheckResult, n: usize) {
    println!("== {} [{:?}] {}", r.id, r.status, r.summary);
    println!("   metrics: {}", serde_json::to_string(&r.metrics).unwrap().chars().take(1500).collect::<String>());
    for it in r.items.iter().take(n) {
        println!("   {}", serde_json::to_string(it).unwrap().chars().take(400).collect::<String>());
    }
}

fn main() {
    let only: Vec<String> = std::env::args().skip(1).collect();
    let want = |s: &str| only.is_empty() || only.iter().any(|x| x == s);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/handkit");
    let t = Instant::now();
    let p = model::load(&root.join("cad/assembly.json"), &Default::default()).unwrap();
    println!("load {} parts {} tris in {:.2} s", p.parts.len(), p.triangle_count(), t.elapsed().as_secs_f64());
    let t = Instant::now();
    let g = checks::geometry(&p);
    println!("bvh build {:.2} s ({} trees)", t.elapsed().as_secs_f64(), g.bvhs.len());
    let mats = p.part_matrices(&BTreeMap::new(), &M4::IDENTITY);

    if want("interference") {
        let t = Instant::now();
        let r = checks::interference(&p, &mats, 0.2, &[]);
        show(&r, 25);
        println!("   time {:.2} s", t.elapsed().as_secs_f64());
    }
    if want("mass") {
        let t = Instant::now();
        let (r, rows) = checks::mass_properties(&p, &mats);
        show(&r, 0);
        println!("   warnings: {}", r.metrics["warnings"]);
        let mut rr: Vec<_> = rows.iter().collect();
        rr.sort_by(|a, b| b.mass_used_g.partial_cmp(&a.mass_used_g).unwrap());
        for x in rr.iter().take(5) {
            println!("   {} {:.1} g (solid {:.1}, ratio {:?}) open {}", x.name, x.mass_used_g, x.mass_computed_g, x.ratio.map(|q| (q * 100.0).round() / 100.0), x.open_edges);
        }
        println!("   time {:.2} s", t.elapsed().as_secs_f64());
    }
    if want("rom") {
        let t = Instant::now();
        let r = checks::rom_sweep(&p, 24, 0.2);
        show(&r, 30);
        println!("   time {:.2} s", t.elapsed().as_secs_f64());
    }
    if want("dfm") {
        let t = Instant::now();
        let r = checks::dfm(&p, DfmRules::default());
        let mut items = r.items.clone();
        items.sort_by_key(|x| std::cmp::Reverse(x["status"].as_str().map(|s| match s { "fail" => 2, "warn" => 1, _ => 0 }).unwrap_or(0)));
        show(&CheckResult { items, ..r }, 12);
        println!("   time {:.2} s", t.elapsed().as_secs_f64());
    }
    if want("contact") {
        let t = Instant::now();
        let ep = model::load_episode(&root.join("sim/episodes/tennis_catch.json"), &p).unwrap();
        let soft = vec![("pad".to_string(), 1.0), ("tpu".to_string(), 1.0)];
        let (r, s) = checks::contact_truth(&p, &ep, &soft, 0.5);
        show(&r, 12);
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for it in &r.items {
            *by.entry(it["part"].as_str().unwrap_or("").to_string()).or_default() += 1;
        }
        println!("   bad frames by part {:?}", by);
        let first = s.iter().find(|x| x.contact);
        println!("   first contact frame {:?}", first.map(|x| (x.frame, x.t, x.gap_mm, &x.nearest_part)));
        println!("   time {:.2} s", t.elapsed().as_secs_f64());
    }
    if want("plan") {
        let t = Instant::now();
        let pl = viaform_report::plan::plan(&p, &mats, &[]);
        println!("== plan: {} parts in {} steps, {:.2} s", pl.order.len(), pl.steps.len(), t.elapsed().as_secs_f64());
        for s in pl.steps.iter().take(40) {
            println!("   {:>2} {} [{}] +{} fasteners dir ({:.2},{:.2},{:.2})", s.n, s.title, s.tool, s.fasteners.len(), s.direction.x, s.direction.y, s.direction.z);
        }
        for n in pl.notes.iter().take(12) {
            println!("   note: {n}");
        }
        let maxo = pl.explode.iter().map(|v| v.len()).fold(0.0, f64::max);
        println!("   max explode offset {:.1} mm", maxo);
    }
}
