//! 2.5-axis operations: facing, pocket, contour, drilling, chamfer.
//!
//! Milling direction: with the spindle turning clockwise (M3), climb milling keeps the material
//! on the right of the travel. A shrunk offset loop (pocket, inside contour) runs that way
//! naturally; a grown one (outside contour) is reversed for climb.

use crate::geom::{bbox, boundary_dist, inside, offset, Loop, Profile, P2, P3};
use crate::path::{CompSide, PathBuilder, Toolpath};
use crate::tool::{Tool, ToolKind};
use crate::{finite, invalid, non_negative, positive, Result};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

fn d_clear() -> f64 {
    1.0
}
fn d_tol() -> f64 {
    0.01
}
fn d_true() -> bool {
    true
}
fn d_extra() -> f64 {
    0.2
}

/// Tool, speeds and depths shared by the milling operations. Z values are absolute, mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    pub tool: Tool,
    /// Spindle speed, rev/min.
    pub rpm: f64,
    /// Cutting feed, mm/min.
    pub feed: f64,
    /// Plunge and ramp feed, mm/min.
    pub plunge: f64,
    /// Top of the material for this operation.
    pub top: f64,
    /// Final depth (tool tip).
    pub bottom: f64,
    /// Largest step down between depth passes.
    pub stepdown: f64,
    /// Safe height for rapids.
    pub safe_z: f64,
    /// Rapids stop this far above material already cut.
    #[serde(default = "d_clear")]
    pub clearance: f64,
    #[serde(default)]
    pub coolant: bool,
    /// Chord tolerance of the arcs in offsets, mm.
    #[serde(default = "d_tol")]
    pub tolerance: f64,
}

impl Cut {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tool: Tool,
        rpm: f64,
        feed: f64,
        plunge: f64,
        top: f64,
        bottom: f64,
        stepdown: f64,
        safe_z: f64,
    ) -> Cut {
        Cut {
            tool,
            rpm,
            feed,
            plunge,
            top,
            bottom,
            stepdown,
            safe_z,
            clearance: 1.0,
            coolant: false,
            tolerance: 0.01,
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.tool.validate()?;
        positive("rpm", self.rpm)?;
        positive("feed", self.feed)?;
        positive("plunge", self.plunge)?;
        positive("stepdown", self.stepdown)?;
        positive("tolerance", self.tolerance)?;
        finite("top", self.top)?;
        finite("bottom", self.bottom)?;
        finite("clearance", self.clearance)?;
        if self.bottom > self.top {
            return invalid("bottom is above top");
        }
        if self.safe_z < self.top + self.clearance {
            return invalid("safe_z must be at least clearance above top");
        }
        if self.top - self.bottom > self.tool.flute_length + 1e-9 {
            return invalid(format!(
                "depth {} mm is more than the flute length {} mm",
                self.top - self.bottom,
                self.tool.flute_length
            ));
        }
        Ok(())
    }

    /// Depth passes from the top down to the bottom, evenly spread, none deeper than stepdown.
    pub fn levels(&self) -> Vec<f64> {
        depth_levels(self.top, self.bottom, self.stepdown)
    }

    fn builder(&self) -> PathBuilder {
        PathBuilder::new(self.safe_z, self.feed, self.plunge)
    }

    fn toolpath(&self, name: &str, b: PathBuilder, warnings: Vec<String>) -> Toolpath {
        Toolpath {
            name: name.into(),
            tool: self.tool.clone(),
            rpm: self.rpm,
            coolant: self.coolant,
            moves: b.finish(),
            compensation: None,
            warnings,
        }
    }
}

/// Depth passes from `top` to `bottom`, none deeper than `step`.
pub fn depth_levels(top: f64, bottom: f64, step: f64) -> Vec<f64> {
    let depth = top - bottom;
    if depth <= 1e-12 {
        return vec![bottom];
    }
    let n = (depth / step - 1e-9).ceil().max(1.0) as usize;
    (1..=n)
        .map(|i| {
            if i == n {
                bottom
            } else {
                top - depth * i as f64 / n as f64
            }
        })
        .collect()
}

/// How the tool goes down into the material.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Entry {
    /// Straight down at the plunge feed.
    Plunge,
    /// Ramp along the path at `angle` degrees.
    Ramp { angle: f64 },
    /// Helix of `radius` mm at `angle` degrees (pockets; elsewhere a ramp).
    Helix { radius: f64, angle: f64 },
}

impl Default for Entry {
    fn default() -> Self {
        Entry::Ramp { angle: 3.0 }
    }
}

impl Entry {
    fn validate(&self, tool: &Tool) -> Result<()> {
        match self {
            Entry::Plunge => Ok(()),
            Entry::Ramp { angle } => angle_ok(*angle),
            Entry::Helix { radius, angle } => {
                angle_ok(*angle)?;
                positive("helix radius", *radius)?;
                if *radius >= tool.radius() * 0.999 {
                    return invalid(
                        "helix radius must be smaller than the tool radius (no core left)",
                    );
                }
                Ok(())
            }
        }
    }
}

