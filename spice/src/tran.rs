//! Transient analysis: trapezoidal rule or Gear order 2 (variable-step BDF2), backward
//! Euler on the first step and after each source breakpoint. The step follows the local
//! truncation error of every charge and flux, estimated by divided differences (Nagel 1975),
//! and lands exactly on the corners of PULSE, PWL, SIN and EXP sources.

use std::collections::{BTreeMap, VecDeque};

use crate::analysis::{operating_point, real_traces};
use crate::circuit::{Element, Method, TranSpan};
use crate::engine::{Engine, Integ, LoadCtx, NrFail};
use crate::error::{ErrorKind, Result, SpiceError};
use crate::output::Dataset;

/// Accepted time points kept for integration and error estimation.
const HISTORY: usize = 4;

pub fn transient(
    eng: &mut Engine,
    tstep: f64,
    tstop: f64,
    tstart: f64,
    tmax: Option<f64>,
    uic: bool,
) -> Result<Dataset> {
    let ckt = eng.ckt;
    let o = ckt.options.clone();
    let span = TranSpan { tstep, tstop };
    eng.span = span;
    eng.reset_devices();
    let tmax = tmax.unwrap_or_else(|| tstep.min((tstop - tstart) / 50.0)).min(tstop / 2.0);
    let hmin = (tstop * 1e-12).max(1e-21);

    // Initial point.
    let mut x;
    if uic {
        x = vec![0.0; eng.n];
        for &(node, v) in &ckt.ics {
            x[node - 1] = v;
        }
        for e in &ckt.elements {
            if let Element::L { ic: Some(i), branch, .. } = e {
                x[eng.nn + branch] = *i;
            }
        }
        eng.load(&x.clone(), &LoadCtx { time: Some(0.0), ..LoadCtx::default() });
        for e in &ckt.elements {
            match e {
                Element::C { c, ic: Some(v), slot, .. } => eng.q[*slot] = c * v,
                Element::L { l, ic: Some(i), slot, .. } => eng.q[*slot] = l * i,
                _ => {}
            }
        }
    } else {
        let op = operating_point(eng, true, &ckt.ics)?;
        x = op.x;
        eng.load(&x.clone(), &LoadCtx { time: Some(0.0), ..LoadCtx::default() });
    }
    eng.accept();

    let flux: Vec<bool> = {
        let mut f = vec![false; ckt.slots];
        for e in &ckt.elements {
            if let Element::L { slot, .. } = e {
                f[*slot] = true;
            }
        }
        f
    };

    let mut times: VecDeque<f64> = VecDeque::from([0.0]);
    let mut qs: VecDeque<Vec<f64>> = VecDeque::from([eng.q.clone()]);
    let mut qdot = vec![0.0; ckt.slots];

    let mut out_t = Vec::new();
    let mut out_x = Vec::new();
    if tstart <= 0.0 {
        out_t.push(0.0);
        out_x.push(x.clone());
    }

    // Breakpoints.
    let mut bps: Vec<f64> = vec![tstop];
    for e in &ckt.elements {
        if let Element::V { src, .. } | Element::I { src, .. } = e
            && let Some(w) = &src.wave
        {
            bps.extend(w.breakpoints(span));
        }
    }
    bps.sort_by(f64::total_cmp);
    bps.dedup_by(|a, b| (*a - *b).abs() <= hmin * 10.0);
    let mut bp = 0usize;

    let mut t = 0.0;
    let mut h = (tstep.min(tstop / 100.0) / 10.0).min(tmax);
    let mut first_order = true;
    let mut accepted = 0usize;
    let mut rejected = 0usize;
    let mut nr_fail = 0usize;
    let mut integ = Integ { a0: 0.0, hist: vec![0.0; ckt.slots] };

    while t < tstop * (1.0 - 1e-12) {
        if accepted + rejected > 5_000_000 {
            return Err(SpiceError::new(ErrorKind::Analysis, format!("transient: too many steps at t = {t:e} s")));
        }
        while bp < bps.len() && bps[bp] <= t + hmin {
            bp += 1;
        }
        let next_bp = bps.get(bp).copied().unwrap_or(tstop);
        let mut hit = false;
        if t + h >= next_bp - hmin || next_bp - (t + h) < 0.25 * h {
            h = next_bp - t;
            hit = true;
        }
        let order = if first_order || times.len() < 2 { 1 } else { 2 };
        // Integration coefficients.
        match (order, o.method) {
            (1, _) => {
                integ.a0 = 1.0 / h;
                for (hs, q0) in integ.hist.iter_mut().zip(&qs[0]) {
                    *hs = -q0 / h;
                }
            }
            (_, Method::Trap) => {
                integ.a0 = 2.0 / h;
                for ((hs, q0), qd) in integ.hist.iter_mut().zip(&qs[0]).zip(&qdot) {
                    *hs = -2.0 / h * q0 - qd;
                }
            }
            (_, Method::Gear) => {
                let h0 = times[0] - times[1];
                integ.a0 = (2.0 * h + h0) / (h * (h + h0));
                let a1 = -(h + h0) / (h * h0);
                let a2 = h / (h0 * (h + h0));
                for ((hs, q0), q1) in integ.hist.iter_mut().zip(&qs[0]).zip(&qs[1]) {
                    *hs = a1 * q0 + a2 * q1;
                }
            }
        }
        let mut xt = x.clone();
        let ctx = LoadCtx { time: Some(t + h), integ: Some(&integ), ..LoadCtx::default() };
        match eng.newton(&mut xt, &ctx, o.itl4) {
            Ok(_) => {}
            Err(NrFail::Singular(k)) => {
                return Err(SpiceError::new(
                    ErrorKind::Singular,
                    format!("transient: singular matrix at {} (t = {:e} s)", eng.unknown_name(k), t + h),
                ));
            }
            Err(NrFail::NoConv { worst }) => {
                nr_fail += 1;
                rejected += 1;
                h /= 8.0;
                first_order = true;
                if h < hmin {
                    return Err(SpiceError::new(
                        ErrorKind::Convergence,
                        format!(
                            "transient: time step too small at t = {t:e} s (no convergence, largest change at {})",
                            eng.unknown_name(worst)
                        ),
                    ));
                }
                continue;
            }
        }
        // Local truncation error.
        let qnew = eng.q.clone();
        let qdot_new: Vec<f64> = qnew.iter().zip(&integ.hist).map(|(q, hs)| integ.a0 * q + hs).collect();
        let hnew = lte_step(&times, &qs, t + h, &qnew, &qdot, &qdot_new, &flux, order, o.method, h, &o);
        if hnew < 0.9 * h && h > 2.0 * hmin {
            rejected += 1;
            h = hnew.max(h / 8.0).max(hmin);
            continue;
        }
        // Accept.
        t += h;
        x = xt;
        eng.accept();
        times.push_front(t);
        qs.push_front(qnew);
        times.truncate(HISTORY);
        qs.truncate(HISTORY);
        qdot = qdot_new;
        accepted += 1;
        if t >= tstart * (1.0 - 1e-12) {
            out_t.push(t);
            out_x.push(x.clone());
        }
        if hit {
            bp += 1;
            first_order = true;
            // Restart the error history at the corner.
            times.truncate(1);
            qs.truncate(1);
            let gap = bps.get(bp).map_or(tmax, |b| b - t);
            h = hnew.min(tmax).min(0.1 * gap).min(2.0 * h).max(hmin * 10.0);
        } else {
            first_order = false;
            h = hnew.min(2.0 * h).min(tmax);
        }
    }
    let mut scalars = BTreeMap::new();
    scalars.insert("accepted_steps".into(), accepted as f64);
    scalars.insert("rejected_steps".into(), rejected as f64);
    scalars.insert("newton_failures".into(), nr_fail as f64);
    Ok(Dataset { analysis: "tran".into(), sweep: "time".into(), x: out_t, traces: real_traces(ckt, &out_x), scalars })
}

