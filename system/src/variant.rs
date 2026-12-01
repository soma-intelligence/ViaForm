//! Assembly variants: one board, several builds. A variant marks parts not fitted (`dnp`),
//! fits parts the base leaves out (`fit`) and replaces parts (`replace`: value, footprint,
//! part number). Gives the BOM and the placement file of each variant, and checks that a
//! variant still powers its nets.
//!
//! Power model: a part `supplies` nets (regulator output, battery, input connector) when every
//! net it `requires` is powered; a power net with a fitted load but no working supplier is
//! unpowered.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::geom::P2;
use crate::{Issue, csv_field, fmt_num};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Assembly {
    pub name: String,
    pub components: Vec<Component>,
    /// Nets that must be powered whenever a fitted part sits on them.
    #[serde(default)]
    pub power_nets: Vec<String>,
    #[serde(default)]
    pub variants: Vec<Variant>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Top,
    Bottom,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Component {
    pub refdes: String,
    pub value: String,
    pub footprint: String,
    #[serde(default)]
    pub mpn: String,
    #[serde(default)]
    pub manufacturer: String,
    /// Centre, board millimetres.
    pub at: P2,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub side: Side,
    /// Pin number to net.
    #[serde(default)]
    pub pins: BTreeMap<String, String>,
    #[serde(default)]
    pub supplies: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    /// Fitted in the base build.
    #[serde(default = "yes")]
    pub fitted: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Replacement {
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub footprint: Option<String>,
    #[serde(default)]
    pub mpn: Option<String>,
    #[serde(default)]
    pub manufacturer: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Variant {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub dnp: Vec<String>,
    #[serde(default)]
    pub fit: Vec<String>,
    #[serde(default)]
    pub replace: BTreeMap<String, Replacement>,
}

/// A part as built in one variant.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Built {
    pub component: Component,
    pub fitted: bool,
    pub replaced: bool,
}

/// `R2` before `R10`: letters compared as text, digit runs as numbers.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(s: &str) -> Vec<(String, u64)> {
        let mut v = Vec::new();
        let mut text = String::new();
        let mut num = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() {
                num.push(c);
            } else {
                if !num.is_empty() {
                    v.push((std::mem::take(&mut text), num.parse().unwrap_or(u64::MAX)));
                    num.clear();
                }
                text.push(c);
            }
        }
        v.push((text, num.parse().unwrap_or(0)));
        v
    }
    split(a).cmp(&split(b)).then_with(|| a.cmp(b))
}

impl Assembly {
    pub fn variant(&self, name: &str) -> Option<&Variant> {
        self.variants.iter().find(|v| v.name == name)
    }

    /// The parts as built in a variant (`None` or `"base"`: the base build). Unknown designators
    /// in the variant come back as issues.
    pub fn build(&self, variant: Option<&str>) -> Result<(Vec<Built>, Vec<Issue>), String> {
        let base = Variant::default();
        let v = match variant {
            None | Some("base") => &base,
            Some(n) => self.variant(n).ok_or(format!("no variant {n}"))?,
        };
        let mut issues = Vec::new();
        let known: BTreeSet<&str> = self.components.iter().map(|c| c.refdes.as_str()).collect();
        for r in v.dnp.iter().chain(&v.fit).chain(v.replace.keys()) {
            if !known.contains(r.as_str()) {
                issues.push(Issue::error("unknown_refdes", format!("variant {}: no part {r}", v.name)).at("refdes", r));
            }
        }
        for r in &v.dnp {
            if v.fit.contains(r) {
                issues.push(Issue::error("fit_and_dnp", format!("variant {}: {r} is both fitted and not fitted", v.name)).at("refdes", r));
            }
        }
        let mut out = Vec::new();
        for c in &self.components {
            let fitted = (c.fitted || v.fit.contains(&c.refdes)) && !v.dnp.contains(&c.refdes);
            let mut comp = c.clone();
            let mut replaced = false;
            if let Some(rep) = v.replace.get(&c.refdes) {
                if !fitted {
                    issues.push(
                        Issue::warning("replace_not_fitted", format!("variant {}: {} is replaced but not fitted", v.name, c.refdes))
                            .at("refdes", &c.refdes),
                    );
                }
                if let Some(x) = &rep.value {
                    comp.value = x.clone();
                }
                if let Some(x) = &rep.footprint {
                    comp.footprint = x.clone();
                }
                if let Some(x) = &rep.mpn {
                    comp.mpn = x.clone();
                }
                if let Some(x) = &rep.manufacturer {
                    comp.manufacturer = x.clone();
                }
                replaced = true;
            }
            out.push(Built { component: comp, fitted, replaced });
        }
        Ok((out, issues))
    }
}

// ---------------------------------------------------------------- BOM and placement

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BomLine {
    pub qty: usize,
    pub refdes: Vec<String>,
    pub value: String,
    pub footprint: String,
    pub mpn: String,
    pub manufacturer: String,
}

