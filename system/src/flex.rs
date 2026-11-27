//! Rigid-flex boards: a stackup per zone (rigid, flexible, transition), bend lines in the flex
//! zones, the bend area rules, the IPC-2223 minimum bend radius, and the fold that gives each
//! rigid zone its 3D pose for the enclosure link.
//!
//! Geometry is in board millimetres on the flat board (z = 0, top side towards +z). A bend
//! starts on its line (`from` to `to`) and runs away from the base zone for an arc length
//! `L = radius * |angle|`. Positive angles fold the far side up (towards the top side).
//! The reference surface is the board mid-plane; the shift of the neutral axis with
//! thickness is not modelled.
//!
//! IPC-2223 minimum bend radius: `R_min = ratio * flex thickness`, with the ratio by copper
//! layer count and use. The ratios are the ones most fabricator summaries of IPC-2223 quote
//! (JLCPCB and Sierra Circuits design guides, read 2026-11-27): static (bend to install)
//! 6:1 one layer, 12:1 two layers, 24:1 three or more; dynamic 100:1, 150:1, 200:1. The
//! summaries disagree on multilayer values (20:1 is also seen): the table is data, check it
//! against the current IPC-2223 revision before release.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use viaform_ecadpro::stackup::{self, Stackup};

use crate::Issue;
use crate::geom::{self, P2, Pose, V3};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RigidFlex {
    pub name: String,
    pub zones: Vec<Zone>,
    #[serde(default)]
    pub bends: Vec<Bend>,
    /// The zone that stays put when folding; the first rigid zone when absent.
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub vias: Vec<Via>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub components: Vec<Part>,
    #[serde(default)]
    pub rules: FlexRules,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ZoneKind {
    Rigid,
    Flex,
    Transition,
}

/// A stackup by template name (`viaform-ecadpro` templates) or written out.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum StackupSpec {
    Template(String),
    Inline(Stackup),
}