fn angle_ok(a: f64) -> Result<()> {
    if a.is_finite() && a > 0.0 && a <= 90.0 {
        Ok(())
    } else {
        invalid("entry angle must be in (0, 90] degrees")
    }
}

/// Arc-length walk along a closed loop (two points make a there-and-back line).
struct Walker {
    pts: Vec<P2>,
    cum: Vec<f64>,
    perim: f64,
}

impl Walker {
    fn new(pts: &[P2]) -> Walker {
        let n = pts.len();
        let mut cum = Vec::with_capacity(n + 1);
        let mut s = 0.0;
        for i in 0..n {
            cum.push(s);
            s += pts[i].dist(pts[(i + 1) % n]);
        }
        cum.push(s);
        Walker {
            pts: pts.to_vec(),
            cum,
            perim: s,
        }
    }

    fn at(&self, s: f64) -> P2 {
        if self.perim <= 0.0 {
            return self.pts[0];
        }
        let mut s = s.rem_euclid(self.perim);
        if !(s > 0.0 && s < self.perim) {
            s = 0.0;
        }
        let n = self.pts.len();
        let i = self
            .cum
            .partition_point(|c| *c <= s)
            .saturating_sub(1)
            .min(n - 1);
        let l = self.cum[i + 1] - self.cum[i];
        let t = if l > 0.0 { (s - self.cum[i]) / l } else { 0.0 };
        self.pts[i].lerp(self.pts[(i + 1) % n], t)
    }

    /// Positions of the vertices strictly between `s0` and `s1` (any number of laps).
    fn vertices_between(&self, s0: f64, s1: f64) -> Vec<f64> {
        let mut out = Vec::new();
        if self.perim <= 0.0 {
            return out;
        }
        let mut lap = (s0 / self.perim).floor();
        let n = self.pts.len();
        'outer: loop {
            for i in 0..n {
                let s = lap * self.perim + self.cum[i];
                if s >= s1 - 1e-9 {
                    break 'outer;
                }
                if s > s0 + 1e-9 {
                    out.push(s);
                }
            }
            lap += 1.0;
        }
        out
    }

    /// Feeds along the loop from `s0` to `s1` (the tool is at `s0`), z given by `zf`, with a
    /// vertical step at each break.
    fn walk(&self, b: &mut PathBuilder, s0: f64, s1: f64, zf: &dyn Fn(f64) -> f64, breaks: &[f64]) {
        let mut ss: Vec<(f64, bool)> = self
            .vertices_between(s0, s1)
            .into_iter()
            .map(|s| (s, false))
            .collect();
        for &k in breaks {
            if k > s0 + 1e-9 && k < s1 - 1e-9 {
                ss.push((k, true));
            }
        }
        ss.push((s1, false));
        ss.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (s, brk) in ss {
            let p = self.at(s);
            if brk {
                b.feed_to(P3::at(p, zf(s - 1e-7)));
                b.feed_to(P3::at(p, zf(s + 1e-7)));
            } else {
                b.feed_to(P3::at(p, zf(s)));
            }
        }
    }
}

/// Tabs left on the last passes of a contour to hold the part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tabs {
    /// Tabs per loop, spread evenly.
    pub count: usize,
    /// Tab width along the profile, mm.
    pub width: f64,
    /// Tab height above the bottom, mm.
    pub height: f64,
}

/// Tab floor along a loop: z under which the tool may not go at position `s`.
struct TabFloor {
    centers: Vec<f64>,
    half: f64,
    perim: f64,
    top: f64,
    active: bool,
}

impl TabFloor {
    fn none() -> TabFloor {
        TabFloor {
            centers: Vec::new(),
            half: 0.0,
            perim: 1.0,
            top: f64::NEG_INFINITY,
            active: false,
        }
    }

    fn new(tabs: &Tabs, perim: f64, tool_r: f64, top: f64) -> TabFloor {
        let n = tabs.count;
        let centers = (0..n)
            .map(|k| (k as f64 + 0.5) * perim / n as f64)
            .collect();
        TabFloor {
            centers,
            half: tabs.width * 0.5 + tool_r,
            perim,
            top,
            active: n > 0,
        }
    }

    fn floor(&self, s: f64) -> f64 {
        if !self.active {
            return f64::NEG_INFINITY;
        }
        for c in &self.centers {
            let d = (s - c).rem_euclid(self.perim);
            if d <= self.half || d >= self.perim - self.half {
                return self.top;
            }
        }
        f64::NEG_INFINITY
    }

    fn breaks(&self, s0: f64, s1: f64) -> Vec<f64> {
        let mut out = Vec::new();
        if !self.active {
            return out;
        }
        let k0 = (s0 / self.perim).floor() as i64 - 1;
        let k1 = (s1 / self.perim).ceil() as i64 + 1;
        for k in k0..=k1 {
            for c in &self.centers {
                for e in [c - self.half, c + self.half] {
                    let s = e + k as f64 * self.perim;
                    if s > s0 && s < s1 {
                        out.push(s);
                    }
                }
            }
        }
        out
    }
}

