//! Every printed part of the hand, as shapes in its link's frame.
//!
//! A phalanx (or the thumb's metacarpal) is one envelope split three ways: a dorsal shell
//! (PETG, dark, Voronoi lattice), a palmar pad (TPU 95A, grey) and the structural core inside
//! (PETG, grown by the generative engine). The envelope tapers, its section a rounded
//! rectangle, and ends in pin hinges ([`crate::hinge`]) so neighbours nest at every angle.

use std::sync::Arc;

use crate::geom::*;
use crate::hinge::Hinge;
use crate::model::*;
use crate::sdf::*;
use crate::voronoi::Lattice;

pub const SHELL_T: f64 = 2.0;
pub const PAD_T: f64 = 2.0;
pub const SKIN_GAP: f64 = 0.4;
pub const INSET: f64 = SHELL_T + SKIN_GAP;
pub const HINGE_GAP: f64 = 0.6;
pub const TONGUE_HALF: f64 = 3.0;
pub const SLOT_CLEAR: f64 = 0.4;
/// Drum radius on a 5 mm pulley (abduction, thumb CMC).
pub const DRUM_R: f64 = 5.9;
/// The drum is the pulley groove radius plus this.
pub const DRUM_OVER: f64 = 0.9;
pub const STRUT: f64 = 1.8;

/// FDM fit offsets (design-rules B1), from handkit/cad/fits.json when present: holes are
/// modelled at 3.00 mm (press) and 3.30 mm (slip), printed, then drilled 2.9 and 3.1 mm (B2).
static FITS: std::sync::LazyLock<(f64, f64)> = std::sync::LazyLock::new(|| {
    let path = crate::root().join("handkit/cad/fits.json");
    let v: Option<serde_json::Value> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let get = |k: &str, d: f64| v.as_ref().and_then(|v| v[k].as_f64()).unwrap_or(d);
    (get("press_offset", PRESS_CLEAR), get("slip_offset", SLIP_CLEAR))
});
/// Press and slip bores for the 3 mm pins.
pub fn press_bore() -> f64 {
    PIN_D + FITS.0
}
pub fn slip_bore() -> f64 {
    PIN_D + FITS.1
}
/// Flanged bronze sleeve 3 x 5 x 4 mm at the MCP's running side (B6): pressed into 4.9 mm.
pub const SLEEVE_BORE: f64 = 4.9;
pub const SLEEVE_LEN: f64 = 4.0;
/// ISO 4762 (DIN 912) M2: clearance 2.4 mm, thread-forming pilot 1.6 mm, counterbore head
/// 3.8 + 0.5 mm (E1).
pub const M2_CLEAR: f64 = 2.4;
pub const M2_PILOT: f64 = 1.6;
/// Shell retention magnets: N52 discs 4 x 2 mm, press fit (0.05 over), in a 3.2 mm boss.
pub const MAG_D: f64 = 4.0;
pub const MAG_T: f64 = 2.0;
pub const MAG_BOSS_R: f64 = 3.2;
pub const M2_HEAD: f64 = 4.3;
/// ISO 4762 M3: clearance 3.4 mm, counterbore 5.5 + 0.5 mm, head 3.0 mm; ISO 4032 nut 5.5 AF.
pub const M3_CLEAR: f64 = 3.4;
pub const M3_HEAD: f64 = 6.0;
pub const M3_NUT_AF: f64 = 5.5;
/// Heat-set inserts (CNC Kitchen, E2): hole diameter, insert length; hole depth = length + 1.
pub const M2_INSERT_D: f64 = 3.2;
pub const M2_INSERT_L: f64 = 3.0;
pub const M3_INSERT_D: f64 = 4.0;
pub const M3_INSERT_L: f64 = 5.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Look {
    /// Dark matte PETG shell.
    Shell,
    /// Structural PETG core (dark grey).
    Core,
    /// TPU 95A pad, soft grey.
    Pad,
    /// Printed mechanism parts (spools, bars), dark.
    Mech,
}

/// A tendon line through a link: points in the link frame, and whether it ends in this link
/// (a knot pocket at its last point, opening to the side `pocket_side` along x).
#[derive(Clone, Debug)]
pub struct Line {
    pub name: String,
    pub pts: Vec<V3>,
    pub knot: Option<f64>,
}

/// A part before surfacing.
#[derive(Clone)]
pub struct PartDef {
    pub name: String,
    pub link: String,
    pub look: Look,
    pub material: &'static str,
    pub shape: Shape,
    /// Surfacing step, mm.
    pub res: f64,
    /// Link frame to the print frame (build along +Z), before placing on the bed.
    pub print: Pose,
    /// Why the part is printed this way up.
    pub print_note: String,
    /// The generative study that grows this part, if any.
    pub grow: Option<crate::grow::GrowSpec>,
    /// Pins pressed or turning in this part: (joint, length mm).
    pub pins: Vec<(String, f64)>,
    pub screws: Vec<String>,
    pub qty: usize,
}

/// One phalanx-like link.
#[derive(Clone)]
pub struct Seg {
    pub name: String,
    pub link: String,
    pub len: f64,
    pub w: [f64; 2],
    pub h: [f64; 2],
    pub prox: Option<Hinge>,
    pub dist: Option<Hinge>,
    pub tip: bool,
    /// Grooves on the proximal drum: (x along the pin, radius).
    pub grooves: Vec<(f64, f64)>,
    pub lines: Vec<Line>,
    /// Where the shell screw goes (x, z); its boss is under the shell's top.
    pub screw: Option<[f64; 2]>,
    /// Joint name at the proximal hinge, at the distal hinge.
    pub joints: [Option<String>; 2],
}

pub fn standard_pin(core_width: f64) -> f64 {
    let lens = [8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 30.0];
    lens.iter().copied().filter(|l| *l <= core_width - 0.4).fold(lens[0], f64::max)
}

