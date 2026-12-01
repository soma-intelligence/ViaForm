//! The flat circuit the analyses run on: numbered nodes (0 is ground), elements with
//! resolved values and models, analysis requests, measures and options.

use serde::Serialize;

use crate::error::Loc;
use crate::models::{BjtModel, DiodeModel, MosModel};

#[derive(Debug, Clone, PartialEq)]
pub struct Circuit {
    pub title: String,
    /// Node names; index 0 is ground (`0`, `gnd`).
    pub nodes: Vec<String>,
    /// Internal nodes (series resistances of devices) are not reported.
    pub internal: Vec<bool>,
    pub elements: Vec<Element>,
    pub diode_models: Vec<DiodeModel>,
    pub bjt_models: Vec<BjtModel>,
    pub mos_models: Vec<MosModel>,
    /// Model names in order of definition, for summaries.
    pub model_names: Vec<(String, String)>,
    pub subckt_names: Vec<String>,
    pub analyses: Vec<Analysis>,
    pub measures: Vec<Measure>,
    /// `.ic v(node)=value`.
    pub ics: Vec<(usize, f64)>,
    pub options: Options,
    pub warnings: Vec<String>,
    /// Number of branch-current unknowns.
    pub branches: usize,
    /// Number of charge (or flux) states.
    pub slots: usize,
}