/// Where the tool centre may go: inside `loops`, at least `min_dist` from their boundary.
struct Room<'a> {
    loops: &'a [Loop],
    min_dist: f64,
    step: f64,
}

impl Room<'_> {
    fn ok(&self, p: P2) -> bool {
        inside(self.loops, p) && boundary_dist(self.loops, p) >= self.min_dist - 1e-6
    }

    fn link_ok(&self, a: P2, b: P2) -> bool {
        let n = (a.dist(b) / self.step).ceil().max(1.0) as usize;
        (0..=n).all(|i| self.ok(a.lerp(b, i as f64 / n as f64)))
    }

    /// Helix centres that fit (sample grid), for entries.
    fn helix_sites(&self, radius: f64) -> Vec<P2> {
        let (lo, hi) = bbox(self.loops);
        let sp = (radius.max(self.step)).max((hi.x - lo.x).max(hi.y - lo.y) / 200.0);
        let mut out = Vec::new();
        let mut y = lo.y + sp * 0.5;
        while y < hi.y {
            let mut x = lo.x + sp * 0.5;
            while x < hi.x {
                let p = P2::new(x, y);
                if inside(self.loops, p)
                    && boundary_dist(self.loops, p) >= self.min_dist + radius + 1e-6
                {
                    out.push(p);
                }
                x += sp;
            }
            y += sp;
        }
        out
    }
}

struct Ctx<'a> {
    entry: Entry,
    room: Option<Room<'a>>,
    sites: Option<Vec<P2>>,
    climb: bool,
    tol: f64,
    clearance: f64,
}

impl Ctx<'_> {
    /// Goes down from `z_from` to `z_to` and ends at the walker's start (s = 0).
    fn enter(&mut self, b: &mut PathBuilder, w: &Walker, z_from: f64, z_to: f64, tabs: &TabFloor) {
        let target = w.at(0.0);
        let mut angle = match self.entry {
            Entry::Plunge => 90.0,
            Entry::Ramp { angle } => angle,
            Entry::Helix { angle, .. } => angle,
        };
        if let (Entry::Helix { radius, angle: ha }, Some(room)) = (&self.entry, &self.room) {
            let sites = self.sites.get_or_insert_with(|| room.helix_sites(*radius));
            let mut best: Option<(f64, P2)> = None;
            for &c in sites.iter() {
                let d = c.dist(target);
                if best.is_none_or(|(bd, _)| d < bd) {
                    let end = helix_end(c, *radius, z_from, z_to, *ha);
                    if room.link_ok(end, target) {
                        best = Some((d, c));
                    }
                }
            }
            if let Some((_, c)) = best {
                helix(b, c, *radius, z_from, z_to, *ha, self.climb, self.tol);
                b.feed_to(P3::at(target, z_to));
                return;
            }
            angle = *ha;
        }
        let dz = z_from - z_to;
        if angle >= 89.999 || dz <= 1e-9 || w.perim <= 1e-9 {
            b.travel(target, z_from.max(tabs.floor(0.0) + self.clearance));
            b.plunge_to(P3::at(target, z_to.max(tabs.floor(0.0))));
            return;
        }
        let lr = dz / angle.to_radians().tan();
        let s0 = -lr;
        let start = w.at(s0);
        b.travel(start, z_from.max(tabs.floor(s0) + self.clearance));
        let ramp = |s: f64| (z_to + dz * (-s / lr).clamp(0.0, 1.0)).max(tabs.floor(s));
        b.feed_to(P3::at(start, ramp(s0)));
        w.walk(b, s0, 0.0, &ramp, &tabs.breaks(s0, 0.0));
    }
}

fn helix_turns(radius: f64, dz: f64, angle: f64) -> f64 {
    let pitch = TAU * radius * angle.to_radians().tan();
    if pitch <= 1e-12 {
        0.0
    } else {
        dz / pitch
    }
}

fn helix_end(c: P2, radius: f64, z_from: f64, z_to: f64, angle: f64) -> P2 {
    let phi = TAU * helix_turns(radius, z_from - z_to, angle);
    c + P2::new(radius, 0.0).rotate(phi)
}

/// Helix down around `c` then one full turn at the bottom; counter-clockwise for climb.
#[allow(clippy::too_many_arguments)]
fn helix(
    b: &mut PathBuilder,
    c: P2,
    radius: f64,
    z_from: f64,
    z_to: f64,
    angle: f64,
    climb: bool,
    tol: f64,
) {
    let dz = (z_from - z_to).max(0.0);
    let phi_down = TAU * helix_turns(radius, dz, angle);
    let step = (2.0 * (1.0 - (tol / radius).min(1.0)).acos()).clamp(TAU / 360.0, TAU / 16.0);
    let sign = if climb { 1.0 } else { -1.0 };
    let total = phi_down + TAU;
    let n = (total / step).ceil().max(1.0) as usize;
    b.travel(c + P2::new(radius, 0.0), z_from);
    for i in 1..=n {
        let phi = total * i as f64 / n as f64;
        let z = if phi >= phi_down {
            z_to
        } else {
            z_from - dz * phi / phi_down.max(1e-12)
        };
        // Down at the helix angle: honour the plunge feed on the way down.
        b.plunge_to(P3::at(c + P2::new(radius, 0.0).rotate(sign * phi), z));
    }
    // The last full turn is cutting, not plunging.
    if let Some(last) = b.moves.last_mut() {
        last.feed = b.feed;
    }
}

