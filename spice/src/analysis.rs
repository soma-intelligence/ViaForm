//! Operating point (Newton, then gmin stepping, then source stepping), DC sweep, AC small
//! signal and noise. The transient analysis is in `tran`.

use std::collections::BTreeMap;

use crate::circuit::{Analysis, Circuit, Element, frequencies};
use crate::engine::{Engine, LoadCtx, NrFail, Stamper, ni};
use crate::error::{ErrorKind, Result, SpiceError};
use crate::models::{bjt, diode, mosfet};
use crate::output::{Dataset, DeviceOp, OpReport, SimResult, Trace};
use crate::sparse::{C64, Lu, Scalar};

pub struct OpOutcome {
    pub x: Vec<f64>,
    pub method: &'static str,
    pub iterations: usize,
}

/// Operating point. `time0`: sources at their transient value at t = 0. `clamp`: nodes held
/// by `.ic`. A singular matrix is retried once with 1e-12 S from every node to ground.
pub fn operating_point(eng: &mut Engine, time0: bool, clamp: &[(usize, f64)]) -> Result<OpOutcome> {
    let base = LoadCtx { time: time0.then_some(0.0), clamp, ..LoadCtx::default() };
    match try_op(eng, &base) {
        Ok(o) => Ok(o),
        Err(NrFail::Singular(k)) if eng.gshunt == 0.0 => {
            let who = eng.unknown_name(k);
            eng.gshunt = 1e-12;
            match try_op(eng, &base) {
                Ok(o) => Ok(o),
                Err(f) => Err(op_error(eng, f, Some(who))),
            }
        }
        Err(f) => Err(op_error(eng, f, None)),
    }
}

fn op_error(eng: &Engine, f: NrFail, floating: Option<String>) -> SpiceError {
    match f {
        NrFail::Singular(k) => SpiceError::new(
            ErrorKind::Singular,
            format!(
                "singular matrix at {}: a loop of voltage sources or inductors, or a node with no DC path to ground",
                floating.unwrap_or_else(|| eng.unknown_name(k))
            ),
        ),
        NrFail::NoConv { worst } => SpiceError::new(
            ErrorKind::Convergence,
            format!(
                "operating point did not converge (Newton, gmin stepping and source stepping all failed); largest change at {}",
                eng.unknown_name(worst)
            ),
        ),
    }
}

fn try_op(eng: &mut Engine, base: &LoadCtx) -> std::result::Result<OpOutcome, NrFail> {
    let n = eng.n;
    let itl = eng.ckt.options.itl1;
    let mut total = 0;
    let mut last = NrFail::NoConv { worst: 0 };
    if !eng.ckt.options.no_plain_newton {
        eng.reset_devices();
        let mut x = vec![0.0; n];
        match eng.newton(&mut x, &LoadCtx { init_jct: true, ..*base }, itl) {
            Ok(it) => return Ok(OpOutcome { x, method: "newton", iterations: it }),
            Err(NrFail::Singular(k)) => return Err(NrFail::Singular(k)),
            Err(e) => {
                total += itl;
                last = e;
            }
        }
    }
    // Gmin stepping: a conductance from every node to ground, reduced step by step.
    eng.reset_devices();
    let mut x = vec![0.0; n];
    let mut g = 1e-2;
    let mut g_ok: Option<f64> = None;
    let mut factor = 10.0f64;
    let gmin_steps = if eng.ckt.options.no_gmin_stepping { 0 } else { 300 };
    for _ in 0..gmin_steps {
        let mut xt = x.clone();
        let ctx = LoadCtx { gdiag: g, init_jct: g_ok.is_none(), ..*base };
        match eng.newton(&mut xt, &ctx, itl) {
            Ok(it) => {
                total += it;
                x = xt;
                if g == 0.0 {
                    return Ok(OpOutcome { x, method: "gmin_stepping", iterations: total });
                }
                g_ok = Some(g);
                factor = (factor * 2.0).min(10.0);
                g /= factor;
                if g < 1e-13 {
                    g = 0.0;
                }
            }
            Err(NrFail::Singular(k)) => return Err(NrFail::Singular(k)),
            Err(e) => {
                total += itl;
                last = e;
                match g_ok {
                    None if g < 1.0 => g *= 10.0,
                    None => break,
                    Some(gp) => {
                        factor = factor.sqrt();
                        if factor < 1.0005 {
                            break;
                        }
                        g = gp / factor;
                    }
                }
            }
        }
    }
    // Source stepping: every independent source ramps from 0 to its value.
    eng.reset_devices();
    let mut x = vec![0.0; n];
    let mut lam_ok = 0.0;
    let mut step = 0.1f64;
    let mut first = true;
    let mut lam = 0.0;
    for _ in 0..1000 {
        let mut xt = x.clone();
        // All sources off: zero is the solution, no junction initialisation needed.
        let ctx = LoadCtx { scale: lam, ..*base };
        match eng.newton(&mut xt, &ctx, itl) {
            Ok(it) => {
                total += it;
                x = xt;
                first = false;
                lam_ok = lam;
                if lam >= 1.0 {
                    return Ok(OpOutcome { x, method: "source_stepping", iterations: total });
                }
                step = (step * 1.5).min(0.5);
                lam = (lam_ok + step).min(1.0);
            }
            Err(NrFail::Singular(k)) => return Err(NrFail::Singular(k)),
            Err(e) => {
                total += itl;
                last = e;
                if first {
                    break;
                }
                step /= 4.0;
                if step < 1e-7 {
                    break;
                }
                lam = lam_ok + step;
            }
        }
    }
    Err(last)
}

