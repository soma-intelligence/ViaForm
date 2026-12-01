//! G-code post-processors. [`PostProcessor`] is the interface; [`Dialect`] is a configurable
//! implementation with two presets, [`grbl`] and [`fanuc`]. Runs of cutting moves are fitted
//! with arcs (G2/G3, helical when Z moves evenly) within a tolerance.

use crate::geom::{P2, P3};
use crate::path::{CompSide, MoveKind, Program};
use crate::{CamError, Result};
use serde::{Deserialize, Serialize};

fn d_true() -> bool {
    true
}
fn d_arc_tol() -> f64 {
    0.005
}
fn d_decimals() -> usize {
    3
}

/// Options shared by all posts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PostOptions {
    /// Fit arcs (G2/G3) on runs of cutting moves.
    #[serde(default = "d_true")]
    pub arcs: bool,
    /// Largest distance between the moves and a fitted arc, mm.
    #[serde(default = "d_arc_tol")]
    pub arc_tolerance: f64,
    /// Decimals of the coordinates.
    #[serde(default = "d_decimals")]
    pub decimals: usize,
    /// Program number (O word) where the dialect uses one.
    #[serde(default)]
    pub program_number: u32,
}

impl Default for PostOptions {
    fn default() -> Self {
        PostOptions {
            arcs: true,
            arc_tolerance: d_arc_tol(),
            decimals: d_decimals(),
            program_number: 1,
        }
    }
}

/// Turns a program into machine code. Implement it to add a machine.
pub trait PostProcessor {
    /// Short name (`grbl`, `fanuc`).
    fn name(&self) -> &str;
    /// The G-code text.
    fn post(&self, program: &Program, opts: &PostOptions) -> Result<String>;
}

/// A G-code dialect described by its features.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dialect {
    pub name: String,
    /// N words on every line.
    pub line_numbers: bool,
    /// `%` lines around the program and an O number.
    pub tape_marks: bool,
    /// Two-digit G and M codes (G01) and a decimal point on every number (10.).
    pub fanuc_style: bool,
    /// Tool change with `T.. M06`; otherwise a comment and a pause (M0) between tools.
    pub tool_change: bool,
    /// Tool length offset (G43 H..).
    pub length_offset: bool,
    /// Cutter radius compensation (G41/G42 D..).
    pub cutter_comp: bool,
    /// Coolant codes (M08/M09).
    pub coolant: bool,
    /// Return to the reference point at the end (G28).
    pub home_at_end: bool,
}

/// GRBL 1.1: no tool changer, no cutter compensation, no length offset.
pub fn grbl() -> Dialect {
    Dialect {
        name: "grbl".into(),
        line_numbers: false,
        tape_marks: false,
        fanuc_style: false,
        tool_change: false,
        length_offset: false,
        cutter_comp: false,
        coolant: true,
        home_at_end: false,
    }
}

/// A generic Fanuc-like control (Haas, Mach and many others read it).
pub fn fanuc() -> Dialect {
    Dialect {
        name: "fanuc".into(),
        line_numbers: true,
        tape_marks: true,
        fanuc_style: true,
        tool_change: true,
        length_offset: true,
        cutter_comp: true,
        coolant: true,
        home_at_end: true,
    }
}

/// A built-in post by name.
pub fn post_by_name(name: &str) -> Option<Box<dyn PostProcessor>> {
    match name.to_ascii_lowercase().as_str() {
        "grbl" => Some(Box::new(grbl())),
        "fanuc" | "haas" | "generic" => Some(Box::new(fanuc())),
        _ => None,
    }
}

/// Formats a number with at most `dec` decimals, trailing zeros dropped.
pub fn num(v: f64, dec: usize, point: bool) -> String {
    let mut s = format!("{:.*}", dec, v);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') && !point {
            s.pop();
        }
    } else if point {
        s.push('.');
    }
    if s == "-0" || s == "-0." {
        s.remove(0);
    }
    s
}

/// A fitted piece of a run of cutting moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Line(P3),
    /// Arc (helical when Z changes) to `to` around `center`, counter-clockwise when `ccw`.
    Arc {
        to: P3,
        center: P2,
        ccw: bool,
    },
}

/// Fits arcs on a polyline (`pts[0]` is where the tool is). Greedy: each arc takes as many
/// points as fit within `tol` (points and chord middles on the circle, Z linear in the angle,
/// one direction, under a full turn); at least four points.
pub fn fit_arcs(pts: &[P3], tol: f64) -> Vec<Piece> {
    let mut out = Vec::new();
    let n = pts.len();
    let mut i = 0;
    while i + 1 < n {
        let mut best: Option<(usize, P2, bool)> = None;
        let mut j = i + 3;
        while j < n && j - i <= 2000 {
            match arc_fit(&pts[i..=j], tol) {
                Some((c, ccw)) => {
                    best = Some((j, c, ccw));
                    j += 1;
                }
                None => break,
            }
        }
        match best {
            Some((j, center, ccw)) => {
                out.push(Piece::Arc {
                    to: pts[j],
                    center,
                    ccw,
                });
                i = j;
            }
            None => {
                out.push(Piece::Line(pts[i + 1]));
                i += 1;
            }
        }
    }
    out
}

