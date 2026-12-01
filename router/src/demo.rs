//! Demo and test boards. Two copper layers, default class 0.2 mm clearance and 0.2 mm tracks.

use crate::geom::{Pt, mm};
use crate::model::{Board, Item, Keepout, NetId, Pad, PadShape, Segment, Via};

pub const W: i64 = 200_000;

pub fn empty() -> Board {
    let mut b = Board::new(vec!["F.Cu".into(), "B.Cu".into()]);
    b.add_class("default", mm(0.2), W);
    b
}

pub fn pad(b: &mut Board, net: NetId, at: Pt, diameter: f64) -> u64 {
    b.add(Item::Pad(Pad { net, at, shape: PadShape::Circle { diameter: mm(diameter) }, layers: b.all_layers(), name: String::new() }))
}

pub fn track(b: &mut Board, net: NetId, pts: &[Pt], layer: u8) -> Vec<u64> {
    pts.windows(2)
        .map(|w| b.add(Item::Segment(Segment { net, layer, a: w[0], b: w[1], width: W, locked: false })))
        .collect()
}

pub fn via(b: &mut Board, net: NetId, at: Pt) -> u64 {
    b.add(Item::Via(Via { net, at, diameter: mm(0.6), drill: mm(0.3), locked: false }))
}

/// `n` parallel horizontal tracks (0.6 mm pitch) between pads at x = 2 and x = 28 mm, the
/// first at y = 5 mm; a free pad of net SIG at (15, 1) to route from.
pub fn bundle(n: usize) -> (Board, Vec<NetId>, NetId) {
    let mut b = empty();
    let sig = b.add_net("SIG", "default");
    pad(&mut b, sig, Pt::mm(15.0, 1.0), 0.6);
    let mut nets = Vec::new();
    for i in 0..n {
        let net = b.add_net(&format!("B{i}"), "default");
        let y = 5.0 + 0.6 * i as f64;
        pad(&mut b, net, Pt::mm(2.0, y), 0.4);
        pad(&mut b, net, Pt::mm(28.0, y), 0.4);
        track(&mut b, net, &[Pt::mm(2.0, y), Pt::mm(28.0, y)], 0);
        nets.push(net);
    }
    b.outline = Some(vec![Pt::mm(0.0, 0.0), Pt::mm(30.0, 0.0), Pt::mm(30.0, 20.0), Pt::mm(0.0, 20.0)]);
    (b, nets, sig)
}

/// A dense board for timings: `rows` horizontal lines, each made of `segs` collinear
/// segments, 0.6 mm pitch, plus a pad of net SIG above the middle.
pub fn dense(rows: usize, segs: usize) -> (Board, NetId) {
    let mut b = empty();
    let sig = b.add_net("SIG", "default");
    let len = 0.5 * segs as f64;
    pad(&mut b, sig, Pt::mm(2.0 + len / 2.0, 1.0), 0.6);
    for i in 0..rows {
        let net = b.add_net(&format!("R{i}"), "default");
        let y = 5.0 + 0.6 * i as f64;
        let pts: Vec<Pt> = (0..=segs).map(|k| Pt::mm(2.0 + 0.5 * k as f64, y)).collect();
        pad(&mut b, net, pts[0], 0.4);
        pad(&mut b, net, *pts.last().unwrap(), 0.4);
        track(&mut b, net, &pts, 0);
    }
    (b, sig)
}

/// A pad of net SIG at (0, 0), a pad of net GOAL at (10, 0), and a via of net OBS at (5, 0).
pub fn walk_case() -> (Board, NetId) {
    let mut b = empty();
    let sig = b.add_net("SIG", "default");
    let obs = b.add_net("OBS", "default");
    pad(&mut b, sig, Pt::mm(0.0, 0.0), 0.6);
    via(&mut b, obs, Pt::mm(5.0, 0.0));
    (b, sig)
}

/// A pair P/N (gap 0.15 mm) with start pads at (2, 4.825) and (2, 5.175), a neighbour track
/// across the route at y = 6 mm and a keep-out far away.
pub fn pair_case() -> (Board, NetId, NetId) {
    let mut b = empty();
    let p = b.add_net("USB_P", "default");
    let n = b.add_net("USB_N", "default");
    b.add_pair(p, n, mm(0.15));
    pad(&mut b, p, Pt::mm(2.0, 4.825), 0.2);
    pad(&mut b, n, Pt::mm(2.0, 5.175), 0.2);
    let nb = b.add_net("NB", "default");
    pad(&mut b, nb, Pt::mm(1.0, 6.2), 0.4);
    pad(&mut b, nb, Pt::mm(25.0, 6.2), 0.4);
    track(&mut b, nb, &[Pt::mm(1.0, 6.2), Pt::mm(25.0, 6.2)], 0);
    b.add(Item::Keepout(Keepout {
        outline: vec![Pt::mm(20.0, 12.0), Pt::mm(24.0, 12.0), Pt::mm(24.0, 14.0), Pt::mm(20.0, 14.0)],
        layers: 1,
    }));
    (b, p, n)
}