/// Orders loops nearest-first from `from`, each rotated to start at its vertex nearest the
/// previous end (unless `keep_start`).
fn order_loops(loops: Vec<Loop>, from: P2, keep_start: bool) -> Vec<Loop> {
    let mut left = loops;
    let mut out = Vec::new();
    let mut cur = from;
    while !left.is_empty() {
        let (mut bi, mut bj, mut bd) = (0, 0, f64::INFINITY);
        for (i, l) in left.iter().enumerate() {
            for (j, p) in l.iter().enumerate() {
                if keep_start && j > 0 {
                    break;
                }
                let d = p.dist(cur);
                if d < bd {
                    (bi, bj, bd) = (i, j, d);
                }
            }
        }
        let mut l = left.swap_remove(bi);
        l.rotate_left(bj);
        cur = l[0];
        out.push(l);
    }
    out
}

fn mill_tool(tool: &Tool) -> Result<()> {
    match tool.kind {
        ToolKind::Flat | ToolKind::Ball | ToolKind::Bull { .. } => Ok(()),
        _ => invalid(format!(
            "{} cannot mill: use a flat, ball or bull nose end mill",
            tool.name
        )),
    }
}

/// Pocket clearing strategy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PocketStrategy {
    /// Successive offsets of the boundary, inside out.
    #[default]
    Offset,
    /// Rows along X, then one lap along the walls.
    Zigzag,
}

/// Pocket: clears the inside of a profile (holes are islands left standing).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PocketParams {
    pub profile: Profile,
    pub cut: Cut,
    /// Distance between passes, mm (at most the tool radius, so nothing is left).
    pub stepover: f64,
    #[serde(default)]
    pub strategy: PocketStrategy,
    #[serde(default)]
    pub entry: Entry,
    /// Material left on the walls, mm.
    #[serde(default)]
    pub stock_to_leave: f64,
    #[serde(default = "d_true")]
    pub climb: bool,
}

/// Pocket toolpath.
pub fn pocket(p: &PocketParams) -> Result<Toolpath> {
    p.profile.validate()?;
    p.cut.validate()?;
    mill_tool(&p.cut.tool)?;
    p.entry.validate(&p.cut.tool)?;
    positive("stepover", p.stepover)?;
    non_negative("stock_to_leave", p.stock_to_leave)?;
    let cut = &p.cut;
    let r = cut.tool.radius();
    let mut warnings = Vec::new();
    let mut s = p.stepover;
    if s > r {
        warnings.push(format!(
            "stepover {s} mm cut to the tool radius {r} mm so the pocket is fully cleared"
        ));
        s = r;
    }
    let loops = p.profile.loops();
    let d0 = r + p.stock_to_leave;
    let tol = cut.tolerance;
    let mut ctx = Ctx {
        entry: p.entry.clone(),
        room: Some(Room {
            loops: &loops,
            min_dist: d0,
            step: (r * 0.2).max(0.05),
        }),
        sites: None,
        climb: p.climb,
        tol,
        clearance: cut.clearance,
    };
    let mut b = cut.builder();
    let none = TabFloor::none();
    let orient = |mut l: Loop| {
        if !p.climb {
            l.reverse();
        }
        l
    };
    match p.strategy {
        PocketStrategy::Offset => {
            let mut rings: Vec<Vec<Loop>> = Vec::new();
            loop {
                let off = offset(&loops, -(d0 + rings.len() as f64 * s), tol);
                if off.is_empty() || rings.len() > 10_000 {
                    break;
                }
                rings.push(off.into_iter().map(orient).collect());
            }
            if rings.is_empty() {
                return invalid("the tool does not fit in the pocket");
            }
            let mut z_prev = cut.top;
            for z in cut.levels() {
                for level in rings.iter().rev() {
                    let from = b.pos.map(|q| q.xy()).unwrap_or(level[0][0]);
                    for ring in order_loops(level.clone(), from, false) {
                        let w = Walker::new(&ring);
                        let here = b.pos;
                        let linked = matches!(here, Some(q) if (q.z - z).abs() < 1e-9 && ctx.room.as_ref().unwrap().link_ok(q.xy(), ring[0]));
                        if linked {
                            b.feed_to(P3::at(ring[0], z));
                        } else {
                            ctx.enter(&mut b, &w, z_prev + cut.clearance, z, &none);
                        }
                        w.walk(&mut b, 0.0, w.perim, &|_| z, &[]);
                    }
                }
                z_prev = z;
            }
        }
        PocketStrategy::Zigzag => {
            let centre = offset(&loops, -d0, tol);
            if centre.is_empty() {
                return invalid("the tool does not fit in the pocket");
            }
            let chains = zigzag_chains(&centre, s, ctx.room.as_ref().unwrap());
            let laps: Vec<Loop> = centre.iter().cloned().map(orient).collect();
            let mut z_prev = cut.top;
            for z in cut.levels() {
                for ch in &chains {
                    let w = Walker::new(&[ch[0].0, ch[0].1]);
                    ctx.enter(&mut b, &w, z_prev + cut.clearance, z, &none);
                    for &(a, e) in ch {
                        b.feed_to(P3::at(a, z));
                        b.feed_to(P3::at(e, z));
                    }
                }
                let from = b.pos.map(|q| q.xy()).unwrap_or(laps[0][0]);
                for ring in order_loops(laps.clone(), from, false) {
                    let w = Walker::new(&ring);
                    let linked = matches!(b.pos, Some(q) if (q.z - z).abs() < 1e-9 && ctx.room.as_ref().unwrap().link_ok(q.xy(), ring[0]));
                    if linked {
                        b.feed_to(P3::at(ring[0], z));
                    } else {
                        ctx.enter(&mut b, &w, z_prev + cut.clearance, z, &none);
                    }
                    w.walk(&mut b, 0.0, w.perim, &|_| z, &[]);
                }
                z_prev = z;
            }
        }
    }
    Ok(cut.toolpath("pocket", b, warnings))
}

