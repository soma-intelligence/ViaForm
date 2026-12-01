//! Interactive length tuning: lengthen a track, or the coupled section of a differential
//! pair, with `viaform-ecadpro` meanders placed in the free space around it.
//!
//! A single track: the longest line of the net (or the line of a given segment) is meandered
//! so the whole net reaches the target; nearby copper of other nets is passed to the meander
//! generator as obstacles with the clearance the rules ask for. A pair: the longest coupled
//! straight section (the two lines parallel at gap plus width) is replaced by a meandered
//! centreline of width `2 w + gap` with square corners, offset to both sides, so the pair keeps
//! its gap through the bumps. The result is checked with the internal clearance check and
//! refused when it breaks a rule.

use crate::drc::check_items;
use crate::geom::{Nm, Pt, V, orient, polyline_length, simplify, to_mm};
use crate::line::{Line, line_of, replace_line};
use crate::model::{Board, Item, ItemId, NetId, net_length_mm};
use crate::pair;
use crate::shape::Shape;
use crate::view::{Changes, View};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use viaform_ecadpro::geom::P;
use viaform_ecadpro::meander::{self, Obstacle, Options, Side, Style};

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct TuneParams {
    #[serde(default)]
    pub net: Option<NetId>,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// Tune the differential pair the net belongs to.
    #[serde(default)]
    pub pair: bool,
    #[serde(default)]
    pub target: Option<f64>,
    #[serde(default)]
    pub match_net: Option<NetId>,
    #[serde(default)]
    pub zone: Option<Vec<Pt>>,
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub side: Side,
    #[serde(default)]
    pub spacing: Option<f64>,
    #[serde(default)]
    pub max_amplitude: Option<f64>,
    #[serde(default)]
    pub tolerance: Option<f64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct TuneReport {
    pub net: NetId,
    pub length_before: f64,
    pub length_after: f64,
    pub target: f64,
    pub reached: bool,
    pub bumps: usize,
    pub amplitude: f64,
    pub notes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair: Option<Value>,
}

fn mm_p(p: Pt) -> P {
    P::new(to_mm(p.x), to_mm(p.y))
}

fn from_p(p: P) -> Pt {
    Pt::mm(p.x, p.y)
}

fn lines_of_net(v: &View, net: NetId) -> Vec<Line> {
    let mut seen: BTreeSet<ItemId> = BTreeSet::new();
    let mut out = Vec::new();
    for (id, it) in v.base.items() {
        if let Item::Segment(s) = it
            && s.net == net
            && !seen.contains(id)
            && let Some(l) = line_of(v, *id)
        {
            seen.extend(l.segs.iter().copied());
            out.push(l);
        }
    }
    out
}

fn longest(v: &View, net: NetId) -> Option<Line> {
    lines_of_net(v, net)
        .into_iter()
        .max_by(|a, b| polyline_length(&a.pts).total_cmp(&polyline_length(&b.pts)).then(b.segs[0].cmp(&a.segs[0])))
}

/// Obstacles for the meander near a line, and the largest clearance they need (nm).
fn obstacles(v: &View, line: &Line, skip_nets: &[NetId], reach: Nm) -> (Vec<Obstacle>, Nm) {
    let bb = crate::geom::Bbox::of_points(&line.pts).grow(reach);
    let mut out = Vec::new();
    let mut need = v.base.required(line.net, 0).min(v.base.net_clearance(line.net));
    for id in v.query(1 << line.layer, bb, None) {
        let Some(it) = v.item(id) else { continue };
        if it.is_copper() && skip_nets.contains(&it.net()) {
            continue;
        }
        let req = if it.is_copper() { v.base.required(line.net, it.net()) } else { 0 };
        need = need.max(req);
        let obstacle = match it.shape() {
            Shape::Cap { a, b, r } => Some(Obstacle {
                points: if a == b { vec![mm_p(a)] } else { vec![mm_p(a), mm_p(b)] },
                width: to_mm((2.0 * r).round() as Nm),
            }),
            Shape::Arc { g, r } => {
                let (pts, sag) = g.samples();
                Some(Obstacle {
                    points: pts.iter().map(|p| mm_p(p.round())).collect(),
                    width: to_mm((2.0 * (r + sag)).ceil() as Nm),
                })
            }
            Shape::Poly { pts } => {
                let mut ring: Vec<P> = pts.iter().map(|p| mm_p(*p)).collect();
                ring.push(mm_p(pts[0]));
                Some(Obstacle { points: ring, width: 0.0 })
            }
        };
        out.extend(obstacle);
    }
    (out, need)
}

fn options(b: &Board, p: &TuneParams, net: NetId, clear: Nm) -> Options {
    let mut o = Options::new(p.spacing.unwrap_or(to_mm(b.net_clearance(net))));
    o.style = p.style;
    o.side = p.side;
    o.clearance = Some(to_mm(clear + 2_000));
    o.max_amplitude = p.max_amplitude;
    if let Some(t) = p.tolerance {
        o.tolerance = t;
    }
    o
}

fn target_of(b: &Board, p: &TuneParams) -> Result<f64, String> {
    match (p.target, p.match_net) {
        (Some(t), _) => Ok(t),
        (None, Some(m)) => Ok(net_length_mm(b.items(), m)),
        (None, None) => Err("give target (mm) or match_net".into()),
    }
}

/// Tune one track. Returns the changes to apply and the report.
pub fn tune(b: &Board, p: &TuneParams) -> Result<(Changes, ItemId, TuneReport), String> {
    if p.pair {
        return tune_pair(b, p);
    }
    let v0 = View::new(b);
    let line = match (p.item, p.net) {
        (Some(id), _) => line_of(&v0, id).ok_or_else(|| format!("item {id} is not a track segment"))?,
        (None, Some(n)) => longest(&v0, n).ok_or_else(|| format!("net {n} has no tracks"))?,
        (None, None) => return Err("give net or item".into()),
    };
    let target = target_of(b, p)?;
    let net_len = net_length_mm(b.items(), line.net);
    let line_len = polyline_length(&line.pts) / 1e6;
    let line_target = target - (net_len - line_len);
    let w = to_mm(line.width);
    let spacing = p.spacing.unwrap_or(to_mm(b.net_clearance(line.net)));
    let amp = p.max_amplitude.unwrap_or(20.0 * (w + spacing));
    let reach = crate::geom::mm(amp + w + spacing) + b.max_clearance();
    let (obst, clear) = obstacles(&v0, &line, &[line.net], reach);
    let zone: Option<Vec<P>> = p.zone.as_ref().map(|z| z.iter().map(|q| mm_p(*q)).collect());
    let opt = options(b, p, line.net, clear);
    let track: Vec<P> = line.pts.iter().map(|q| mm_p(*q)).collect();
    let out = meander::tune(&track, w, line_target, zone.as_deref(), &obst, &opt)?;
    let mut pts: Vec<Pt> = out.points.iter().map(|q| from_p(*q)).collect();
    pts[0] = line.pts[0];
    *pts.last_mut().unwrap() = *line.pts.last().unwrap();
    let mut v = View::new(b);
    let ids = replace_line(&mut v, &line, &pts);
    let bad = check_items(&v, &ids);
    if let Some(x) = bad.first() {
        return Err(format!("the meander would break clearance between items {} and {}", x.a, x.b));
    }
    let after = net_length_mm(b.items(), line.net) - line_len + polyline_length(&simplify(&pts)) / 1e6;
    let report = TuneReport {
        net: line.net,
        length_before: net_len,
        length_after: after,
        target,
        reached: (after - target).abs() <= opt.tolerance + 1e-6,
        bumps: out.bumps,
        amplitude: out.amplitude,
        notes: out.violations,
        pair: None,
    };
    let next = v.next_id;
    Ok((v.changes, next, report))
}

/// The longest coupled straight section of two lines: (index on p, index on n, from, to on p).
fn coupled_section(lp: &Line, ln: &Line, pitch: f64) -> Option<(usize, usize, Pt, Pt, V)> {
    let mut best: Option<(f64, usize, usize, Pt, Pt, V)> = None;
    for i in 0..lp.pts.len() - 1 {
        let (a, b) = (lp.pts[i], lp.pts[i + 1]);
        let u = b.v().sub(a.v());
        let len = u.norm();
        let uu = u.unit();
        for j in 0..ln.pts.len() - 1 {
            let (c, d) = (ln.pts[j], ln.pts[j + 1]);
            // Parallel (either direction).
            let cd = d.sub(c);
            let cross = (b.x - a.x) as i128 * cd.y as i128 - (b.y - a.y) as i128 * cd.x as i128;
            if cross != 0 {
                continue;
            }
            let off = c.v().sub(a.v());
            let perp = uu.perp().scale(uu.perp().dot(off));
            if (perp.norm() - pitch).abs() > 2_000.0 || orient(a, b, c) == 0 {
                continue;
            }
            let (s1, s2) = (c.v().sub(a.v()).dot(uu), d.v().sub(a.v()).dot(uu));
            let (lo, hi) = (s1.min(s2).max(0.0), s1.max(s2).min(len));
            if hi - lo <= 0.0 {
                continue;
            }
            let from = a.v().add(uu.scale(lo)).round();
            let to = a.v().add(uu.scale(hi)).round();
            if best.as_ref().is_none_or(|x| hi - lo > x.0 + 0.5) {
                best = Some((hi - lo, i, j, from, to, perp));
            }
        }
    }
    best.map(|(_, i, j, f, t, perp)| (i, j, f, t, perp))
}

fn splice(line: &Line, k: usize, inner: &[Pt]) -> Vec<Pt> {
    let mut pts = line.pts[..=k].to_vec();
    pts.extend_from_slice(inner);
    pts.extend_from_slice(&line.pts[k + 1..]);
    simplify(&pts)
}

fn tune_pair(b: &Board, p: &TuneParams) -> Result<(Changes, ItemId, TuneReport), String> {
    let net = p.net.ok_or("pair tuning needs net (either net of the pair)")?;
    let dp = b.pair_of(net).ok_or_else(|| format!("net {net} is not in a declared pair"))?.clone();
    let v0 = View::new(b);
    let lp = longest(&v0, dp.p).ok_or("the positive net has no tracks")?;
    let ln = longest(&v0, dp.n).ok_or("the negative net has no tracks")?;
    if lp.width != ln.width || lp.layer != ln.layer {
        return Err("both lines of the pair must have one width and one layer".into());
    }
    let w = lp.width;
    let pitch = (dp.gap + w) as f64;
    let (ip, jn, from, to, perp) = coupled_section(&lp, &ln, pitch).ok_or("no coupled section found")?;
    let target = target_of(b, p)?;
    let net_len = net_length_mm(b.items(), dp.p);
    let off = perp.round();
    let half = perp.scale(0.5);
    let c0 = from.v().add(half).round();
    let c1 = to.v().add(half).round();
    let sect = c0.dist(c1) / 1e6;
    let line_target = sect + (target - net_len);
    let w_eff = to_mm(2 * w + dp.gap);
    let mut opt_p = p.clone();
    opt_p.style = Style::Trombone;
    let spacing = p.spacing.unwrap_or(to_mm(b.net_clearance(dp.p)));
    let amp = p.max_amplitude.unwrap_or(20.0 * (w_eff + spacing));
    let reach = crate::geom::mm(amp + w_eff + spacing) + b.max_clearance();
    let centre_line = Line { pts: vec![c0, c1], ..lp.clone() };
    let (obst, clear) = obstacles(&v0, &centre_line, &[dp.p, dp.n], reach);
    let mut opt = options(b, &opt_p, dp.p, clear);
    opt.miter = 0.0;
    let zone: Option<Vec<P>> = p.zone.as_ref().map(|z| z.iter().map(|q| mm_p(*q)).collect());
    let out = meander::tune(&[mm_p(c0), mm_p(c1)], w_eff, line_target, zone.as_deref(), &obst, &opt)?;
    let centre: Vec<Pt> = out.points.iter().map(|q| from_p(*q)).collect();
    let d = pitch / 2.0;
    // Which offset side is the positive line.
    let left = crate::geom::offset(&centre, d);
    let right = crate::geom::offset(&centre, -d);
    let (op, on) = if left[0].dist(from) <= right[0].dist(from) { (left, right) } else { (right, left) };
    let mut inner_p = op.clone();
    inner_p[0] = from;
    *inner_p.last_mut().unwrap() = to;
    let n_from = from.add(off);
    let n_to = to.add(off);
    let mut inner_n = on.clone();
    inner_n[0] = n_from;
    *inner_n.last_mut().unwrap() = n_to;
    // Keep the negative line's own direction.
    let (c, dd) = (ln.pts[jn], ln.pts[jn + 1]);
    if c.v().sub(dd.v()).dot(to.v().sub(from.v())) > 0.0 {
        inner_n.reverse();
    }
    let new_p = splice(&lp, ip, &inner_p);
    let new_n = splice(&ln, jn, &inner_n);
    let mut v = View::new(b);
    let mut ids = replace_line(&mut v, &lp, &new_p);
    ids.extend(replace_line(&mut v, &ln, &new_n));
    if let Some(x) = check_items(&v, &ids).first() {
        return Err(format!("the pair meander would break clearance between items {} and {}", x.a, x.b));
    }
    let len_after = |n: NetId, old: &Line, new: &[Pt]| {
        net_length_mm(b.items(), n) - polyline_length(&old.pts) / 1e6 + polyline_length(new) / 1e6
    };
    let after = len_after(dp.p, &lp, &new_p);
    let after_n = len_after(dp.n, &ln, &new_n);
    let rep = pair::check(&new_p, &new_n, w, &pair::gap_rule(dp.gap))?;
    let report = TuneReport {
        net: dp.p,
        length_before: net_len,
        length_after: after,
        target,
        reached: (after - target).abs() <= opt.tolerance + 1e-6,
        bumps: out.bumps,
        amplitude: out.amplitude,
        notes: out.violations,
        pair: Some(json!({
            "length_n": after_n,
            "skew": (after - after_n).abs(),
            "gap_min": rep.gap_min,
            "gap_max": rep.gap_max,
            "coupled_length": rep.coupled_length,
            "check_ok": rep.ok,
        })),
    };
    let next = v.next_id;
    Ok((v.changes, next, report))
}