/// Step allowed by the truncation error of every state, infinite without enough history.
#[allow(clippy::too_many_arguments)]
fn lte_step(
    times: &VecDeque<f64>,
    qs: &VecDeque<Vec<f64>>,
    tnew: f64,
    qnew: &[f64],
    qdot_old: &[f64],
    qdot_new: &[f64],
    flux: &[bool],
    order: usize,
    method: Method,
    h: f64,
    o: &crate::circuit::Options,
) -> f64 {
    let pts = order + 2;
    if times.len() + 1 < pts {
        return f64::INFINITY;
    }
    let coef = match (order, method) {
        (1, _) => 0.5,
        (_, Method::Trap) => 1.0 / 12.0,
        (_, Method::Gear) => 2.0 / 9.0,
    };
    let fact = if order == 1 { 2.0 } else { 6.0 };
    let mut ts = vec![tnew];
    ts.extend(times.iter().take(pts - 1));
    let mut best = f64::INFINITY;
    let mut dd = vec![0.0; pts];
    for s in 0..qnew.len() {
        dd[0] = qnew[s];
        for k in 1..pts {
            dd[k] = qs[k - 1][s];
        }
        // Divided differences in place.
        for lvl in 1..pts {
            for k in (lvl..pts).rev() {
                dd[k] = (dd[k] - dd[k - 1]) / (ts[k - lvl] - ts[k]);
            }
        }
        let deriv = (dd[pts - 1] * fact).abs();
        if deriv == 0.0 || !deriv.is_finite() {
            continue;
        }
        let atol = if flux[s] { o.vntol } else { o.abstol };
        let tol_i = o.reltol * qdot_new[s].abs().max(qdot_old[s].abs()) + atol;
        let tol_q = (o.reltol * qnew[s].abs().max(qs[0][s].abs()) + o.chgtol) / h;
        let tol = tol_i.max(tol_q);
        let hs = (o.trtol * tol / (coef * deriv)).powf(1.0 / order as f64);
        best = best.min(hs);
    }
    best
}