impl StackupSpec {
    pub fn resolve(&self) -> Option<Stackup> {
        match self {
            StackupSpec::Template(n) => stackup::template(n),
            StackupSpec::Inline(s) => Some(s.clone()),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Zone {
    pub name: String,
    pub kind: ZoneKind,
    /// Closed outline, board millimetres.
    pub outline: Vec<P2>,
    pub stackup: StackupSpec,
    /// Coverlay over each outer side, millimetres (added twice to the flex thickness).
    #[serde(default)]
    pub coverlay_mm: f64,
    #[serde(default)]
    pub stiffeners: Vec<Stiffener>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Top,
    Bottom,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Stiffener {
    pub material: String,
    pub thickness_mm: f64,
    #[serde(default)]
    pub side: Side,
    /// Outline, board millimetres.
    pub outline: Vec<P2>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BendUse {
    /// Bent once at assembly (flex to install).
    #[default]
    Static,
    /// Flexed in service (hinge, moving head).
    Dynamic,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bend {
    pub name: String,
    /// The flex zone the bend sits in.
    pub zone: String,
    /// Bend start line.
    pub from: P2,
    pub to: P2,
    /// Degrees, positive folds the far side towards the top side.
    pub angle_deg: f64,
    /// Inside radius, millimetres.
    pub radius_mm: f64,
    #[serde(default, rename = "use")]
    pub usage: BendUse,
    /// Zones this bend moves; by default the zones on the side away from the base.
    #[serde(default)]
    pub moves: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Via {
    pub at: P2,
    #[serde(default)]
    pub drill_mm: f64,
    #[serde(default)]
    pub net: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Track {
    pub layer: String,
    #[serde(default)]
    pub net: Option<String>,
    #[serde(default)]
    pub width_mm: f64,
    pub points: Vec<P2>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Part {
    pub refdes: String,
    pub at: P2,
    /// Body size, millimetres.
    #[serde(default)]
    pub size: Option<P2>,
}

fn d_angle() -> f64 {
    10.0
}
fn d_rigid() -> f64 {
    1.5
}
fn d_margin() -> f64 {
    0.5
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FlexRules {
    /// Largest angle between a track crossing a bend and the bend normal, degrees.
    #[serde(default = "d_angle")]
    pub max_track_angle_deg: f64,
    /// Smallest distance from a bend area to a rigid zone, millimetres.
    #[serde(default = "d_rigid")]
    pub min_bend_to_rigid_mm: f64,
    /// Keep-out added around the bend arc on every side, millimetres.
    #[serde(default = "d_margin")]
    pub bend_margin_mm: f64,
}

impl Default for FlexRules {
    fn default() -> Self {
        FlexRules { max_track_angle_deg: d_angle(), min_bend_to_rigid_mm: d_rigid(), bend_margin_mm: d_margin() }
    }
}

// ---------------------------------------------------------------- IPC-2223

/// IPC-2223 bend ratio (radius over thickness) by copper layers and use.
pub fn ipc2223_ratio(copper_layers: usize, usage: BendUse) -> f64 {
    match (usage, copper_layers) {
        (BendUse::Static, 0 | 1) => 6.0,
        (BendUse::Static, 2) => 12.0,
        (BendUse::Static, _) => 24.0,
        (BendUse::Dynamic, 0 | 1) => 100.0,
        (BendUse::Dynamic, 2) => 150.0,
        (BendUse::Dynamic, _) => 200.0,
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MinRadius {
    pub copper_layers: usize,
    pub thickness_mm: f64,
    pub ratio: f64,
    pub min_radius_mm: f64,
    #[serde(rename = "use")]
    pub usage: BendUse,
}

/// Minimum inside bend radius for a flex of `thickness_mm` with `copper_layers` layers.
pub fn min_bend_radius(copper_layers: usize, thickness_mm: f64, usage: BendUse) -> MinRadius {
    let ratio = ipc2223_ratio(copper_layers, usage);
    MinRadius { copper_layers, thickness_mm: geom::tidy(thickness_mm), ratio, min_radius_mm: geom::tidy(ratio * thickness_mm), usage }
}

/// Flex thickness of a zone: its stackup plus the coverlay on both sides.
pub fn zone_thickness(z: &Zone) -> Option<(usize, f64)> {
    let s = z.stackup.resolve()?;
    Some((s.copper_count(), s.total_thickness() + 2.0 * z.coverlay_mm))
}

// ---------------------------------------------------------------- bend frame

/// A bend placed on the board: origin, unit direction along the line, unit normal towards
/// the moving side, line length and arc length.
#[derive(Clone, Copy, Debug)]
pub struct BendFrame {
    pub o: P2,
    pub u: P2,
    pub n: P2,
    pub len: f64,
    pub arc: f64,
}

impl BendFrame {
    /// (t along the line, s across it towards the moving side).
    pub fn local(&self, p: P2) -> (f64, f64) {
        let d = geom::sub2(p, self.o);
        (geom::dot2(d, self.u), geom::dot2(d, self.n))
    }
    pub fn point(&self, t: f64, s: f64) -> P2 {
        [self.o[0] + self.u[0] * t + self.n[0] * s, self.o[1] + self.u[1] * t + self.n[1] * s]
    }
    /// The bend area grown by `m`, as a closed outline.
    pub fn area(&self, m: f64) -> Vec<P2> {
        vec![
            self.point(-m, -m),
            self.point(self.len + m, -m),
            self.point(self.len + m, self.arc + m),
            self.point(-m, self.arc + m),
        ]
    }
    fn contains(&self, p: P2, m: f64) -> bool {
        let (t, s) = self.local(p);
        t >= -m && t <= self.len + m && s >= -m && s <= self.arc + m
    }
    /// Does segment a-b cross the area grown by `m`? (Liang-Barsky clip in local coordinates.)
    fn crosses(&self, a: P2, b: P2, m: f64) -> bool {
        let (t0, s0) = self.local(a);
        let (t1, s1) = self.local(b);
        let (dt, ds) = (t1 - t0, s1 - s0);
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for (pk, qk) in [
            (-dt, t0 + m),
            (dt, self.len + m - t0),
            (-ds, s0 + m),
            (ds, self.arc + m - s0),
        ] {
            if pk.abs() < 1e-15 {
                if qk < 0.0 {
                    return false;
                }
            } else {
                let r = qk / pk;
                if pk < 0.0 {
                    lo = lo.max(r);
                } else {
                    hi = hi.min(r);
                }
            }
        }
        lo <= hi
    }
}

impl RigidFlex {
    pub fn zone(&self, name: &str) -> Option<&Zone> {
        self.zones.iter().find(|z| z.name == name)
    }

    pub fn base_zone(&self) -> Option<&Zone> {
        match &self.base {
            Some(b) => self.zone(b),
            None => self.zones.iter().find(|z| z.kind == ZoneKind::Rigid).or(self.zones.first()),
        }
    }

    /// The frame of a bend, its normal turned away from the base zone.
    pub fn frame(&self, b: &Bend) -> Option<BendFrame> {
        let d = geom::sub2(b.to, b.from);
        let len = geom::norm2(d);
        if len < 1e-9 {
            return None;
        }
        let u = [d[0] / len, d[1] / len];
        let mut n = [-u[1], u[0]];
        if let Some(base) = self.base_zone() {
            let c = geom::centroid(&base.outline);
            if geom::dot2(geom::sub2(c, b.from), n) > 0.0 {
                n = [-n[0], -n[1]];
            }
        }
        Some(BendFrame { o: b.from, u, n, len, arc: b.radius_mm.max(0.0) * b.angle_deg.to_radians().abs() })
    }

    /// Zones a bend moves (never the zone the bend sits in, which is only partly moved).
    pub fn moved_by(&self, b: &Bend) -> BTreeSet<String> {
        if let Some(m) = &b.moves {
            return m.iter().cloned().collect();
        }
        let Some(f) = self.frame(b) else { return BTreeSet::new() };
        self.zones
            .iter()
            .filter(|z| z.name != b.zone && f.local(geom::centroid(&z.outline)).1 > 0.0)
            .map(|z| z.name.clone())
            .collect()
    }
}

// ---------------------------------------------------------------- checks

/// Every rigid-flex rule: stackups, bend radius (IPC-2223), no via, pad or stiffener in a
/// bend area, tracks square to the bend, bends clear of rigid zones and inside their flex
/// zone, flex layers carried through the rigid zones, parts on flex backed by a stiffener.
pub fn check(rf: &RigidFlex) -> Vec<Issue> {
    let mut out = Vec::new();
    let r = &rf.rules;
    let mut copper: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for z in &rf.zones {
        let Some(s) = z.stackup.resolve() else {
            out.push(Issue::error("stackup_invalid", format!("zone {}: unknown stackup template", z.name)).at("zone", &z.name));
            continue;
        };
        for i in s.validate().into_iter().filter(|i| i.severity == "error") {
            out.push(
                Issue::error("stackup_invalid", format!("zone {}: {} ({})", z.name, i.message, i.code)).at("zone", &z.name),
            );
        }
        copper.insert(&z.name, s.copper_names().into_iter().collect());
    }
    // Flex layers must run on through transitions and rigid zones.
    for f in rf.zones.iter().filter(|z| z.kind == ZoneKind::Flex) {
        let Some(fl) = copper.get(f.name.as_str()) else { continue };
        for z in rf.zones.iter().filter(|z| z.kind != ZoneKind::Flex) {
            let Some(zl) = copper.get(z.name.as_str()) else { continue };
            let missing: Vec<&String> = fl.difference(zl).collect();
            if !missing.is_empty() {
                out.push(
                    Issue::error(
                        "flex_layers_not_in_rigid",
                        format!(
                            "flex zone {} layers {:?} do not continue into {} zone {}",
                            f.name,
                            missing,
                            if z.kind == ZoneKind::Rigid { "rigid" } else { "transition" },
                            z.name
                        ),
                    )
                    .at("zone", &z.name),
                );
            }
        }
    }
    for b in &rf.bends {
        let Some(z) = rf.zone(&b.zone) else {
            out.push(Issue::error("unknown_reference", format!("bend {}: no zone {}", b.name, b.zone)).at("bend", &b.name));
            continue;
        };
        let Some(f) = rf.frame(b) else {
            out.push(Issue::error("bend_degenerate", format!("bend {}: line has no length", b.name)).at("bend", &b.name));
            continue;
        };
        if z.kind != ZoneKind::Flex {
            out.push(Issue::error("bend_outside_flex", format!("bend {} sits in {} which is not a flex zone", b.name, z.name)).at("bend", &b.name));
        } else if !f.area(0.0).iter().all(|p| geom::inside(&z.outline, *p)) {
            out.push(
                Issue::error("bend_outside_flex", format!("bend {}: its bend area leaves flex zone {}", b.name, z.name))
                    .at("bend", &b.name),
            );
        }
        // Radius.
        if let Some((layers, th)) = zone_thickness(z) {
            let m = min_bend_radius(layers, th, b.usage);
            if b.radius_mm + 1e-12 < m.min_radius_mm {
                out.push(
                    Issue::error(
                        "bend_radius_too_small",
                        format!(
                            "bend {}: radius {} mm under the IPC-2223 minimum {} mm ({} layer(s), {} mm thick, {}:1 {})",
                            b.name,
                            crate::fmt_num(b.radius_mm),
                            crate::fmt_num(m.min_radius_mm),
                            layers,
                            crate::fmt_num(th),
                            crate::fmt_num(m.ratio),
                            if b.usage == BendUse::Static { "static" } else { "dynamic" }
                        ),
                    )
                    .at("bend", &b.name),
                );
            }
            if b.usage == BendUse::Dynamic && layers > 2 {
                out.push(
                    Issue::warning("dynamic_multilayer", format!("bend {}: dynamic flexing of {layers} copper layers is not advised", b.name))
                        .at("bend", &b.name),
                );
            }
        }
        let m = r.bend_margin_mm;
        for (i, v) in rf.vias.iter().enumerate() {
            if f.contains(v.at, m + v.drill_mm / 2.0) {
                out.push(
                    Issue::error(
                        "via_in_bend",
                        format!("via {} at ({}, {}) is in the bend area of {}", i + 1, crate::fmt_num(v.at[0]), crate::fmt_num(v.at[1]), b.name),
                    )
                    .at("bend", &b.name)
                    .at("via", (i + 1).to_string()),
                );
            }
        }
        for (i, t) in rf.tracks.iter().enumerate() {
            let hw = t.width_mm / 2.0;
            for w in t.points.windows(2) {
                if !f.crosses(w[0], w[1], m + hw) {
                    continue;
                }
                let d = geom::sub2(w[1], w[0]);
                let l = geom::norm2(d);
                if l < 1e-12 {
                    continue;
                }
                let c = (geom::dot2(d, f.n) / l).abs().clamp(0.0, 1.0);
                let ang = c.acos().to_degrees();
                if ang > r.max_track_angle_deg {
                    out.push(
                        Issue::error(
                            "track_not_perpendicular",
                            format!(
                                "track {} on {} crosses bend {} at {} degrees from square (max {})",
                                i + 1,
                                t.layer,
                                b.name,
                                crate::fmt_num((ang * 10.0).round() / 10.0),
                                crate::fmt_num(r.max_track_angle_deg)
                            ),
                        )
                        .at("bend", &b.name)
                        .at("track", (i + 1).to_string()),
                    );
                    break;
                }
            }
        }
        for p in &rf.components {
            let half = p.size.map(|s| s[0].max(s[1]) / 2.0).unwrap_or(0.0);
            if f.contains(p.at, m + half) {
                out.push(Issue::error("component_in_bend", format!("{} is in the bend area of {}", p.refdes, b.name)).at("bend", &b.name).at("refdes", &p.refdes));
            }
        }
        for zz in &rf.zones {
            for st in &zz.stiffeners {
                let n = st.outline.len();
                let hit = (0..n).any(|k| f.crosses(st.outline[k], st.outline[(k + 1) % n], m))
                    || geom::inside(&st.outline, f.point(f.len / 2.0, f.arc / 2.0));
                if hit {
                    out.push(
                        Issue::error("stiffener_in_bend", format!("{} stiffener of zone {} overlaps the bend area of {}", st.material, zz.name, b.name))
                            .at("bend", &b.name)
                            .at("zone", &zz.name),
                    );
                }
            }
        }
        // Clear of rigid zones.
        let area = f.area(m);
        for rz in rf.zones.iter().filter(|z| z.kind == ZoneKind::Rigid) {
            let d = poly_distance(&area, &rz.outline);
            if d + 1e-9 < r.min_bend_to_rigid_mm {
                out.push(
                    Issue::error(
                        "bend_too_close_to_rigid",
                        format!(
                            "bend {} is {} mm from rigid zone {} (min {} mm)",
                            b.name,
                            crate::fmt_num((d * 1000.0).round() / 1000.0),
                            rz.name,
                            crate::fmt_num(r.min_bend_to_rigid_mm)
                        ),
                    )
                    .at("bend", &b.name)
                    .at("zone", &rz.name),
                );
            }
        }
    }
    // Tracks on layers the flex does not have.
    for f in rf.zones.iter().filter(|z| z.kind == ZoneKind::Flex) {
        let Some(fl) = copper.get(f.name.as_str()) else { continue };
        for (i, t) in rf.tracks.iter().enumerate() {
            if !fl.contains(&t.layer) && t.points.iter().any(|p| geom::inside(&f.outline, *p)) {
                out.push(
                    Issue::error("track_layer_not_in_flex", format!("track {} on {} enters flex zone {} which has no such layer", i + 1, t.layer, f.name))
                        .at("zone", &f.name)
                        .at("track", (i + 1).to_string()),
                );
            }
        }
        for p in &rf.components {
            if geom::inside(&f.outline, p.at) && !f.stiffeners.iter().any(|s| geom::inside(&s.outline, p.at)) {
                out.push(
                    Issue::warning("component_on_flex_unstiffened", format!("{} sits on flex zone {} with no stiffener under it", p.refdes, f.name))
                        .at("zone", &f.name)
                        .at("refdes", &p.refdes),
                );
            }
        }
    }
    out.sort_by_key(|x| x.severity);
    out
}

fn seg_seg(a: P2, b: P2, c: P2, d: P2) -> f64 {
    let o = |p: P2, q: P2, r: P2| geom::cross2(geom::sub2(q, p), geom::sub2(r, p));
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) {
        return 0.0;
    }
    geom::dist_point_segment(a, c, d)
        .min(geom::dist_point_segment(b, c, d))
        .min(geom::dist_point_segment(c, a, b))
        .min(geom::dist_point_segment(d, a, b))
}

/// Distance between two polygons, zero when they overlap.
fn poly_distance(p: &[P2], q: &[P2]) -> f64 {
    if p.iter().any(|x| geom::inside(q, *x)) || q.iter().any(|x| geom::inside(p, *x)) {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    for i in 0..p.len() {
        for j in 0..q.len() {
            best = best.min(seg_seg(p[i], p[(i + 1) % p.len()], q[j], q[(j + 1) % q.len()]));
        }
    }
    best
}

// ---------------------------------------------------------------- fold

/// The rigid transform a bend applies to everything past its arc, in flat board coordinates:
/// rotation by the bend angle about the axis `n x z`, plus the offset of the arc
/// (`r sin(phi)` along the normal, `r (1 - cos(phi))` up or down).
pub fn bend_transform(f: &BendFrame, angle_deg: f64, radius_mm: f64) -> Pose {
    let th = angle_deg.to_radians();
    let phi = th.abs();
    let sg = th.signum();
    let n3: V3 = [f.n[0], f.n[1], 0.0];
    let z: V3 = [0.0, 0.0, 1.0];
    let axis = geom::cross3(n3, z);
    let rot = Pose::rotation(axis, th);
    let o: V3 = [f.o[0], f.o[1], 0.0];
    let start = geom::add3(o, geom::scale3(n3, radius_mm * phi));
    let end = geom::add3(geom::add3(o, geom::scale3(n3, radius_mm * phi.sin())), geom::scale3(z, sg * radius_mm * (1.0 - phi.cos())));
    Pose { r: rot.r, t: geom::sub3(end, rot.rotate(start)) }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ZonePose {
    pub zone: String,
    /// 3 rows of 4: rotation then translation (millimetres), flat board to folded.
    pub matrix: [[f64; 4]; 3],
    pub axis: V3,
    pub angle_deg: f64,
    /// Bends crossed from the base, nearest first.
    pub bends: Vec<String>,
    /// The outline corners after folding.
    pub outline_3d: Vec<V3>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BendState {
    pub bend: String,
    pub arc_length_mm: f64,
    /// Bend axis in the folded assembly (line start, unit direction).
    pub axis_point: V3,
    pub axis_dir: V3,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Folded {
    pub base: String,
    pub rigid: Vec<ZonePose>,
    /// Flex and transition zones keep a pose too when no bend runs through them.
    pub other: Vec<ZonePose>,
    /// Flex zones a bend runs through: deformed, no single pose.
    pub bent_zones: Vec<String>,
    pub bends: Vec<BendState>,
}

/// Folds the board: the pose of each zone after every bend, the base zone fixed.
pub fn fold(rf: &RigidFlex) -> Result<Folded, String> {
    let base = rf.base_zone().ok_or("no zones")?.name.clone();
    let mut info: Vec<(&Bend, BendFrame, BTreeSet<String>, Pose)> = Vec::new();
    for b in &rf.bends {
        let f = rf.frame(b).ok_or(format!("bend {}: line has no length", b.name))?;
        let moved = rf.moved_by(b);
        if moved.contains(&base) {
            return Err(format!("bend {} would move the base zone {base}", b.name));
        }
        info.push((b, f, moved, bend_transform(&f, b.angle_deg, b.radius_mm)));
    }
    // Bend j is nearer the base than bend i when i's line lies on j's moving side.
    let mid = |f: &BendFrame| f.point(f.len / 2.0, 0.0);
    let nearer = |j: usize, i: usize| -> bool { j != i && info[j].1.local(mid(&info[i].1)).1 > 1e-9 };
    let chain = |set: Vec<usize>| -> (Pose, Vec<String>) {
        let mut set = set;
        let rank = |i: usize, set: &[usize]| set.iter().filter(|&&j| nearer(j, i)).count();
        let ranks: Vec<(usize, usize)> = set.iter().map(|&i| (rank(i, &set), i)).collect();
        set.sort_by_key(|i| ranks.iter().find(|r| r.1 == *i).map(|r| r.0).unwrap_or(0));
        let mut p = Pose::IDENTITY;
        for &i in &set {
            p = p.then_after(&info[i].3);
        }
        (p, set.iter().map(|&i| info[i].0.name.clone()).collect())
    };
    let pose_of = |zone: &str| chain((0..info.len()).filter(|&i| info[i].2.contains(zone)).collect());
    let bent: BTreeSet<&str> = rf.bends.iter().map(|b| b.zone.as_str()).collect();
    let mut rigid = Vec::new();
    let mut other = Vec::new();
    for z in &rf.zones {
        if bent.contains(z.name.as_str()) {
            continue;
        }
        let (p, bends) = pose_of(&z.name);
        let (axis, angle) = p.axis_angle();
        let zp = ZonePose {
            zone: z.name.clone(),
            matrix: p.rows().map(|r| r.map(geom::tidy)),
            axis: geom::tidy3(axis),
            angle_deg: geom::tidy(angle),
            bends,
            outline_3d: z.outline.iter().map(|q| geom::tidy3(p.apply([q[0], q[1], 0.0]))).collect(),
        };
        if z.kind == ZoneKind::Rigid { rigid.push(zp) } else { other.push(zp) }
    }
    // Each bend axis is carried by the bends nearer the base.
    let mut bends = Vec::new();
    for (i, (b, f, _, _)) in info.iter().enumerate() {
        let (p, _) = chain((0..info.len()).filter(|&j| nearer(j, i)).collect());
        bends.push(BendState {
            bend: b.name.clone(),
            arc_length_mm: geom::tidy(f.arc),
            axis_point: geom::tidy3(p.apply([f.o[0], f.o[1], 0.0])),
            axis_dir: geom::tidy3(p.rotate([f.u[0], f.u[1], 0.0])),
        });
    }
    Ok(Folded { base, rigid, other, bent_zones: bent.into_iter().map(String::from).collect(), bends })
}