impl Circuit {
    /// Unknown index of a node voltage, `None` for ground.
    pub fn node_unknown(n: usize) -> Option<usize> {
        n.checked_sub(1)
    }
    pub fn node_count(&self) -> usize {
        self.nodes.len() - 1
    }
    pub fn unknowns(&self) -> usize {
        self.node_count() + self.branches
    }
    /// Unknown index of branch `b`.
    pub fn branch_unknown(&self, b: usize) -> usize {
        self.node_count() + b
    }
    pub fn find_node(&self, name: &str) -> Option<usize> {
        let n = name.to_ascii_lowercase();
        if n == "0" || n == "gnd" {
            return Some(0);
        }
        self.nodes.iter().position(|x| *x == n)
    }
    pub fn find_element(&self, name: &str) -> Option<usize> {
        let n = name.to_ascii_lowercase();
        self.elements.iter().position(|e| e.name() == n)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Element {
    R { name: String, a: usize, b: usize, r: f64 },
    C { name: String, a: usize, b: usize, c: f64, ic: Option<f64>, slot: usize },
    L { name: String, a: usize, b: usize, l: f64, ic: Option<f64>, branch: usize, slot: usize },
    /// Mutual coupling between inductors (element indices).
    K { name: String, l1: usize, l2: usize, k: f64 },
    V { name: String, a: usize, b: usize, src: Source, branch: usize },
    I { name: String, a: usize, b: usize, src: Source },
    /// Voltage-controlled voltage source.
    E { name: String, a: usize, b: usize, cp: usize, cn: usize, gain: f64, branch: usize },
    /// Voltage-controlled current source.
    G { name: String, a: usize, b: usize, cp: usize, cn: usize, gm: f64 },
    /// Current-controlled current source; `ctrl` is the branch of the controlling source.
    F { name: String, a: usize, b: usize, ctrl: usize, gain: f64 },
    /// Current-controlled voltage source.
    H { name: String, a: usize, b: usize, ctrl: usize, r: f64, branch: usize },
    /// Diode; `ai` is the internal anode (equal to `a` without series resistance).
    D { name: String, a: usize, k: usize, ai: usize, model: usize, area: f64, slot: usize },
    /// Bipolar transistor; `ci`, `bi`, `ei` are internal nodes behind RC, RB, RE.
    Q { name: String, c: usize, b: usize, e: usize, ci: usize, bi: usize, ei: usize, model: usize, area: f64, slot: usize },
    /// MOSFET level 1; `di`, `si` are internal nodes behind RD, RS.
    M { name: String, d: usize, g: usize, s: usize, b: usize, di: usize, si: usize, model: usize, w: f64, l: f64, slot: usize },
}

impl Element {
    pub fn name(&self) -> &str {
        match self {
            Element::R { name, .. }
            | Element::C { name, .. }
            | Element::L { name, .. }
            | Element::K { name, .. }
            | Element::V { name, .. }
            | Element::I { name, .. }
            | Element::E { name, .. }
            | Element::G { name, .. }
            | Element::F { name, .. }
            | Element::H { name, .. }
            | Element::D { name, .. }
            | Element::Q { name, .. }
            | Element::M { name, .. } => name,
        }
    }

    /// Branch unknown (relative to the branch block) if the element has one.
    pub fn branch(&self) -> Option<usize> {
        match self {
            Element::L { branch, .. }
            | Element::V { branch, .. }
            | Element::E { branch, .. }
            | Element::H { branch, .. } => Some(*branch),
            _ => None,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Element::R { .. } => "resistor",
            Element::C { .. } => "capacitor",
            Element::L { .. } => "inductor",
            Element::K { .. } => "coupling",
            Element::V { .. } => "vsource",
            Element::I { .. } => "isource",
            Element::E { .. } => "vcvs",
            Element::G { .. } => "vccs",
            Element::F { .. } => "cccs",
            Element::H { .. } => "ccvs",
            Element::D { .. } => "diode",
            Element::Q { .. } => "bjt",
            Element::M { .. } => "mosfet",
        }
    }

    /// External terminals.
    pub fn terminals(&self) -> Vec<usize> {
        match self {
            Element::R { a, b, .. }
            | Element::C { a, b, .. }
            | Element::L { a, b, .. }
            | Element::V { a, b, .. }
            | Element::I { a, b, .. }
            | Element::F { a, b, .. }
            | Element::H { a, b, .. } => vec![*a, *b],
            Element::E { a, b, cp, cn, .. } | Element::G { a, b, cp, cn, .. } => vec![*a, *b, *cp, *cn],
            Element::K { .. } => vec![],
            Element::D { a, k, .. } => vec![*a, *k],
            Element::Q { c, b, e, .. } => vec![*c, *b, *e],
            Element::M { d, g, s, b, .. } => vec![*d, *g, *s, *b],
        }
    }
}

/// An independent source: DC value, AC magnitude and phase, transient waveform.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source {
    pub dc: Option<f64>,
    pub ac_mag: f64,
    /// Degrees.
    pub ac_phase: f64,
    pub wave: Option<Waveform>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Waveform {
    /// v1 v2 td tr tf pw per (zero means "use the default").
    Pulse { v1: f64, v2: f64, td: f64, tr: f64, tf: f64, pw: f64, per: f64 },
    /// vo va freq td theta phase(degrees).
    Sin { vo: f64, va: f64, freq: f64, td: f64, theta: f64, phase: f64 },
    /// v1 v2 td1 tau1 td2 tau2.
    Exp { v1: f64, v2: f64, td1: f64, tau1: f64, td2: f64, tau2: f64 },
    Pwl { points: Vec<(f64, f64)> },
}

/// Defaults of the waveform parameters that depend on the transient request.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TranSpan {
    pub tstep: f64,
    pub tstop: f64,
}

impl Default for TranSpan {
    fn default() -> Self {
        TranSpan { tstep: 1.0, tstop: 1.0 }
    }
}

impl Source {
    /// Value for DC analyses (operating point, DC sweep).
    pub fn dc_value(&self, span: TranSpan) -> f64 {
        match (self.dc, &self.wave) {
            (Some(v), _) => v,
            (None, Some(w)) => w.eval(0.0, span),
            (None, None) => 0.0,
        }
    }
    /// Value at time `t` in a transient run.
    pub fn tran_value(&self, t: f64, span: TranSpan) -> f64 {
        match &self.wave {
            Some(w) => w.eval(t, span),
            None => self.dc.unwrap_or(0.0),
        }
    }
}

impl Waveform {
    pub fn eval(&self, t: f64, span: TranSpan) -> f64 {
        match *self {
            Waveform::Pulse { v1, v2, td, tr, tf, pw, per } => {
                let (tr, tf, pw, per) = pulse_defaults(tr, tf, pw, per, span);
                if t < td {
                    return v1;
                }
                let mut tt = t - td;
                if per > 0.0 && tt >= per {
                    tt -= (tt / per).floor() * per;
                }
                if tt < tr {
                    v1 + (v2 - v1) * tt / tr
                } else if tt < tr + pw {
                    v2
                } else if tt < tr + pw + tf {
                    v2 + (v1 - v2) * (tt - tr - pw) / tf
                } else {
                    v1
                }
            }
            Waveform::Sin { vo, va, freq, td, theta, phase } => {
                let f = if freq > 0.0 { freq } else { 1.0 / span.tstop };
                let ph = phase.to_radians();
                if t < td {
                    vo + va * ph.sin()
                } else {
                    let tt = t - td;
                    vo + va * (-tt * theta).exp() * (2.0 * std::f64::consts::PI * f * tt + ph).sin()
                }
            }
            Waveform::Exp { v1, v2, td1, tau1, td2, tau2 } => {
                let tau1 = if tau1 > 0.0 { tau1 } else { span.tstep };
                let td2 = if td2 > 0.0 { td2 } else { td1 + span.tstep };
                let tau2 = if tau2 > 0.0 { tau2 } else { span.tstep };
                let mut v = v1;
                if t >= td1 {
                    v += (v2 - v1) * (1.0 - (-(t - td1) / tau1).exp());
                }
                if t >= td2 {
                    v += (v1 - v2) * (1.0 - (-(t - td2) / tau2).exp());
                }
                v
            }
            Waveform::Pwl { ref points } => {
                let Some(first) = points.first() else { return 0.0 };
                if t <= first.0 {
                    return first.1;
                }
                for w in points.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if t <= b.0 {
                        if b.0 <= a.0 {
                            return b.1;
                        }
                        return a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0);
                    }
                }
                points.last().map_or(0.0, |p| p.1)
            }
        }
    }

    /// Times in (0, tstop] where the waveform has a corner.
    pub fn breakpoints(&self, span: TranSpan) -> Vec<f64> {
        let mut out = Vec::new();
        match *self {
            Waveform::Pulse { td, tr, tf, pw, per, .. } => {
                let (tr, tf, pw, per) = pulse_defaults(tr, tf, pw, per, span);
                let mut start = td;
                let mut guard = 0;
                while start <= span.tstop && guard < 100_000 {
                    for t in [start, start + tr, start + tr + pw, start + tr + pw + tf] {
                        out.push(t);
                    }
                    if per <= 0.0 {
                        break;
                    }
                    start += per;
                    guard += 1;
                }
            }
            Waveform::Sin { td, .. } => out.push(td),
            Waveform::Exp { td1, td2, .. } => {
                out.push(td1);
                out.push(if td2 > 0.0 { td2 } else { td1 + span.tstep });
            }
            Waveform::Pwl { ref points } => out.extend(points.iter().map(|p| p.0)),
        }
        out.retain(|&t| t > 0.0 && t <= span.tstop);
        out
    }
}