impl Seg {
    pub fn hx(&self, z: f64) -> f64 {
        0.5 * lerp(self.w[0], self.w[1], clamp01(z / self.len))
    }
    pub fn hy(&self, z: f64) -> f64 {
        0.5 * lerp(self.h[0], self.h[1], clamp01(z / self.len))
    }
    /// Section centre's y: the fingertip pad bulges palmar.
    fn yc(&self, z: f64) -> f64 {
        if self.tip { -0.12 * self.hy(z) * smoothstep(0.3 * self.len, self.len, z) } else { 0.0 }
    }
    /// The tapering body, before the hinges.
    fn body(&self) -> Shape {
        let s = self.clone();
        let z0 = if self.prox.is_some() { -2.0 } else { -self.hy(0.0) };
        let tip_c = if self.tip { 0.95 * self.hy(self.len) } else { 0.0 };
        let z1 = if self.tip { self.len - tip_c } else { self.len };
        let wmax = self.w[0].max(self.w[1]) * 0.5;
        let hmax = self.h[0].max(self.h[1]) * 0.5;
        let crown = self.crown();
        let len = self.len;
        let section = Shape::new(Aabb::new([-wmax, -hmax - 2.0, z0], [wmax, hmax + crown + 1.0, z1]), move |p| {
            let (hx, hy) = (s.hx(p[2]), s.hy(p[2]));
            let y = p[1] - s.yc(p[2]);
            let d = superellipse(p[0], y, hx, hy, SECTION_N);
            // Dorsal crown (look critique 1): an elliptical dome over the flat-sided section,
            // highest mid-segment and gone at the hinge ends, so the outline only grows (every
            // pin, line and core keep-in stays inside) and the joints' clearances are unchanged.
            let c = crown * smoothstep(0.22 * len, 0.45 * len, p[2]) * (1.0 - smoothstep(0.55 * len, 0.8 * len, p[2]));
            let dc = if y > 0.0 && c > 0.0 {
                let (ax, ay) = (0.92 * hx, hy + c);
                (((p[0] / ax).powi(2) + (y / ay).powi(2)).sqrt() - 1.0) * ax.min(ay)
            } else {
                f64::MAX
            };
            smin(d, dc, 2.0).max(z0 - p[2]).max(p[2] - z1)
        });
        if self.tip {
            let (hx, hy) = (self.hx(self.len), self.hy(self.len));
            let c = [0.0, self.yc(self.len), z1];
            let dome = ellipsoid(c, [hx, hy, tip_c]);
            section.smooth_union(&dome, 1.5)
        } else {
            section
        }
    }
    /// Height of the dorsal crown over the section, mm: a fraction of the thickness, less on
    /// the fingertip (its dome already rounds it).
    pub fn crown(&self) -> f64 {
        let h = 0.5 * (self.h[0] + self.h[1]);
        if self.tip { 0.04 * h } else { 0.08 * h }
    }
    pub fn envelope(&self) -> Shape {
        let mut e = self.body();
        if let Some(d) = &self.dist {
            e = e.union(&d.cap());
            e = e.minus(&d.parent_cuts());
        }
        if let Some(p) = &self.prox {
            e = e.smooth_minus(&p.child_cuts(), 0.6);
        }
        e
    }
    /// Shell above, pad below: negative on the shell's side.
    pub fn split(&self) -> Shape {
        let s = self.clone();
        let b = self.envelope().b.pad(1.0);
        Shape::new(b, move |p| {
            let z = p[2];
            let hy = s.hy(z);
            let mean = 0.25 * (s.h[0] + s.h[1]);
            let mut ys = -0.22 * mean;
            if s.tip {
                ys += 0.62 * hy * smoothstep(s.len - 1.4 * hy, s.len + 0.2, z);
            }
            ys - p[1]
        })
    }
    pub fn core_space(&self) -> Shape {
        self.envelope().offset(-INSET)
    }
}

/// What a segment becomes: core, shell, pad.
pub struct SegParts {
    pub core: PartDef,
    pub shell: PartDef,
    pub pad: PartDef,
    pub lattice: Arc<Lattice>,
}

/// The textured region of a shell (negative inside, in mm or close to it): the top and the
/// upper sides, clear of the hinge edges (the proximal scoop and the distal slot) and the tip.
pub fn texture_mask(seg: &Seg) -> Shape {
    let s = seg.clone();
    let b = seg.envelope().b;
    Shape::new(b, move |p| {
        let z = p[2];
        let hy = s.hy(z);
        let mut d = (0.30 * hy) - p[1];
        if s.tip {
            d = d.max(z - (s.len - 0.9 * hy));
        }
        if let Some(h) = &s.prox {
            let q = h.frame.inverse().point(p);
            d = d.max(h.r_cap + h.gap + 2.4 - q[1].hypot(q[2]));
        }
        if let Some(h) = &s.dist {
            let q = h.frame.inverse().point(p);
            if q[2] > -2.0 {
                // Polar angle about the distal pin: the slot opens from -9 deg; keep 25 deg of
                // skin before it, as arc length.
                let phi = (-q[1]).atan2(q[2]);
                let r = q[1].hypot(q[2]);
                d = d.max((phi + 34f64.to_radians()) * r);
            }
        }
        d
    })
}

/// Two TPU pegs on the pad's inner face, pressed into holes in the core: (centre, axis end).
pub fn pad_pegs(seg: &Seg) -> Vec<(V3, V3)> {
    let zs: [f64; 2] = if seg.tip { [0.30, 0.58] } else { [0.32, 0.72] };
    zs.iter()
        .map(|t| {
            let z = t * seg.len;
            let x = -0.45 * seg.hx(z);
            let y0 = -seg.hy(z) + PAD_T - 0.3;
            ([x, y0, z], [x, y0 + 2.6, z])
        })
        .collect()
}

