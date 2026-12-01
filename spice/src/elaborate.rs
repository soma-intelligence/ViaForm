//! Netlist meaning: evaluates values and parameters, builds models, flattens subcircuits
//! into one circuit with numbered nodes, and reads the analysis, measure and option cards.

use std::collections::HashMap;

use crate::circuit::*;
use crate::error::{ErrorKind, Loc, Result, SpiceError};
use crate::expr::{eval, parse_expr, parse_number};
use crate::models::{BjtModel, DiodeModel, ModelParams, MosModel};
use crate::parse::{Card, Deck, SubcktDef, Tok, value_after_eq};

#[derive(Debug, Clone, Copy)]
enum ModelRef {
    Diode(usize),
    Bjt(usize),
    Mos(usize),
}

#[derive(Clone)]
struct Scope<'a> {
    prefix: String,
    params: HashMap<String, f64>,
    ports: HashMap<String, usize>,
    models: HashMap<String, ModelRef>,
    subckts: HashMap<String, &'a SubcktDef>,
    depth: usize,
}

enum Pending {
    /// F or H element index, controlling source name.
    Ctrl(usize, String, String, Loc),
    /// K element index, inductor names.
    Coupling(usize, [String; 2], String, Loc),
}

struct Builder {
    ckt: Circuit,
    node_map: HashMap<String, usize>,
    names: HashMap<String, Loc>,
    pending: Vec<Pending>,
}

fn perr(m: impl Into<String>, loc: &Loc) -> SpiceError {
    SpiceError::at(ErrorKind::Parse, m, loc)
}
fn eerr(m: impl Into<String>, loc: &Loc) -> SpiceError {
    SpiceError::at(ErrorKind::Elaborate, m, loc)
}

/// Builds the flat circuit of a parsed deck.
pub fn elaborate(deck: &Deck) -> Result<Circuit> {
    let mut b = Builder {
        ckt: Circuit {
            title: deck.title.clone(),
            nodes: vec!["0".into()],
            internal: vec![false],
            elements: Vec::new(),
            diode_models: Vec::new(),
            bjt_models: Vec::new(),
            mos_models: Vec::new(),
            model_names: Vec::new(),
            subckt_names: Vec::new(),
            analyses: Vec::new(),
            measures: Vec::new(),
            ics: Vec::new(),
            options: Options::default(),
            warnings: Vec::new(),
            branches: 0,
            slots: 0,
        },
        node_map: HashMap::new(),
        names: HashMap::new(),
        pending: Vec::new(),
    };
    let mut scope = Scope {
        prefix: String::new(),
        params: HashMap::new(),
        ports: HashMap::new(),
        models: HashMap::new(),
        subckts: HashMap::new(),
        depth: 0,
    };
    for s in &deck.subckts {
        b.ckt.subckt_names.push(s.name.clone());
        scope.subckts.insert(s.name.clone(), s);
    }
    // Options first: they do not depend on anything else.
    for c in &deck.cards {
        if matches!(c.name(), ".options" | ".option" | ".opt") {
            b.options(c)?;
        } else if c.name() == ".temp" {
            let t = c.toks.get(1).ok_or_else(|| perr("`.temp` needs a value", c.loc()))?;
            b.ckt.options.temp = num(t, &scope)?;
        }
    }
    b.cards(&deck.cards, &mut scope, true)?;
    b.resolve()?;
    if b.ckt.analyses.is_empty() {
        b.ckt.warnings.push("no analysis card (.op, .dc, .ac, .tran, .noise): nothing to run".into());
    }
    Ok(b.ckt)
}

/// Value of a token: a number, a parameter name or an expression.
fn num(t: &Tok, scope: &Scope) -> Result<f64> {
    if let Some(v) = parse_number(&t.text) {
        return Ok(v);
    }
    expr_value(&t.text, &t.loc, scope)
}

fn expr_value(text: &str, loc: &Loc, scope: &Scope) -> Result<f64> {
    let e = parse_expr(text).map_err(|m| perr(m, loc))?;
    let v = eval(&e, &|n| scope.params.get(n).copied()).map_err(|m| eerr(m, loc))?;
    if !v.is_finite() {
        return Err(eerr(format!("`{text}` is not a finite number"), loc));
    }
    Ok(v)
}

fn is_number_like(t: &Tok, scope: &Scope) -> bool {
    parse_number(&t.text).is_some()
        || t.text.starts_with('{')
        || t.text.starts_with('\'')
        || scope.params.contains_key(&t.text)
        || (t.text.starts_with('-') || t.text.starts_with('+')) && parse_number(&t.text[1..]).is_some()
}

