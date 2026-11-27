//! Test helpers: a small G-code reader that replays the moves (G0/G1/G2/G3 with I/J, helical Z).
#![allow(dead_code)]

use viaform_cam::geom::{P2, P3};
use viaform_cam::path::{Move, MoveKind};

/// What a G-code program does.
#[derive(Debug, Default)]
pub struct Replay {
    /// Straight moves, arcs cut in one-degree steps.
    pub moves: Vec<Move>,
    /// End of every motion line.
    pub ends: Vec<P3>,
    pub arcs: usize,
    pub seconds: f64,
    pub feed_length: f64,
    pub rapid_length: f64,
    pub end: P3,
}

fn words(line: &str) -> Vec<(char, f64)> {
    let mut clean = String::new();
    let mut depth = 0;
    for c in line.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ if depth == 0 => clean.push(c),
            _ => {}
        }
    }
    let clean = clean.trim();
    if clean.is_empty() || clean.starts_with('%') {
        return Vec::new();
    }
    let mut out = Vec::new();
    let chars: Vec<char> = clean.chars().filter(|c| !c.is_whitespace()).collect();
    let mut i = 0;
    while i < chars.len() {
        let l = chars[i].to_ascii_uppercase();
        assert!(l.is_ascii_alphabetic(), "bad word start {l:?} in {line:?}");
        let mut j = i + 1;
        while j < chars.len()
            && (chars[j].is_ascii_digit() || chars[j] == '.' || chars[j] == '-' || chars[j] == '+')
        {
            j += 1;
        }
        let s: String = chars[i + 1..j].iter().collect();
        let v: f64 = s
            .parse()
            .unwrap_or_else(|_| panic!("bad number {s:?} in {line:?}"));
        out.push((l, v));
        i = j;
    }
    out
}

/// Replays `gcode` from `start`, rapids at `rapid_rate` mm/min.
pub fn replay(gcode: &str, start: P3, rapid_rate: f64) -> Replay {
    let mut r = Replay {
        end: start,
        ..Default::default()
    };
    let mut pos = start;
    let mut motion: Option<u8> = None;
    let mut feed = 0.0;
    for line in gcode.lines() {
        let w = words(line);
        if w.is_empty() || w[0].0 == 'O' {
            continue;
        }
        if w.iter().any(|&(l, v)| l == 'G' && (v == 28.0 || v == 91.0)) {
            continue; // return home in incremental mode, ends the program
        }
        let mut to = pos;
        let mut has_axis = false;
        let (mut i, mut j) = (0.0, 0.0);
        for &(l, v) in &w {
            match l {
                'G' if [0.0, 1.0, 2.0, 3.0].contains(&v) => motion = Some(v as u8),
                'X' => {
                    to.x = v;
                    has_axis = true
                }
                'Y' => {
                    to.y = v;
                    has_axis = true
                }
                'Z' => {
                    to.z = v;
                    has_axis = true
                }
                'I' => i = v,
                'J' => j = v,
                'F' => feed = v,
                _ => {}
            }
        }
        if !has_axis {
            continue;
        }
        let m = motion.expect("axis words before any motion code");
        match m {
            0 | 1 => {
                let l = pos.dist(to);
                let kind = if m == 0 {
                    MoveKind::Rapid
                } else {
                    MoveKind::Feed
                };
                if m == 0 {
                    r.rapid_length += l;
                    r.seconds += l / rapid_rate * 60.0;
                } else {
                    assert!(feed > 0.0, "G1 without a feed: {line}");
                    r.feed_length += l;
                    r.seconds += l / feed * 60.0;
                }
                r.moves.push(Move { kind, to, feed });
            }
            _ => {
                assert!(feed > 0.0, "arc without a feed: {line}");
                r.arcs += 1;
                let c = P2::new(pos.x + i, pos.y + j);
                let rad = pos.xy().dist(c);
                let rad_end = to.xy().dist(c);
                assert!(
                    (rad - rad_end).abs() < 0.01,
                    "arc radii differ: {rad} {rad_end} in {line}"
                );
                let a0 = (pos.y - c.y).atan2(pos.x - c.x);
                let a1 = (to.y - c.y).atan2(to.x - c.x);
                let ccw = m == 3;
                let mut sweep = a1 - a0;
                if ccw {
                    while sweep <= 0.0 {
                        sweep += std::f64::consts::TAU;
                    }
                } else {
                    while sweep >= 0.0 {
                        sweep -= std::f64::consts::TAU;
                    }
                }
                let len = ((rad * sweep).powi(2) + (to.z - pos.z).powi(2)).sqrt();
                r.feed_length += len;
                r.seconds += len / feed * 60.0;
                let n = (sweep.abs().to_degrees().ceil() as usize).max(2);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let a = a0 + sweep * t;
                    let p = if k == n {
                        to
                    } else {
                        P3::new(
                            c.x + rad * a.cos(),
                            c.y + rad * a.sin(),
                            pos.z + (to.z - pos.z) * t,
                        )
                    };
                    r.moves.push(Move {
                        kind: MoveKind::Feed,
                        to: p,
                        feed,
                    });
                }
            }
        }
        r.ends.push(to);
        pos = to;
    }
    r.end = pos;
    r
}