pub fn build_seg(seg: &Seg, grow: Option<crate::grow::GrowSpec>, stress_hint: Option<Arc<dyn Fn(V3) -> f64 + Send + Sync>>, seed: u64) -> SegParts {
    let env = seg.envelope();
    let split = seg.split();
    let inner_shell = env.offset(-SHELL_T);
    let inner_pad = env.offset(-PAD_T);
    // Shell.
    let mut shell = env.minus(&inner_shell).and(&split);
    // Boss under the top for the screw from the palm side.
    let mut core_extra_cuts: Vec<Shape> = seg_extra_cuts(seg);
    if let Some([sx, sz]) = seg.screw {
        let top = seg.hy(sz) + seg.h[0];
        let boss_bottom = seg.hy(sz) - INSET - 3.0;
        // G2, E3: no screw. The boss drops into a socket in the core (shear), and a pair of
        // 4 x 2 mm N52 disc magnets, one in the boss's end and one in the socket's floor, holds
        // the shell on (pull it off with a fingernail at the seam).
        let boss = cylinder([sx, boss_bottom, sz], [sx, top, sz], MAG_BOSS_R).and(&env.offset(-0.6));
        shell = shell.union(&boss.and(&split));
        let pocket = cylinder([sx, boss_bottom - 1.0, sz], [sx, boss_bottom + MAG_T + 0.1, sz], 0.5 * MAG_D + 0.05);
        shell = shell.minus(&pocket);
    }
    // Lattice: cell size graded by the core's stress (small cells where it works hard) and by
    // the taper (smaller toward the tip).
    let mask = texture_mask(seg);
    let len = seg.len;
    let _ = &mask;
    let hint = stress_hint.clone();
    let size = move |p: V3| {
        let t = clamp01(p[2] / len);
        let base = lerp(8.6, 7.0, t);
        match &hint {
            Some(h) => (base - 2.0 * h(p).clamp(0.0, 1.0)).clamp(6.0, 10.0),
            None => base,
        }
    };
    let mut lattice = Lattice::new(&env, &split.and(&env.offset(1.0)), &size, seed);
    // Cells near the edges and round the screw boss stay closed.
    let m2 = mask.clone();
    let screw = seg.screw;
    lattice.close_where(&|p| m2.d(p) > -2.2 || screw.is_some_and(|[sx, sz]| (p[0] - sx).hypot(p[2] - sz) < 5.0));
    let lattice = Arc::new(lattice);
    let holes = lattice.holes(STRUT, mask.offset(-0.4));
    shell = shell.smooth_minus(&holes.and(&env.offset(1.0)), 0.5);
    // The tongue runs out of the core into the parent's slot, through this segment's own skin:
    // the shell and the pad are cut clear of it.
    if let Some(p) = &seg.prox {
        let t = p.tongue(p.drum_r, p.r_cap + p.gap + 3.0).offset(0.3);
        shell = shell.minus(&t);
    }
    // Pad: palmar, clear of the caps.
    let mut pad = env.minus(&inner_pad).minus(&split);
    if let Some(p) = &seg.prox {
        pad = pad.minus(&p.tongue(p.drum_r, p.r_cap + p.gap + 3.0).offset(0.3));
    }
    if let Some(d) = &seg.dist {
        pad = pad.minus(&cylinder(d.frame.point([-30.0, 0.0, 0.0]), d.frame.point([30.0, 0.0, 0.0]), d.r_cap + 0.6));
    }
    // The parent's cap turns inside the pad's proximal end: keep the pad out of its sweep.
    if let Some(p) = &seg.prox {
        pad = pad.minus(&cylinder(p.frame.point([-30.0, 0.0, 0.0]), p.frame.point([30.0, 0.0, 0.0]), p.r_cap + p.gap + 0.8));
    }
    for (a, e) in pad_pegs(seg) {
        pad = pad.union(&cylinder(a, e, 1.2).and(&env));
    }
    // F1: a dome on the pad's inside presses the FSR's active area.
    if let Some(f) = fsr_site(seg) {
        pad = pad.union(&sphere(add(f, [0.0, 0.1 - 2.0, 0.0]), 2.0).and(&env));
    }
    // Core.
    let core = seg_core_space(seg);
    let core_cuts = seg_core_cuts(seg, &core_extra_cuts);
    let core_shape = match &grow {
        Some(g) => g.apply(core.clone(), &core_cuts),
        None => core.minus(&core_cuts),
    };
    let w_core = seg.w[0].max(seg.w[1]) - 2.0 * INSET;
    let mut pins = Vec::new();
    if let (Some(d), Some(j)) = (&seg.dist, &seg.joints[1]) {
        // 4 mm under the core's width: the pin ends stay clear of the shell's side walls.
        pins.push((j.clone(), standard_pin(d.width - 2.0 * INSET - 4.0)));
    }
    let _ = w_core;
    // Print on the side: pins vertical (round bores), layers across the bending plane.
    let print = Pose::from_axes([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0; 3]).inverse();
    // Shell: open side down, the dorsal dome up (supports only inside, hidden). Pad: open side
    // down too, its grip face up.
    let shell_print = Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]).inverse();
    let pad_print = Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]).inverse();
    let n = &seg.name;
    SegParts {
        core: PartDef {
            name: format!("{n}_core"),
            link: seg.link.clone(),
            look: Look::Core,
            material: "PETG",
            shape: core_shape,
            res: 0.22,
            print,
            print_note: "on its side: pin bores vertical and round, layers parallel to the flexion plane so tendon and grip bending runs along the strands".into(),
            grow,
            pins,
            screws: vec![],
            qty: 1,
        },
        shell: PartDef {
            name: format!("{n}_shell"),
            link: seg.link.clone(),
            look: Look::Shell,
            material: "PETG",
            shape: shell,
            res: 0.2,
            print: shell_print,
            print_note: "open (palmar) side down, dorsal dome up: the outer face never touches a support; tree supports only under the inner ceiling (hidden); boss pilot vertical".into(),
            grow: None,
            pins: vec![],
            screws: vec![],
            qty: 1,
        },
        pad: PartDef {
            name: format!("{n}_pad"),
            link: seg.link.clone(),
            look: Look::Pad,
            material: "TPU 95A",
            shape: pad,
            res: 0.2,
            print: pad_print,
            print_note: "open side down, grip face up and clean; supports only inside (hidden)".into(),
            grow: None,
            pins: vec![],
            screws: vec![],
            qty: 1,
        },
        lattice,
    }
}