/// The BOM of a variant: fitted parts grouped by value, footprint and part number.
pub fn bom(a: &Assembly, variant: Option<&str>) -> Result<Vec<BomLine>, String> {
    let (built, _) = a.build(variant)?;
    let mut groups: BTreeMap<(String, String, String, String), Vec<String>> = BTreeMap::new();
    for b in built.iter().filter(|b| b.fitted) {
        let c = &b.component;
        groups
            .entry((c.value.clone(), c.footprint.clone(), c.mpn.clone(), c.manufacturer.clone()))
            .or_default()
            .push(c.refdes.clone());
    }
    let mut lines: Vec<BomLine> = groups
        .into_iter()
        .map(|((value, footprint, mpn, manufacturer), mut refdes)| {
            refdes.sort_by(|x, y| natural_cmp(x, y));
            BomLine { qty: refdes.len(), refdes, value, footprint, mpn, manufacturer }
        })
        .collect();
    lines.sort_by(|x, y| natural_cmp(&x.refdes[0], &y.refdes[0]));
    Ok(lines)
}

pub fn bom_csv(lines: &[BomLine]) -> String {
    let mut s = String::from("Qty,Designators,Value,Footprint,MPN,Manufacturer\n");
    for l in lines {
        let f = [l.qty.to_string(), l.refdes.join(" "), l.value.clone(), l.footprint.clone(), l.mpn.clone(), l.manufacturer.clone()];
        s.push_str(&f.iter().map(|x| csv_field(x)).collect::<Vec<_>>().join(","));
        s.push('\n');
    }
    s
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Placement {
    pub refdes: String,
    pub x_mm: f64,
    pub y_mm: f64,
    pub rotation_deg: f64,
    pub side: Side,
    pub value: String,
    pub footprint: String,
}

/// Placement (pick and place) of the fitted parts of a variant.
pub fn placement(a: &Assembly, variant: Option<&str>) -> Result<Vec<Placement>, String> {
    let (built, _) = a.build(variant)?;
    let mut rows: Vec<Placement> = built
        .iter()
        .filter(|b| b.fitted)
        .map(|b| {
            let c = &b.component;
            Placement {
                refdes: c.refdes.clone(),
                x_mm: c.at[0],
                y_mm: c.at[1],
                rotation_deg: c.rotation_deg.rem_euclid(360.0),
                side: c.side,
                value: c.value.clone(),
                footprint: c.footprint.clone(),
            }
        })
        .collect();
    rows.sort_by(|x, y| natural_cmp(&x.refdes, &y.refdes));
    Ok(rows)
}

pub fn placement_csv(rows: &[Placement]) -> String {
    let mut s = String::from("Designator,Mid X,Mid Y,Layer,Rotation,Value,Footprint\n");
    for r in rows {
        let f = [
            r.refdes.clone(),
            format!("{}mm", fmt_num(r.x_mm)),
            format!("{}mm", fmt_num(r.y_mm)),
            if r.side == Side::Top { "Top".into() } else { "Bottom".into() },
            fmt_num(r.rotation_deg),
            r.value.clone(),
            r.footprint.clone(),
        ];
        s.push_str(&f.iter().map(|x| csv_field(x)).collect::<Vec<_>>().join(","));
        s.push('\n');
    }
    s
}

// ---------------------------------------------------------------- checks

/// Nets powered in a build: suppliers switch on once all they require is powered.
pub fn powered_nets(built: &[Built]) -> BTreeSet<String> {
    let mut on: BTreeSet<String> = BTreeSet::new();
    loop {
        let before = on.len();
        for b in built.iter().filter(|b| b.fitted) {
            if b.component.requires.iter().all(|n| on.contains(n)) {
                on.extend(b.component.supplies.iter().cloned());
            }
        }
        if on.len() == before {
            return on;
        }
    }
}

/// Checks a variant: references, power nets left without a supply, nets left with one pin.
pub fn check(a: &Assembly, variant: Option<&str>) -> Result<Vec<Issue>, String> {
    let (built, mut out) = a.build(variant)?;
    let name = variant.unwrap_or("base");
    let on = powered_nets(&built);
    for net in &a.power_nets {
        let loads: Vec<&str> = built
            .iter()
            .filter(|b| b.fitted && b.component.pins.values().any(|n| n == net) && !b.component.supplies.contains(net))
            .map(|b| b.component.refdes.as_str())
            .collect();
        if !loads.is_empty() && !on.contains(net) {
            out.push(
                Issue::error(
                    "unpowered_net",
                    format!("variant {name}: {net} feeds {} but nothing fitted supplies it", loads.join(", ")),
                )
                .at("net", net),
            );
        }
    }
    // Nets that lose all but one connection.
    let mut all: BTreeMap<&str, usize> = BTreeMap::new();
    let mut fitted: BTreeMap<&str, usize> = BTreeMap::new();
    for b in &built {
        for n in b.component.pins.values() {
            *all.entry(n).or_default() += 1;
            if b.fitted {
                *fitted.entry(n).or_default() += 1;
            }
        }
    }
    for (n, k) in &all {
        if *k >= 2 && fitted.get(n).copied().unwrap_or(0) == 1 {
            out.push(Issue::warning("dangling_net", format!("variant {name}: {n} is left with a single connection")).at("net", *n));
        }
    }
    out.sort_by_key(|x| x.severity);
    Ok(out)
}