fn circumcenter(a: P2, b: P2, c: P2) -> Option<P2> {
    let d = 2.0 * (a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y));
    if d.abs() < 1e-12 {
        return None;
    }
    let (a2, b2, c2) = (a.dot(a), b.dot(b), c.dot(c));
    Some(P2::new(
        (a2 * (b.y - c.y) + b2 * (c.y - a.y) + c2 * (a.y - b.y)) / d,
        (a2 * (c.x - b.x) + b2 * (a.x - c.x) + c2 * (b.x - a.x)) / d,
    ))
}

fn arc_fit(pts: &[P3], tol: f64) -> Option<(P2, bool)> {
    let n = pts.len();
    let (a, m, e) = (pts[0].xy(), pts[n / 2].xy(), pts[n - 1].xy());
    let c = circumcenter(a, m, e)?;
    let r = a.dist(c);
    if !(r > tol * 4.0 && r < 2000.0) {
        return None;
    }
    let mut sweep = 0.0;
    let mut sign = 0.0;
    let mut angles = Vec::with_capacity(n);
    angles.push(0.0);
    for k in 0..n - 1 {
        let (p, q) = (pts[k].xy(), pts[k + 1].xy());
        if p.dist(q) < 1e-9 {
            return None;
        }
        if (q.dist(c) - r).abs() > tol || (p.lerp(q, 0.5).dist(c) - r).abs() > tol {
            return None;
        }
        let (u, v) = (p - c, q - c);
        let d = u.cross(v).atan2(u.dot(v));
        if d.abs() < 1e-9 || d.abs() > std::f64::consts::FRAC_PI_2 {
            return None;
        }
        let s = d.signum();
        if sign != 0.0 && s != sign {
            return None;
        }
        sign = s;
        sweep += d;
        angles.push(sweep);
    }
    if sweep.abs() > std::f64::consts::TAU - 1e-3 {
        return None;
    }
    let (z0, z1) = (pts[0].z, pts[n - 1].z);
    for (k, p) in pts.iter().enumerate() {
        let zl = z0 + (z1 - z0) * angles[k] / sweep;
        if (p.z - zl).abs() > tol {
            return None;
        }
    }
    Some((c, sign > 0.0))
}

struct Writer<'a> {
    d: &'a Dialect,
    dec: usize,
    lines: Vec<String>,
    n: u32,
    motion: Option<u8>,
    pos: [Option<String>; 3],
    feed: Option<String>,
}

impl Writer<'_> {
    fn g(&self, code: u8) -> String {
        if self.d.fanuc_style {
            format!("G{code:02}")
        } else {
            format!("G{code}")
        }
    }

    fn m(&self, code: u8) -> String {
        if self.d.fanuc_style {
            format!("M{code:02}")
        } else {
            format!("M{code}")
        }
    }

    fn v(&self, x: f64) -> String {
        num(x, self.dec, self.d.fanuc_style)
    }

    fn line(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.d.line_numbers {
            self.n += 10;
            self.lines.push(format!("N{} {}", self.n, text));
        } else {
            self.lines.push(text);
        }
    }

    fn comment(&mut self, text: &str) {
        let clean: String = text
            .chars()
            .map(|c| if c == '(' || c == ')' { ' ' } else { c })
            .collect();
        let t = format!("({})", clean.trim());
        if self.d.line_numbers {
            self.lines.push(t);
        } else {
            self.line(t);
        }
    }

    /// One motion line; only changed words are written.
    fn motion(
        &mut self,
        code: u8,
        to: P3,
        extra: &str,
        arc: Option<(f64, f64)>,
        feed: Option<f64>,
        prefix: &str,
    ) {
        let mut words = Vec::new();
        if !prefix.is_empty() {
            words.push(prefix.to_string());
        }
        if self.motion != Some(code) || arc.is_some() {
            words.push(self.g(code));
            self.motion = Some(code);
        }
        let coords = [to.x, to.y, to.z];
        for (k, axis) in ["X", "Y", "Z"].iter().enumerate() {
            if coords[k].is_nan() {
                continue;
            }
            let s = self.v(coords[k]);
            if self.pos[k].as_deref() != Some(s.as_str()) || (arc.is_some() && k < 2) {
                words.push(format!("{axis}{s}"));
                self.pos[k] = Some(s);
            }
        }
        if let Some((i, j)) = arc {
            words.push(format!("I{}", self.v(i)));
            words.push(format!("J{}", self.v(j)));
        }
        if !extra.is_empty() {
            words.push(extra.to_string());
        }
        if let Some(f) = feed {
            let s = num(f, 1, self.d.fanuc_style);
            if self.feed.as_deref() != Some(s.as_str()) {
                words.push(format!("F{s}"));
                self.feed = Some(s);
            }
        }
        let only_g = words.len() == 1 && words[0].starts_with('G');
        if words.is_empty() || only_g {
            return;
        }
        self.line(words.join(" "));
    }
}

impl PostProcessor for Dialect {
    fn name(&self) -> &str {
        &self.name
    }