/// The core's cuts besides the hinges and lines: the shell screw and the pad pegs' holes.
pub fn seg_extra_cuts(seg: &Seg) -> Vec<Shape> {
    let mut v = Vec::new();
    if let Some([sx, sz]) = seg.screw {
        let top = seg.hy(sz) + seg.h[0];
        let boss_bottom = seg.hy(sz) - INSET - 3.0;
        // The boss's socket (0.25 clear all round) and the core magnet's pocket under it.
        v.push(cylinder([sx, boss_bottom - 0.25, sz], [sx, top, sz], MAG_BOSS_R + 0.25));
        v.push(cylinder([sx, boss_bottom - 0.25 - MAG_T - 0.1, sz], [sx, boss_bottom, sz], 0.5 * MAG_D + 0.05));
    }
    for (a, e) in pad_pegs(seg) {
        v.push(cylinder(sub(a, [0.0, 0.5, 0.0]), add(e, [0.0, 0.4, 0.0]), 1.1));
    }
    v
}

/// Tendon terminations (R3, C3): each knotted line wraps 3 turns round a 3 mm steel pin before
/// its knot. The pin runs across the phalanx from just inboard of the line to the knot's side
/// wall, tangent to the line on its inner side. Returns (pin end, pin end) in the seg frame.
pub fn knot_pins(seg: &Seg) -> Vec<(V3, V3)> {
    let mut v = Vec::new();
    let lens = [6.0, 8.0, 10.0, 12.0];
    for l in &seg.lines {
        let Some(side) = l.knot else { continue };
        let e = *l.pts.last().unwrap();
        let z = e[2] + 2.6;
        let yc = e[1] - e[1].signum() * (0.5 * PIN_D + 0.5 * TENDON_D);
        let wall = seg.hx(z) - INSET - 0.6;
        let start = e[0] - side * 2.0;
        let room = (side * wall - start).abs();
        let len = lens.iter().copied().filter(|l| *l <= room).fold(0.0, f64::max);
        if len < 6.0 {
            continue;
        }
        let end = side * wall;
        v.push(([end - side * len, yc, z], [end, yc, z]));
    }
    v
}

/// The core's design space: inside the skins, plus the tongue on the proximal pin.
pub fn seg_core_space(seg: &Seg) -> Shape {
    let mut core = seg.core_space();
    if let Some(p) = &seg.prox {
        let neck_to = p.r_cap + p.gap + 3.0;
        core = core.smooth_union(&p.tongue(p.drum_r, neck_to), 1.0);
    }
    core
}

/// What the grown core must keep: the tongue, the rings round the pins, walls round the
/// tendon channels, knots, the screw and the pegs, and a floor under the pad.
pub fn seg_core_keep(seg: &Seg) -> Shape {
    let mut k = Vec::new();
    for (a, b) in knot_pins(seg) {
        k.push(tube(a, b, 1.3, 3.3));
    }
    if let Some(p) = &seg.prox {
        let neck_to = p.r_cap + p.gap + 3.0;
        k.push(p.tongue(p.drum_r, neck_to));
    }
    if let Some(d) = &seg.dist {
        let w = 0.5 * d.width;
        k.push(tube(d.frame.point([-w, 0.0, 0.0]), d.frame.point([w, 0.0, 0.0]), 1.4, 3.9));
    }
    let half_w = 0.5 * seg.w[0].max(seg.w[1]);
    for l in &seg.lines {
        for w in l.pts.windows(2) {
            k.push(capsule(w[0], w[1], 1.7));
        }
        if let Some(side) = l.knot {
            let e = *l.pts.last().unwrap();
            let x_out = side * (half_w + 2.0);
            let (x0, x1) = if side > 0.0 { (e[0] - 1.0, x_out) } else { (x_out, e[0] + 1.0) };
            k.push(rbox([0.5 * (x0 + x1), e[1], e[2] + 1.6], [0.5 * (x1 - x0), 2.6, 3.2], 0.8));
        }
    }
    if let Some([sx, sz]) = seg.screw {
        let top = seg.hy(sz) + seg.h[0];
        k.push(cylinder([sx, -top, sz], [sx, top, sz], 3.9));
    }
    for (a, e) in pad_pegs(seg) {
        k.push(cylinder(sub(a, [0.0, 0.5, 0.0]), add(e, [0.0, 0.8, 0.0]), 2.3));
    }
    let s2 = seg.clone();
    let floor = Shape::new(seg.envelope().b, move |p| (-s2.hy(p[2]) + INSET + 1.6) - p[1]);
    let space = seg_core_space(seg);
    union(k).union(&floor.and(&space)).and(&space)
}

/// Interlink FSR 400 (Ø7.6 mm round, 0.35 mm thick; active Ø5.08) on a fingertip core, R3 F1:
/// the centre of its seat on the core's palmar face (seg frame), or None off the tips.
pub const FSR_R: f64 = 3.8;
pub const FSR_T: f64 = 0.35;
pub fn fsr_site(seg: &Seg) -> Option<V3> {
    if !seg.tip {
        return None;
    }
    let z = 0.55 * seg.len;
    let core = seg.core_space();
    let mut y = -seg.hy(z) - 2.0;
    while y < 0.0 {
        if core.d([0.0, y, z]) <= 0.0 {
            return Some([0.0, y, z]);
        }
        y += 0.02;
    }
    None
}