/// `key = value` pairs from `toks`, parentheses skipped.
fn key_values(toks: &[Tok]) -> Result<Vec<(String, String, Loc)>> {
    let mut out = Vec::new();
    let mut k = 0;
    while k < toks.len() {
        let t = &toks[k];
        if t.is("(") || t.is(")") {
            k += 1;
            continue;
        }
        if toks.get(k + 1).is_some_and(|n| n.is("=")) {
            let (v, next) = value_after_eq(toks, k + 2, &t.loc)?;
            out.push((t.text.clone(), v, t.loc.clone()));
            k = next;
        } else {
            return Err(perr(format!("expected `name=value`, found `{}`", t.text), &t.loc));
        }
    }
    Ok(out)
}

impl Builder {
    fn options(&mut self, c: &Card) -> Result<()> {
        let toks = &c.toks[1..];
        let mut k = 0;
        let empty = Scope {
            prefix: String::new(),
            params: HashMap::new(),
            ports: HashMap::new(),
            models: HashMap::new(),
            subckts: HashMap::new(),
            depth: 0,
        };
        while k < toks.len() {
            let t = &toks[k];
            if toks.get(k + 1).is_some_and(|n| n.is("=")) {
                // One token per value: flags may follow.
                let v = toks.get(k + 2).ok_or_else(|| perr("missing value after `=`", &t.loc))?.text.clone();
                k += 3;
                let o = &mut self.ckt.options;
                if t.text == "method" {
                    o.method = match v.as_str() {
                        "trap" | "trapezoidal" => Method::Trap,
                        "gear" | "bdf2" => Method::Gear,
                        _ => return Err(perr(format!("unknown method `{v}` (trap or gear)"), &t.loc)),
                    };
                    continue;
                }
                let x = expr_value(&v, &t.loc, &empty)?;
                match t.text.as_str() {
                    "reltol" => o.reltol = x,
                    "abstol" => o.abstol = x,
                    "vntol" => o.vntol = x,
                    "chgtol" => o.chgtol = x,
                    "trtol" => o.trtol = x,
                    "gmin" => o.gmin = x,
                    "itl1" => o.itl1 = x.max(1.0) as usize,
                    "itl4" => o.itl4 = x.max(1.0) as usize,
                    "temp" => o.temp = x,
                    _ => self.ckt.warnings.push(format!("option `{}` ignored", t.text)),
                }
            } else {
                match t.text.as_str() {
                    "noplainnewton" => self.ckt.options.no_plain_newton = true,
                    "nogminstepping" => self.ckt.options.no_gmin_stepping = true,
                    "trap" => self.ckt.options.method = Method::Trap,
                    "gear" => self.ckt.options.method = Method::Gear,
                    _ => self.ckt.warnings.push(format!("option `{}` ignored", t.text)),
                }
                k += 1;
            }
        }
        Ok(())
    }

    fn node(&mut self, name: &str, scope: &Scope) -> usize {
        if name == "0" || name == "gnd" {
            return 0;
        }
        if let Some(&n) = scope.ports.get(name) {
            return n;
        }
        let full = format!("{}{}", scope.prefix, name);
        self.named_node(full, false)
    }

    fn named_node(&mut self, full: String, internal: bool) -> usize {
        if let Some(&n) = self.node_map.get(&full) {
            return n;
        }
        let n = self.ckt.nodes.len();
        self.ckt.nodes.push(full.clone());
        self.ckt.internal.push(internal);
        self.node_map.insert(full, n);
        n
    }

    fn branch(&mut self) -> usize {
        self.ckt.branches += 1;
        self.ckt.branches - 1
    }

    fn slots(&mut self, n: usize) -> usize {
        self.ckt.slots += n;
        self.ckt.slots - n
    }

    fn push(&mut self, e: Element, loc: &Loc) -> Result<usize> {
        let name = e.name().to_string();
        if let Some(prev) = self.names.get(&name) {
            return Err(eerr(format!("duplicate element `{name}` (first at line {})", prev.line), loc));
        }
        self.names.insert(name, loc.clone());
        self.ckt.elements.push(e);
        Ok(self.ckt.elements.len() - 1)
    }