fn pulse_defaults(tr: f64, tf: f64, pw: f64, per: f64, span: TranSpan) -> (f64, f64, f64, f64) {
    let tr = if tr > 0.0 { tr } else { span.tstep };
    let tf = if tf > 0.0 { tf } else { span.tstep };
    let pw = if pw > 0.0 { pw } else { span.tstop };
    let per = if per > 0.0 { per } else { 0.0 };
    (tr, tf, pw, per)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepKind {
    Dec,
    Oct,
    Lin,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Analysis {
    Op,
    Dc { source: String, start: f64, stop: f64, step: f64 },
    Ac { sweep: SweepKind, points: usize, fstart: f64, fstop: f64 },
    Tran { tstep: f64, tstop: f64, tstart: f64, tmax: Option<f64>, uic: bool },
    Noise { out_p: String, out_n: Option<String>, source: String, sweep: SweepKind, points: usize, fstart: f64, fstop: f64 },
}

impl Analysis {
    pub fn kind(&self) -> &'static str {
        match self {
            Analysis::Op => "op",
            Analysis::Dc { .. } => "dc",
            Analysis::Ac { .. } => "ac",
            Analysis::Tran { .. } => "tran",
            Analysis::Noise { .. } => "noise",
        }
    }
}

/// Frequencies of an AC or noise sweep.
pub fn frequencies(kind: SweepKind, n: usize, f1: f64, f2: f64) -> Vec<f64> {
    let n = n.max(1);
    match kind {
        SweepKind::Lin => {
            if n == 1 {
                return vec![f1];
            }
            (0..n).map(|i| f1 + (f2 - f1) * i as f64 / (n - 1) as f64).collect()
        }
        SweepKind::Dec | SweepKind::Oct => {
            let per = if kind == SweepKind::Dec { 10f64 } else { 2f64 };
            let mut out = Vec::new();
            let mut i = 0u32;
            loop {
                let f = f1 * per.powf(f64::from(i) / n as f64);
                if f > f2 * (1.0 + 1e-9) || i > 10_000_000 {
                    break;
                }
                out.push(f);
                i += 1;
            }
            out
        }
    }
}

/// A measured signal: `v(a)`, `v(a,b)`, `vdb(a)`, `vp(a)`, `vm(a)`, `vr(a)`, `vi(a)`, `i(vx)`,
/// `onoise`, `inoise`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SignalRef {
    pub func: String,
    pub p: String,
    pub n: Option<String>,
}