/// Bores, grooves, tendon channels and knot pockets cut from a segment's core.
pub fn seg_core_cuts(seg: &Seg, extra: &[Shape]) -> Shape {
    let mut cuts: Vec<Shape> = extra.to_vec();
    if let Some(f) = fsr_site(seg) {
        // The FSR's pocket (0.45 deep, so the 0.35 sensor sits 0.1 proud of nothing) and its
        // tail's channel (3.2 wide) running proximally, then up into the core to the lead.
        cuts.push(cylinder(add(f, [0.0, -0.6, 0.0]), add(f, [0.0, 0.45, 0.0]), FSR_R + 0.25));
        cuts.push(rbox([0.0, f[1], 0.5 * (f[2] + 2.0)], [1.6, 0.45, 0.5 * (f[2] - 2.0)], 0.2));
        cuts.push(capsule([0.0, f[1], 2.5], [0.0, f[1] + 4.0, 2.5], 1.6));
    }
    if let Some(p) = &seg.prox {
        cuts.push(p.bore(slip_bore()));
        // MCP: the running side turns on a pressed bronze sleeve, not on bare PETG (B6).
        if let Some(j) = seg.joints[0].as_deref().filter(|j| j.ends_with("_mcp")) {
            // Fingers: the sleeve sits beside the PIP idler groove (x -2.2), under the MCP groove.
            let c = if j.starts_with("thumb") { 0.0 } else { 0.7 };
            let h = 0.5 * SLEEVE_LEN + 0.1;
            cuts.push(cylinder(p.frame.point([c - h, 0.0, 0.0]), p.frame.point([c + h, 0.0, 0.0]), 0.5 * SLEEVE_BORE));
        }
        for &(x, r) in &seg.grooves {
            cuts.push(p.groove(x, r, p.drum_r));
        }
    }
    if let Some(d) = &seg.dist {
        cuts.push(d.bore(press_bore()));
    }
    let half_w = 0.5 * seg.w[0].max(seg.w[1]);
    for (a, b) in knot_pins(seg) {
        cuts.push(cylinder(a, b, 0.5 * press_bore()));
        // Room for the three wraps round the pin, beside the line.
        let c = scale(add(a, b), 0.5);
        let dir = unit(sub(b, a));
        let _ = c;
        cuts.push(cylinder(sub(a, scale(dir, 0.5)), add(a, scale(dir, 3.0)), 0.5 * PIN_D + 1.0));
    }
    for l in &seg.lines {
        for w in l.pts.windows(2) {
            cuts.push(capsule(w[0], w[1], 0.65));
        }
        if let Some(side) = l.knot {
            let e = *l.pts.last().unwrap();
            // A pocket from the line's end out to the side face: the knot sits in it.
            let x_out = side * (half_w + 2.0);
            let (x0, x1) = if side > 0.0 { (e[0] - 1.0, x_out) } else { (x_out, e[0] + 1.0) };
            cuts.push(rbox([0.5 * (x0 + x1), e[1], e[2] + 1.6], [0.5 * (x1 - x0), 1.4, 2.0], 0.5));
        }
    }
    union(cuts)
}

/// The four finger links of digit `fi`, in their link frames, with their tendon lines.
pub fn finger_segs(fi: usize) -> (KnuckleSpec, Vec<Seg>) {
    let d = FINGERS[fi];
    let n = d.name;
    let s = d.w_pip / 20.0;
    // Outer sizes, mm: widths at the joints, heights (thickness).
    let wpp = [21.0 * s, 20.0 * s];
    let wmp = [20.0 * s, 19.0 * s];
    let wdp = [19.0 * s, 16.2 * s];
    let hs = 0.5 + 0.5 * s;
    let hpp = [20.0 * hs, 18.6 * hs];
    let hmp = [18.6 * hs, 17.2 * hs];
    let hdp = [17.2 * hs, 12.6 * hs];
    let knuckle_r = 0.5 * hpp[0] + 1.0;
    let hinge = |z: f64, r: f64, width: f64, range: [f64; 2], pulley: f64| Hinge {
        frame: Pose::trans([0.0, 0.0, z]),
        r_cap: r,
        width,
        slot_half: TONGUE_HALF + SLOT_CLEAR,
        tongue_half: TONGUE_HALF,
        range,
        gap: HINGE_GAP,
        drum_r: pulley + DRUM_OVER,
    };
    let mcp = hinge(0.0, knuckle_r, wpp[0], MCP, MCP_PULLEY_R);
    let pip = |z| hinge(z, 0.5 * hpp[1], wpp[1], PIP, PIP_PULLEY_R);
    let dip = |z| hinge(z, 0.5 * hmp[1], wmp[1], DIP, DIP_PULLEY_R);
    let (pp, mp) = (d.pp, d.mp);
    // Groove positions (x on the drums) and the lines.
    // The PIP pair crosses the MCP on equal 3.5 mm idler grooves, palmar and dorsal (C12).
    let (x_mcp, x_pip, x_ca, x_cb) = (1.4, -2.2, 0.4, 1.6);
    // Line radii: on the groove, plus a hair.
    let (rm, rp, rd, rc) = (MCP_PULLEY_R + 0.2, PIP_PULLEY_R + 0.2, DIP_PULLEY_R + 0.2, DIP_COUPLING_PIP_R + 0.2);
    let ri = MCP_IDLER_R + 0.25;
    let proximal = Seg {
        name: format!("{n}_proximal"),
        link: format!("{n}_proximal"),
        len: pp,
        w: wpp,
        h: hpp,
        prox: Some(mcp),
        dist: Some(pip(pp)),
        tip: false,
        grooves: vec![(x_mcp, MCP_PULLEY_R), (x_pip, MCP_IDLER_R)],
        lines: vec![
            Line { name: format!("{n}_mcp_flexor"), pts: vec![[x_mcp, -rm, 0.0], [x_mcp, -rm, 8.5]], knot: Some(1.0) },
            Line { name: format!("{n}_mcp_extensor"), pts: vec![[x_mcp, rm, 0.0], [x_mcp, rm, 8.5]], knot: Some(1.0) },
            Line { name: format!("{n}_pip_flexor"), pts: vec![[x_pip, -ri, 0.0], [x_pip, -rp, pp]], knot: None },
            Line { name: format!("{n}_pip_extensor"), pts: vec![[x_pip, ri, 0.0], [x_pip, rp, pp]], knot: None },
            Line { name: format!("{n}_dip_coupling_a"), pts: vec![[x_ca, rc, pp], [x_ca, rc, pp - 11.0]], knot: Some(1.0) },
            Line { name: format!("{n}_dip_coupling_b"), pts: vec![[x_cb, -rc, pp], [x_cb, -rc, pp - 11.0]], knot: Some(1.0) },
        ],
        screw: Some([3.4, 0.55 * pp]),
        joints: [Some(format!("{n}_mcp")), Some(format!("{n}_pip"))],
    };
    let middle = Seg {
        name: format!("{n}_middle"),
        link: format!("{n}_middle"),
        len: mp,
        w: wmp,
        h: hmp,
        prox: Some(Hinge { r_cap: 0.5 * hpp[1], width: wpp[1], ..pip(0.0) }),
        dist: Some(dip(mp)),
        tip: false,
        grooves: vec![(x_pip, PIP_PULLEY_R), (x_ca, DIP_COUPLING_PIP_R), (x_cb, DIP_COUPLING_PIP_R)],
        lines: vec![
            Line { name: format!("{n}_pip_flexor"), pts: vec![[x_pip, -rp, 0.0], [x_pip, -rp, 7.5]], knot: Some(-1.0) },
            Line { name: format!("{n}_pip_extensor"), pts: vec![[x_pip, rp, 0.0], [x_pip, rp, 7.5]], knot: Some(-1.0) },
            Line { name: format!("{n}_dip_coupling_a"), pts: vec![[x_ca, rc, 0.0], [x_ca, -rd, mp]], knot: None },
            Line { name: format!("{n}_dip_coupling_b"), pts: vec![[x_cb, -rc, 0.0], [x_cb, rd, mp]], knot: None },
        ],
        screw: Some([3.2, 0.62 * mp]),
        joints: [Some(format!("{n}_pip")), Some(format!("{n}_dip"))],
    };
    let distal = Seg {
        name: format!("{n}_distal"),
        link: format!("{n}_distal"),
        len: d.dp,
        w: wdp,
        h: hdp,
        prox: Some(Hinge { r_cap: 0.5 * hmp[1], width: wmp[1], ..dip(0.0) }),
        dist: None,
        tip: true,
        grooves: vec![(x_ca, DIP_PULLEY_R), (x_cb, DIP_PULLEY_R)],
        lines: vec![
            Line { name: format!("{n}_dip_coupling_a"), pts: vec![[x_ca, -rd, 0.0], [x_ca, -rd, 7.0]], knot: Some(-1.0) },
            Line { name: format!("{n}_dip_coupling_b"), pts: vec![[x_cb, rd, 0.0], [x_cb, rd, 7.0]], knot: Some(-1.0) },
        ],
        screw: Some([2.6, 0.5 * d.dp]),
        joints: [Some(format!("{n}_dip")), None],
    };
    let kh = 2.0 * knuckle_r;
    let abd_range = if fi == 1 { ABD_MIDDLE } else { ABD };
    let k = BlockSpec {
        name: format!("{n}_knuckle"),
        link: format!("{n}_knuckle"),
        parent: abd_hinge(wpp[0], kh, abd_range),
        child: Hinge { frame: Pose::trans([0.0, 0.0, ABD_OFFSET]), ..mcp },
        w: wpp[0],
        h: kh,
        lines: knuckle_lines(n, x_mcp, x_pip),
        grooves: vec![(0.0, PULLEY_R)],
        print: Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]).inverse(),
        print_note: "abduction pin vertical (round slip bore, tongue layers across the abduction load), knuckle dome up; the flexion press bore is horizontal (ream to 3.1 if tight)".into(),
        joints: [format!("{n}_abd"), format!("{n}_mcp")],
    };
    (k, vec![proximal, middle, distal])
}