/// Names of the reported unknowns: `v(node)` for external nodes, `i(element)` for branches.
pub fn unknown_traces(ckt: &Circuit) -> Vec<(String, usize)> {
    let nn = ckt.node_count();
    let mut out = Vec::new();
    for (i, name) in ckt.nodes.iter().enumerate().skip(1) {
        if !ckt.internal[i] {
            out.push((format!("v({name})"), i - 1));
        }
    }
    for e in &ckt.elements {
        if let Some(b) = e.branch() {
            out.push((format!("i({})", e.name()), nn + b));
        }
    }
    out
}

/// Real traces from a list of solutions.
pub fn real_traces(ckt: &Circuit, sols: &[Vec<f64>]) -> Vec<Trace> {
    unknown_traces(ckt)
        .into_iter()
        .map(|(name, i)| Trace { name, values: sols.iter().map(|x| x[i]).collect(), imag: None })
        .collect()
}

fn op_report(eng: &mut Engine, o: &OpOutcome) -> OpReport {
    let ckt = eng.ckt;
    let mut nodes = BTreeMap::new();
    let mut currents = BTreeMap::new();
    for (name, i) in unknown_traces(ckt) {
        if name.starts_with("v(") {
            nodes.insert(name, o.x[i]);
        } else {
            currents.insert(name, o.x[i]);
        }
    }
    OpReport {
        method: o.method.to_string(),
        iterations: o.iterations,
        nodes,
        currents,
        devices: device_report(ckt, &o.x),
    }
}

/// Bias of every semiconductor device at `x` (actual polarity).
pub fn device_report(ckt: &Circuit, x: &[f64]) -> Vec<DeviceOp> {
    let v = |n: usize| if n == 0 { 0.0 } else { x[n - 1] };
    let vt = ckt.options.vt();
    let gmin = ckt.options.gmin;
    let mut out = Vec::new();
    for e in &ckt.elements {
        let mut vals = BTreeMap::new();
        let mut region = None;
        match e {
            Element::D { ai, k, model, area, .. } => {
                let vd = v(*ai) - v(*k);
                let op = diode::eval(&ckt.diode_models[*model], *area, vd, vt, gmin);
                vals.insert("vd".into(), vd);
                vals.insert("id".into(), op.id);
                vals.insert("gd".into(), op.gd);
            }
            Element::Q { ci, bi, ei, model, area, .. } => {
                let m = &ckt.bjt_models[*model];
                let p = m.polarity;
                let vbe = p * (v(*bi) - v(*ei));
                let vbc = p * (v(*bi) - v(*ci));
                let op = bjt::eval(m, *area, vbe, vbc, vt, gmin);
                vals.insert("vbe".into(), p * vbe);
                vals.insert("vce".into(), p * (vbe - vbc));
                vals.insert("ic".into(), p * op.ic);
                vals.insert("ib".into(), p * op.ib);
                vals.insert("gm".into(), op.gm);
                region = Some(
                    match (vbe > 0.4, vbc > 0.4) {
                        (true, false) => "forward_active",
                        (true, true) => "saturation",
                        (false, true) => "reverse_active",
                        (false, false) => "cutoff",
                    }
                    .to_string(),
                );
            }
            Element::M { g, b, di, si, model, w, l, .. } => {
                let m = &ckt.mos_models[*model];
                let p = m.polarity;
                let vgs = p * (v(*g) - v(*si));
                let vds = p * (v(*di) - v(*si));
                let vbs = p * (v(*b) - v(*si));
                let ch = if vds >= 0.0 {
                    mosfet::channel(m, *w, *l, vgs, vds, vbs)
                } else {
                    mosfet::channel(m, *w, *l, vgs - vds, -vds, vbs - vds)
                };
                let id = if vds >= 0.0 { ch.ids } else { -ch.ids };
                vals.insert("vgs".into(), p * vgs);
                vals.insert("vds".into(), p * vds);
                vals.insert("id".into(), p * id);
                vals.insert("gm".into(), ch.gm);
                vals.insert("gds".into(), ch.gds);
                vals.insert("vth".into(), p * ch.vth);
                region = Some(["cutoff", "linear", "saturation"][ch.region as usize].to_string());
            }
            _ => continue,
        }
        out.push(DeviceOp { name: e.name().to_string(), kind: e.kind().to_string(), values: vals, region });
    }
    out
}