/// Rows of a zigzag over a region, grouped in chains joined by safe links.
fn zigzag_chains(region: &[Loop], step: f64, room: &Room) -> Vec<Vec<(P2, P2)>> {
    let (lo, hi) = bbox(region);
    let n = ((hi.y - lo.y) / step).ceil().max(1.0) as usize;
    let sp = (hi.y - lo.y) / n as f64;
    let mut rows: Vec<(f64, Vec<(f64, f64)>)> = Vec::with_capacity(n);
    for j in 0..n {
        let y = lo.y + (j as f64 + 0.5) * sp;
        let mut xs = Vec::new();
        for l in region {
            let m = l.len();
            for i in 0..m {
                let a = l[i];
                let b = l[(i + 1) % m];
                if (a.y <= y) != (b.y <= y) {
                    xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        rows.push((
            y,
            xs.as_chunks::<2>()
                .0
                .iter()
                .filter(|c| c[1] - c[0] > 1e-6)
                .map(|c| (c[0], c[1]))
                .collect(),
        ));
    }
    chain_rows(&rows, &|a, b| room.link_ok(a, b))
}

/// Groups row intervals `(y, [(x0, x1)])` into zigzag chains: each next row's interval is
/// joined when the straight link from the current end is accepted by `link_ok`.
pub(crate) fn chain_rows(
    rows: &[(f64, Vec<(f64, f64)>)],
    link_ok: &dyn Fn(P2, P2) -> bool,
) -> Vec<Vec<(P2, P2)>> {
    let n = rows.len();
    let mut used: Vec<Vec<bool>> = rows.iter().map(|r| vec![false; r.1.len()]).collect();
    let mut chains = Vec::new();
    while let Some((j0, i0)) = (0..n).find_map(|j| used[j].iter().position(|u| !u).map(|i| (j, i)))
    {
        let mut chain = Vec::new();
        let (mut j, mut i) = (j0, i0);
        let mut fwd = true;
        loop {
            used[j][i] = true;
            let y = rows[j].0;
            let (x0, x1) = rows[j].1[i];
            let (a, e) = if fwd {
                (P2::new(x0, y), P2::new(x1, y))
            } else {
                (P2::new(x1, y), P2::new(x0, y))
            };
            chain.push((a, e));
            if j + 1 >= n {
                break;
            }
            let y1 = rows[j + 1].0;
            let mut next: Option<(usize, f64)> = None;
            for (k, &(u0, u1)) in rows[j + 1].1.iter().enumerate() {
                if used[j + 1][k] {
                    continue;
                }
                let near = if fwd {
                    P2::new(u1, y1)
                } else {
                    P2::new(u0, y1)
                };
                let d = near.dist(e);
                if next.is_none_or(|(_, bd)| d < bd) && link_ok(e, near) {
                    next = Some((k, d));
                }
            }
            match next {
                Some((k, _)) => {
                    j += 1;
                    i = k;
                    fwd = !fwd;
                }
                None => break,
            }
        }
        chains.push(chain);
    }
    chains
}

/// Goes down from `z_from` to `z_to` with `entry` (a helix becomes a ramp) along the line
/// `a e` and ends at `a`.
pub(crate) fn enter_line(
    b: &mut PathBuilder,
    a: P2,
    e: P2,
    z_from: f64,
    z_to: f64,
    entry: &Entry,
    clearance: f64,
) {
    let entry = match entry {
        Entry::Helix { angle, .. } => Entry::Ramp { angle: *angle },
        other => other.clone(),
    };
    let mut ctx = Ctx {
        entry,
        room: None,
        sites: None,
        climb: true,
        tol: 0.01,
        clearance,
    };
    let w = Walker::new(&[a, e]);
    ctx.enter(b, &w, z_from, z_to, &TabFloor::none());
}

/// Side of the profile the tool runs on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Outside the outer boundary and inside the holes: cuts the part out.
    #[default]
    Outside,
    /// Inside the outer boundary: cuts an opening out.
    Inside,
    /// On the profile (engraving).
    On,
}

/// Radius compensation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compensation {
    /// The path is offset here (CAM side).
    #[default]
    Computer,
    /// The path is the profile and the controller offsets it (G41/G42), with a lead-in.
    Control,
}

/// Contour: follows a profile at the tool radius, with tabs on the last passes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContourParams {
    pub profile: Profile,
    pub cut: Cut,
    #[serde(default)]
    pub side: Side,
    #[serde(default)]
    pub compensation: Compensation,
    #[serde(default = "d_true")]
    pub climb: bool,
    #[serde(default)]
    pub tabs: Option<Tabs>,
    #[serde(default)]
    pub entry: Entry,
    #[serde(default)]
    pub stock_to_leave: f64,
}