    fn cards<'a>(&mut self, cards: &'a [Card], scope: &mut Scope<'a>, top: bool) -> Result<()> {
        // Parameters, then models, then everything else.
        for c in cards {
            if c.name() == ".param" {
                for (k, v, loc) in key_values(&c.toks[1..])? {
                    let x = expr_value(&v, &loc, scope)?;
                    scope.params.insert(k, x);
                }
            }
        }
        for c in cards {
            if c.name() == ".model" {
                self.model(c, scope)?;
            }
        }
        for c in cards {
            let name = c.name();
            if name.starts_with('.') {
                match name {
                    ".param" | ".model" => {}
                    ".options" | ".option" | ".opt" | ".temp" if top => {}
                    ".op" | ".dc" | ".ac" | ".tran" | ".noise" | ".meas" | ".measure" | ".ic" if top => {
                        self.directive(c, scope)?
                    }
                    ".print" | ".plot" | ".probe" | ".save" | ".width" | ".nodeset" | ".global" | ".control"
                    | ".endc" | ".four" | ".backanno" => {
                        self.ckt.warnings.push(format!("line {}: `{name}` ignored", c.loc().line));
                    }
                    _ if !top => {
                        return Err(perr(format!("`{name}` is not allowed inside a subcircuit"), c.loc()));
                    }
                    _ => return Err(perr(format!("unknown directive `{name}`"), c.loc())),
                }
            } else {
                self.element(c, scope)?;
            }
        }
        Ok(())
    }

    fn model(&mut self, c: &Card, scope: &mut Scope) -> Result<()> {
        let loc = c.loc();
        let name = c.toks.get(1).ok_or_else(|| perr("`.model` needs a name", loc))?;
        let ty = c.toks.get(2).ok_or_else(|| perr("`.model` needs a type", loc))?;
        let mut kvs = key_values(&c.toks[3..])?;
        // `d(is=...)` written without space: the type token is followed by `(`.
        let full = format!("{}{}", scope.prefix, name.text);
        let mut level = 1.0;
        let mut apply = |m: &mut dyn ModelParams, warnings: &mut Vec<String>| -> Result<()> {
            for (k, v, l) in kvs.drain(..) {
                let x = expr_value(&v, &l, scope)?;
                if k == "level" {
                    level = x;
                }
                if !m.set(&k, x) {
                    warnings.push(format!("line {}: model `{}` parameter `{k}` ignored", l.line, name.text));
                }
            }
            Ok(())
        };
        let r = match ty.text.as_str() {
            "d" => {
                let mut m = DiodeModel::new(&full);
                apply(&mut m, &mut self.ckt.warnings)?;
                self.ckt.diode_models.push(m);
                ModelRef::Diode(self.ckt.diode_models.len() - 1)
            }
            "npn" | "pnp" => {
                let mut m = BjtModel::new(&full, if ty.is("npn") { 1.0 } else { -1.0 });
                apply(&mut m, &mut self.ckt.warnings)?;
                self.ckt.bjt_models.push(m);
                ModelRef::Bjt(self.ckt.bjt_models.len() - 1)
            }
            "nmos" | "pmos" => {
                let mut m = MosModel::new(&full, if ty.is("nmos") { 1.0 } else { -1.0 });
                apply(&mut m, &mut self.ckt.warnings)?;
                if level != 1.0 {
                    self.ckt.warnings.push(format!(
                        "line {}: MOS model `{}` level {level} simulated as level 1",
                        loc.line, name.text
                    ));
                }
                self.ckt.mos_models.push(m);
                ModelRef::Mos(self.ckt.mos_models.len() - 1)
            }
            other => {
                return Err(perr(
                    format!("model type `{other}` is not supported (d, npn, pnp, nmos, pmos)"),
                    &ty.loc,
                ));
            }
        };
        self.ckt.model_names.push((full, ty.text.clone()));
        scope.models.insert(name.text.clone(), r);
        Ok(())
    }

    fn element<'a>(&mut self, c: &'a Card, scope: &mut Scope<'a>) -> Result<()> {
        let loc = c.loc().clone();
        let raw = c.name();
        let name = format!("{}{}", scope.prefix, raw);
        let t = &c.toks;
        let need = |n: usize, what: &str| -> Result<()> {
            if t.len() < n {
                let at = t.last().map_or(&loc, |x| &x.loc);
                Err(perr(format!("`{raw}`: missing {what}"), at))
            } else {
                Ok(())
            }
        };
        let letter = raw.as_bytes()[0];
        match letter {
            b'r' | b'c' | b'l' => {
                need(4, "nodes and value")?;
                let a = self.node(&t[1].text, scope);
                let bn = self.node(&t[2].text, scope);
                let (vtok, rest) = if t.len() > 4 && t[4].is("=") && matches!(t[3].text.as_str(), "r" | "c" | "l") {
                    (&t[5], 6)
                } else {
                    (&t[3], 4)
                };
                let v = num(vtok, scope)?;
                let mut ic = None;
                for (k, val, l) in key_values(&t[rest.min(t.len())..])? {
                    match k.as_str() {
                        "ic" => ic = Some(expr_value(&val, &l, scope)?),
                        "m" | "tc" | "tc1" | "tc2" | "temp" => {
                            self.ckt.warnings.push(format!("line {}: `{k}` on `{raw}` ignored", l.line))
                        }
                        _ => return Err(perr(format!("unknown parameter `{k}` on `{raw}`"), &l)),
                    }
                }
                let e = match letter {
                    b'r' => {
                        if v == 0.0 {
                            return Err(eerr(format!("`{raw}`: zero resistance"), &vtok.loc));
                        }
                        Element::R { name, a, b: bn, r: v }
                    }
                    b'c' => Element::C { name, a, b: bn, c: v, ic, slot: self.slots(1) },
                    _ => Element::L { name, a, b: bn, l: v, ic, branch: self.branch(), slot: self.slots(1) },
                };
                self.push(e, &loc)?;
            }
            b'k' => {
                need(4, "two inductors and a coupling factor")?;
                let k = num(&t[3], scope)?;
                if !(k > 0.0 && k <= 1.0) {
                    return Err(eerr(format!("`{raw}`: coupling factor must be in (0, 1]"), &t[3].loc));
                }
                let idx = self.push(Element::K { name, l1: usize::MAX, l2: usize::MAX, k }, &loc)?;
                self.pending.push(Pending::Coupling(
                    idx,
                    [t[1].text.clone(), t[2].text.clone()],
                    scope.prefix.clone(),
                    t[1].loc.clone(),
                ));
            }
            b'v' | b'i' => {
                need(3, "nodes")?;
                let a = self.node(&t[1].text, scope);
                let bn = self.node(&t[2].text, scope);
                let src = self.source(&t[3..], scope, &loc)?;
                let e = if letter == b'v' {
                    Element::V { name, a, b: bn, src, branch: self.branch() }
                } else {
                    Element::I { name, a, b: bn, src }
                };
                self.push(e, &loc)?;
            }
            b'e' | b'g' => {
                need(6, "output nodes, control nodes and gain")?;
                let a = self.node(&t[1].text, scope);
                let bn = self.node(&t[2].text, scope);
                let cp = self.node(&t[3].text, scope);
                let cn = self.node(&t[4].text, scope);
                let g = num(&t[5], scope)?;
                let e = if letter == b'e' {
                    Element::E { name, a, b: bn, cp, cn, gain: g, branch: self.branch() }
                } else {
                    Element::G { name, a, b: bn, cp, cn, gm: g }
                };
                self.push(e, &loc)?;
            }
            b'f' | b'h' => {
                need(5, "nodes, controlling source and gain")?;
                let a = self.node(&t[1].text, scope);
                let bn = self.node(&t[2].text, scope);
                let g = num(&t[4], scope)?;
                let e = if letter == b'f' {
                    Element::F { name, a, b: bn, ctrl: usize::MAX, gain: g }
                } else {
                    Element::H { name, a, b: bn, ctrl: usize::MAX, r: g, branch: self.branch() }
                };
                let idx = self.push(e, &loc)?;
                self.pending.push(Pending::Ctrl(idx, t[3].text.clone(), scope.prefix.clone(), t[3].loc.clone()));
            }
            b'd' => {
                need(4, "nodes and model")?;
                let a = self.node(&t[1].text, scope);
                let k = self.node(&t[2].text, scope);
                let Some(ModelRef::Diode(m)) = scope.models.get(&t[3].text).copied() else {
                    return Err(eerr(format!("`{raw}`: no diode model `{}`", t[3].text), &t[3].loc));
                };
                let area = match t.get(4) {
                    Some(x) if !t.get(5).is_some_and(|n| n.is("=")) => num(x, scope)?,
                    _ => 1.0,
                };
                let ai = if self.ckt.diode_models[m].rs > 0.0 { self.named_node(format!("{name}#a"), true) } else { a };
                let slot = self.slots(1);
                self.push(Element::D { name, a, k, ai, model: m, area, slot }, &loc)?;
            }
            b'q' => {
                need(5, "three nodes and model")?;
                let c_ = self.node(&t[1].text, scope);
                let b_ = self.node(&t[2].text, scope);
                let e_ = self.node(&t[3].text, scope);
                // Optional substrate node before the model name.
                let (mtok, next) = if matches!(scope.models.get(&t[4].text), Some(ModelRef::Bjt(_))) {
                    (&t[4], 5)
                } else if t.len() > 5 {
                    self.ckt.warnings.push(format!("line {}: substrate node of `{raw}` ignored", loc.line));
                    (&t[5], 6)
                } else {
                    (&t[4], 5)
                };
                let Some(ModelRef::Bjt(m)) = scope.models.get(&mtok.text).copied() else {
                    return Err(eerr(format!("`{raw}`: no bipolar model `{}`", mtok.text), &mtok.loc));
                };
                let area = match t.get(next) {
                    Some(x) if !t.get(next + 1).is_some_and(|n| n.is("=")) => num(x, scope)?,
                    _ => 1.0,
                };
                let md = &self.ckt.bjt_models[m];
                let (rc, rb, re) = (md.rc, md.rb, md.re);
                let ci = if rc > 0.0 { self.named_node(format!("{name}#c"), true) } else { c_ };
                let bi = if rb > 0.0 { self.named_node(format!("{name}#b"), true) } else { b_ };
                let ei = if re > 0.0 { self.named_node(format!("{name}#e"), true) } else { e_ };
                let slot = self.slots(2);
                self.push(Element::Q { name, c: c_, b: b_, e: e_, ci, bi, ei, model: m, area, slot }, &loc)?;
            }
            b'm' => {
                need(6, "four nodes and model")?;
                let d = self.node(&t[1].text, scope);
                let g = self.node(&t[2].text, scope);
                let s = self.node(&t[3].text, scope);
                let bb = self.node(&t[4].text, scope);
                let Some(ModelRef::Mos(m)) = scope.models.get(&t[5].text).copied() else {
                    return Err(eerr(format!("`{raw}`: no MOS model `{}`", t[5].text), &t[5].loc));
                };
                let (mut w, mut l) = (100e-6, 100e-6);
                for (k, v, kl) in key_values(&t[6..])? {
                    let x = expr_value(&v, &kl, scope)?;
                    match k.as_str() {
                        "w" => w = x,
                        "l" => l = x,
                        "ad" | "as" | "pd" | "ps" | "nrd" | "nrs" | "m" => {
                            self.ckt.warnings.push(format!("line {}: `{k}` on `{raw}` ignored", kl.line))
                        }
                        _ => return Err(perr(format!("unknown parameter `{k}` on `{raw}`"), &kl)),
                    }
                }
                if w <= 0.0 || l <= 0.0 {
                    return Err(eerr(format!("`{raw}`: W and L must be positive"), &loc));
                }
                let md = &self.ckt.mos_models[m];
                let (rd, rs) = (md.rd, md.rs);
                let di = if rd > 0.0 { self.named_node(format!("{name}#d"), true) } else { d };
                let si = if rs > 0.0 { self.named_node(format!("{name}#s"), true) } else { s };
                let slot = self.slots(5);
                self.push(Element::M { name, d, g, s, b: bb, di, si, model: m, w, l, slot }, &loc)?;
            }
            b'x' => self.instance(c, scope)?,
            _ => return Err(perr(format!("unknown element type `{}`", letter as char), &loc)),
        }
        Ok(())
    }

    fn instance<'a>(&mut self, c: &'a Card, scope: &Scope<'a>) -> Result<()> {
        let loc = c.loc();
        let t = &c.toks;
        // Last token before parameters is the subcircuit name.
        let mut end = t.len();
        for (i, x) in t.iter().enumerate().skip(1) {
            if x.is("params:") || t.get(i + 1).is_some_and(|n| n.is("=")) {
                end = i;
                break;
            }
        }
        if end < 2 {
            return Err(perr(format!("`{}` needs nodes and a subcircuit name", c.name()), loc));
        }
        let sname = &t[end - 1];
        let Some(def) = scope.subckts.get(&sname.text).copied() else {
            return Err(eerr(format!("unknown subcircuit `{}`", sname.text), &sname.loc));
        };
        let nodes = &t[1..end - 1];
        if nodes.len() != def.ports.len() {
            return Err(eerr(
                format!(
                    "`{}` connects {} node(s) but `{}` has {} port(s)",
                    c.name(),
                    nodes.len(),
                    def.name,
                    def.ports.len()
                ),
                loc,
            ));
        }
        if scope.depth > 50 {
            return Err(eerr("subcircuits nested more than 50 deep (recursive definition?)", loc));
        }
        let mut inner = scope.clone();
        inner.depth += 1;
        inner.prefix = format!("{}{}.", scope.prefix, c.name());
        inner.ports.clear();
        for (p, n) in def.ports.iter().zip(nodes) {
            let idx = self.node(&n.text, scope);
            inner.ports.insert(p.clone(), idx);
        }
        for (k, v) in &def.params {
            let x = expr_value(v, &def.loc, scope)?;
            inner.params.insert(k.clone(), x);
        }
        let skip = usize::from(t.get(end).is_some_and(|x| x.is("params:")));
        for (k, v, l) in key_values(&t[end + skip..])? {
            if !def.params.iter().any(|(p, _)| *p == k) {
                self.ckt.warnings.push(format!("line {}: `{k}` is not a parameter of `{}`", l.line, def.name));
            }
            let x = expr_value(&v, &l, scope)?;
            inner.params.insert(k, x);
        }
        for s in &def.subckts {
            inner.subckts.insert(s.name.clone(), s);
        }
        self.cards(&def.body, &mut inner, false)
    }

    fn source(&mut self, toks: &[Tok], scope: &Scope, loc: &Loc) -> Result<Source> {
        let mut src = Source::default();
        let t: Vec<&Tok> = toks.iter().filter(|x| !x.is("(") && !x.is(")")).collect();
        let mut k = 0;
        let is_kw = |x: &Tok| matches!(x.text.as_str(), "dc" | "ac" | "pulse" | "sin" | "exp" | "pwl");
        while k < t.len() {
            let x = t[k];
            match x.text.as_str() {
                "dc" => {
                    let v = t.get(k + 1).ok_or_else(|| perr("`dc` needs a value", &x.loc))?;
                    src.dc = Some(num(v, scope)?);
                    k += 2;
                }
                "ac" => {
                    k += 1;
                    src.ac_mag = 1.0;
                    if let Some(v) = t.get(k).filter(|v| is_number_like(v, scope)) {
                        src.ac_mag = num(v, scope)?;
                        k += 1;
                        if let Some(p) = t.get(k).filter(|v| is_number_like(v, scope)) {
                            src.ac_phase = num(p, scope)?;
                            k += 1;
                        }
                    }
                }
                "pulse" | "sin" | "exp" | "pwl" => {
                    let kind = x.text.clone();
                    k += 1;
                    let mut a = Vec::new();
                    while k < t.len() && !is_kw(t[k]) {
                        a.push(num(t[k], scope)?);
                        k += 1;
                    }
                    let g = |i: usize| a.get(i).copied().unwrap_or(0.0);
                    src.wave = Some(match kind.as_str() {
                        "pulse" => {
                            if a.len() < 2 {
                                return Err(perr("`pulse` needs at least v1 v2", &x.loc));
                            }
                            Waveform::Pulse { v1: g(0), v2: g(1), td: g(2), tr: g(3), tf: g(4), pw: g(5), per: g(6) }
                        }
                        "sin" => {
                            if a.len() < 2 {
                                return Err(perr("`sin` needs at least vo va", &x.loc));
                            }
                            Waveform::Sin { vo: g(0), va: g(1), freq: g(2), td: g(3), theta: g(4), phase: g(5) }
                        }
                        "exp" => {
                            if a.len() < 2 {
                                return Err(perr("`exp` needs at least v1 v2", &x.loc));
                            }
                            Waveform::Exp { v1: g(0), v2: g(1), td1: g(2), tau1: g(3), td2: g(4), tau2: g(5) }
                        }
                        _ => {
                            if a.len() < 2 || a.len() % 2 != 0 {
                                return Err(perr("`pwl` needs time-value pairs", &x.loc));
                            }
                            let points: Vec<(f64, f64)> = a.chunks(2).map(|p| (p[0], p[1])).collect();
                            if points.windows(2).any(|w| w[1].0 < w[0].0) {
                                return Err(eerr("`pwl` times must not decrease", &x.loc));
                            }
                            Waveform::Pwl { points }
                        }
                    });
                }
                _ if is_number_like(x, scope) && src.dc.is_none() && k == 0 => {
                    src.dc = Some(num(x, scope)?);
                    k += 1;
                }
                _ => return Err(perr(format!("unexpected `{}` in source", x.text), &x.loc)),
            }
        }
        let _ = loc;
        Ok(src)
    }

    fn directive(&mut self, c: &Card, scope: &Scope) -> Result<()> {
        let loc = c.loc().clone();
        let t: Vec<&Tok> = c.toks.iter().collect();
        let need = |n: usize, what: &str| -> Result<()> {
            if t.len() < n { Err(perr(format!("`{}` needs {what}", c.name()), &loc)) } else { Ok(()) }
        };
        match c.name() {
            ".op" => self.ckt.analyses.push(Analysis::Op),
            ".dc" => {
                need(5, "source start stop step")?;
                let step = num(t[4], scope)?;
                if step == 0.0 {
                    return Err(eerr("`.dc` step must not be zero", &t[4].loc));
                }
                if t.len() > 5 {
                    self.ckt.warnings.push(format!("line {}: nested `.dc` sweep ignored", loc.line));
                }
                self.ckt.analyses.push(Analysis::Dc {
                    source: t[1].text.clone(),
                    start: num(t[2], scope)?,
                    stop: num(t[3], scope)?,
                    step,
                });
            }
            ".ac" => {
                need(5, "dec|oct|lin points fstart fstop")?;
                let (sweep, points, fstart, fstop) = self.freq_sweep(&t[1..5], scope)?;
                self.ckt.analyses.push(Analysis::Ac { sweep, points, fstart, fstop });
            }
            ".tran" => {
                need(3, "tstep tstop")?;
                let mut vals = Vec::new();
                let mut uic = false;
                for x in &t[1..] {
                    if x.is("uic") {
                        uic = true;
                    } else {
                        vals.push(num(x, scope)?);
                    }
                }
                if vals.len() < 2 || vals[0] <= 0.0 || vals[1] <= 0.0 {
                    return Err(eerr("`.tran` needs positive tstep and tstop", &loc));
                }
                let tstart = vals.get(2).copied().unwrap_or(0.0);
                if tstart >= vals[1] {
                    return Err(eerr("`.tran` tstart must be below tstop", &loc));
                }
                self.ckt.analyses.push(Analysis::Tran {
                    tstep: vals[0],
                    tstop: vals[1],
                    tstart,
                    tmax: vals.get(3).copied(),
                    uic,
                });
            }
            ".noise" => {
                // .noise v(out[,ref]) src dec n f1 f2
                let mut k = 1;
                let sig = parse_signal(&t, &mut k, &loc)?;
                if sig.func != "v" {
                    return Err(perr("`.noise` output must be v(node) or v(node,ref)", &loc));
                }
                if t.len() < k + 5 {
                    return Err(perr("`.noise` needs v(out) source dec|oct|lin points fstart fstop", &loc));
                }
                let source = t[k].text.clone();
                let (sweep, points, fstart, fstop) = self.freq_sweep(&t[k + 1..k + 5], scope)?;
                self.ckt.analyses.push(Analysis::Noise {
                    out_p: sig.p,
                    out_n: sig.n,
                    source,
                    sweep,
                    points,
                    fstart,
                    fstop,
                });
            }
            ".ic" => {
                let mut k = 1;
                while k < t.len() {
                    let sig = parse_signal(&t, &mut k, &loc)?;
                    if sig.func != "v" || sig.n.is_some() {
                        return Err(perr("`.ic` entries are v(node)=value", &loc));
                    }
                    if !t.get(k).is_some_and(|x| x.is("=")) || k + 1 >= t.len() {
                        return Err(perr("`.ic` entries are v(node)=value", &loc));
                    }
                    let v = num(t[k + 1], scope)?;
                    k += 2;
                    let n = self.node(&sig.p, scope);
                    if n != 0 {
                        self.ckt.ics.push((n, v));
                    }
                }
            }
            ".meas" | ".measure" => {
                let m = parse_measure(&t, scope, &loc)?;
                self.ckt.measures.push(m);
            }
            _ => unreachable!("directive filtered by caller"),
        }
        Ok(())
    }

    fn freq_sweep(&self, t: &[&Tok], scope: &Scope) -> Result<(SweepKind, usize, f64, f64)> {
        let sweep = match t[0].text.as_str() {
            "dec" => SweepKind::Dec,
            "oct" => SweepKind::Oct,
            "lin" => SweepKind::Lin,
            other => return Err(perr(format!("sweep type `{other}` (dec, oct or lin)"), &t[0].loc)),
        };
        let n = num(t[1], scope)?;
        let f1 = num(t[2], scope)?;
        let f2 = num(t[3], scope)?;
        if n < 1.0 || f1 <= 0.0 || f2 < f1 {
            return Err(eerr("frequency sweep needs points >= 1 and 0 < fstart <= fstop", &t[0].loc));
        }
        Ok((sweep, n as usize, f1, f2))
    }

    fn resolve(&mut self) -> Result<()> {
        let pending = std::mem::take(&mut self.pending);
        let find = |ckt: &Circuit, name: &str, prefix: &str| -> Option<usize> {
            ckt.find_element(&format!("{prefix}{name}")).or_else(|| ckt.find_element(name))
        };
        for p in pending {
            match p {
                Pending::Ctrl(idx, name, prefix, loc) => {
                    let Some(ci) = find(&self.ckt, &name, &prefix) else {
                        return Err(eerr(format!("controlling source `{name}` not found"), &loc));
                    };
                    let Some(br) = (match &self.ckt.elements[ci] {
                        Element::V { branch, .. } => Some(*branch),
                        _ => None,
                    }) else {
                        return Err(eerr(format!("controlling element `{name}` must be a voltage source"), &loc));
                    };
                    match &mut self.ckt.elements[idx] {
                        Element::F { ctrl, .. } | Element::H { ctrl, .. } => *ctrl = br,
                        _ => unreachable!(),
                    }
                }
                Pending::Coupling(idx, [n1, n2], prefix, loc) => {
                    let mut ids = [0usize; 2];
                    for (slot, n) in ids.iter_mut().zip([&n1, &n2]) {
                        match find(&self.ckt, n, &prefix) {
                            Some(i) if matches!(self.ckt.elements[i], Element::L { .. }) => *slot = i,
                            _ => return Err(eerr(format!("coupled inductor `{n}` not found"), &loc)),
                        }
                    }
                    if ids[0] == ids[1] {
                        return Err(eerr("an inductor cannot be coupled to itself", &loc));
                    }
                    if let Element::K { l1, l2, .. } = &mut self.ckt.elements[idx] {
                        *l1 = ids[0];
                        *l2 = ids[1];
                    }
                }
            }
        }
        Ok(())
    }
}