fn dc_sweep(eng: &mut Engine, source: &str, start: f64, stop: f64, step: f64) -> Result<Dataset> {
    let ckt = eng.ckt;
    let Some(ei) = ckt.find_element(source) else {
        return Err(SpiceError::new(ErrorKind::Analysis, format!("`.dc`: no source `{source}`")));
    };
    if !matches!(ckt.elements[ei], Element::V { .. } | Element::I { .. }) {
        return Err(SpiceError::new(ErrorKind::Analysis, format!("`.dc`: `{source}` is not an independent source")));
    }
    let n = ((stop - start) / step + 1e-9).floor();
    if !(0.0..=1e7).contains(&n) {
        return Err(SpiceError::new(ErrorKind::Analysis, "`.dc`: step goes away from stop, or too many points"));
    }
    let mut xs = Vec::new();
    let mut sols = Vec::new();
    let mut x: Option<Vec<f64>> = None;
    for i in 0..=(n as usize) {
        let val = start + step * i as f64;
        eng.src_override = Some((ei, val));
        let mut done = false;
        if let Some(prev) = &x {
            let mut xt = prev.clone();
            if eng.newton(&mut xt, &LoadCtx::default(), ckt.options.itl1).is_ok() {
                x = Some(xt);
                done = true;
            }
        }
        if !done {
            let o = operating_point(eng, false, &[]).map_err(|e| SpiceError {
                message: format!("`.dc` at {source} = {val}: {}", e.message),
                ..e
            })?;
            x = Some(o.x);
        }
        xs.push(val);
        sols.push(x.clone().unwrap_or_default());
    }
    eng.src_override = None;
    Ok(Dataset {
        analysis: "dc".into(),
        sweep: source.to_string(),
        x: xs,
        traces: real_traces(ckt, &sols),
        scalars: BTreeMap::new(),
    })
}

fn ac(eng: &mut Engine, x: &[f64], freqs: &[f64]) -> Result<Dataset> {
    let ckt = eng.ckt;
    let mut sols: Vec<Vec<C64>> = Vec::new();
    for &f in freqs {
        let st = eng.load_ac(x, 2.0 * std::f64::consts::PI * f, false);
        let lu = Lu::factor(&st.mat).map_err(|k| singular(eng, k, f))?;
        sols.push(lu.solve(&st.rhs));
    }
    let traces = unknown_traces(ckt)
        .into_iter()
        .map(|(name, i)| Trace {
            name,
            values: sols.iter().map(|s| s[i].re).collect(),
            imag: Some(sols.iter().map(|s| s[i].im).collect()),
        })
        .collect();
    Ok(Dataset { analysis: "ac".into(), sweep: "frequency".into(), x: freqs.to_vec(), traces, scalars: BTreeMap::new() })
}

fn singular(eng: &Engine, k: usize, f: f64) -> SpiceError {
    SpiceError::new(ErrorKind::Singular, format!("singular AC matrix at {} (f = {f} Hz)", eng.unknown_name(k)))
}