/// A block between two pins (finger knuckle, thumb CMC yoke): it turns on its parent about
/// `parent` (a hinge frame in the block's frame; the block carries the tongue) and holds the
/// child's pin in `child` (the block carries the cap and the slot).
#[derive(Clone)]
pub struct BlockSpec {
    pub name: String,
    pub link: String,
    pub parent: Hinge,
    pub child: Hinge,
    pub w: f64,
    pub h: f64,
    pub lines: Vec<Line>,
    /// Grooves on the tongue drum (x along the parent pin, radius).
    pub grooves: Vec<(f64, f64)>,
    pub print: Pose,
    pub print_note: String,
    /// Joint names at the parent pin and at the child pin.
    pub joints: [String; 2],
}

pub type KnuckleSpec = BlockSpec;

/// The palm's cap for a knuckle's abduction pin (frame x along the knuckle's y).
pub fn abd_hinge(w: f64, h: f64, range: [f64; 2]) -> Hinge {
    let _ = w;
    Hinge {
        frame: Pose::from_axes([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]),
        r_cap: 6.2,
        width: h - 1.0,
        slot_half: 3.4 + SLOT_CLEAR,
        tongue_half: 3.4,
        range,
        gap: HINGE_GAP,
        drum_r: DRUM_R,
    }
}

/// Tendon lines through a knuckle: the finger's four lines pass beside the abduction pin and
/// run to the proximal phalanx's drum; the abduction pair wraps the tongue drum.
pub fn knuckle_lines(n: &str, x_mcp: f64, x_pip: f64) -> Vec<Line> {
    let r5 = PULLEY_R + 0.2;
    let rm = MCP_PULLEY_R + 0.2;
    let ri = MCP_IDLER_R + 0.25;
    let z = ABD_OFFSET;
    vec![
        Line { name: format!("{n}_mcp_flexor"), pts: vec![[2.4, -1.6, -9.0], [2.4, -1.6, 0.0], [x_mcp, -rm, z]], knot: None },
        Line { name: format!("{n}_mcp_extensor"), pts: vec![[2.4, 1.6, -9.0], [2.4, 1.6, 0.0], [x_mcp, rm, z]], knot: None },
        Line { name: format!("{n}_pip_flexor"), pts: vec![[-2.4, -1.6, -9.0], [-2.4, -1.6, 0.0], [x_pip, -ri, z]], knot: None },
        Line { name: format!("{n}_pip_extensor"), pts: vec![[-2.4, 1.6, -9.0], [-2.4, 1.6, 0.0], [x_pip, ri, z]], knot: None },
        Line { name: format!("{n}_abd_radial"), pts: vec![[r5, 0.0, 0.0], [r5, 0.0, 4.5]], knot: Some(1.0) },
        Line { name: format!("{n}_abd_ulnar"), pts: vec![[-r5, 0.0, 0.0], [-r5, 0.0, 4.5]], knot: Some(-1.0) },
    ]
}

/// The block's tongue on its parent pin: the drum and a plate out to the block's cheeks,
/// kept short of the child's drum disk.
pub fn block_tongue(b: &BlockSpec) -> Shape {
    let t = b.parent.tongue_half;
    let dist = norm(sub(b.child.frame.t, b.parent.frame.t));
    let z_top = dist - b.child.clear_r() - 0.6;
    let plate_half = 0.5 * b.w - 1.2;
    let drum = cylinder([-t, 0.0, 0.0], [t, 0.0, 0.0], b.parent.drum_r);
    let plate = rbox([0.0, 0.0, 0.5 * (1.0 + z_top)], [t, plate_half, 0.5 * (z_top - 1.0)], 0.8);
    drum.smooth_union(&plate, 1.0).at(b.parent.frame)
}