/// Contour toolpath.
pub fn contour(p: &ContourParams) -> Result<Toolpath> {
    p.profile.validate()?;
    p.cut.validate()?;
    mill_tool(&p.cut.tool)?;
    p.entry.validate(&p.cut.tool)?;
    non_negative("stock_to_leave", p.stock_to_leave)?;
    let cut = &p.cut;
    let r = cut.tool.radius();
    let tol = cut.tolerance;
    let mut warnings = Vec::new();
    let sign = match p.side {
        Side::Outside | Side::On => 1.0,
        Side::Inside => -1.0,
    };
    let control = p.compensation == Compensation::Control;
    let dist = match (p.side, control) {
        (Side::On, _) => 0.0,
        (_, true) => sign * p.stock_to_leave,
        (_, false) => sign * (r + p.stock_to_leave),
    };
    if control && p.side == Side::On {
        return invalid("control compensation needs an inside or outside contour");
    }
    let base = p.profile.loops();
    let mut loops = offset(&base, dist, tol);
    if loops.is_empty() {
        return invalid("the tool does not fit inside the profile");
    }
    // Grown loops run conventional naturally, shrunk ones climb.
    let reverse = if sign > 0.0 { p.climb } else { !p.climb };
    if reverse {
        for l in &mut loops {
            l.reverse();
        }
    }
    let tab_top = p.tabs.as_ref().map(|t| cut.bottom + t.height);
    if let Some(t) = &p.tabs {
        positive("tab width", t.width)?;
        positive("tab height", t.height)?;
        if t.count == 0 {
            warnings.push("tabs asked with a count of zero: none left".into());
        }
    }
    let entry = if matches!(p.entry, Entry::Helix { .. }) {
        warnings.push("helix entry is for pockets: the contour ramps along the profile".into());
        match p.entry {
            Entry::Helix { angle, .. } => Entry::Ramp { angle },
            _ => unreachable!(),
        }
    } else {
        p.entry.clone()
    };
    let mut ctx = Ctx {
        entry,
        room: None,
        sites: None,
        climb: p.climb,
        tol,
        clearance: cut.clearance,
    };
    let mut b = cut.builder();
    let loops = order_loops(loops, P2::new(0.0, 0.0), true);
    let mut z_prev = cut.top;
    for z in cut.levels() {
        for l in &loops {
            let w = Walker::new(l);
            let tabs = match (&p.tabs, tab_top) {
                (Some(t), Some(tt)) if z < tt - 1e-9 && tt < cut.top => {
                    TabFloor::new(t, w.perim, r, tt)
                }
                _ => TabFloor::none(),
            };
            if control {
                // Lead-in square to the first edge, on the tool side.
                let t0 = (l[1] - l[0]).norm();
                let tool_side = if reverse == (sign > 0.0) {
                    t0.perp()
                } else {
                    -t0.perp()
                };
                let lead = l[0] + tool_side * (2.0 * r);
                b.travel(lead, z_prev + cut.clearance);
                b.plunge_to(P3::at(lead, z));
                b.feed_to(P3::at(l[0], z.max(tabs.floor(0.0))));
                w.walk(
                    &mut b,
                    0.0,
                    w.perim,
                    &|s| z.max(tabs.floor(s)),
                    &tabs.breaks(0.0, w.perim),
                );
                b.feed_to(P3::at(lead, z.max(tabs.floor(0.0))));
                b.retract();
            } else {
                ctx.enter(&mut b, &w, z_prev + cut.clearance, z, &tabs);
                w.walk(
                    &mut b,
                    0.0,
                    w.perim,
                    &|s| z.max(tabs.floor(s)),
                    &tabs.breaks(0.0, w.perim),
                );
                b.retract();
            }
        }
        z_prev = z;
    }
    let mut tp = cut.toolpath("contour", b, warnings);
    if control {
        tp.compensation = Some(if p.climb {
            CompSide::Left
        } else {
            CompSide::Right
        });
        tp.warnings.push("control compensation: the moves are the profile; the simulation shows the uncompensated path".into());
    }
    Ok(tp)
}