#[allow(clippy::too_many_arguments)]
fn noise(
    eng: &mut Engine,
    x: &[f64],
    out_p: &str,
    out_n: Option<&str>,
    source: &str,
    freqs: &[f64],
) -> Result<Dataset> {
    let ckt = eng.ckt;
    let bad = |m: String| SpiceError::new(ErrorKind::Analysis, m);
    let op = ckt.find_node(out_p).ok_or_else(|| bad(format!("`.noise`: no node `{out_p}`")))?;
    let on = match out_n {
        Some(n) => ckt.find_node(n).ok_or_else(|| bad(format!("`.noise`: no node `{n}`")))?,
        None => 0,
    };
    let si = ckt.find_element(source).ok_or_else(|| bad(format!("`.noise`: no source `{source}`")))?;
    let sources = eng.noise_sources(x);
    let mut onoise = Vec::new();
    let mut inoise = Vec::new();
    for &f in freqs {
        let st: Stamper<C64> = eng.load_ac(x, 2.0 * std::f64::consts::PI * f, true);
        // Gain from the input source.
        let mut rhs = vec![C64::default(); eng.n];
        match &ckt.elements[si] {
            Element::V { branch, .. } => rhs[eng.nn + branch] = C64::real(1.0),
            Element::I { a, b, .. } => {
                if let Some(i) = ni(*a) {
                    rhs[i] -= C64::real(1.0);
                }
                if let Some(i) = ni(*b) {
                    rhs[i] += C64::real(1.0);
                }
            }
            _ => return Err(bad(format!("`.noise`: `{source}` is not an independent source"))),
        }
        let lu = Lu::factor(&st.mat).map_err(|k| singular(eng, k, f))?;
        let xin = lu.solve(&rhs);
        let pick = |s: &[C64], node: usize| ni(node).map_or(C64::default(), |i| s[i]);
        let gain = pick(&xin, op) - pick(&xin, on);
        // Adjoint: transfer from every current injection to the output.
        let lut = Lu::factor(&st.mat.transpose()).map_err(|k| singular(eng, k, f))?;
        let mut e = vec![C64::default(); eng.n];
        if let Some(i) = ni(op) {
            e[i] = C64::real(1.0);
        }
        if let Some(i) = ni(on) {
            e[i] = C64::real(-1.0);
        }
        let z = lut.solve(&e);
        let mut total = 0.0;
        for (p, n, s, _) in &sources {
            total += s * (pick(&z, *p) - pick(&z, *n)).norm_sqr();
        }
        onoise.push(total.sqrt());
        let g2 = gain.norm_sqr();
        inoise.push(if g2 > 0.0 { (total / g2).sqrt() } else { f64::INFINITY });
    }
    // Integrated noise (trapezoid over frequency of the power densities).
    let integ = |d: &[f64]| -> f64 {
        let mut s = 0.0;
        for i in 1..freqs.len() {
            s += 0.5 * (d[i] * d[i] + d[i - 1] * d[i - 1]) * (freqs[i] - freqs[i - 1]);
        }
        s.sqrt()
    };
    let mut scalars = BTreeMap::new();
    scalars.insert("onoise_total".into(), integ(&onoise));
    if inoise.iter().all(|v| v.is_finite()) {
        scalars.insert("inoise_total".into(), integ(&inoise));
    }
    Ok(Dataset {
        analysis: "noise".into(),
        sweep: "frequency".into(),
        x: freqs.to_vec(),
        traces: vec![
            Trace { name: "onoise".into(), values: onoise, imag: None },
            Trace { name: "inoise".into(), values: inoise, imag: None },
        ],
        scalars,
    })
}

/// Runs every analysis of the circuit, then the measures.
pub fn run(ckt: &Circuit) -> Result<SimResult> {
    let mut eng = Engine::new(ckt);
    let mut res = SimResult {
        title: ckt.title.clone(),
        op: None,
        datasets: Vec::new(),
        measures: Vec::new(),
        warnings: ckt.warnings.clone(),
    };
    let mut op_cache: Option<Vec<f64>> = None;
    for a in &ckt.analyses {
        let needs_op = matches!(a, Analysis::Op | Analysis::Ac { .. } | Analysis::Noise { .. });
        if needs_op && op_cache.is_none() {
            let o = operating_point(&mut eng, false, &[])?;
            res.op = Some(op_report(&mut eng, &o));
            op_cache = Some(o.x);
        }
        match a {
            Analysis::Op => {}
            Analysis::Dc { source, start, stop, step } => {
                res.datasets.push(dc_sweep(&mut eng, source, *start, *stop, *step)?);
            }
            Analysis::Ac { sweep, points, fstart, fstop } => {
                let f = frequencies(*sweep, *points, *fstart, *fstop);
                let x = op_cache.clone().unwrap_or_default();
                res.datasets.push(ac(&mut eng, &x, &f)?);
            }
            Analysis::Noise { out_p, out_n, source, sweep, points, fstart, fstop } => {
                let f = frequencies(*sweep, *points, *fstart, *fstop);
                let x = op_cache.clone().unwrap_or_default();
                res.datasets.push(noise(&mut eng, &x, out_p, out_n.as_deref(), source, &f)?);
            }
            Analysis::Tran { tstep, tstop, tstart, tmax, uic } => {
                res.datasets.push(crate::tran::transient(&mut eng, *tstep, *tstop, *tstart, *tmax, *uic)?);
            }
        }
    }
    if eng.gshunt > 0.0 {
        res.warnings.push("singular matrix: 1e-12 S added from every node to ground (floating node?)".into());
    }
    res.measures = crate::meas::evaluate(ckt, &res.datasets);
    Ok(res)
}
