//! Repeats the dense-board shove step for profiling: `cargo run --release --example bench_shove`.
use std::time::Instant;
use viaform_router::demo;
use viaform_router::geom::Pt;
use viaform_router::router::{Mode, Router, StartParams};

fn main() {
    let (b, _) = demo::dense(60, 50);
    let mut r = Router::new(b);
    r.start(StartParams::new(Pt::mm(14.5, 1.0), 0, Mode::Shove)).unwrap();
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let t0 = Instant::now();
    for k in 0..n {
        let x = 14.5 + 0.1 * (k % 4) as f64;
        let y = 5.0 + 0.6 * 7.0 + 0.3 + 0.05 * (k % 3) as f64;
        let rep = r.move_to(Pt::mm(x, y)).unwrap();
        assert_eq!(rep.status, "ok");
    }
    println!("{:.2} ms per step", t0.elapsed().as_secs_f64() * 1e3 / n as f64);
}