/// Parses `func ( a [b] )` at `t[*k]`.
fn parse_signal(t: &[&Tok], k: &mut usize, loc: &Loc) -> Result<SignalRef> {
    let f = t.get(*k).ok_or_else(|| perr("missing signal", loc))?;
    let func = f.text.clone();
    if matches!(func.as_str(), "onoise" | "inoise") {
        *k += 1;
        return Ok(SignalRef { func, p: String::new(), n: None });
    }
    if !matches!(func.as_str(), "v" | "vdb" | "vm" | "vp" | "vr" | "vi" | "i") {
        return Err(perr(format!("unknown signal `{func}` (v, vdb, vm, vp, vr, vi, i)"), &f.loc));
    }
    if !t.get(*k + 1).is_some_and(|x| x.is("(")) {
        return Err(perr(format!("`{func}` needs `(node)`"), &f.loc));
    }
    let p = t.get(*k + 2).ok_or_else(|| perr("missing node", &f.loc))?;
    let (n, close) = match t.get(*k + 3) {
        Some(x) if x.is(")") => (None, *k + 3),
        Some(x) => (Some(x.text.clone()), *k + 4),
        None => return Err(perr("missing `)`", &f.loc)),
    };
    if !t.get(close).is_some_and(|x| x.is(")")) {
        return Err(perr("missing `)` after signal", &f.loc));
    }
    *k = close + 1;
    Ok(SignalRef { func, p: p.text.clone(), n })
}

