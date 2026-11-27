//! Electrical length and matched-length groups.
//!
//! Delay per millimetre comes from the line's effective permittivity on its layer (microstrip
//! on outer layers, stripline inside), so a millimetre on F.Cu is faster than one on In1.Cu.
//! Vias add their barrel length between the two layers at the dielectric's speed.

use crate::consts::{C_MM_PER_PS, delay_ps_per_mm};
use crate::geom::{P, length};
use crate::impedance::{self, LineKind, Method, solver};
use crate::stackup::Stackup;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub layer: String,
    pub width: f64,
    pub points: Vec<P>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Via {
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Net {
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub vias: Vec<Via>,
    /// Length outside the board model (package pins), mm, counted at the first track's speed.
    #[serde(default)]
    pub extra_length: f64,
    /// Delay outside the board model, ps.
    #[serde(default)]
    pub extra_delay: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The longest member (in the group's unit).
    Longest,
    Length(f64),
    Delay(f64),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Tolerance {
    /// Millimetres of length.
    Mm(f64),
    /// Picoseconds of delay.
    Ps(f64),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub name: String,
    pub nets: Vec<String>,
    pub target: Target,
    pub tolerance: Tolerance,
}

impl Group {
    fn by_delay(&self) -> bool {
        matches!(self.tolerance, Tolerance::Ps(_)) || matches!(self.target, Target::Delay(_))
    }
}

/// Delay per millimetre for each (layer, width), computed once.
pub struct DelayModel<'a> {
    pub stackup: Option<&'a Stackup>,
    pub f_hz: f64,
    pub method: Method,
    cache: HashMap<(String, u64), f64>,
}

impl<'a> DelayModel<'a> {
    pub fn new(stackup: Option<&'a Stackup>, f_hz: f64, method: Method) -> Self {
        DelayModel {
            stackup,
            f_hz,
            method,
            cache: HashMap::new(),
        }
    }

    /// ps/mm of a line of `width` on `layer`.
    pub fn per_mm(&mut self, layer: &str, width: f64) -> Result<f64, String> {
        let st = self.stackup.ok_or("delay needs a stackup")?;
        let key = (layer.to_string(), width.to_bits());
        if let Some(v) = self.cache.get(&key) {
            return Ok(*v);
        }
        let (g, _) = impedance::geometry_on_layer(st, layer, width, LineKind::Single, self.f_hz)?;
        let a = impedance::analyze(&g, self.method, self.f_hz, &solver::Options::default())?;
        let v = delay_ps_per_mm(a.eps_eff);
        self.cache.insert(key, v);
        Ok(v)
    }

    /// Barrel length and delay of a via between two copper layers.
    pub fn via(&self, v: &Via) -> Result<(f64, f64), String> {
        let st = self.stackup.ok_or("via delay needs a stackup")?;
        let (len, dk) = st
            .span(&v.from, &v.to, self.f_hz)
            .ok_or_else(|| format!("via {}-{}: unknown layer", v.from, v.to))?;
        Ok((len, len * dk.sqrt() / C_MM_PER_PS))
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct NetLength {
    pub name: String,
    /// Track length plus via barrels plus extra length, mm.
    pub length: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<f64>,
    pub per_layer: Vec<(String, f64)>,
}

/// Length and (with a stackup) delay of one net.
pub fn measure(net: &Net, dm: &mut DelayModel) -> Result<NetLength, String> {
    let mut per: Vec<(String, f64)> = Vec::new();
    let mut len = net.extra_length;
    let mut delay = Some(net.extra_delay);
    for t in &net.tracks {
        let l = length(&t.points);
        len += l;
        match per.iter_mut().find(|(n, _)| *n == t.layer) {
            Some(e) => e.1 += l,
            None => per.push((t.layer.clone(), l)),
        }
        delay = match (delay, dm.stackup) {
            (Some(d), Some(_)) => Some(d + l * dm.per_mm(&t.layer, t.width)?),
            _ => None,
        };
    }
    if net.extra_length > 0.0
        && let (Some(d), Some(t)) = (delay, net.tracks.first())
    {
        delay = Some(d + net.extra_length * dm.per_mm(&t.layer, t.width)?);
    }
    for v in &net.vias {
        if dm.stackup.is_some() {
            let (l, d) = dm.via(v)?;
            len += l;
            delay = delay.map(|x| x + d);
        }
    }
    Ok(NetLength {
        name: net.name.clone(),
        length: len,
        delay,
        per_layer: per,
    })
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Member {
    pub name: String,
    pub length: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<f64>,
    /// Value minus target, in the group's unit (mm or ps).
    pub deviation: f64,
    /// "ok", "short" or "long".
    pub status: &'static str,
    /// Length to add (positive) or remove on the net's longest track to sit on the target.
    pub needed_length: f64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct GroupReport {
    pub name: String,
    pub unit: &'static str,
    pub target: f64,
    pub tolerance: f64,
    pub ok: bool,
    pub spread: f64,
    pub members: Vec<Member>,
}

/// Compare a group's nets with its target.
pub fn report(group: &Group, nets: &[Net], dm: &mut DelayModel) -> Result<GroupReport, String> {
    let by_delay = group.by_delay();
    if by_delay && dm.stackup.is_none() {
        return Err(format!(
            "group `{}` is matched by delay: give a stackup",
            group.name
        ));
    }
    let mut ms = Vec::new();
    for name in &group.nets {
        let net = nets
            .iter()
            .find(|n| &n.name == name)
            .ok_or_else(|| format!("group `{}`: no net `{name}`", group.name))?;
        ms.push((net, measure(net, dm)?));
    }
    if ms.is_empty() {
        return Err(format!("group `{}` has no nets", group.name));
    }
    let value = |m: &NetLength| {
        if by_delay {
            m.delay.unwrap_or(f64::NAN)
        } else {
            m.length
        }
    };
    let target = match group.target {
        Target::Longest => ms
            .iter()
            .map(|(_, m)| value(m))
            .fold(f64::NEG_INFINITY, f64::max),
        Target::Length(l) => {
            if by_delay {
                return Err("a length target needs a millimetre tolerance".into());
            }
            l
        }
        Target::Delay(d) => d,
    };
    let tol = match group.tolerance {
        Tolerance::Mm(v) | Tolerance::Ps(v) => v,
    };
    let mut members = Vec::new();
    for (net, m) in &ms {
        let dev = value(m) - target;
        let status = if dev.abs() <= tol + 1e-9 {
            "ok"
        } else if dev < 0.0 {
            "short"
        } else {
            "long"
        };
        let needed = if by_delay {
            match net
                .tracks
                .iter()
                .max_by(|a, b| length(&a.points).total_cmp(&length(&b.points)))
            {
                Some(t) => -dev / dm.per_mm(&t.layer, t.width)?,
                None => f64::NAN,
            }
        } else {
            -dev
        };
        members.push(Member {
            name: m.name.clone(),
            length: m.length,
            delay: m.delay,
            deviation: dev,
            status,
            needed_length: needed,
        });
    }
    let vals: Vec<f64> = ms.iter().map(|(_, m)| value(m)).collect();
    let spread = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - vals.iter().copied().fold(f64::INFINITY, f64::min);
    Ok(GroupReport {
        name: group.name.clone(),
        unit: if by_delay { "ps" } else { "mm" },
        target,
        tolerance: tol,
        ok: members.iter().all(|m| m.status == "ok"),
        spread,
        members,
    })
}
