//! `.meas` evaluation on the traces: statistics over a window (max, min, peak to peak,
//! average, RMS, integral), value at a point, crossings (WHEN) and the distance between two
//! crossings (TRIG/TARG: rise time, delay). Values between samples are interpolated linearly.

use crate::circuit::{Circuit, Crossing, EdgeKind, MeasureKind, SignalRef};
use crate::output::{Dataset, MeasResult};

pub fn evaluate(ckt: &Circuit, datasets: &[Dataset]) -> Vec<MeasResult> {
    ckt.measures
        .iter()
        .map(|m| {
            let r = datasets
                .iter()
                .rev()
                .find(|d| d.analysis == m.analysis)
                .ok_or_else(|| format!("no `{}` analysis was run", m.analysis))
                .and_then(|d| measure(d, &m.kind));
            match r {
                Ok(v) => MeasResult { name: m.name.clone(), analysis: m.analysis.clone(), value: Some(v), error: None },
                Err(e) => MeasResult { name: m.name.clone(), analysis: m.analysis.clone(), value: None, error: Some(e) },
            }
        })
        .collect()
}

pub fn measure(d: &Dataset, k: &MeasureKind) -> Result<f64, String> {
    match k {
        MeasureKind::Stat { func, signal: s, from, to } => {
            let y = signal(d, s)?;
            let (xs, ys) = window(&d.x, &y, *from, *to)?;
            match func.as_str() {
                "max" => Ok(ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
                "min" => Ok(ys.iter().copied().fold(f64::INFINITY, f64::min)),
                "pp" => {
                    let mx = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    let mn = ys.iter().copied().fold(f64::INFINITY, f64::min);
                    Ok(mx - mn)
                }
                "integ" => Ok(trapz(&xs, &ys)),
                "avg" | "rms" => {
                    let span = xs.last().unwrap_or(&0.0) - xs.first().unwrap_or(&0.0);
                    if span <= 0.0 {
                        return Ok(ys[0]);
                    }
                    if func == "avg" {
                        Ok(trapz(&xs, &ys) / span)
                    } else {
                        let sq: Vec<f64> = ys.iter().map(|v| v * v).collect();
                        Ok((trapz(&xs, &sq) / span).sqrt())
                    }
                }
                other => Err(format!("unknown statistic `{other}`")),
            }
        }
        MeasureKind::FindAt { signal: s, at } => {
            let y = signal(d, s)?;
            interp(&d.x, &y, *at).ok_or_else(|| format!("`at={at}` is outside the sweep"))
        }
        MeasureKind::FindWhen { signal: s, when } => {
            let x = crossing(d, when)?;
            let y = signal(d, s)?;
            interp(&d.x, &y, x).ok_or_else(|| "crossing outside the sweep".into())
        }
        MeasureKind::When { when } => crossing(d, when),
        MeasureKind::TrigTarg { trig, targ } => Ok(crossing(d, targ)? - crossing(d, trig)?),
    }
}

/// The values of a signal along the sweep.
pub fn signal(d: &Dataset, s: &SignalRef) -> Result<Vec<f64>, String> {
    let n = d.x.len();
    if s.func == "onoise" || s.func == "inoise" {
        return d.trace(&s.func).map(|t| t.values.clone()).ok_or_else(|| format!("no `{}` trace", s.func));
    }
    let get = |name: &str| -> Result<(Vec<f64>, Vec<f64>), String> {
        if name == "0" || name == "gnd" {
            return Ok((vec![0.0; n], vec![0.0; n]));
        }
        let key = if s.func == "i" { format!("i({name})") } else { format!("v({name})") };
        let t = d.trace(&key).ok_or_else(|| format!("no trace `{key}`"))?;
        Ok((t.values.clone(), t.imag.clone().unwrap_or_else(|| vec![0.0; n])))
    };
    let (mut re, mut im) = get(&s.p)?;
    let complex = d.traces.iter().any(|t| t.imag.is_some());
    if let Some(m) = &s.n {
        let (r2, i2) = get(m)?;
        for i in 0..n {
            re[i] -= r2[i];
            im[i] -= i2[i];
        }
    }
    let mag = |i: usize| re[i].hypot(im[i]);
    Ok((0..n)
        .map(|i| match s.func.as_str() {
            "vdb" => 20.0 * mag(i).max(1e-300).log10(),
            "vm" => mag(i),
            "vp" => im[i].atan2(re[i]).to_degrees(),
            "vr" => re[i],
            "vi" => im[i],
            _ if complex => mag(i),
            _ => re[i],
        })
        .collect())
}

fn interp(x: &[f64], y: &[f64], at: f64) -> Option<f64> {
    if x.is_empty() {
        return None;
    }
    let tol = 1e-12 * (x[x.len() - 1] - x[0]).abs().max(at.abs());
    if (at - x[0]).abs() <= tol {
        return Some(y[0]);
    }
    for i in 1..x.len() {
        if (x[i - 1] <= at && at <= x[i]) || (x[i - 1] >= at && at >= x[i]) {
            if x[i] == x[i - 1] {
                return Some(y[i]);
            }
            return Some(y[i - 1] + (y[i] - y[i - 1]) * (at - x[i - 1]) / (x[i] - x[i - 1]));
        }
    }
    if (at - x[x.len() - 1]).abs() <= tol { Some(y[y.len() - 1]) } else { None }
}

fn window(x: &[f64], y: &[f64], from: Option<f64>, to: Option<f64>) -> Result<(Vec<f64>, Vec<f64>), String> {
    if x.is_empty() {
        return Err("empty sweep".into());
    }
    let a = from.unwrap_or(x[0]);
    let b = to.unwrap_or(x[x.len() - 1]);
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    if let Some(v) = interp(x, y, a) {
        xs.push(a);
        ys.push(v);
    }
    for i in 0..x.len() {
        if x[i] > a && x[i] < b {
            xs.push(x[i]);
            ys.push(y[i]);
        }
    }
    if b > a
        && let Some(v) = interp(x, y, b)
    {
        xs.push(b);
        ys.push(v);
    }
    if ys.is_empty() {
        return Err("window holds no point".into());
    }
    Ok((xs, ys))
}

fn trapz(x: &[f64], y: &[f64]) -> f64 {
    (1..x.len()).map(|i| 0.5 * (y[i] + y[i - 1]) * (x[i] - x[i - 1])).sum()
}

/// Sweep value of the requested crossing (`count` 0 means the last one).
pub fn crossing(d: &Dataset, c: &Crossing) -> Result<f64, String> {
    let y = signal(d, &c.signal)?;
    let x = &d.x;
    let mut found = Vec::new();
    for i in 1..y.len() {
        let (a, b) = (y[i - 1] - c.value, y[i] - c.value);
        let rise = a < 0.0 && b >= 0.0;
        let fall = a > 0.0 && b <= 0.0;
        let ok = match c.edge {
            EdgeKind::Rise => rise,
            EdgeKind::Fall => fall,
            EdgeKind::Cross => rise || fall,
        };
        if ok {
            let f = a / (a - b);
            found.push(x[i - 1] + f * (x[i] - x[i - 1]));
        }
    }
    let pick = if c.count == 0 { found.last() } else { found.get(c.count - 1) };
    pick.copied().ok_or_else(|| {
        format!("{} never crosses {} ({:?} #{})", c.signal.label(), c.value, c.edge, c.count.max(1))
    })
}