fn parse_measure(t: &[&Tok], scope: &Scope, loc: &Loc) -> Result<Measure> {
    if t.len() < 4 {
        return Err(perr("`.meas` needs analysis, name and a measurement", loc));
    }
    let analysis = t[1].text.clone();
    if !matches!(analysis.as_str(), "tran" | "ac" | "dc" | "noise") {
        return Err(perr(format!("`.meas` analysis `{analysis}` (tran, ac, dc or noise)"), &t[1].loc));
    }
    let name = t[2].text.clone();
    let mut k = 3;
    let kw = t[k].text.clone();
    let kw_loc = t[k].loc.clone();
    k += 1;
    // `key=value` options after the main part.
    let opts = |k: usize| -> Result<HashMap<String, (f64, Loc)>> {
        let mut m = HashMap::new();
        let mut i = k;
        while i < t.len() {
            if t.get(i + 1).is_some_and(|x| x.is("=")) && i + 2 < t.len() {
                let v = if t[i + 2].is("last") { -1.0 } else { num(t[i + 2], scope)? };
                m.insert(t[i].text.clone(), (v, t[i].loc.clone()));
                i += 3;
            } else {
                break;
            }
        }
        Ok(m)
    };
    let crossing = |k: &mut usize, sig: SignalRef| -> Result<Crossing> {
        let mut value = None;
        let mut edge = EdgeKind::Cross;
        let mut count = 1usize;
        if t.get(*k).is_some_and(|x| x.is("=")) {
            let v = t.get(*k + 1).ok_or_else(|| perr("missing value after `=`", loc))?;
            value = Some(num(v, scope)?);
            *k += 2;
        }
        while *k + 2 < t.len() + 1 && t.get(*k + 1).is_some_and(|x| x.is("=")) {
            let key = t[*k].text.as_str();
            if matches!(key, "trig" | "targ") {
                break;
            }
            let v = t.get(*k + 2).ok_or_else(|| perr("missing value", loc))?;
            match key {
                "val" => value = Some(num(v, scope)?),
                "rise" | "fall" | "cross" => {
                    edge = match key {
                        "rise" => EdgeKind::Rise,
                        "fall" => EdgeKind::Fall,
                        _ => EdgeKind::Cross,
                    };
                    count = if v.is("last") { 0 } else { num(v, scope)?.max(1.0) as usize };
                }
                "td" | "from" | "to" => {}
                _ => break,
            }
            *k += 3;
        }
        let value = value.ok_or_else(|| perr("crossing needs a value (`val=` or `signal=value`)", loc))?;
        Ok(Crossing { signal: sig, value, edge, count })
    };
    let kind = match kw.as_str() {
        "max" | "min" | "pp" | "avg" | "rms" | "integ" | "integral" => {
            let sig = parse_signal(t, &mut k, loc)?;
            let o = opts(k)?;
            MeasureKind::Stat {
                func: if kw == "integral" { "integ".into() } else { kw.clone() },
                signal: sig,
                from: o.get("from").map(|x| x.0),
                to: o.get("to").map(|x| x.0),
            }
        }
        "find" => {
            let sig = parse_signal(t, &mut k, loc)?;
            match t.get(k).map(|x| x.text.as_str()) {
                Some("at") => {
                    if !t.get(k + 1).is_some_and(|x| x.is("=")) || k + 2 >= t.len() {
                        return Err(perr("`at` needs `=value`", loc));
                    }
                    MeasureKind::FindAt { signal: sig, at: num(t[k + 2], scope)? }
                }
                Some("when") => {
                    k += 1;
                    let ws = parse_signal(t, &mut k, loc)?;
                    MeasureKind::FindWhen { signal: sig, when: crossing(&mut k, ws)? }
                }
                _ => return Err(perr("`find` needs `at=` or `when`", &kw_loc)),
            }
        }
        "when" => {
            let ws = parse_signal(t, &mut k, loc)?;
            MeasureKind::When { when: crossing(&mut k, ws)? }
        }
        "trig" => {
            let s1 = parse_signal(t, &mut k, loc)?;
            let trig = crossing(&mut k, s1)?;
            if !t.get(k).is_some_and(|x| x.is("targ")) {
                return Err(perr("`trig` needs a `targ` part", loc));
            }
            k += 1;
            let s2 = parse_signal(t, &mut k, loc)?;
            let targ = crossing(&mut k, s2)?;
            MeasureKind::TrigTarg { trig, targ }
        }
        other => {
            return Err(perr(
                format!("measurement `{other}` (max, min, pp, avg, rms, integ, find, when, trig)"),
                &kw_loc,
            ));
        }
    };
    Ok(Measure { name, analysis, kind, loc: loc.clone() })
}