    fn post(&self, program: &Program, opts: &PostOptions) -> Result<String> {
        if !self.cutter_comp {
            if let Some(tp) = program.toolpaths.iter().find(|t| t.compensation.is_some()) {
                return Err(CamError::Unsupported(format!(
                    "{} has no cutter radius compensation (toolpath {}): use computer compensation",
                    self.name, tp.name
                )));
            }
        }
        let mut w = Writer {
            d: self,
            dec: opts.decimals.clamp(1, 6),
            lines: Vec::new(),
            n: 0,
            motion: None,
            pos: [None, None, None],
            feed: None,
        };
        if self.tape_marks {
            w.lines.push("%".into());
            let o = format!("O{:04}", opts.program_number.max(1));
            w.lines
                .push(format!("{o} ({})", program.name.replace(['(', ')'], " ")));
        } else {
            w.comment(&program.name);
        }
        let units = format!("{} {} {}", w.g(21), w.g(17), w.g(90));
        if self.fanuc_style {
            w.line(format!("{units} {} {} {}", w.g(40), w.g(49), w.g(80)));
        } else {
            w.line(format!("{units} {}", w.g(94)));
        }
        let start = program.start_point();
        let mut pos = start;
        let mut last_tool: Option<u32> = None;
        for (k, tp) in program.toolpaths.iter().enumerate() {
            w.comment(&format!("{} - {}", tp.name, tp.tool.name));
            let change = last_tool != Some(tp.tool.id);
            if change {
                if self.tool_change {
                    let t = format!("T{} {}", tp.tool.id, w.m(6));
                    w.line(t);
                } else {
                    w.comment(&format!("tool T{}: {}", tp.tool.id, tp.tool.name));
                    if k > 0 {
                        let m0 = w.m(0);
                        w.line(format!("{m0} (change tool)"));
                    }
                }
                last_tool = Some(tp.tool.id);
            }
            let s = format!("S{} {}", tp.rpm.round() as i64, w.m(3));
            w.line(s);
            if tp.coolant && self.coolant {
                let c = w.m(8);
                w.line(c);
            }
            if k == 0 || change {
                // Known position after a tool change: go to the start height first.
                let h = if self.length_offset {
                    format!("H{}", tp.tool.id)
                } else {
                    String::new()
                };
                let pre = if self.length_offset {
                    w.g(43)
                } else {
                    String::new()
                };
                w.pos = [None, None, None];
                w.motion = None;
                let z = pos.z;
                w.motion(0, P3::new(f64::NAN, f64::NAN, z), &h, None, None, &pre);
                if k == 0 {
                    w.motion(0, start, "", None, None, "");
                }
            }
            let mut comp_on = false;
            let mut i = 0;
            let moves = &tp.moves;
            while i < moves.len() {
                let m = moves[i];
                match m.kind {
                    MoveKind::Rapid => {
                        let pre = if comp_on {
                            comp_on = false;
                            w.g(40)
                        } else {
                            String::new()
                        };
                        w.motion(0, m.to, "", None, None, &pre);
                        pos = m.to;
                        i += 1;
                    }
                    MoveKind::Feed => {
                        let mut j = i;
                        while j < moves.len()
                            && moves[j].kind == MoveKind::Feed
                            && moves[j].feed == m.feed
                        {
                            j += 1;
                        }
                        let mut pts = vec![pos];
                        pts.extend(moves[i..j].iter().map(|q| q.to));
                        let pieces = if opts.arcs && !(tp.compensation.is_some() && !comp_on) {
                            fit_arcs(&pts, opts.arc_tolerance)
                        } else {
                            pts[1..].iter().map(|&p| Piece::Line(p)).collect()
                        };
                        for piece in pieces {
                            let pre = match (tp.compensation, comp_on) {
                                (Some(side), false) => {
                                    comp_on = true;
                                    let g = w.g(if side == CompSide::Left { 41 } else { 42 });
                                    format!("{g} D{}", tp.tool.id)
                                }
                                _ => String::new(),
                            };
                            match piece {
                                Piece::Line(p) => {
                                    w.motion(1, p, "", None, Some(m.feed), &pre);
                                    pos = p;
                                }
                                Piece::Arc { to, center, ccw } => {
                                    let ij = (center.x - pos.x, center.y - pos.y);
                                    w.motion(
                                        if ccw { 3 } else { 2 },
                                        to,
                                        "",
                                        Some(ij),
                                        Some(m.feed),
                                        &pre,
                                    );
                                    pos = to;
                                }
                            }
                        }
                        i = j;
                    }
                }
            }
            if comp_on {
                let g = w.g(40);
                w.line(g);
            }
            if tp.coolant && self.coolant {
                let c = w.m(9);
                w.line(c);
            }
            let m5 = w.m(5);
            w.line(m5);
        }
        if self.home_at_end {
            w.line(format!("{} {} Z0.", w.g(91), w.g(28)));
            let g90 = w.g(90);
            w.line(g90);
        }
        let end = w.m(30);
        w.line(end);
        if self.tape_marks {
            w.lines.push("%".into());
        }
        let mut s = w.lines.join("\n");
        s.push('\n');
        Ok(s)
    }
}