impl SignalRef {
    pub fn label(&self) -> String {
        match &self.n {
            Some(n) => format!("{}({},{})", self.func, self.p, n),
            None if self.p.is_empty() => self.func.clone(),
            None => format!("{}({})", self.func, self.p),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Rise,
    Fall,
    Cross,
}

/// A crossing condition: signal reaches `value` on the `count`-th edge of the given kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Crossing {
    pub signal: SignalRef,
    pub value: f64,
    pub edge: EdgeKind,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MeasureKind {
    /// MAX, MIN, PP, AVG, RMS, INTEG over an optional window.
    Stat { func: String, signal: SignalRef, from: Option<f64>, to: Option<f64> },
    /// FIND signal AT=x.
    FindAt { signal: SignalRef, at: f64 },
    /// FIND signal WHEN crossing.
    FindWhen { signal: SignalRef, when: Crossing },
    /// WHEN crossing: the sweep value where it happens.
    When { when: Crossing },
    /// TRIG ... TARG ...: sweep distance between two crossings (rise time, delay).
    TrigTarg { trig: Crossing, targ: Crossing },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measure {
    pub name: String,
    /// `tran`, `ac`, `dc` or `noise`.
    pub analysis: String,
    pub kind: MeasureKind,
    #[serde(skip)]
    pub loc: Loc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Trap,
    Gear,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Options {
    pub reltol: f64,
    pub abstol: f64,
    pub vntol: f64,
    pub chgtol: f64,
    pub trtol: f64,
    /// Conductance across every pn junction.
    pub gmin: f64,
    /// DC iteration limit.
    pub itl1: usize,
    /// Iteration limit per time point.
    pub itl4: usize,
    pub method: Method,
    /// Celsius; sets the thermal voltage only.
    pub temp: f64,
    /// Skip plain Newton (start with gmin stepping), for tests of the fallbacks.
    pub no_plain_newton: bool,
    /// Skip gmin stepping (go from Newton to source stepping), for tests of the fallbacks.
    pub no_gmin_stepping: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            reltol: 1e-3,
            abstol: 1e-12,
            vntol: 1e-6,
            chgtol: 1e-14,
            trtol: 7.0,
            gmin: 1e-12,
            itl1: 100,
            itl4: 10,
            method: Method::Trap,
            temp: 27.0,
            no_plain_newton: false,
            no_gmin_stepping: false,
        }
    }
}

impl Options {
    pub fn vt(&self) -> f64 {
        crate::models::thermal_voltage(self.temp)
    }
}