/// Facing: zigzag over a rectangle of the stock, the tool running off every edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceParams {
    pub min: P2,
    pub max: P2,
    pub cut: Cut,
    pub stepover: f64,
}

/// Facing toolpath.
pub fn face(p: &FaceParams) -> Result<Toolpath> {
    p.cut.validate()?;
    mill_tool(&p.cut.tool)?;
    positive("stepover", p.stepover)?;
    if !(p.max.x > p.min.x && p.max.y > p.min.y) {
        return invalid("face rectangle is empty");
    }
    let cut = &p.cut;
    let r = cut.tool.radius();
    let mut warnings = Vec::new();
    let mut s = p.stepover;
    let flat = match cut.tool.kind {
        ToolKind::Bull { corner_radius } => r - corner_radius,
        ToolKind::Ball => 0.0,
        _ => r,
    };
    if flat <= 0.0 {
        warnings.push("facing with a ball end mill leaves scallops".into());
    }
    let smax = (2.0 * flat.max(r * 0.2)) * 0.95;
    if s > smax {
        warnings.push(format!(
            "stepover {s} mm cut to {smax:.3} mm so the rows overlap"
        ));
        s = smax;
    }
    let x0 = p.min.x - r - cut.clearance;
    let x1 = p.max.x + r + cut.clearance;
    let n = ((p.max.y - p.min.y) / s).ceil().max(1.0) as usize;
    let mut b = cut.builder();
    for z in cut.levels() {
        for j in 0..=n {
            let y = p.min.y + (p.max.y - p.min.y) * j as f64 / n as f64;
            let (a, e) = if j % 2 == 0 { (x0, x1) } else { (x1, x0) };
            if j == 0 {
                b.travel(P2::new(a, y), z);
            } else {
                b.feed_to(P3::new(a, y, z));
            }
            b.feed_to(P3::new(e, y, z));
        }
        b.retract();
    }
    Ok(cut.toolpath("face", b, warnings))
}

/// Drilling: simple or with pecking (full retract to clear the chips).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrillParams {
    pub points: Vec<P2>,
    pub tool: Tool,
    pub rpm: f64,
    /// Drilling feed, mm/min.
    pub feed: f64,
    /// Top of the material.
    pub top: f64,
    /// Depth of the tip.
    pub bottom: f64,
    /// Peck depth, mm (none: one go).
    #[serde(default)]
    pub peck: Option<f64>,
    pub safe_z: f64,
    /// Retract plane above the top, mm.
    #[serde(default = "d_clear")]
    pub clearance: f64,
    #[serde(default)]
    pub coolant: bool,
}

/// Drilling toolpath.
pub fn drill(p: &DrillParams) -> Result<Toolpath> {
    p.tool.validate()?;
    positive("rpm", p.rpm)?;
    positive("feed", p.feed)?;
    finite("top", p.top)?;
    finite("bottom", p.bottom)?;
    if p.points.is_empty() || p.points.iter().any(|q| !q.is_finite()) {
        return invalid("drilling needs at least one finite point");
    }
    if p.bottom >= p.top {
        return invalid("bottom must be below top");
    }
    if p.safe_z < p.top + p.clearance {
        return invalid("safe_z must be at least clearance above top");
    }
    if p.top - p.bottom > p.tool.flute_length {
        return invalid("hole deeper than the flute length");
    }
    let mut warnings = Vec::new();
    match p.tool.kind {
        ToolKind::Drill { .. } => {}
        ToolKind::Flat => {
            warnings.push("drilling with a flat end mill: it must be centre cutting".into())
        }
        _ => return invalid("drilling needs a drill or a flat end mill"),
    }
    if let Some(q) = p.peck {
        positive("peck", q)?;
    }
    let rplane = p.top + p.clearance;
    let mut b = PathBuilder::new(p.safe_z, p.feed, p.feed);
    let mut left = p.points.clone();
    let mut cur = P2::new(0.0, 0.0);
    while !left.is_empty() {
        let i = (0..left.len())
            .min_by(|&i, &j| left[i].dist(cur).total_cmp(&left[j].dist(cur)))
            .unwrap();
        let pt = left.swap_remove(i);
        cur = pt;
        b.travel(pt, rplane);
        match p.peck {
            None => b.plunge_to(P3::at(pt, p.bottom)),
            Some(q) => {
                let mut depth = p.top;
                let mut first = true;
                while depth > p.bottom + 1e-9 {
                    let next = (depth - q).max(p.bottom);
                    if !first {
                        b.rapid(P3::at(pt, (depth + 0.5).min(rplane)));
                    }
                    b.plunge_to(P3::at(pt, next));
                    b.rapid(P3::at(pt, rplane));
                    depth = next;
                    first = false;
                }
            }
        }
        b.rapid(P3::at(pt, rplane));
    }
    Ok(Toolpath {
        name: if p.peck.is_some() {
            "drill_peck".into()
        } else {
            "drill".into()
        },
        tool: p.tool.clone(),
        rpm: p.rpm,
        coolant: p.coolant,
        moves: b.finish(),
        compensation: None,
        warnings,
    })
}