pub fn block_envelope(b: &BlockSpec) -> Shape {
    let c = b.child.frame.t;
    let (hw, hh) = (0.5 * b.w, 0.5 * b.h);
    let z0 = 2.5;
    let body = rbox([0.0, 0.0, 0.5 * (z0 + c[2])], [hw - 0.3, hh - 0.6, 0.5 * (c[2] - z0)], 4.0);
    let e = body.smooth_union(&b.child.cap(), 3.0).minus(&b.child.parent_cuts());
    e.smooth_minus(&b.parent.child_cuts(), 0.6)
}

pub fn block_solid(b: &BlockSpec) -> Shape {
    block_envelope(b).smooth_union(&block_tongue(b), 1.0)
}

/// A block's cuts: bores, the child's drum disk, the drum grooves, channels and knot pockets.
pub fn block_cuts(b: &BlockSpec) -> Shape {
    let mut cuts = vec![b.child.bore(press_bore()), b.parent.bore(slip_bore()), b.child.drum_clear()];
    for &(x, r) in &b.grooves {
        cuts.push(b.parent.groove(x, r, b.parent.drum_r));
    }
    for l in &b.lines {
        for w in l.pts.windows(2) {
            cuts.push(capsule(w[0], w[1], 0.65));
        }
        if let Some(side) = l.knot {
            let e = *l.pts.last().unwrap();
            cuts.push(rbox([e[0] + side * 2.5, e[1], e[2] + 1.5], [3.0, 1.4, 1.6], 0.5));
        }
    }
    union(cuts)
}

/// What a grown block must keep: the tongue, the ring round the child's pin, channel and knot
/// walls.
pub fn block_keep(b: &BlockSpec) -> Shape {
    let mut k = vec![block_tongue(b)];
    let w = 0.5 * b.child.width;
    k.push(tube(b.child.frame.point([-w, 0.0, 0.0]), b.child.frame.point([w, 0.0, 0.0]), 1.4, 3.9));
    for l in &b.lines {
        for s in l.pts.windows(2) {
            k.push(capsule(s[0], s[1], 1.7));
        }
        if let Some(side) = l.knot {
            let e = *l.pts.last().unwrap();
            k.push(rbox([e[0] + side * 2.5, e[1], e[2] + 1.5], [4.2, 2.6, 2.8], 0.8));
        }
    }
    union(k).and(&block_solid(b))
}

pub fn build_block(b: &BlockSpec, grow: Option<crate::grow::GrowSpec>) -> PartDef {
    let solid = block_solid(b);
    let cuts = block_cuts(b);
    let shape = match &grow {
        Some(g) => g.apply(solid, &cuts),
        None => solid.minus(&cuts),
    };
    PartDef {
        name: b.name.clone(),
        link: b.link.clone(),
        look: Look::Shell,
        material: "PETG",
        shape,
        res: 0.2,
        print: b.print,
        print_note: b.print_note.clone(),
        grow,
        pins: vec![(b.joints[1].clone(), standard_pin(b.child.width - 0.6))],
        screws: vec![],
        qty: 1,
    }
}