/// Chamfer of the top edges of a profile with a V (chamfer) mill.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChamferParams {
    pub profile: Profile,
    pub tool: Tool,
    pub rpm: f64,
    pub feed: f64,
    pub plunge: f64,
    /// Top of the edge.
    pub top: f64,
    /// Chamfer width (horizontal leg), mm.
    pub width: f64,
    /// Outside: the edges of the outer boundary from outside (and holes from inside).
    #[serde(default)]
    pub side: Side,
    pub safe_z: f64,
    #[serde(default = "d_clear")]
    pub clearance: f64,
    /// The tip goes this much below the chamfer, mm.
    #[serde(default = "d_extra")]
    pub extra_depth: f64,
    #[serde(default = "d_true")]
    pub climb: bool,
    #[serde(default = "d_tol")]
    pub tolerance: f64,
    #[serde(default)]
    pub coolant: bool,
}

/// Chamfer toolpath: with half angle a and tip radius rt, the tip goes to
/// `width / tan a + extra` below the top and the path runs `R0 - width` from the edge, where
/// `R0` is the cone radius at the top.
pub fn chamfer(p: &ChamferParams) -> Result<Toolpath> {
    p.profile.validate()?;
    p.tool.validate()?;
    positive("width", p.width)?;
    positive("rpm", p.rpm)?;
    positive("feed", p.feed)?;
    positive("plunge", p.plunge)?;
    non_negative("extra_depth", p.extra_depth)?;
    let ToolKind::Chamfer {
        angle,
        tip_diameter,
    } = p.tool.kind
    else {
        return invalid("chamfer needs a chamfer mill");
    };
    if p.side == Side::On {
        return invalid("chamfer needs an inside or outside side");
    }
    let ta = (angle.to_radians() * 0.5).tan();
    let depth = p.width / ta + p.extra_depth;
    let r0 = tip_diameter * 0.5 + depth * ta;
    if r0 > p.tool.radius() + 1e-9 {
        return invalid(format!(
            "chamfer too wide for this tool: needs a cone radius of {r0:.3} mm at the top"
        ));
    }
    if depth > p.tool.flute_length {
        return invalid("chamfer deeper than the flute length");
    }
    let o = r0 - p.width;
    let cut = Cut {
        tool: p.tool.clone(),
        rpm: p.rpm,
        feed: p.feed,
        plunge: p.plunge,
        top: p.top,
        bottom: p.top - depth,
        stepdown: depth + 1.0,
        safe_z: p.safe_z,
        clearance: p.clearance,
        coolant: p.coolant,
        tolerance: p.tolerance,
    };
    if p.safe_z < p.top + p.clearance {
        return invalid("safe_z must be at least clearance above top");
    }
    let sign = if p.side == Side::Outside { 1.0 } else { -1.0 };
    let mut loops = offset(&p.profile.loops(), sign * o, p.tolerance);
    if loops.is_empty() {
        return invalid("the chamfer path vanishes inside the profile");
    }
    let reverse = if sign > 0.0 { p.climb } else { !p.climb };
    if reverse {
        for l in &mut loops {
            l.reverse();
        }
    }
    let mut ctx = Ctx {
        entry: Entry::Ramp { angle: 10.0 },
        room: None,
        sites: None,
        climb: p.climb,
        tol: p.tolerance,
        clearance: p.clearance,
    };
    let mut b = cut.builder();
    let z = cut.bottom;
    for l in order_loops(loops, P2::new(0.0, 0.0), true) {
        let w = Walker::new(&l);
        ctx.enter(&mut b, &w, p.top + p.clearance, z, &TabFloor::none());
        w.walk(&mut b, 0.0, w.perim, &|_| z, &[]);
        b.retract();
    }
    Ok(cut.toolpath("chamfer", b, Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_even_and_reach_bottom() {
        assert_eq!(depth_levels(0.0, -6.0, 2.0), vec![-2.0, -4.0, -6.0]);
        let l = depth_levels(0.0, -5.0, 2.0);
        assert_eq!(l.len(), 3);
        assert_eq!(*l.last().unwrap(), -5.0);
    }

    #[test]
    fn walker_wraps() {
        let w = Walker::new(&crate::geom::rect_loop(0.0, 0.0, 10.0, 10.0));
        assert_eq!(w.perim, 40.0);
        assert!(w.at(-5.0).dist(P2::new(0.0, 5.0)) < 1e-12);
        assert_eq!(w.vertices_between(-15.0, 5.0).len(), 2);
    }
}