/// The thumb: CMC yoke, metacarpal, proximal and distal, in their link frames.
pub fn thumb_parts() -> (BlockSpec, Vec<Seg>) {
    let m = model();
    let jf = m.joint("thumb_cmc_flex");
    let ja = m.joint("thumb_cmc_abd");
    let zl = [0.0, 0.0, 1.0];
    let frame_for = |x: V3, t: V3| {
        let x = unit(x);
        Pose::from_axes(x, cross(zl, x), zl, t)
    };
    let flex_f = frame_for(jf.axis, [0.0; 3]);
    let abd_f = frame_for(ja.axis, [0.0, 0.0, CMC_ABD_OFFSET]);
    // Look critique 2: a thick metacarpal and a broad distal pad (human thumb: 25 mm across the
    // IP, the pad about 20 mm wide).
    let (wmc, hmc) = ([26.0, 24.0], [23.0, 20.5]);
    let (wpp, hpp) = ([23.5, 22.0], [20.0, 18.0]);
    let (wdp, hdp) = ([22.0, 19.5], [18.0, 13.6]);
    let lmc = THUMB.mc - CMC_ABD_OFFSET;
    let mk = |frame: Pose, r: f64, width: f64, range: [f64; 2], pulley: f64| Hinge { frame, r_cap: r, width, slot_half: TONGUE_HALF + SLOT_CLEAR, tongue_half: TONGUE_HALF, range, gap: HINGE_GAP, drum_r: pulley + DRUM_OVER };
    let yoke_child = mk(abd_f, 0.5 * hmc[0] + 0.5, wmc[0], CMC_ABD, CMC_PULLEY_R);
    let yoke_parent = Hinge { r_cap: 6.2, width: 19.0, slot_half: 3.4 + SLOT_CLEAR, tongue_half: 3.4, ..mk(flex_f, 6.2, 19.0, CMC_FLEX, CMC_PULLEY_R) };
    // The IP pin is tilted (A7): both sides of the IP hinge use the tilted frame.
    let ip_tilt = Pose::rot([0.0, 1.0, 0.0], THUMB_IP_TILT_DEG.to_radians());
    // Lines past both CMC pins: on the bisectors of the two pin directions, 4.2 mm out.
    let (u1, u2) = (unit(jf.axis), unit(ja.axis));
    let b1 = unit(add(u1, u2));
    let b2 = unit(sub(u1, u2));
    let mut offs = vec![scale(b1, 4.2), scale(b1, -4.2), scale(b2, 4.2), scale(b2, -4.2)];
    offs.sort_by(|a, b| a[1].partial_cmp(&b[1]).unwrap());
    // offs[0], offs[1] palmar (flexors); offs[2], offs[3] dorsal (extensors).
    let (x_mcp, x_ip) = (1.4, -1.0);
    let r5 = CMC_PULLEY_R + 0.2;
    let (rm, rp) = (MCP_PULLEY_R + 0.2, PIP_PULLEY_R + 0.2);
    let o = |v: V3, z: f64| [v[0], v[1], z];
    let yoke_lines = vec![
        Line { name: "thumb_mcp_flexor".into(), pts: vec![o(offs[0], -10.0), o(offs[0], CMC_ABD_OFFSET)], knot: None },
        Line { name: "thumb_ip_flexor".into(), pts: vec![o(offs[1], -10.0), o(offs[1], CMC_ABD_OFFSET)], knot: None },
        Line { name: "thumb_mcp_extensor".into(), pts: vec![o(offs[3], -10.0), o(offs[3], CMC_ABD_OFFSET)], knot: None },
        Line { name: "thumb_ip_extensor".into(), pts: vec![o(offs[2], -10.0), o(offs[2], CMC_ABD_OFFSET)], knot: None },
        Line { name: "thumb_cmc_flex_flexor".into(), pts: vec![flex_f.point([0.0, -r5, 0.0]), flex_f.point([0.0, -r5, 4.5])], knot: Some(1.0) },
        Line { name: "thumb_cmc_flex_extensor".into(), pts: vec![flex_f.point([0.0, r5, 0.0]), flex_f.point([0.0, r5, 4.5])], knot: Some(-1.0) },
    ];
    let yoke = BlockSpec {
        name: "thumb_cmc".into(),
        link: "thumb_cmc".into(),
        parent: yoke_parent,
        child: yoke_child,
        w: wmc[0],
        h: hmc[0],
        lines: yoke_lines,
        grooves: vec![(0.0, CMC_PULLEY_R)],
        print: Pose::from_axes(cross(flex_f.axis(1), flex_f.axis(0)), flex_f.axis(1), flex_f.axis(0), [0.0; 3]).inverse(),
        print_note: "flexion pin vertical: its slip bore prints round and the tongue's layers lie across the pin load".into(),
        joints: ["thumb_cmc_flex".into(), "thumb_cmc_abd".into()],
    };
    let abd_child_frame = frame_for(ja.axis, [0.0; 3]);
    let metacarpal = Seg {
        name: "thumb_metacarpal".into(),
        link: "thumb_metacarpal".into(),
        len: lmc,
        w: wmc,
        h: hmc,
        prox: Some(Hinge { frame: abd_child_frame, ..yoke_child }),
        dist: Some(mk(Pose::trans([0.0, 0.0, lmc]), 0.5 * hpp[0] + 0.5, wpp[0], THUMB_MCP, MCP_PULLEY_R)),
        tip: false,
        grooves: vec![(0.0, CMC_PULLEY_R)],
        lines: vec![
            Line { name: "thumb_mcp_flexor".into(), pts: vec![o(offs[0], 0.0), [x_mcp, -rm, lmc]], knot: None },
            Line { name: "thumb_ip_flexor".into(), pts: vec![o(offs[1], 0.0), [x_ip, -rm, lmc]], knot: None },
            Line { name: "thumb_mcp_extensor".into(), pts: vec![o(offs[3], 0.0), [x_mcp, rm, lmc]], knot: None },
            Line { name: "thumb_ip_extensor".into(), pts: vec![o(offs[2], 0.0), [x_ip, rm, lmc]], knot: None },
            Line { name: "thumb_cmc_abd_flexor".into(), pts: vec![abd_child_frame.point([0.0, -r5, 0.0]), abd_child_frame.point([0.0, -r5, 4.5])], knot: Some(1.0) },
            Line { name: "thumb_cmc_abd_extensor".into(), pts: vec![abd_child_frame.point([0.0, r5, 0.0]), abd_child_frame.point([0.0, r5, 4.5])], knot: Some(-1.0) },
        ],
        screw: Some([3.4, 0.6 * lmc]),
        joints: [Some("thumb_cmc_abd".into()), Some("thumb_mcp".into())],
    };
    let proximal = Seg {
        name: "thumb_proximal".into(),
        link: "thumb_proximal".into(),
        len: THUMB.pp,
        w: wpp,
        h: hpp,
        prox: Some(mk(Pose::ID, 0.5 * hpp[0] + 0.5, wpp[0], THUMB_MCP, MCP_PULLEY_R)),
        dist: Some(mk(Pose::trans([0.0, 0.0, THUMB.pp]).then(&ip_tilt), 0.5 * hpp[1], wpp[1], THUMB_IP, PIP_PULLEY_R)),
        tip: false,
        grooves: vec![(x_mcp, MCP_PULLEY_R), (x_ip, MCP_PULLEY_R)],
        lines: vec![
            Line { name: "thumb_mcp_flexor".into(), pts: vec![[x_mcp, -rm, 0.0], [x_mcp, -rm, 8.5]], knot: Some(1.0) },
            Line { name: "thumb_mcp_extensor".into(), pts: vec![[x_mcp, rm, 0.0], [x_mcp, rm, 8.5]], knot: Some(1.0) },
            Line { name: "thumb_ip_flexor".into(), pts: vec![[x_ip, -rm, 0.0], [x_ip, -rp, THUMB.pp]], knot: None },
            Line { name: "thumb_ip_extensor".into(), pts: vec![[x_ip, rm, 0.0], [x_ip, rp, THUMB.pp]], knot: None },
        ],
        screw: Some([3.4, 0.55 * THUMB.pp]),
        joints: [Some("thumb_mcp".into()), Some("thumb_ip".into())],
    };
    let distal = Seg {
        name: "thumb_distal".into(),
        link: "thumb_distal".into(),
        len: THUMB.dp,
        w: wdp,
        h: hdp,
        prox: Some(mk(ip_tilt, 0.5 * hpp[1], wpp[1], THUMB_IP, PIP_PULLEY_R)),
        dist: None,
        tip: true,
        grooves: vec![(x_ip, PIP_PULLEY_R)],
        lines: vec![
            Line { name: "thumb_ip_flexor".into(), pts: vec![[x_ip, -rp, 0.0], [x_ip, -rp, 7.0]], knot: Some(-1.0) },
            Line { name: "thumb_ip_extensor".into(), pts: vec![[x_ip, rp, 0.0], [x_ip, rp, 7.0]], knot: Some(-1.0) },
        ],
        screw: Some([2.8, 0.5 * THUMB.dp]),
        joints: [Some("thumb_ip".into()), None],
    };
    (yoke, vec![metacarpal, proximal, distal])
}
