//! Every printed part of HandKit R5 as a signed distance shape in its link frame: phalanges
//! with pin forks and tongues, pads, palm, carpus, the forearm frame (the muscle bank), the
//! one-piece forearm sleeve, the wrist skin, the elbow cap and the spools.
//!
//! Joints are made by rule: the fork side keeps cheeks round the pin, the tongue side keeps a
//! disc, then each side is cut by the other's sweep over the joint range (0.5 mm gap), so
//! the ROM is clear by construction and the check (checks.rs) measures what is left.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::geom::*;
use crate::layout::*;
use crate::model::*;
use crate::sdf::*;
use crate::tendons::{Elem, Tendon};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Look {
    Shell,
    Pad,
    Mech,
    Skin,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Fastener {
    pub kind: String,
    /// Link-local position of the head (or the open end) and the insertion direction.
    pub at: V3,
    pub dir: V3,
    pub length_mm: f64,
    pub into: String,
}

#[derive(Clone)]
pub struct PartDef {
    pub name: String,
    pub link: String,
    pub material: &'static str,
    pub look: Look,
    pub shape: Shape,
    pub res: f64,
    /// Link frame to the print frame (the part's bed face down at z = 0 after the export
    /// moves it there).
    pub print: Pose,
    pub print_note: String,
    /// Copies in the link frame (most parts: one, at the identity).
    pub places: Vec<Pose>,
    pub fasteners: Vec<Fastener>,
    /// Flexible (TPU skin): excluded from rigid ROM collisions, bent with the wrist.
    pub flexible: bool,
    /// Assembly order hint (lower first) and a group name.
    pub order: u32,
    pub group: &'static str,
    /// Printed for the build but not assembled (the fit coupon).
    pub assembled: bool,
    /// Surfacing opens the part by a ball of this radius (mm, 0 none): the slivers and fins
    /// thinner than twice it, left between the joint sweeps, go (DFM thin wall).
    pub open: f64,
}

impl PartDef {
    fn new(name: &str, link: &str, material: &'static str, look: Look, shape: Shape, res: f64) -> PartDef {
        PartDef { name: name.into(), link: link.into(), material, look, shape, res, print: Pose::ID, print_note: String::new(), places: vec![Pose::ID], fasteners: vec![], flexible: false, order: 50, group: "hand", assembled: true, open: 0.0 }
    }
}

pub const GAP: f64 = 0.5;
/// The tongue side is cut by the already-slotted fork side with this small margin only.
pub const SECOND_GAP: f64 = 0.15;
pub const PTFE_R: f64 = 1.15;

pub fn fits() -> (f64, f64) {
    let p = crate::root().join("handkit/cad/fits.json");
    let v: serde_json::Value = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    (v["press_offset"].as_f64().unwrap_or(0.0), v["slip_offset"].as_f64().unwrap_or(0.3))
}
pub fn press_r() -> f64 {
    0.5 * (PIN_D + fits().0)
}
pub fn slip_r() -> f64 {
    0.5 * (PIN_D + fits().1)
}

/// Pin hole along local x through `c`, from x0 to x1.
fn pin_hole(c: V3, x0: f64, x1: f64, r: f64) -> Shape {
    cylinder([x0, c[1], c[2]], [x1, c[1], c[2]], r)
}

/// A hole that lets the pin rock +-`deg` about local y through `c` (the MCP and CMC rocking
/// pin): two cones meeting at the slip radius in the middle.
fn rocking_hole(c: V3, half_t: f64, deg: f64) -> Shape {
    let r0 = slip_r();
    let k = deg.to_radians().tan();
    let b = Aabb::new(sub(c, [half_t + 1.0, r0 + half_t * k + 1.0, r0 + half_t * k + 1.0]), add(c, [half_t + 1.0, r0 + half_t * k + 1.0, r0 + half_t * k + 1.0]));
    Shape::new(b, move |p| {
        let q = sub(p, c);
        // Rocking about y: the pin sweeps in the x-z plane; at |x| the allowed z offset grows.
        let rz = r0 + q[0].abs() * k;
        let dz = (q[2].abs() - (rz - r0)).max(0.0);
        let d = (q[1] * q[1] + dz * dz).sqrt() - r0;
        d.max(q[0].abs() - half_t - 1.0)
    })
}

/// Distance field of a lofted segment along local z: superellipse sections from (a0, b0) at
/// z0 to (a1, b1) at z1, centre y offset `yc`, ends rounded by `k`.
fn loft(z0: f64, z1: f64, a0: f64, b0: f64, a1: f64, b1: f64, yc: f64, n: f64, k: f64) -> Shape {
    let b = Aabb::new([-a0.max(a1) - 1.0, yc - b0.max(b1) - 1.0, z0 - 1.0], [a0.max(a1) + 1.0, yc + b0.max(b1) + 1.0, z1 + 1.0]);
    Shape::new(b, move |p| {
        let t = clamp01((p[2] - z0) / (z1 - z0));
        let a = lerp(a0, a1, t);
        let bb = lerp(b0, b1, t);
        let ds = superellipse(p[0], p[1] - yc, a, bb, n);
        let dz = (z0 - p[2]).max(p[2] - z1);
        -smin(-ds, -dz, k)
    })
}

/// The finger joint pair spec at a pin on local x.
#[derive(Clone, Copy)]
pub struct JointSpec {
    pub t: f64,
    pub rt: f64,
    pub rc: f64,
    pub rock_deg: f64,
}

pub fn spec_mcp(w: f64) -> JointSpec {
    JointSpec { t: (0.40 * w).max(7.5), rt: 8.0, rc: 9.6, rock_deg: 16.0 }
}
pub fn spec_pip(w: f64) -> JointSpec {
    JointSpec { t: (0.38 * w).max(6.8), rt: 5.9, rc: 7.6, rock_deg: 0.0 }
}
pub fn spec_dip(w: f64) -> JointSpec {
    JointSpec { t: (0.36 * w).max(6.2), rt: 5.9, rc: 7.0, rock_deg: 0.0 }
}

/// Fork end of a segment at pin `c` (local, axis x): cheeks only, slot cut for the tongue.
/// `toward`: +1 the segment lies on +z of the pin (a base), -1 on -z (a head).
fn fork_end(body: &Shape, c: V3, j: JointSpec, toward: f64, w: f64) -> Shape {
    let rc = j.rc;
    // Beyond the pin, keep only the round cheeks.
    let cyl = cylinder([-w, c[1], c[2]], [w, c[1], c[2]], rc);
    let segment_side = half_space(c, [0.0, 0.0, -toward]); // inside: the segment's side of the pin plane
    let keep = cyl.union(&segment_side);
    let shaped = body.and(&keep);
    // Slot for the tongue: the tongue's disc plus room to rock.
    let extra = j.rock_deg.to_radians().sin() * j.rt;
    let half = 0.5 * j.t + GAP + extra;
    let slot_disc = cylinder([-half, c[1], c[2]], [half, c[1], c[2]], j.rt + GAP);
    let slot_back = bx([-half, c[1] - 30.0, c[2] - 30.0], [half, c[1] + 30.0, c[2]]).at(Pose::trans([0.0, 0.0, 0.0]));
    // slot_back: the half of the slot on the far side of the pin (where the tongue's neck runs).
    let slot_back = if toward > 0.0 { slot_back } else { bx([-half, c[1] - 30.0, c[2]], [half, c[1] + 30.0, c[2] + 30.0]) };
    shaped.minus(&slot_disc.union(&slot_back))
}

/// Tongue end: near the pin only the central |x| < t / 2 stays, ending in a disc.
fn tongue_end(body: &Shape, c: V3, j: JointSpec, toward: f64) -> Shape {
    let lateral = {
        let h = 0.5 * j.t;
        let reach = j.rc + GAP;
        // |x| > h within reach of the pin's plane on the segment side, and everything beyond.
        let zc = c[2];
        let b = body.b;
        Shape::new(b, move |p| {
            let dz = toward * (zc - p[2]); // > 0 on the segment side
            let inside_band = reach - dz; // > 0 when within `reach` of the pin plane
            let lat = p[0].abs() - h; // > 0 outside the tongue
            // Remove where lat > 0 and inside_band > 0; keep the rest.
            lat.min(inside_band)
        })
    };
    let disc = cylinder([-30.0, c[1], c[2]], [30.0, c[1], c[2]], j.rt);
    let keep = disc.union(&half_space(c, [0.0, 0.0, toward]));
    body.and(&keep).and(&lateral)
}

// ---------------------------------------------------------------- fingers

pub struct FingerParts {
    pub proximal: PartDef,
    pub middle: PartDef,
    pub distal: PartDef,
    pub pad: PartDef,
}

fn finger_dims(d: &Digit) -> [[f64; 4]; 3] {
    let w = d.w_pip;
    // (half width base, half height base, half width head, half height head)
    [[0.5 * w + 0.9, 0.42 * w, 0.5 * w, 0.40 * w], [0.5 * w * 0.97, 0.39 * w, 0.5 * w * 0.9, 0.36 * w], [0.5 * w * 0.9, 0.36 * w, 0.5 * w * 0.78, 0.30 * w]]
}

/// Phalanx shapes before the mutual sweep cuts (local frames).
pub fn finger_raw(d: &Digit) -> (Shape, Shape, Shape) {
    let w = d.w_pip;
    let dm = finger_dims(d);
    let (jm, jp, jd) = (spec_mcp(w + 1.5), spec_pip(w), spec_dip(w * 0.92));
    // Proximal: MCP fork base at 0, PIP tongue head at pp.
    let p0 = loft(-jm.rc, d.pp + jp.rt, dm[0][0], dm[0][1], dm[0][2], dm[0][3], 0.3, SECTION_N, 3.0);
    let p1 = fork_end(&p0, [0.0; 3], jm, 1.0, w);
    let prox = tongue_end(&p1, [0.0, 0.0, d.pp], jp, 1.0);
    // Middle: PIP fork base, DIP fork head.
    let m0 = loft(-jp.rc, d.mp + jd.rc, dm[1][0], dm[1][1], dm[1][2], dm[1][3], 0.3, SECTION_N, 3.0);
    let m1 = fork_end(&m0, [0.0; 3], jp, 1.0, w);
    let mid = fork_end(&m1, [0.0, 0.0, d.mp], jd, -1.0, w);
    // Distal: DIP tongue base, rounded tip with the nail line.
    let tip = d.dp;
    let dl = loft(-jd.rt, tip, dm[2][0], dm[2][1], dm[2][2], dm[2][3], 0.0, SECTION_N, 0.5 * dm[2][2] + 1.0);
    let dist = tongue_end(&dl, [0.0; 3], jd, -1.0);
    (prox, mid, dist)
}

/// Fingertip pad region (TPU) of a distal phalanx: the palmar half and the tip, 3 mm.
pub fn pad_region(dist_outer: &Shape, tip: f64, y_split: f64, z0: f64, t: f64) -> Shape {
    let inner = dist_outer.offset(-t);
    let o = dist_outer.clone();
    let b = o.b;
    Shape::new(b, move |p| {
        let shell = o.d(p).max(-inner.d(p));
        // Palmar of the split plane (rising toward the tip so the pad wraps the tip), distal
        // of z0.
        let rise = smoothstep(tip - 7.0, tip, p[2]) * 6.0;
        let palmar = p[1] - (y_split + rise);
        let prox = z0 - p[2];
        shell.max(palmar).max(prox)
    })
}

/// Palmar phalanx pad (sim mesh pass item 14): a TPU saddle PAD_T thick, inlaid in the
/// palmar half of a proximal or middle phalanx between z0 and z1 (clear of the joints), wrapping
/// past the widest point of the section (y_split above the axis) so it snaps on; the tendon
/// channels keep a PETG ring (the pad stops 1.2 mm round them).
pub const PHALANX_PAD_T: f64 = 4.2;
pub fn palmar_pad(outer: &Shape, z0: f64, z1: f64, y_split: f64, tendons: &[Tendon], link: &str) -> Shape {
    let t = PHALANX_PAD_T;
    let inner = outer.offset(-t);
    let o = outer.clone();
    let band = Shape::new(o.b, move |p| o.d(p).max(-inner.d(p)).max(p[1] - y_split).max(z0 - p[2]).max(p[2] - z1));
    // The PTFE tube runs through the pad (a TPU sheath over the span, like the flexor sheath
    // under the pulp): a ring of core round it would float inside the pad.
    band.minus(&channels(tendons, link, PTFE_R + 0.3))
}

// ---------------------------------------------------------------- builders

pub struct Hand {
    pub model: Model,
    pub act: Actuator,
    pub parts: Vec<PartDef>,
    pub tendons: Vec<Tendon>,
    pub homes: BTreeMap<String, Pose>,
}

pub fn rel(m: &Model, base: &str, other: &str, a: &Angles) -> Pose {
    let p = m.poses(a);
    p[base].inverse().then(&p[other])
}

pub fn linspace(a: f64, b: f64, n: usize) -> Vec<f64> {
    (0..n).map(|i| a + (b - a) * i as f64 / (n - 1).max(1) as f64).collect()
}

pub fn grid(axes: &[(&str, Vec<f64>)]) -> Vec<Angles> {
    let mut out = vec![Angles::new()];
    for (n, vals) in axes {
        let mut next = Vec::new();
        for a in &out {
            for v in vals {
                let mut b = a.clone();
                b.insert(n.to_string(), *v);
                next.push(b);
            }
        }
        out = next;
    }
    out
}

/// The union of `s` (in link `other`) placed at every grid pose, in link `base`'s frame.
pub fn sweep(m: &Model, s: &Shape, base: &str, other: &str, g: &[Angles], gap: f64) -> Shape {
    union(g.iter().map(|a| s.at(rel(m, base, other, a)).offset(gap)).collect())
}

/// A sweep whose neighbouring copies blend over `k` mm: the cavity it cuts has no cusps (the
/// cusps print as thin ridges, DFM thin wall). The cavity only grows (smin <= min).
pub fn sweep_smooth(m: &Model, s: &Shape, base: &str, other: &str, g: &[Angles], gap: f64, k: f64) -> Shape {
    union_smooth(g.iter().map(|a| s.at(rel(m, base, other, a)).offset(gap)).collect(), k)
}

/// Channel capsules for every pair of consecutive sites of a tendon in `link` (PTFE-lined).
/// The TAB adductor's redirect pin in the palm (link frame): centre and axis (square to the
/// strand's bend from the palm entry toward the drum's tangent point).
pub fn tab_redirect_pin(m: &Model, tendons: &[Tendon]) -> Option<(V3, V3)> {
    let cmc_p = rel(m, "palm", "thumb_cmc", &zero());
    let t = tendons.iter().find(|t| t.name == "tab_adductor")?;
    let el = &t.branches.first()?.elems;
    let mut entry = None;
    let mut pin = None;
    let mut tp = None;
    for e in el {
        match e {
            Elem::Site { link, p, name } if link == "palm" && name == "radial_entry" => entry = Some(*p),
            Elem::Site { link, p, name } if link == "palm" && name == "tab_redirect" => pin = Some(*p),
            Elem::Wrap { link, c, r, side, .. } if link == "thumb_cmc" && pin.is_some() && tp.is_none() => tp = Some(cmc_p.point(add(*c, scale(*side, *r)))),
            _ => {}
        }
    }
    let (e, q, tp) = (entry?, pin?, tp?);
    let ax = unit(cross(unit(sub(q, e)), unit(sub(tp, q))));
    Some((q, ax))
}

pub fn channels(tendons: &[Tendon], link: &str, r: f64) -> Shape {
    let mut caps = Vec::new();
    for t in tendons {
        for b in &t.branches {
            let mut prev: Option<(String, V3)> = None;
            for e in &b.elems {
                if let Elem::Site { link: l, p, .. } = e {
                    if let Some((pl, pp)) = &prev {
                        if pl == link && l == link {
                            caps.push(capsule(*pp, *p, r));
                        }
                    }
                    prev = Some((l.clone(), *p));
                } else {
                    // A wrap keeps the run in the same link going.
                }
            }
        }
    }
    union(caps)
}

fn to_link(homes: &BTreeMap<String, Pose>, link: &str, s: &Shape) -> Shape {
    s.at(homes[link].inverse())
}

/// Phalanx print: pin axes (local x) vertical, on its side.
fn side_print() -> Pose {
    // Link x (the pin axes) to bed z.
    Pose::from_axes([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3])
}

pub fn build() -> Hand {
    let m = model();
    let act = Actuator::load();
    let homes = m.poses(&zero());
    let tendons = tendons(&m, &act);
    let mut parts: Vec<PartDef> = Vec::new();
    let x = [1.0, 0.0, 0.0];
    let (pr, sr) = (press_r(), slip_r());

    // ---------------- fingers
    let mut prox_raw: Vec<Shape> = Vec::new();
    for (fi, d) in FINGERS.iter().enumerate() {
        let n = d.name;
        let w = d.w_pip;
        let (jm, jp, jd) = (spec_mcp(w + 1.5), spec_pip(w), spec_dip(w * 0.92));
        let (p_raw, m_raw, d_raw) = finger_raw(d);
        let (lp, lm, ld) = (format!("{n}_proximal"), format!("{n}_middle"), format!("{n}_distal"));
        // Mutual sweeps at PIP and DIP.
        let near = |c: V3, r: f64| sphere(c, r);
        let g_pip = grid(&[(&format!("{n}_pip"), linspace(PIP[0] - 2.0, PIP[1] + 2.0, 15))]);
        let g_dip = grid(&[(&format!("{n}_pip"), linspace(PIP[0] - 2.0, PIP[1] + 2.0, 15))]);
        // PIP: parent proximal (tongue) loses what the middle sweeps near the pin; then the
        // middle loses what is left of the proximal there.
        // Fork side first (cut by the tongue's sweep), then the tongue by what is left.
        // Extensor hood ridge (FEA EDC hood arc SF 0.22 / 0.32): the EDC liner ran 0.4 to
        // 0.8 mm under the dorsal surface over the MCP fork; a 3 mm ridge over it, like the
        // human extensor hood, gives the liner a wall. The palm head sweep still clears it.
        // Not on the little finger: its sweep cuts the palm's little tongue loose behind the
        // pin (a 399 mm3 second body).
        let p_raw = if n == "little" { p_raw } else { p_raw.smooth_union(&capsule([0.0, 7.0, -1.0], [0.0, 6.8, d.pp - 12.0], 3.0), 2.0) };
        let p_env = p_raw.clone();
        let sw_palm = sweep(&m, &palm_head(fi), &lp, "palm", &mcp_grid(fi), GAP);
        let p_raw = p_raw.minus(&sw_palm);
        let p_near = p_raw.and(&near([0.0, 0.0, d.pp], 13.0));
        let sw_pip = sweep(&m, &p_near, &lm, &lp, &g_pip, GAP);
        let m1 = m_raw.minus(&sw_pip);
        let m_near = m1.and(&near([0.0; 3], 13.0));
        let sw_mc = sweep(&m, &cheeks(&m_near, 0.5 * jp.t), &lp, &lm, &g_pip, SECOND_GAP);
        let p1 = p_raw.minus(&sw_mc);
        // DIP: parent middle (fork), child distal (tongue).
        let d_near = d_raw.and(&near([0.0; 3], 12.0));
        let sw_dm = sweep(&m, &d_near, &lm, &ld, &g_dip, GAP);
        let m2 = m1.minus(&sw_dm);
        let m_near2 = m2.and(&near([0.0, 0.0, d.mp], 12.0));
        let d1 = d_raw.minus(&sweep(&m, &cheeks(&m_near2, 0.5 * jd.t), &ld, &lm, &g_dip, SECOND_GAP));
        // Pins: PIP pressed in the middle's cheeks, running in the proximal tongue; DIP
        // pressed in the middle's cheeks, running in the distal tongue.
        let wp = 0.5 * w + 2.0;
        let mut prox = p1.minus(&pin_hole([0.0, 0.0, d.pp], -wp, wp, sr));
        let mut mid = m2.minus(&pin_hole([0.0; 3], -wp, wp, pr)).minus(&pin_hole([0.0, 0.0, d.mp], -wp, wp, pr));
        let mut dist = d1.minus(&pin_hole([0.0; 3], -wp, wp, sr));
        // MCP rocking pin pressed in the proximal's cheeks.
        prox = prox.minus(&pin_hole([0.0; 3], -wp, wp, pr));
        // ORL: a 0.6 mm groove in the proximal tongue (r 3.15) and the distal tongue (r 4.5),
        // a 1.8 mm slot through the middle between its cheeks.
        let groove = |c: V3, r: f64, rmax: f64| cylinder([-0.65, c[1], c[2]], [0.65, c[1], c[2]], rmax).minus(&cylinder([-1.0, c[1], c[2]], [1.0, c[1], c[2]], r - 0.35));
        prox = prox.minus(&groove([0.0, 0.0, d.pp], 3.15, jp.rt + 1.0));
        dist = dist.minus(&groove([0.0; 3], 4.5, jd.rt + 1.0));
        mid = mid.minus(&bx([-0.9, -4.9, -2.0], [0.9, 4.9, d.mp + 2.0]));
        // Tendon channels (PTFE 1 x 2 mm liners) and termination pin pockets.
        prox = prox.minus(&channels(&tendons, &lp, PTFE_R));
        mid = mid.minus(&channels(&tendons, &lm, PTFE_R));
        dist = dist.minus(&channels(&tendons, &ld, PTFE_R));
        // FDP insertion: a 3 mm steel pin across the distal base (C3 / NG2: drum wrap + loop
        // on the pin, no glue), EDC central slip: same on the middle base.
        dist = dist.minus(&pin_hole([0.0, -4.2, 5.5], -0.5 * w, 0.5 * w, pr));
        // EDC central slip pin: at (y 6, z 3.5) it sat over the tongue's sweep with only the
        // 1 mm cheek edges round it (FEA little_middle SF 0.11). Now 7 mm distal of the PIP in
        // the solid base, in a dorsal tubercle (as the human middle phalanx has for the slip),
        // clear of the proximal's sweep, with a groove from the drum to the pin.
        let cs = CENTRAL_SLIP;
        let tub = capsule([-(0.5 * w - 2.0), cs[1], cs[2]], [0.5 * w - 2.0, cs[1], cs[2]], pr + 1.6).minus(&sw_pip);
        mid = mid.union(&tub.minus(&bx([-0.9, -4.9, -2.0], [0.9, 4.9, d.mp + 2.0])));
        mid = mid.minus(&pin_hole(cs, -(0.5 * w - 2.0), 0.5 * w - 2.0, pr));
        mid = mid.minus(&capsule([0.0, 6.4, 0.0], cs, 0.7));
        // Fingertip pad: TPU over the palmar side and the tip; the core is recessed by 0.15.
        let dm = finger_dims(d);
        let pad = pad_region(&d1, d.dp, -0.6, (0.25 * d.dp).max(jd.rc + 2.5), 3.0);
        let pegs = union(vec![cylinder([0.0, -1.5, 0.55 * d.dp], [0.0, -5.5, 0.55 * d.dp], 1.3), cylinder([0.0, 0.0, d.dp - 4.5], [0.0, 0.0, d.dp - 1.0], 1.3).at(Pose::ID)]);
        let pad_shape = pad.union(&pegs.and(&d1.offset(-0.5))).minus(&channels(&tendons, &ld, PTFE_R));
        dist = dist.minus(&pad.offset(0.15)).minus(&pegs.offset(0.2));
        // Proximal and middle palmar pads (TPU 95A, 4.2 mm), clear of the MCP cheeks, the PIP
        // and the DIP.
        let ppad = palmar_pad(&p1, jm.rc + 8.0, d.pp - jp.rt - 3.5, -3.5, &tendons, &lp);
        let mpad = palmar_pad(&m2, jp.rc + 3.5, d.mp - jd.rt - 3.0, 1.0, &tendons, &lm);
        prox = prox.minus(&ppad.offset(0.15));
        mid = mid.minus(&mpad.offset(0.15));
        // Cord edges (FEA VF-4, dc53ed5a): the pulley entries and exits (A2, A4) read the cord's
        // own 1 mm, the FDP ran in an open groove with nothing palmar of it. Each proximal bend
        // gets a seat of R CORD_EDGE_R (a pulley roof at most 1.8 mm proud, inside the joint
        // sweeps), the sharp corner cut back to it; the proximal pad clears its seats. None round
        // the PIP head (ROM pip_max met them at 0.5 mm). The middle phalanges keep their edges:
        // on c5098ade their A4 seats took ring_middle from SF 0.40 to 0.07 and little_middle
        // from 0.46 to 0.24 (the next contact sharper), and the seat alone did not help.
        let clip_p = p_env.offset(1.8).minus(&sw_palm).minus(&sw_mc).minus(&sphere([0.0, 0.0, d.pp], 14.0));
        let (p2, seat_p, _) = round_cord_edges(&prox, &bends(&m, &tendons, &lp, Pose::ID), Some(&clip_p), 1.0);
        prox = p2.minus(&channels(&tendons, &lp, PTFE_R));
        let ppad = ppad.minus(&seat_p.offset(0.15));
        let _ = (jm, dm);
        let mut pp = PartDef::new(&format!("{n}_proximal"), &lp, "PETG", Look::Shell, prox, 0.22);
        pp.print = side_print();
        pp.print_note = "on its side: MCP and PIP pin axes vertical (B3); drill press holes 2.9, running holes 3.1 (B2)".into();
        pp.order = 30 + fi as u32;
        pp.group = "finger";
        let mut mp = PartDef::new(&format!("{n}_middle"), &lm, "PETG", Look::Shell, mid, 0.2);
        mp.print = side_print();
        mp.print_note = "on its side: PIP and DIP pin axes vertical".into();
        mp.order = 30 + fi as u32;
        mp.group = "finger";
        mp.open = 0.4;
        let mut dp = PartDef::new(&format!("{n}_distal"), &ld, "PETG", Look::Shell, dist, 0.2);
        dp.print = side_print();
        dp.print_note = "on its side: DIP pin axis vertical; the pad face is hidden under the TPU pad".into();
        dp.order = 30 + fi as u32;
        dp.group = "finger";
        let mut pd = PartDef::new(&format!("{n}_tip_pad"), &ld, "TPU 95A", Look::Pad, pad_shape, 0.2);
        // Pad prints nail face down? It is a cup: print the open (dorsal) face down.
        pd.print = Pose::rot([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2);
        pd.print_note = "open side down, 20 % gyroid so the pad stays soft".into();
        pd.order = 36;
        pd.group = "finger";
        let mut ppd = PartDef::new(&format!("{n}_proximal_pad"), &lp, "TPU 95A", Look::Pad, ppad, 0.2);
        ppd.print = Pose::rot([1.0, 0.0, 0.0], -std::f64::consts::FRAC_PI_2);
        ppd.print_note = "open (dorsal) side down, 20 % gyroid; snaps over the phalanx".into();
        ppd.order = 37;
        ppd.group = "finger";
        let mut mpd = PartDef::new(&format!("{n}_middle_pad"), &lm, "TPU 95A", Look::Pad, mpad, 0.2);
        mpd.print = Pose::rot([1.0, 0.0, 0.0], -std::f64::consts::FRAC_PI_2);
        mpd.print_note = "open (dorsal) side down, 20 % gyroid; snaps over the phalanx".into();
        mpd.order = 37;
        mpd.group = "finger";
        parts.extend([pp, mp, dp, pd, ppd, mpd]);
        prox_raw.push(p1.clone());
        let _ = x;
        let _ = fi;
    }

    // ---------------- thumb
    let tw = THUMB.w_pip;
    let (jc, jtm, jti) = (CMC_SPEC, spec_pip(tw), spec_pip(tw * 0.95));
    let mc_raw = {
        let b = loft(-jc.rc, THUMB.mc + jtm.rt, 0.5 * tw + 0.5, 0.42 * tw, 0.5 * tw * 0.92, 0.38 * tw, 0.0, SECTION_N, 3.0);
        let b = fork_end(&b, [0.0; 3], jc, 1.0, tw);
        tongue_end(&b, [0.0, 0.0, THUMB.mc], jtm, 1.0)
    };
    let tp_raw = {
        let b = loft(-jtm.rc, THUMB.pp + jti.rt, 0.5 * tw * 0.95, 0.38 * tw, 0.5 * tw * 0.88, 0.35 * tw, 0.2, SECTION_N, 3.0);
        let b = fork_end(&b, [0.0; 3], jtm, 1.0, tw);
        // The IP pin is tilted: shape the tongue in a frame whose x is the pin.
        let r = ip_frame([0.0, 0.0, THUMB.pp]);
        tongue_end(&b.at(r.inverse()), [0.0; 3], jti, 1.0).at(r)
    };
    let td_raw = {
        let b = loft(-jti.rc, THUMB.dp, 0.5 * tw * 0.9, 0.34 * tw, 0.5 * tw * 0.8, 0.28 * tw, 0.0, SECTION_N, 0.5 * tw * 0.8);
        let r = ip_frame([0.0; 3]);
        fork_end(&b.at(r.inverse()), [0.0; 3], jti, 1.0, tw).at(r)
    };
    {
        let g_mcp = grid(&[("thumb_mcp", linspace(THUMB_MCP[0] - 2.0, THUMB_MCP[1] + 2.0, 13))]);
        let g_ip = grid(&[("thumb_ip", linspace(THUMB_IP[0] - 2.0, THUMB_IP[1] + 2.0, 13))]);
        let near = |c: V3, r: f64| sphere(c, r);
        let mc_env = mc_raw.clone();
        let sw_mc_trap = sweep(&m, &trapezium_tongue(), "thumb_metacarpal", "thumb_cmc", &cmc_flex_grid(), GAP);
        let mc_raw = mc_raw.minus(&sw_mc_trap);
        // Trapezium: the metacarpal fork's cheeks swept over flexion, pin holes, TAB anchors.
        let mut trap = trapezium_raw().minus(&sweep(&m, &cheeks(&mc_raw.and(&near([0.0; 3], 14.0)), 0.5 * jc.t), "thumb_cmc", "thumb_metacarpal", &cmc_flex_grid(), SECOND_GAP));
        let d = CMC_ABD_OFFSET;
        trap = trap.minus(&cylinder([-6.0, 0.0, d], [6.0, 0.0, d], sr)).minus(&cylinder([0.0, -7.0, 0.0], [0.0, 7.0, 0.0], sr));
        trap = trap.minus(&channels(&tendons, "thumb_cmc", PTFE_R));
        let sw_tp_mc = sweep(&m, &mc_raw.and(&near([0.0, 0.0, THUMB.mc], 14.0)), "thumb_proximal", "thumb_metacarpal", &g_mcp, GAP);
        let tp1 = tp_raw.minus(&sw_tp_mc);
        let sw_mc_tp = sweep(&m, &cheeks(&tp1.and(&near([0.0; 3], 14.0)), 0.5 * jtm.t), "thumb_metacarpal", "thumb_proximal", &g_mcp, SECOND_GAP);
        let mc1 = mc_raw.minus(&sw_mc_tp);
        let td1 = td_raw.minus(&sweep(&m, &tp1.and(&near([0.0, 0.0, THUMB.pp], 13.0)), "thumb_distal", "thumb_proximal", &g_ip, GAP));
        let ipf = ip_frame([0.0; 3]);
        let sw_tp_td = sweep(&m, &cheeks(&td1.and(&near([0.0; 3], 13.0)).at(ipf.inverse()), 0.5 * jti.t).at(ipf), "thumb_proximal", "thumb_distal", &g_ip, SECOND_GAP);
        let tp2 = tp1.minus(&sw_tp_td);
        let wp = 0.5 * tw + 2.0;
        let ipa = thumb_ip_axis();
        let ip_hole = |r: f64| cylinder(scale(ipa, -wp), scale(ipa, wp), r);
        let mut mc = mc1.minus(&pin_hole([0.0; 3], -wp, wp, pr)).minus(&pin_hole([0.0, 0.0, THUMB.mc], -wp, wp, sr));
        let mut tpx = tp2.minus(&pin_hole([0.0; 3], -wp, wp, pr)).minus(&cylinder(add([0.0, 0.0, THUMB.pp], scale(ipa, -wp)), add([0.0, 0.0, THUMB.pp], scale(ipa, wp)), sr));
        let mut tdx = td1.minus(&ip_hole(pr));
        mc = mc.minus(&channels(&tendons, "thumb_metacarpal", PTFE_R));
        tpx = tpx.minus(&channels(&tendons, "thumb_proximal", PTFE_R));
        tdx = tdx.minus(&channels(&tendons, "thumb_distal", PTFE_R));
        // Cord edges (FEA VF-4): the mc_in, pp_in and pp_out bends get seats of R CORD_EDGE_R
        // (the EPL pp_out roof was thinner than the 0.4 mm opening and printed as nothing).
        let clip_mc = mc_env.offset(1.8).minus(&sw_mc_trap).minus(&sw_mc_tp);
        // Palmar side (sim item 21): the FPL seats stood 1.7 mm proud of the pad face and met
        // the ball first. The FPL now runs TP_FPL_Y deep (layout.rs) and a palmar seat stops at
        // y TP_SEAT_Y, 0.5 mm inside the pad face (y -7.9), so the ball meets the TPU first.
        // No seat round the IP head: the distal turns there (ROM thumb_ip_max met a seat).
        let clip_tp = tp_raw.offset(1.8).minus(&sw_tp_mc).minus(&sw_tp_td).minus(&sphere([0.0, 0.0, THUMB.pp], 11.0));
        let clip_tp = clip_tp.and(&half_space([0.0, TP_SEAT_Y, 0.0], [0.0, -1.0, 0.0]));
        let (mc_r, seat_mc, _) = round_cord_edges(&mc, &bends(&m, &tendons, "thumb_metacarpal", Pose::ID), Some(&clip_mc), 1.0);
        let (tp_r, seat_tp, _) = round_cord_edges(&tpx, &bends(&m, &tendons, "thumb_proximal", Pose::ID), Some(&clip_tp), 1.0);
        mc = mc_r.minus(&channels(&tendons, "thumb_metacarpal", PTFE_R)).minus(&pin_hole([0.0; 3], -wp, wp, pr)).minus(&pin_hole([0.0, 0.0, THUMB.mc], -wp, wp, sr));
        // EPL pp_out roof (FEA VF-4: at home the cord there presses dorsally on a roof thinner
        // than the 0.4 mm opening, the site was in air): a 2.6 mm rib over the channel, clear
        // of the distal phalanx over the IP range.
        let sw_td_tp = sweep(&m, &td1.and(&near([0.0; 3], 13.0)), "thumb_proximal", "thumb_distal", &g_ip, GAP);
        let epl_roof = capsule([0.0, 7.2, THUMB.pp - 13.0], [0.0, 7.2, THUMB.pp - 8.0], 2.6).minus(&sw_td_tp);
        let tp_r = tp_r.smooth_union(&epl_roof, 1.0);
        tpx = tp_r.minus(&channels(&tendons, "thumb_proximal", PTFE_R)).minus(&pin_hole([0.0; 3], -wp, wp, pr)).minus(&cylinder(add([0.0, 0.0, THUMB.pp], scale(ipa, -wp)), add([0.0, 0.0, THUMB.pp], scale(ipa, wp)), sr));
        // EPL pin over the metacarpal head; OPP drum groove on the ulnar cheek (r 7, 1.4 wide).
        mc = mc.minus(&pin_hole([0.0, 7.5, THUMB.mc - 3.0], -3.0, 3.0, pr));
        mc = mc.minus(&cylinder([-8.7, 0.0, 0.0], [-7.3, 0.0, 0.0], 12.0).minus(&cylinder([-9.0, 0.0, 0.0], [-7.0, 0.0, 0.0], 7.0)));
        tdx = tdx.minus(&pin_hole([0.0, -4.5, 6.0], -0.5 * tw, 0.5 * tw, pr));
        // Tip pad and thenar pad.
        let pad = pad_region(&td1, THUMB.dp, -0.5, (0.2 * THUMB.dp).max(jti.rc + 2.5), 3.2);
        let pegs = cylinder([0.0, -1.5, 0.55 * THUMB.dp], [0.0, -5.5, 0.55 * THUMB.dp], 1.3);
        let tpad = pad.union(&pegs.and(&td1.offset(-0.5))).minus(&channels(&tendons, "thumb_distal", PTFE_R));
        tdx = tdx.minus(&pad.offset(0.15)).minus(&pegs.offset(0.2));
        let tppad = palmar_pad(&tp2, jtm.rc + 5.0, THUMB.pp - jti.rt - 3.5, 1.0, &tendons, "thumb_proximal").minus(&seat_tp.offset(0.15));
        tpx = tpx.minus(&tppad.offset(0.15));
        // Thenar: a soft 5 mm pad over the palmar-radial face of the metacarpal (the thenar
        // eminence), clipped on two pegs.
        let thenar_outer = loft(11.0, THUMB.mc - 7.0, 0.5 * tw + 4.5, 0.42 * tw + 4.5, 0.5 * tw + 2.0, 0.38 * tw + 2.5, -1.0, 2.3, 6.0);
        let thenar = thenar_outer.minus(&mc_raw.offset(0.15)).minus(&seat_mc.offset(0.15)).and(&half_space([0.0, -1.0, 0.0], [0.0, 1.0, 0.0])).minus(&channels(&tendons, "thumb_metacarpal", PTFE_R + 0.3));
        let tpegs = union(vec![cylinder([1.5, -4.0, 16.0], [1.5, -9.0, 16.0], 1.4), cylinder([1.5, -4.0, 30.0], [1.5, -9.0, 30.0], 1.4)]);
        let thenar = thenar.union(&tpegs.and(&mc_raw.offset(-0.6))).minus(&sweep(&m, &tp2.and(&near([0.0; 3], 16.0)), "thumb_metacarpal", "thumb_proximal", &g_mcp, GAP));
        mc = mc.minus(&tpegs.offset(0.2));
        let mut a = PartDef::new("thumb_metacarpal", "thumb_metacarpal", "PETG", Look::Shell, mc, 0.22);
        a.print = side_print();
        a.print_note = "on its side: CMC and MCP pin axes vertical".into();
        a.order = 40;
        a.group = "thumb";
        let mut b = PartDef::new("thumb_proximal", "thumb_proximal", "PETG", Look::Shell, tpx, 0.2);
        b.print = side_print();
        b.print_note = "on its side: MCP pin vertical, IP pin 7 deg off (drill it)".into();
        b.order = 41;
        b.group = "thumb";
        let mut c = PartDef::new("thumb_distal", "thumb_distal", "PETG", Look::Shell, tdx, 0.2);
        c.print = side_print();
        c.print_note = "on its side; pad face hidden under the TPU pad".into();
        c.order = 42;
        c.group = "thumb";
        let mut dpd = PartDef::new("thumb_tip_pad", "thumb_distal", "TPU 95A", Look::Pad, tpad, 0.2);
        dpd.print = Pose::rot([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2);
        dpd.print_note = "open side down".into();
        dpd.order = 43;
        dpd.group = "thumb";
        let mut tz = PartDef::new("thumb_trapezium", "thumb_cmc", "PETG", Look::Mech, trap, 0.15);
        tz.print = Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]);
        tz.print_note = "abduction pin axis vertical (round end on the bed); the flexion pin bore is horizontal: print it 2.8 and drill 3.1".into();
        tz.order = 39;
        tz.group = "thumb";
        parts.push(tz);
        let mut e = PartDef::new("thenar_pad", "thumb_metacarpal", "TPU 95A", Look::Pad, thenar, 0.3);
        e.print = Pose::rot([1.0, 0.0, 0.0], -std::f64::consts::FRAC_PI_2);
        e.print_note = "inner face down (it is hidden against the metacarpal)".into();
        e.order = 44;
        e.group = "thumb";
        let mut tpp = PartDef::new("thumb_proximal_pad", "thumb_proximal", "TPU 95A", Look::Pad, tppad, 0.2);
        tpp.print = Pose::rot([1.0, 0.0, 0.0], -std::f64::consts::FRAC_PI_2);
        tpp.print_note = "open (dorsal) side down, 20 % gyroid; snaps over the phalanx".into();
        tpp.order = 43;
        tpp.group = "thumb";
        parts.extend([a, b, c, dpd, e, tpp]);
    }
    // The palm clears the metacarpal with its thenar pad (the pad swings with it).
    let mc_shape = parts.iter().find(|p| p.name == "thumb_metacarpal").unwrap().shape.union(&parts.iter().find(|p| p.name == "thenar_pad").unwrap().shape);

    // ---------------- palm
    let tp_shape = parts.iter().find(|p| p.name == "thumb_proximal").unwrap().shape.clone();
    let palm = palm_parts(&m, &homes, &tendons, &prox_raw, &mc_raw, &mc_shape, &tp_shape);
    parts.extend(palm);

    // ---------------- carpus, forearm, elbow
    parts.extend(wrist_and_forearm(&m, &homes, &tendons, &act));

    // ---------------- fit coupon (first print, not assembled)
    parts.push(fit_coupon());

    // DFM (viaform-report 2026-11-28): slivers under 0.4 mm (2 to 7 % of wall samples) where
    // the joint sweeps, pad recesses and bores meet on the proximal phalanges, the middle pads,
    // the trapezium and the thumb proximal (and the frame, round the clevis cheeks and the lane
    // plate): open them like the palm and the middles.
    for p in parts.iter_mut() {
        let sliver = p.name.ends_with("_proximal") || p.name.ends_with("_middle_pad") || p.name == "thumb_trapezium";
        if sliver && p.open == 0.0 {
            p.open = 0.4;
        }
    }

    Hand { model: m, act, parts, tendons, homes }
}

/// Only the fork's cheeks (|x| beyond the tongue's half width): the second sweep cut uses
/// them, the fork's middle has already been slotted by the tongue.
fn cheeks(s: &Shape, h: f64) -> Shape {
    s.and(&Shape::new(s.b, move |p| h + 0.2 - p[0].abs()))
}

/// A frame at `c` whose x is the thumb IP pin and whose z stays near the digit's axis.
fn ip_frame(c: V3) -> Pose {
    let x = thumb_ip_axis();
    let z = unit(sub([0.0, 0.0, 1.0], scale(x, x[2])));
    Pose::from_axes(x, cross(z, x), z, c)
}

// ---------------------------------------------------------------- palm

/// The palm's MCP head of finger `fi` (a tongue round the rocking pin), palm frame.
pub fn palm_head(fi: usize) -> Shape {
    let m = model();
    let d = &FINGERS[fi];
    let j = spec_mcp(d.w_pip + 1.5);
    let h = 0.5 * j.t;
    let kn = rel(&m, "palm", &format!("{}_knuckle", d.name), &zero());
    cylinder([-h, 0.0, 0.0], [h, 0.0, 0.0], j.rt).union(&bx([-h, -j.rt, -16.0], [h, j.rt, 0.0])).at(kn)
}
pub fn mcp_grid(fi: usize) -> Vec<Angles> {
    let n = FINGERS[fi].name;
    let lim = abd_limits(fi);
    grid(&[(&format!("{n}_abd"), linspace(lim[0] - 1.0, lim[1] + 1.0, 5)), (&format!("{n}_mcp"), linspace(MCP[0] - 2.0, MCP[1] + 2.0, 12))])
}
pub const CMC_SPEC: JointSpec = JointSpec { t: 9.0, rt: 8.5, rc: 10.0, rock_deg: 16.0 };
/// Trapezium (link thumb_cmc, the offset Cardan of the two thumb base axes): a round
/// proximal end on the abduction pin (frame y, 12 mm thick, the TAB drum grooves either side
/// of the bar), a 9 x 7 bar along z and the distal tongue on the flexion pin (x, at z
/// CMC_ABD_OFFSET) that runs in the metacarpal fork.
pub const TRAP_R: f64 = 8.5;
pub const TRAP_T: f64 = 12.0;
pub fn trapezium_raw() -> Shape {
    let j = CMC_SPEC;
    let h = 0.5 * j.t;
    let d = CMC_ABD_OFFSET;
    let disc = cylinder([0.0, -0.5 * TRAP_T, 0.0], [0.0, 0.5 * TRAP_T, 0.0], TRAP_R);
    let bar = bx([-h, -3.5, 0.0], [h, 3.5, d]);
    let tongue = cylinder([-h, 0.0, d], [h, 0.0, d], j.rt);
    let g = |y0: f64, y1: f64| cylinder([0.0, y0, 0.0], [0.0, y1, 0.0], TRAP_R + 3.0).minus(&cylinder([0.0, y0 - 1.0, 0.0], [0.0, y1 + 1.0, 0.0], TAB_DRUM_R));
    let gy = TAB_GROOVE_Y;
    disc.union(&bar).union(&tongue).minus(&g(gy - 0.75, gy + 0.75)).minus(&g(-gy - 0.75, -gy + 0.75))
}
/// The trapezium's distal tongue only (thumb_cmc frame): what the metacarpal fork sweeps.
pub fn trapezium_tongue() -> Shape {
    let j = CMC_SPEC;
    let h = 0.5 * j.t;
    let d = CMC_ABD_OFFSET;
    cylinder([-h, 0.0, d], [h, 0.0, d], j.rt).union(&bx([-h, -3.5, 0.0], [h, 3.5, d]))
}
pub fn cmc_flex_grid() -> Vec<Angles> {
    grid(&[("thumb_cmc_flex", linspace(CMC_FLEX[0] - 2.0, CMC_FLEX[1] + 2.0, 16))])
}
pub fn cmc_abd_grid(n: usize) -> Vec<Angles> {
    grid(&[("thumb_cmc_abd", linspace(CMC_ABD[0] - 1.0, CMC_ABD[1] + 1.0, n))])
}

/// Palm outer in the hand frame at home (core + pads, before cuts).
pub fn palm_outer_hand() -> Shape {
    // Slab: from the wrist (z 9) to the knuckles, sections widen and shift ulnar.
    let slab = Shape::new(Aabb::new([-56.0, -22.0, 6.0], [40.0, 16.0, 86.0]), |p| {
        let z = p[2];
        let t = clamp01((z - 10.0) / 62.0);
        let xr = lerp(25.0, 33.0, smoothstep(0.0, 1.0, t)); // radial edge
        let xu = lerp(-25.0, -51.0, smoothstep(0.0, 1.0, t)); // ulnar edge
        let xc = 0.5 * (xr + xu);
        let a = 0.5 * (xr - xu);
        let u = (p[0] - xc) / a;
        // Dorsal arch: +12 in the middle falling to +6 at the edges; palmar core face -10.
        let yd = 12.0 - 5.0 * u * u;
        let yp = -10.5 + 1.0 * u * u;
        let yc = 0.5 * (yd + yp);
        let b = 0.5 * (yd - yp);
        let ds = superellipse(p[0] - xc, p[1] - yc, a, b.max(3.0), 3.2);
        let dz = (9.0 - z).max(z - 84.0);
        -smin(-ds, -dz, 6.0)
    });
    // Metacarpal heads toward each MCP.
    let mut rays = Vec::new();
    for f in 0..4 {
        let c = mcp_centre(f);
        rays.push(capsule([c[0] * 0.55, 1.0, 30.0], c, 8.0));
    }
    // Trapezium root of the thumb.
    rays.push(round_cone([10.0, -2.0, 16.0], thumb_rest_frame().t, 10.0, 8.5));
    // The dev tongue between the carpus plates.
    let tongue = bx([-6.5, CLEVIS_SLOT_Y[0] + 0.3, -2.0], [6.5, CLEVIS_SLOT_Y[1] - 0.3, 16.0]).union(&cylinder([0.0, CLEVIS_SLOT_Y[0] + 0.3, DEV_OFFSET], [0.0, CLEVIS_SLOT_Y[1] - 0.3, DEV_OFFSET], DEV_TONGUE_R));
    slab.smooth_union(&union(rays), 5.0).union(&tongue)
}

/// The palm ball seat (R5, CAD request after the sim pass): the soft palm pad is a thick
/// cushion with a conical seat carved in it, so a ball arriving at the palm meets the pad on a
/// ring (several pads at once) and is centred, not on one proud ridge; the rim is flush with
/// the pad (no proud eminences), and a low rounded heel lip stops the ball rolling to the
/// wrist. Hand frame, mm and deg.
pub struct Seat {
    /// Seat centre (x, z) on the palm and the palmar face of the core there (y).
    pub c: [f64; 2],
    pub core_y: f64,
    /// Pad thickness at the rim (flush level), the seat radius, the cone slope and the apex
    /// rounding radius.
    pub rim_t: f64,
    pub r: f64,
    pub slope_deg: f64,
    pub apex_r: f64,
    /// Heel lip: an x span at z, its radius and how far it stands proud of the rim level.
    pub lip_x: [f64; 2],
    pub lip_z: f64,
    pub lip_r: f64,
    pub lip_proud: f64,
}
/// Seat moved distal and ulnar (2026-11-27, second thumb axis): the seat sits ulnar of the
/// opposed thumb's path (x -19, z 50; the old centre was -6, 40), so the thumb sweep does not
/// eat its radial side and the cone stays level.
/// Seat narrowed and moved ulnar (2026-11-27, sim mesh pass items 9 to 15): the opposed thumb
/// metacarpal sweeps the palm radial of x -12 over CMC flexion, so a 22 mm seat lost its radial
/// half there. The seat now sits wholly ulnar of that path (x -26, r 12, rim from x -38 to -14),
/// steeper (24 deg, apex 3 mm) for the same 4 mm depth. Distal of palm z 61 the proximal
/// phalanges sweep the pad, so the seat cannot move to the wrap (z 64).
pub const SEAT: Seat = Seat { c: [-26.0, 52.0], core_y: -10.5, rim_t: 12.0, r: 12.0, slope_deg: 24.0, apex_r: 3.0, lip_x: [-30.0, -21.0], lip_z: 21.5, lip_r: 5.0, lip_proud: 8.0 };
impl Seat {
    /// The rim plane (y of the flush pad face over the seat).
    pub fn rim_y(&self) -> f64 {
        self.core_y - self.rim_t
    }
    /// Seat surface y at distance `rho` from the centre (the rim plane outside `r`).
    pub fn surface_y(&self, rho: f64) -> f64 {
        let t = self.slope_deg.to_radians().tan();
        self.rim_y() + ((self.r - (rho * rho + self.apex_r * self.apex_r).sqrt()) * t).max(0.0)
    }
    /// Depth of the seat at its apex below the rim, and the pad left there.
    pub fn depth(&self) -> f64 {
        self.surface_y(0.0) - self.rim_y()
    }
}

/// The palm pad region (hand frame): a soft cushion of SEAT.rim_t over the palmar face of the
/// core, kept within 2 mm of the core's radial and ulnar edges, the conical seat carved in it
/// and the heel lip on it.
pub fn palm_pad_region(core_hand: &Shape) -> Shape {
    let c = core_hand.clone();
    let b = c.b.pad(SEAT.rim_t + SEAT.lip_r + 2.0);
    let cushion = Shape::new(b, move |p| {
        let (x, z) = (p[0], p[2]);
        // Palm edges (as palm_outer_hand's slab).
        let tt = clamp01((z - 10.0) / 62.0);
        let xr = lerp(25.0, 33.0, smoothstep(0.0, 1.0, tt));
        let xu = lerp(-25.0, -51.0, smoothstep(0.0, 1.0, tt));
        let lat = (xu - 2.0 - x).max(x - xr - 2.0);
        let t = SEAT.rim_t;
        let dc = c.d(p);
        // Below (palmar of) the core: within t of its palmar face, not past its edges.
        let below = p[1] + 3.0;
        // Not past the palm's base (the wrist sweeps there) nor over the knuckles.
        // The wrist skin covers the palm base to hand z 16: the cushion starts there.
        let zb = (16.6 - z).max(z - 82.0);
        (dc - t).max(-dc).max(below).max(lat).max(zb)
    });
    // The seat: everything palmar of the cone surface inside the seat radius goes.
    let seat = Shape::new(Aabb::new([SEAT.c[0] - SEAT.r - 2.0, SEAT.rim_y() - 30.0, SEAT.c[1] - SEAT.r - 2.0], [SEAT.c[0] + SEAT.r + 2.0, SEAT.surface_y(0.0) + 1.0, SEAT.c[1] + SEAT.r + 2.0]), |p| {
        let rho = ((p[0] - SEAT.c[0]).powi(2) + (p[2] - SEAT.c[1]).powi(2)).sqrt();
        let ca = SEAT.slope_deg.to_radians().cos();
        ((p[1] - SEAT.surface_y(rho)) * ca).max(rho - SEAT.r)
    });
    let lip = capsule([SEAT.lip_x[0], SEAT.rim_y() + SEAT.lip_r - SEAT.lip_proud, SEAT.lip_z], [SEAT.lip_x[1], SEAT.rim_y() + SEAT.lip_r - SEAT.lip_proud, SEAT.lip_z], SEAT.lip_r);
    let lip = lip.and(&half_space([0.0, -3.0, 0.0], [0.0, 1.0, 0.0]));
    // Rounded eminences beside the seat, EMINENCE_H proud of the rim plane: hypothenar on the
    // ulnar heel, thenar on the radial heel (the thumb's own thenar pad sits distal of it).
    let ry = SEAT.rim_y();
    let emi = |c: [f64; 2], r: V3| ellipsoid([c[0], ry + r[1] - EMINENCE_H, c[1]], r).and(&half_space([0.0, ry + 2.0, 0.0], [0.0, 1.0, 0.0]));
    let ry = SEAT.rim_y();
    let eminences = union(EMINENCES.iter().map(|(c, r)| emi(*c, *r)).collect());
    // Level seat: round the seat (to r + 12, the 67 mm ball footprint) the cushion stops at the rim plane even where the
    // core's palmar face sits lower, and fills up to it where the core sits higher, so the
    // cone is level and a ball meets it all round.
    let (sx, sz, sr) = (SEAT.c[0], SEAT.c[1], SEAT.r + 12.0);
    let disc = cylinder([sx, ry - 30.0, sz], [sx, ry + 0.5, sz], sr);
    let cushion = cushion.minus(&disc.and(&half_space([0.0, ry, 0.0], [0.0, 1.0, 0.0]))).union(&cylinder([sx, ry, sz], [sx, SEAT.core_y + 4.0, sz], sr).minus(&core_hand.offset(0.2)));
    let cushion = cushion.and(&half_space([0.0, ry - PAD_CAP_PROUD, 0.0], [0.0, -1.0, 0.0]));
    // Clearance bowl: nothing of the cushion inside a 67 mm ball resting on the seat rim
    // (plus 0.8 mm), so that ball meets the seat ring, not the heel or the thenar plateau.
    // Same for a 100 mm ball.
    let bowl = |rb: f64| { let cy = ry - (rb * rb - SEAT.r * SEAT.r).sqrt(); sphere([SEAT.c[0], cy, SEAT.c[1]], rb + 0.8) };
    let cushion = cushion.minus(&bowl(33.5).union(&bowl(50.0)).and(&half_space([0.0, ry - 0.3, 0.0], [0.0, 1.0, 0.0])));
    if std::env::var("HK_PADSKIP").unwrap_or_default().contains('s') { return cushion; }
    cushion.smooth_minus(&seat, 2.0).smooth_union(&lip, 3.0).smooth_union(&eminences, 4.0)
}
/// Thenar and hypothenar eminences: height above the rim plane (mm).
pub const EMINENCE_H: f64 = 6.0;
/// (x, z) centre and semi-axes of the hypothenar and thenar eminences, hand frame mm.
/// Both 34 mm from the seat centre (260 and 300 deg round it, on the heel): a 67 mm ball resting
/// on the seat rim clears them, a ball rolling off the seat meets them.
/// Both start distal of the wrist skin's end (hand z 16), which covers the palm base.
/// The thenar eminence sits at x -15, z 26 (was -4, 31; sim item 17), the hypothenar mirrored about the seat axis (clear of the 100 mm ball), and the heel lip now stops at x -21 where it meets it: the thumb closing from any rest
/// (abduction -65 to +3 at flexion -15) to abduction +20 / flexion 45 sweeps x -8 to +2.
pub const EMINENCES: [([f64; 2], [f64; 3]); 2] = [([-37.0, 26.0], [6.0, 9.0, 6.5]), ([-15.0, 26.0], [6.5, 9.0, 6.5])];
/// The cushion is capped at the eminence tops (EMINENCE_H proud of the rim): over the radial
/// heel, where the core's thenar face lies deeper, the 12 mm cushion would otherwise stand up
/// to 17 mm proud (the radial heel lump of sim item 11). That area is the thenar plateau.
pub const PAD_CAP_PROUD: f64 = EMINENCE_H - 1.5;

fn palm_parts(m: &Model, homes: &BTreeMap<String, Pose>, tendons: &[Tendon], prox_raw: &[Shape], mc_raw: &Shape, mc_final: &Shape, tp_final: &Shape) -> Vec<PartDef> {
    let (pr, _sr) = (press_r(), slip_r());
    let outer_h = palm_outer_hand();
    let po = homes["palm"];
    let outer0 = to_link(homes, "palm", &outer_h);
    // Each MCP head becomes a tongue: lateral material near the pin goes, and what lies past
    // the pin plane outside the pin disc. Each finger trims its own lane only (FEA VF-4 on
    // a92a2dc6, palm 0.11 at the little MCP with "no bore found": applied one after the
    // other over the whole palm, the index's trim cut every head distal of its pin plane and
    // the neighbours' lateral bands cut the rest, so no MCP pin ran in a palm bore). Lanes
    // end halfway to the next knuckle; the index and little lanes run out over the edge.
    let mut trims = Vec::new();
    for (fi, d) in FINGERS.iter().enumerate() {
        let kn = rel(m, "palm", &format!("{}_knuckle", d.name), &zero());
        let half = |o: usize| 0.5 * norm(sub(rel(m, "palm", &format!("{}_knuckle", FINGERS[o].name), &zero()).t, kn.t));
        // Knuckle frame x is radial (+) as the hand frame's.
        let x_hi = if fi == 0 { 40.0 } else { half(fi - 1) };
        let x_lo = if fi + 1 == FINGERS.len() { -40.0 } else { -half(fi + 1) };
        let o_k = outer0.at(kn.inverse());
        let kept = tongue_end(&o_k, [0.0; 3], spec_mcp(d.w_pip + 1.5), 1.0);
        trims.push(o_k.minus(&kept).and(&bx([x_lo, -40.0, -30.0], [x_hi, 40.0, 40.0])).at(kn));
    }
    let outer = outer0.minus(&union(trims));
    // The trapezium's round end sits in a slot of the palm (the palm is the fork of the
    // abduction pin now).
    // Children sweeps: proximal phalanx forks over abduction x flexion.
    let mut cuts = Vec::new();
    for (fi, d) in FINGERS.iter().enumerate() {
        let n = d.name;
        let lim = abd_limits(fi);
        let g = grid(&[(&format!("{n}_abd"), linspace(lim[0] - 1.0, lim[1] + 1.0, 5)), (&format!("{n}_mcp"), linspace(MCP[0] - 2.0, MCP[1] + 2.0, 12))]);
        let near = prox_raw[fi].and(&sphere([0.0; 3], 16.0));
        let _ = &lim;
        // The little tongue hangs on a narrow neck behind its pin (the fork swings over it in
        // abduction): a blend there would cut it loose, so the little sweep stays plain.
        let k = if n == "little" { 0.0 } else { 0.8 };
        cuts.push(sweep_smooth(m, &near, "palm", &format!("{n}_proximal"), &g, SECOND_GAP, k));
    }
    let gc = grid(&[("thumb_cmc_abd", linspace(CMC_ABD[0] - 1.0, CMC_ABD[1] + 1.0, 12)), ("thumb_cmc_flex", linspace(CMC_FLEX[0] - 2.0, CMC_FLEX[1] + 2.0, 12))]);
    cuts.push(sweep_smooth(m, &trapezium_raw(), "palm", "thumb_cmc", &cmc_abd_grid(24), GAP, 1.0));
    let mc_cut_i = cuts.len();
    cuts.push(sweep_smooth(m, &mc_final.and(&sphere([0.0; 3], 30.0)), "palm", "thumb_metacarpal", &gc, SECOND_GAP, 1.5));
    // Carpus over the deviation range (the carpus is the parent: palm moves).
    let carpus = carpus_raw_hand();
    let gd = grid(&[("wrist_dev", linspace(WRIST_DEV[0] - 2.0, WRIST_DEV[1] + 2.0, 13))]);
    // The dev tongue stays: the carpus slot is the tongue's own sweep, so the raw carpus (no
    // slot) must not cut it (it did: the palm had no material round the dev pin and hung on
    // nothing, FEA "no bore found"). Kept: the outer tongue, GAP inside the slot walls.
    let tongue_keep = to_link(homes, "palm", &bx([-6.5, CLEVIS_SLOT_Y[0] + GAP, -2.0], [6.5, CLEVIS_SLOT_Y[1] - GAP, 16.0]).union(&cylinder([0.0, CLEVIS_SLOT_Y[0] + GAP, DEV_OFFSET], [0.0, CLEVIS_SLOT_Y[1] - GAP, DEV_OFFSET], DEV_TONGUE_R)));
    cuts.push(sweep(m, &to_link(homes, "carpus", &carpus), "palm", "carpus", &gd, GAP).minus(&tongue_keep));
    // Frame forks over flexion x deviation.
    let forks = to_link(homes, "radius", &frame_forks_hand());
    let gfd = grid(&[("wrist_flex", linspace(WRIST_FLEX[0] - 2.0, WRIST_FLEX[1] + 2.0, 20)), ("wrist_dev", linspace(WRIST_DEV[0] - 2.0, WRIST_DEV[1] + 2.0, 9))]);
    cuts.push(sweep(m, &forks, "palm", "radius", &gfd, GAP));
    // The soft pad is cut by every rigid sweep except the metacarpal's full CMC box: the pad
    // clears the metacarpal along each CMC axis instead (thenar_clear below), and in the
    // corners of the box (full flexion with full adduction) the thumb meets the cushion as a
    // human thumb meets the palm.
    let cut_pad = union(cuts.iter().enumerate().filter(|(i, _)| *i != mc_cut_i).map(|(_, c)| c.clone()).collect());
    let cut_all = union(cuts);
    let mut core = outer.minus(&cut_all);
    // MCP neck behind each head: the finger sweeps leave a thin sheet about 8.5 mm behind the
    // pin across the index, middle and ring heads (the head came out as a separate body); a
    // core of the neck, inside the fork's slot and behind the cheeks' reach, is put back.
    for d in FINGERS.iter().filter(|d| d.name != "little") {
        let kn = rel(m, "palm", &format!("{}_knuckle", d.name), &zero());
        let h = 0.5 * spec_mcp(d.w_pip + 1.5).t;
        core = core.union(&bx([-(h - 0.6), -4.5, -12.0], [h - 0.6, 4.5, -5.0]).at(kn).and(&outer));
    }
    // TAB adductor redirect: a rib round its channel from the palm entry to the pin and a
    // 4.4 mm boss round the pin, clear of every sweep, at most 1.2 mm proud of the skin; then a
    // 2.4 mm pocket for the strand round the pin and the 3 mm pin bore (press fit).
    let tab_pin = tab_redirect_pin(m, tendons);
    if let Some((q, ax)) = tab_pin {
        if let Some(e) = tendons.iter().find(|t| t.name == "tab_adductor").and_then(|t| t.branches[0].elems.iter().find_map(|e| if let Elem::Site { link, p, name } = e { if link == "palm" && name == "radial_entry" { Some(*p) } else { None } } else { None })) {
            let rib = capsule(e, q, 3.0).union(&sphere(q, 4.4)).and(&outer.offset(1.2)).minus(&cut_all);
            core = core.union(&rib);
        }
        core = core.minus(&sphere(q, 2.4)).minus(&cylinder(sub(q, scale(ax, 3.2)), add(q, scale(ax, 3.2)), pr));
    }
    // Pins: the MCP rocking pins run in a double-cone bore; CMC same; dev pin pressed in the
    // carpus, running in the tongue.
    for (fi, d) in FINGERS.iter().enumerate() {
        let kn = rel(m, "palm", &format!("{}_knuckle", d.name), &zero());
        let jm = spec_mcp(d.w_pip + 1.5);
        core = core.minus(&rocking_hole([0.0; 3], 0.5 * jm.t + 1.5, 17.0).at(kn));
        // Sagittal steel pin over the knuckle for the extensor (3 x 10).
        core = core.minus(&cylinder([-5.0, 8.2, -9.0], [5.0, 8.2, -9.0], pr).at(kn));
        let _ = fi;
    }
    let cmc = rel(m, "palm", "thumb_cmc", &zero());
    core = core.minus(&cylinder([0.0, -11.0, 0.0], [0.0, 11.0, 0.0], pr).at(cmc));
    core = core.minus(&cylinder([0.0, -1.0, 0.0], [0.0, 20.0, 0.0], _sr).at(Pose::trans(sub([0.0, 0.0, DEV_OFFSET], po.t))));
    // Tendon channels.
    core = core.minus(&channels(tendons, "palm", PTFE_R));
    // Carpal tunnel inlet (sim item 16): the flexors come down from the wrist flexion rod to
    // the palm's tunnel exit, more dorsal than before; the palm base is cleared along that run.
    {
        let mut inlet = Vec::new();
        for t in tendons {
            for b in &t.branches {
                let mut rod: Option<V3> = None;
                for e in &b.elems {
                    match e {
                        Elem::Wrap { name, link, c, .. } if name == "wrist_axis_rod" => rod = Some(homes[link.as_str()].point(add(*c, [0.0, 0.5 * FLEX_ROD_D, 0.0]))),
                        Elem::Site { name, link, p } if name == "tunnel_exit" && link == "palm" => {
                            if let Some(r0) = rod {
                                inlet.push(capsule(homes["palm"].inverse().point(r0), *p, PTFE_R + 0.6));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if !inlet.is_empty() {
            core = core.minus(&union(inlet));
        }
    }
    // Cord edges: no seats in the palm (FEA VF-4 on c5098ade: the A1 mouth seats took
    // fdp_index from SF 0.54 to 0.43, 0.46 without the corner cut).
    // Redirect pins for the OPP loop and WDV anchors (3 mm steel pins across their pockets).
    for t in tendons.iter().filter(|t| t.name.starts_with("opp") || t.name.starts_with("wdv")) {
        for b in &t.branches {
            for e in &b.elems {
                if let Elem::Site { link, p, name } = e {
                    if link == "palm" && (name == "redirect_pin" || name == "palm_anchor") {
                        core = core.minus(&sphere(*p, 2.4)).minus(&cylinder(add(*p, [0.0, -4.0, 0.0]), add(*p, [0.0, 4.0, 0.0]), pr));
                    }
                }
            }
        }
    }
    // Pad: region below the core's palmar face, core recessed under it.
    let pad_h = palm_pad_region(&outer_h);
    let pad = to_link(homes, "palm", &pad_h).minus(&union(Vec::new()));
    // Pegs: four 2.6 mm TPU pegs into the core.
    let peg_pts = [[-38.0, -8.0, 40.0], [-20.0, -8.0, 66.0], [10.0, -8.0, 68.0], [-2.0, -8.0, 22.0]];
    let pegs = union(peg_pts.iter().map(|p| capsule(sub(*p, [0.0, 3.0, 0.0]), add(*p, [0.0, 4.0, 0.0]), 1.3)).collect()).at(po.inverse());
    let pad_shape = pad.minus(&union(vec![core.offset(0.15)])).union(&pegs.and(&core.offset(-0.6)));
    // The metacarpal over the CMC range, 2 mm proud: the thenar pad may then press the palm
    // pad at most 2.5 mm (TPU on TPU) at full flexion, and the seat's radial side stays.
    // The metacarpal and its thenar pad, shrunk 0.8 mm: the opposed thumb presses up to about
    // 2 mm into the soft cushion (the ROM rule allows 2.5 mm on a pad), as a thumb rests on a
    // human thenar, and the seat keeps more of its radial side.
    let thumb_axes: Vec<Angles> = {
        let mut v = Vec::new();
        let dbg = std::env::var("HK_THUMBAX").unwrap_or_else(|_| "AaFfPo".into());
        // Sim item 17: the thumb rests anywhere from abduction -65 to +3 at flexion -15 and
        // closes to abduction +20 and flexion about 45: the pad clears that whole box (CMC
        // flexion now stops at 47), and fills the low band outside it.
        // Sim item 17: the thumb rests anywhere from abduction -65 to +3 at flexion -15 and
        // closes to abduction +20 at flexion 45 (CMC flexion now stops at 47): those closing
        // paths are cleared too, and the pad fills the low band outside them.
        if dbg.contains('P') { for a0 in linspace(CMC_ABD[0] - 1.0, 3.0, 8) { for k in linspace(0.0, 1.0, 8) { v.push(angles(&[("thumb_cmc_abd", a0 + k * (CMC_ABD[1] + 1.0 - a0)), ("thumb_cmc_flex", CMC_FLEX[0] - 2.0 + k * (CMC_FLEX[1] + 4.0 - CMC_FLEX[0]))])); } } }
        if dbg.contains('G') { for a in linspace(CMC_ABD[0] - 1.0, CMC_ABD[1] + 1.0, 11) { for f in linspace(CMC_FLEX[0] - 2.0, CMC_FLEX[1] + 2.0, 8) { v.push(angles(&[("thumb_cmc_abd", a), ("thumb_cmc_flex", f)])); } } }
        if dbg.contains('A') { for a in linspace(CMC_ABD[0] - 1.0, 0.0, 12) { v.push(angles(&[("thumb_cmc_abd", a), ("thumb_cmc_flex", 0.0)])); } }
        if dbg.contains('a') { for a in linspace(0.0, CMC_ABD[1] + 1.0, 6) { v.push(angles(&[("thumb_cmc_abd", a), ("thumb_cmc_flex", 0.0)])); } }
        if dbg.contains('F') { for f in linspace(CMC_FLEX[0] - 2.0, 0.0, 4) { v.push(angles(&[("thumb_cmc_abd", 0.0), ("thumb_cmc_flex", f)])); } }
        let fmax: f64 = std::env::var("HK_FMAX").ok().and_then(|s| s.parse().ok()).unwrap_or(CMC_FLEX[1] + 2.0);
        if dbg.contains('f') { for f in linspace(0.0, fmax, 12) { v.push(angles(&[("thumb_cmc_abd", 0.0), ("thumb_cmc_flex", f)])); } }
        // The catch pre-shape (thumb open beside the palm) and the path to it from home.
        if dbg.contains('o') { for k in linspace(0.0, 1.0, 6) { v.push(angles(&[("thumb_cmc_abd", k * CMC_ABD[0]), ("thumb_cmc_flex", k * CMC_FLEX[0])])); } }
        v
    };
    let thenar_clear = sweep(m, &mc_final.and(&sphere([0.0; 3], 60.0)).offset(-0.8), "palm", "thumb_metacarpal", &thumb_axes, 0.0);
    // The forearm's distal end (sleeve and frame) over wrist flexion x deviation: the thick
    // palm cushion's heel must clear it.
    let forearm_end = to_link(homes, "radius", &forearm_outer(-60.0, SLEEVE_Z[1]));
    let pad_wrist_clear = sweep(m, &forearm_end, "palm", "radius", &gfd, 2.5);
    // The whole proximal phalanx (not only its base) over abduction x flexion: the pad
    // stays clear of a fully flexed finger.
    let mut pad_cuts = Vec::new();
    for (fi, d) in FINGERS.iter().enumerate() {
        let n = d.name;
        let lim = abd_limits(fi);
        let g = grid(&[(&format!("{n}_abd"), vec![lim[0] - 1.0, 0.0, lim[1] + 1.0]), (&format!("{n}_mcp"), linspace(MCP[0] - 2.0, MCP[1] + 2.0, 12))]);
        pad_cuts.push(sweep(m, &prox_raw[fi].and(&sphere([0.0; 3], 45.0)), "palm", &format!("{n}_proximal"), &g, 0.6));
    }
    let skip = std::env::var("HK_PADSKIP").unwrap_or_default();
    // A 1.6 mm base layer over the core stays under the thumb's path (the metacarpal reaches
    // it at full CMC flexion, soft on soft): the pad stays one piece and the ball never meets
    // the PETG core there.
    let base = pad_shape.and(&outer.offset(1.6));
    // The wrist skin covers the palm base (to hand z 16): the pad clears it at home.
    let skin_clear = to_link(homes, "palm", &wrist_skin_outer_hand().offset(0.4));
    let pad_shape = pad_shape.minus(&skin_clear);
    // The metacarpal and its thenar pad at home and at the grasp, full size, 0.4 mm clear.
    let thumb_home = sweep(m, &mc_final.and(&sphere([0.0; 3], 60.0)), "palm", "thumb_metacarpal", &[zero(), power_grasp()], 0.4);
    let pad_shape = pad_shape.minus(&thumb_home);
    // The thumb proximal phalanx at full CMC flexion (MCP and IP at 0) may squeeze the pad by
    // 1.5 mm, no more (the soft-contact rule allows 2.5).
    let tp_flex: Vec<Angles> = linspace(0.5 * CMC_FLEX[1], CMC_FLEX[1] + 1.0, 6).into_iter().map(|f| angles(&[("thumb_cmc_flex", f)])).collect();
    let pad_shape = pad_shape.minus(&sweep(m, &tp_final.offset(-1.5), "palm", "thumb_proximal", &tp_flex, 0.0));
    let base = base.minus(&skin_clear).minus(&thumb_home);
    let mut pad_shape = pad_shape;
    if !skip.contains('t') { pad_shape = pad_shape.minus(&thenar_clear).union(&base.minus(&thenar_clear.offset(-0.6))); }
    if skip.contains('W') { pad_shape = pad_shape.minus(&pad_wrist_clear); }
    if !skip.contains('c') { pad_shape = pad_shape.minus(&cut_pad.offset(0.3)); }
    if !skip.contains('f') { pad_shape = pad_shape.minus(&union(pad_cuts)); }
    if !skip.contains('h') { pad_shape = pad_shape.minus(&channels(tendons, "palm", PTFE_R + 0.4)); }
    core = core.minus(&pegs.offset(0.2));
    // MCP ligament: hook post on the ulnar edge for the little finger's outer loop (rest
    // spread, model.rs ABD_REST_DEG), and the pad cleared round the cord's ulnar strand.
    {
        let post = ulnar_ligament_post();
        let hk = ligament_hooks(m);
        core = core.union(&to_link(homes, "palm", &capsule(add(post, [0.0, 3.5, 0.0]), add(post, [0.0, -1.5, 0.0]), 1.2)));
        pad_shape = pad_shape.minus(&to_link(homes, "palm", &capsule(hk[3], post, 1.6)).union(&to_link(homes, "palm", &sphere(post, 2.2))));
    }
    // Wrist skin groove at the palm base (the skin's distal bead clips in).
    let mut p = PartDef::new("palm", "palm", "PETG", Look::Shell, core.clone(), 0.35);
    p.print = Pose::rot([1.0, 0.0, 0.0], -std::f64::consts::FRAC_PI_2);
    p.print_note = "palmar face down (hidden under the pad): the dorsal face prints without support; MCP rocking bores and the CMC bore drilled 3.1 at the waist".into();
    p.order = 20;
    p.group = "palm";
    p.open = 0.4;
    let mut q = PartDef::new("palm_pad", "palm", "TPU 95A", Look::Pad, pad_shape, 0.4);
    q.print = Pose::rot([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2);
    q.print_note = "Bambu TPU 95A (the A1 0.4 mm profile has no 85A preset; Bambu TPU 90A @BBL A1 is the softer option, or a foaming TPU such as varioShore for more damping), inner face down, 12 % gyroid, 2 walls: the soft gyroid cushion is the damper; the conical ball seat and the heel lip print face up, no support".into();
    q.order = 60;
    q.group = "palm";
    q.open = 0.4;
    // The MCP ligament (deep transverse metacarpal ligament) is a bought silicone cord now
    // (bought.rs `mcp_ligament`), which frees a printed part for the trapezium.
    vec![p, q]
}

// ---------------------------------------------------------------- wrist and forearm

/// Carpus raw (hand frame, home).
pub fn carpus_raw_hand() -> Shape {
    carpus_raw_hand_nolug().smooth_union(&ext_stop_lug(), 0.8)
}
/// Carpus raw without the extension stop lug (hand frame, home).
pub fn carpus_raw_hand_nolug() -> Shape {
    let body = rbox([0.0, 0.5 * (CARPUS_Y[0] + CARPUS_Y[1]), 0.5 * (CARPUS_Z[0] + CARPUS_Z[1])], [CARPUS_HX, 0.5 * (CARPUS_Y[1] - CARPUS_Y[0]), 0.5 * (CARPUS_Z[1] - CARPUS_Z[0])], 3.0);
    // Tunnel walls (ears) down to EAR_Y, holding the roof rod (WFX flexor anchor).
    let ears = union(vec![rbox([11.9, 0.5 * (EAR_Y + CARPUS_Y[0]) + 1.0, 1.0], [1.7, 0.5 * (CARPUS_Y[0] - EAR_Y) + 1.0, 6.0], 1.5), rbox([-11.9, 0.5 * (EAR_Y + CARPUS_Y[0]) + 1.0, 1.0], [1.7, 0.5 * (CARPUS_Y[0] - EAR_Y) + 1.0, 6.0], 1.5)]);
    // Dorsal rod ears on top.
    // 1.5 mm of wall over the bore (FEA carpus EPL 0.31: 0.5 mm there before).
    let top = union(vec![rbox([11.9, DORSAL_ROD[0] - 0.5, DORSAL_ROD[1]], [1.7, 3.5, 3.6], 1.2), rbox([-11.9, DORSAL_ROD[0] - 0.5, DORSAL_ROD[1]], [1.7, 3.5, 3.6], 1.2)]);
    body.smooth_union(&ears, 1.5).smooth_union(&top, 1.0)
}

/// Wrist extension stop (sim 2026-11-28: the wrist had no stop at -60). A lug on the carpus,
/// ulnar of the extensor lanes (EDC at x -7.7), strikes a bought O-ring seated in a boss of
/// the forearm frame; the boss face behind it is the hard stop. Carpus link frame (= hand
/// frame at home).
pub fn ext_stop_lug() -> Shape {
    rbox(EXT_STOP_C, EXT_STOP_H, 0.6)
}
/// Lug centre and half sizes (carpus link): ulnar of the carpus body (x -13.6), its leading
/// face (proximal, -z) 10.6 x 7.4 mm so the rings (OD 7.02) sit whole under it, their rim 0.5 mm
/// ulnar of the carpus body, and wider than the 9.8 mm boss (no sliver left on its sides).
pub const EXT_STOP_C: V3 = [-17.6, 17.4, 8.2];
pub const EXT_STOP_H: V3 = [5.3, 3.7, 1.8];
pub const EXT_STOP_X: f64 = EXT_STOP_C[0];
/// The O-rings: STOP_N x AS568-104 NBR 90 Shore A (ID 1.78, cross section 2.62, OD 7.02 mm)
/// stacked on the post, in series; the lug face covers them and lands on the boss rim and the
/// post, the hard stop. History 2026-11-28: one AS568-004 (1.78 section, about 8 mJ to the
/// bottom, 9 % of the sim throws bottomed on PETG), one AS568-104 (1.6 % of training throws
/// bottomed), one AS568-201 (3.53 section, OD 11.4: its boss meets the forearm sleeve, it does
/// not fit in the 60 x 40 wrist). Two -104 in series: 0.2 %.
pub const STOP_ORING: (f64, f64) = (1.78, 2.62);
pub const STOP_N: usize = 2;
/// Groove depth: the stack stands 30 % of its height (1.57 mm) proud of the boss face.
pub const STOP_GROOVE: f64 = 0.7 * STOP_ORING.1 * STOP_N as f64;
/// Wrist angle (deg) at which the lug's leading face sits GAP off the boss face; the ring top
/// is level with the lug there (contact), the boss face about 1.5 deg later (bottom, 30 %
/// squeeze). See assembly.json wrist_extension_stop.
pub const STOP_SEAT_DEG: f64 = -65.4;
/// The O-ring seat (hand frame): point F on the boss face in front of the lug's leading flat
/// face and that face's normal n, both at STOP_SEAT_DEG, so the ring lies flat under the
/// face it meets.
pub fn ext_stop_seat(m: &Model) -> (V3, V3) {
    let homes = m.poses(&zero());
    let ps = m.poses(&angles(&[("wrist_flex", STOP_SEAT_DEG)]))["carpus"];
    let ps1 = m.poses(&angles(&[("wrist_flex", STOP_SEAT_DEG - 1.0)]))["carpus"];
    let to_link = homes["carpus"].inverse();
    let (c, h) = (EXT_STOP_C, EXT_STOP_H);
    let t0 = unit(sub(ps1.point(to_link.point(c)), ps.point(to_link.point(c))));
    let mut best = (f64::MIN, [0.0; 3], [0.0; 3]);
    for (i, s) in [(0usize, 1.0), (0, -1.0), (1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0)] {
        let mut nh = [0.0; 3];
        nh[i] = s;
        let mut fc = c;
        fc[i] += s * h[i];
        let n = unit(ps.vector(to_link.vector(nh)));
        let k = dot(n, t0);
        if k > best.0 {
            best = (k, ps.point(to_link.point(fc)), n);
        }
    }
    (add(best.1, scale(best.2, GAP)), best.2)
}

/// Frame wrist forks (hand frame, home): plates round the flexion pins.
pub fn frame_forks_hand() -> Shape {
    let mut v = Vec::new();
    for s in [1.0, -1.0] {
        let (x0, x1) = (s * FORK_X[0], s * FORK_X[1]);
        let disc = cylinder([x0, 0.0, 0.0], [x1, 0.0, 0.0], FORK_R);
        let arm = bx([x0.min(x1), -FORK_R, -22.0], [x0.max(x1), FORK_R, 0.0]);
        v.push(disc.union(&arm));
    }
    union(v)
}

/// Forearm outer surface field (hand frame): superellipse sections along z.
pub fn forearm_outer(z0: f64, z1: f64) -> Shape {
    let b = Aabb::new([-50.0, -48.0, z0 - 1.0], [50.0, 56.0, z1 + 1.0]);
    Shape::new(b, move |p| {
        let s = section(p[2]);
        let d = superellipse(p[0] - s.x0, p[1] - s.y0, s.a, s.b, s.n);
        let dz = (z0 - p[2]).max(p[2] - z1);
        d.max(dz)
    })
}

/// The frame liner's outer surface field (model::liner_section), as forearm_outer.
pub fn liner_outer(z0: f64, z1: f64) -> Shape {
    let b = Aabb::new([-50.0, -48.0, z0 - 1.0], [50.0, 56.0, z1 + 1.0]);
    Shape::new(b, move |p| {
        let s = liner_section(p[2]);
        let d = superellipse(p[0] - s.x0, p[1] - s.y0, s.a, s.b, s.n);
        let dz = (z0 - p[2]).max(p[2] - z1);
        d.max(dz)
    })
}

pub const SEAM_Z: f64 = -274.0;
/// Length of the brass heat-set inserts M3 in the frame flange's distal bosses (bought.rs).
pub const FLANGE_INSERT_L: f64 = 4.0;
/// Frame and sleeve split plane (hand z), between row D (TAB, top at -219) and row A (base -211).
pub const FRAME_SPLIT_Z: f64 = -215.0;
pub const SLEEVE_Z: [f64; 2] = [-272.6, -14.0];
/// Elbow cap (R5, lead decision 2026-11-27): the motor drivers live in the cap, in the
/// envelope that handkit/actuator.json "elbow_cap" gives (CapSpec): under the PRO spider
/// (ROOF_Z) the driver layers, then the bank / hub / fuse layer, then the end plate. The
/// end plate is a bought 5 mm aluminium plate (cut, not printed: the printed count stays at
/// 40) held by four M3 into inserts in a ledge; it carries the M20 gland (12 V pair, USB,
/// e-stop) and the hidden 1/4-20 nut, and the bay air intake holes.
pub const ROOF_Z: [f64; 2] = [-316.0, -313.4];
pub const BAY_TOP_Z: f64 = -316.5;
pub const PLATE_T: f64 = 5.0;
pub const LEDGE_T: f64 = 3.0;
pub const GLAND_XY: [f64; 2] = [18.0, 0.0];
pub const INSERT_XY: [f64; 2] = [-24.0, 0.0];
/// Outer end face of the cap (the end plate's outer face), from the envelope.
pub fn cap_end_z(c: &CapSpec) -> f64 {
    BAY_TOP_Z - c.inner_len - c.wall
}
/// Bay z spans: drivers, bank / hub / fuses, end plate zone (top, bottom).
pub fn bay_layers(c: &CapSpec) -> [[f64; 2]; 3] {
    let t = BAY_TOP_Z;
    [[t, t - c.driver_len], [t - c.driver_len, t - c.driver_len - c.bank_len], [t - c.driver_len - c.bank_len, cap_end_z(c)]]
}
/// The cap's side surface (no ends). VF-4 look review: the cap was round at the lip and
/// flared to the 95 x 75 oval of actuator.json over the bay, so it read as a cone opening
/// toward the elbow. It now follows the sleeve: round, from the 84 mm lip (LIP_R) tapering to
/// CAP_END_R at the end face. The HK-MD stacks (30 mm, centres at most 21 mm off the axis)
/// keep 1.7 mm to the inner wall at the bottom of the driver bay, so the oval is not needed;
/// the olecranon stays as a low swell toward dorsal-ulnar at the human elbow (ELBOW_Z).
pub fn cap_side_field(c: &CapSpec) -> Shape {
    let end_z = cap_end_z(c);
    Shape::new(Aabb::new([-52.0, -50.0, end_z - 1.0], [52.0, 50.0, CAP_LIP_Z + 4.0]), move |p| {
        let z = p[2];
        let t = ((z - end_z) / (CAP_LIP_Z - end_z)).clamp(0.0, 1.0);
        let r_out = lerp(CAP_END_R, LIP_R, t);
        let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
        let ole = 2.5 * (-((p[0] + 12.0) / 20.0).powi(2) - ((p[1] - r_out) / 12.0).powi(2) - ((z - ELBOW_Z) / 18.0).powi(2)).exp();
        // Flush seam (VF-4 renders: a 0.2 to 0.6 mm step and a groove at the lip): over its
        // last 16 mm the cap takes the sleeve's own section (forearm_outer at that z), which
        // is within 0.6 mm of round there, so the two skins meet without a step at home.
        let w = smoothstep(CAP_LIP_Z - 16.0, CAP_LIP_Z - 4.0, z);
        let sl = section(z);
        let d_sl = superellipse(p[0] - sl.x0, p[1] - sl.y0, sl.a, sl.b, sl.n);
        (1.0 - w) * (r - r_out - ole) + w * d_sl
    })
}
/// Outer radius of the cap's end face (VF-4: the cap tapers from the lip, LIP_R).
pub const CAP_END_R: f64 = 39.6;
/// Driver stack centres (hand frame, home): layer by layer from the spider down, odd layers
/// mirrored in x when actuator.json says so (zigzag air path).
pub fn stack_centres(c: &CapSpec) -> Vec<V3> {
    let mut v = Vec::new();
    for l in 0..c.layers {
        for xy in &c.centres {
            if v.len() < c.stacks {
                let x = if c.mirror_odd && l % 2 == 1 { -xy[0] } else { xy[0] };
                v.push([x, xy[1], BAY_TOP_Z - 1.0 - c.pitch * l as f64 - 0.5 * c.stack_h]);
            }
        }
    }
    v
}
/// The end plate's M3 screws, hand frame xy: on the diagonals (clear of the gland and the
/// 1/4-20 nut on the x axis), 6 mm inside the end face's rim, each in a full ring of OD 9
/// that runs the whole depth (plate zone and ledge) and takes a heat-set insert from the end
/// face; the plate is notched round the rings and clamped by the screws' 12 mm washers.
pub fn plate_screws(_c: &CapSpec) -> Vec<[f64; 2]> {
    let r = (CAP_END_R - 6.0) * std::f64::consts::FRAC_1_SQRT_2;
    vec![[r, r], [-r, r], [-r, -r], [r, -r]]
}
/// Lead channels through the driver bay (actuator.json `lead_channels`): four 12 mm channels
/// at (+-35, +-12) do not fit the round cap (VF-4), so the axial space that stays free in
/// every layer, mirrored or not, is used: two 10 mm channels on the dorsal and palmar axis for
/// the ribbons (at most 5 stacked 6-way ribbons, 7.6 x 5 mm, 9.1 across) and four 6.6 mm
/// channels in the corners for the phase and 12 V leads (at most 7 wires of 2.0 mm OD each,
/// 6.0 mm hexagonal bundle). Centres (hand xy) and radii; they run from the spider to the
/// bank layer.
pub fn bay_lead_channels(_c: &CapSpec) -> Vec<([f64; 2], f64)> {
    vec![([0.0, 32.3], 5.0), ([0.0, -32.3], 5.0), ([31.4, 12.7], 3.3), ([-31.4, 12.7], 3.3), ([-31.4, -12.7], 3.3), ([31.4, -12.7], 3.3)]
}
/// Outer radius of the plate screws' rings and their insert length.
pub const PLATE_RING_R: f64 = 4.5;
pub const PLATE_INSERT_L: f64 = 5.7;
/// Two 25 x 25 x 7 mm 12 V fans (palmar and dorsal) pull air in through the cap grilles
/// and pressurise the PRO chamber: most of it leaves through the race plate opening, along
/// the muscle bank and out of the dorsal Voronoi; a share goes down through the roof vents,
/// over the driver boards, and out of the bay vents near the end face.
pub const FAN_BOXES: [[[f64; 3]; 2]; 2] = [[[-12.5, -32.0, -308.5], [12.5, -25.0, -283.5]], [[-12.5, 25.0, -308.5], [12.5, 32.0, -283.5]]];
pub const CAP_LIP_Z: f64 = -268.5;
/// Outer radius of the cap lip, equal to the sleeve's round section there (flush seam).
/// 42 since 2026-11-29 (VF-4 silhouette: an 84 mm round elbow; neck and race 4 mm smaller).
pub const LIP_R: f64 = 42.0;
pub const SKIN_T: f64 = 2.0;
/// Outer radius of the sleeve's round neck under the cap lip.
pub const NECK_R: f64 = 38.0;
/// Start of the sleeve's neck and the axial place of its two rim screws, mm along the
/// pronation axis from the seam (the cap lip is at CAP_LIP_Z - SEAM_Z = 5.5).
pub const NECK_START: f64 = 0.7;
pub const RIM_SCREW_AX: f64 = 3.2;
/// Ball race between the cap and the frame: ball circle radius, ball diameter, race plane.
pub const RACE_R: f64 = 33.5;
pub const BALL_D: f64 = 5.0;
pub const RACE_Z: f64 = -277.0;
pub const N_BALLS: usize = 39;
/// Ball loading plug: its axis PLUG_DZ under the race plane (load frame z), the M6 insert from
/// PLUG_R0 (0.3 mm outside the ball groove) to PLUG_R1 (inside the skin), radius about the
/// pronation axis.
pub const PLUG_DZ: f64 = -0.6;
pub const PLUG_R0: f64 = RACE_R + 0.5 * BALL_D + 0.1 + 0.3;
pub const PLUG_R1: f64 = PLUG_R0 + 5.0;

pub fn pro_frame() -> Pose {
    let z = pro_axis();
    let x = unit(cross([0.0, 1.0, 0.0], z));
    let y = cross(z, x);
    Pose::from_axes(x, y, z, PRO_A)
}

/// The wrist skin's outer surface (hand frame, home): the forearm section grown into the palm
/// base past z 0, three shallow creases.
pub fn wrist_skin_outer_hand() -> Shape {
    // Dorsal hood (VF-4 renders: the carpus's dorsal rod, its ears and the extension stop lug
    // stood out of the skin at home): a rounded box over them, blended into the section, so
    // the soft skin covers them like the extensor retinaculum.
    let hood = rbox(WRIST_HOOD_C, WRIST_HOOD_H, 10.0);
    Shape::new(Aabb::new([-40.0, -26.0, -24.0], [40.0, 28.0, 20.0]), move |p| {
        let s = section(p[2].min(-1.0));
        // Grows into the palm base past z 0.
        let g = smoothstep(0.0, 18.0, p[2]);
        // Flush with the sleeve (VF-4, no collar): over the sleeve end the skin lies in the
        // sleeve's 1 mm rebate with the sleeve's own section, then grows into the palm.
        let a = s.a + 4.0 * g;
        let b = s.b + 2.0 * g;
        let n = lerp(s.n, 2.4, smoothstep(-10.0, 0.0, p[2]));
        let d = superellipse(p[0] - s.x0 + 2.0 * g, p[1] - s.y0, a, b, n);
        // Creases: three shallow grooves.
        let crease = [-6.0, 1.0, 8.0].iter().map(|z0| 0.5 * (-((p[2] - z0) / 0.9).powi(2)).exp()).sum::<f64>();
        // Wide blend (k 9) and 10 mm edges: a 6 mm box read as a block in the renders.
        let d = smin(d, hood.d(p), 9.0);
        (d + crease).max((-22.0 - p[2]).max(p[2] - 16.0))
    })
}
/// The wrist skin's dorsal hood (hand frame): it holds the carpus's dorsal rod ends and ears
/// (x +-13.6, y 21.5, z +-3.6) and the extension stop lug (x -22.9 to -12.3, y 21.1, z 6.4 to
/// 10) about 0.5 mm inside the 1.6 mm skin at home.
pub const WRIST_HOOD_C: V3 = [-4.5, 13.0, 3.4];
pub const WRIST_HOOD_H: V3 = [24.0, 12.5, 10.4];

fn wrist_and_forearm(m: &Model, homes: &BTreeMap<String, Pose>, tendons: &[Tendon], a: &Actuator) -> Vec<PartDef> {
    let pr = press_r();
    let mut out = Vec::new();
    // ---- carpus
    let carpus_h = carpus_raw_hand();
    let palm_tongue = bx([-6.8, CLEVIS_SLOT_Y[0], -2.0], [6.8, CLEVIS_SLOT_Y[1], 30.0]).union(&cylinder([0.0, CLEVIS_SLOT_Y[0], DEV_OFFSET], [0.0, CLEVIS_SLOT_Y[1], DEV_OFFSET], DEV_TONGUE_R + 0.4));
    let gd = grid(&[("wrist_dev", linspace(WRIST_DEV[0] - 2.0, WRIST_DEV[1] + 2.0, 13))]);
    let slot = sweep(m, &to_link(homes, "palm", &palm_tongue), "carpus", "palm", &gd, 0.1);
    let mut carpus = to_link(homes, "carpus", &carpus_h).minus(&slot);
    // The trapezium (second thumb axis) swings beside the carpus: clear it over abduction x
    // wrist deviation.
    let gtd = grid(&[("thumb_cmc_abd", linspace(CMC_ABD[0] - 1.0, CMC_ABD[1] + 1.0, 10)), ("wrist_dev", linspace(WRIST_DEV[0] - 2.0, WRIST_DEV[1] + 2.0, 8))]);
    carpus = carpus.minus(&sweep(m, &trapezium_raw(), "carpus", "thumb_cmc", &gtd, GAP));
    // Carpal tunnel (clear of the rods) and the rods' holes.
    // The tunnel runs over the flexion rod (sim item 16): the flexors cross the wrist on
    // the rod's dorsal side, so the tunnel roof is at y 3.4 and the rod spans it bare
    // between the carpus walls (|x| 10 to 13.6) and the frame forks.
    carpus = carpus.minus(&bx([-TUNNEL_HX, ROOF_ROD[0] + 1.4, -12.0], [TUNNEL_HX, 3.4, 14.0]));
    for (y, z) in [(ROOF_ROD[0], ROOF_ROD[1]), (DORSAL_ROD[0], DORSAL_ROD[1])] {
        carpus = carpus.minus(&cylinder([-14.0, y, z], [14.0, y, z], pr));
    }
    // Flexion pins (running in the carpus), dev pin (pressed in the carpus).
    carpus = carpus.minus(&cylinder([-15.0, 0.0, 0.0], [15.0, 0.0, 0.0], 0.5 * (FLEX_ROD_D + fits().1)));
    carpus = carpus.minus(&cylinder([0.0, CARPUS_Y[0] - 1.0, DEV_OFFSET], [0.0, CARPUS_Y[1] + 1.0, DEV_OFFSET], pr));
    // Extensor and flexor clearances through the middle of the carpus top: the extensors
    // run over the dorsal rod (above the top plate).
    let mut c = PartDef::new("carpus", "carpus", "PETG", Look::Mech, carpus, 0.2);
    c.print = Pose::ID;
    c.print_note = "tunnel ears down? no: dorsal face down, rod and pin holes along x horizontal: teardrop and drill 2.9 / 3.1".into();
    c.order = 15;
    c.group = "wrist";
    out.push(c);

    // ---- frame (the muscle bank), radius link
    let us = units(a);
    let outer = liner_outer(SEAM_Z - 4.0, 0.0);
    // The sleeve's inside, 0.4 clear; round (inside the neck) up to the shoulder.
    // Over the sleeve shoulder (pro frame, square to the pronation axis) the oval; under it
    // the round neck.
    let above = half_space(add(PRO_A, scale(pro_axis(), CAP_LIP_Z - SEAM_Z + 3.0)), scale(pro_axis(), -1.0));
    let env_in = outer.offset(-(SKIN_T + 0.9)).and(&cylinder([0.0, 0.0, -30.0], [0.0, 0.0, CAP_LIP_Z - SEAM_Z + 3.5], NECK_R - SKIN_T - 0.4).at(pro_frame()).union(&above));
    let shell = {
        let e = env_in.clone();
        Shape::new(e.b, move |p| {
            let d = e.d(p);
            d.max(-1.6 - d)
        })
    };
    let shell = shell.and(&bx([-60.0, -60.0, SEAM_Z - 6.0], [60.0, 60.0, -15.0])).and(&half_space(add(PRO_A, scale(pro_axis(), 1.6)), scale(pro_axis(), -1.0)));
    // Unit bodies and their clearance; windows over each unit.
    let mut bodies = Vec::new();
    let mut windows = Vec::new();
    let mut mounts = Vec::new();
    let r_env = a.envelope_r();
    for u in us.iter().filter(|u| u.link == "radius") {
        let top = add(u.base, scale(u.axis, a.length()));
        bodies.push(cylinder(sub(u.base, scale(u.axis, 0.8)), add(top, scale(u.axis, 0.5)), r_env + 0.3));
        // Window: the shell over the unit's outer side, unit length, 50 deg each way.
        let dir = unit([u.base[0], u.base[1], 0.0]);
        let w_c = add(u.base, scale(u.axis, 0.5 * a.body_l()));
        let o = scale(dir, r_env + 6.0);
        windows.push(cylinder(add(u.base, add(o, scale(u.axis, 4.0))), add(u.base, add(o, scale(u.axis, a.body_l() - 4.0))), r_env - 3.0));
        // Cradle round the motor (the unit's body), tied to the liner by two ribs; a radial
        // M3 through a boss locks the unit (the stage housing has an M3 thread).
        let (c0, c1) = (add(u.base, scale(u.axis, 1.0)), add(u.base, scale(u.axis, a.motor_l + a.stage_l - 1.0)));
        // Outer side only (from 6 mm inside the axis outward): with row B 1 mm tighter (VF-4)
        // the inner arcs of the four cradles were cut off by the neighbours' bodies and left a
        // loose ring in the middle of the diamond.
        let cradle = tube(c0, c1, r_env + 0.3, r_env + 2.0).and(&env_in).and(&half_space(sub(u.base, scale(dir, 6.0)), scale(dir, -1.0)));
        let side = unit(cross(u.axis, dir));
        let mid = add(u.base, scale(u.axis, 0.5 * (a.motor_l + a.stage_l)));
        let ribs = union(vec![
            capsule(add(mid, scale(dir, r_env)), add(mid, scale(dir, r_env + 30.0)), 2.0),
            capsule(add(mid, scale(side, r_env)), add(add(mid, scale(side, r_env + 12.0)), scale(dir, 18.0)), 1.6),
            capsule(add(mid, scale(side, -r_env)), add(add(mid, scale(side, -r_env - 12.0)), scale(dir, 18.0)), 1.6),
        ])
        .and(&env_in);
        let (lv, ins) = unit_lock(u);
        let boss = if ins {
            // Insert boss run out to the liner, which carries it (see unit_lock).
            cylinder(add(mid, scale(lv, r_env)), add(mid, scale(lv, r_env + 14.0)), LOCK_BOSS_R).and(&env_in)
        } else {
            cylinder(add(mid, scale(dir, r_env)), add(mid, scale(dir, r_env + 4.0)), 3.2).and(&env_in)
        };
        mounts.push(cradle.union(&ribs).union(&boss));
    }
    // Race ring and hub (couples to the PRO output on the axis).
    let pf = pro_frame();
    let race_ring = cylinder([0.0, 0.0, -4.0], [0.0, 0.0, 5.5], RACE_R - 1.2).minus(&cylinder([0.0, 0.0, -5.0], [0.0, 0.0, 5.0], RACE_R - 6.0));
    let groove = Shape::new(Aabb::new([-RACE_R - 4.0, -RACE_R - 4.0, -4.0], [RACE_R + 4.0, RACE_R + 4.0, 4.0]), |p| {
        let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
        ((r - RACE_R).powi(2) + p[2].powi(2)).sqrt() - (0.5 * BALL_D + 0.1)
    });
    let spokes = union((0..3).map(|k| {
        let a0 = k as f64 * std::f64::consts::TAU / 3.0 + 0.5;
        capsule([0.0, 0.0, 6.5], [(RACE_R - 3.0) * a0.cos(), (RACE_R - 3.0) * a0.sin(), 6.5], 2.6)
    }).collect());
    // Hub: clamps the PRO output face directly (local z 2 = PRO_OUTPUT_FROM_A) with one M3
    // through a counterbore, a 24-tooth face spline on its underside like the spools. This
    // replaced the printed PRO coupler (one printed part less).
    let hub_spline = Shape::new(Aabb::new([-9.0, -9.0, 1.9], [9.0, 9.0, 2.9]), |p| {
        let th = p[1].atan2(p[0]);
        let h = 2.4 + 0.35 * (24.0 * th).sin();
        (p[2] - h).max((p[0] * p[0] + p[1] * p[1]).sqrt() - 7.3).max(2.0 - p[2])
    });
    let hub = cylinder([0.0, 0.0, 2.9], [0.0, 0.0, 9.5], 9.0).union(&hub_spline).minus(&cylinder([0.0, 0.0, 1.0], [0.0, 0.0, 10.5], 1.7)).minus(&cylinder([0.0, 0.0, 6.5], [0.0, 0.0, 10.5], 3.1));
    let race = race_ring.minus(&groove).union(&spokes).union(&hub).at(Pose { t: add(PRO_A, scale(pro_axis(), RACE_Z - SEAM_Z)), ..pf });
    // Distal: eyelet blocks (retinaculum, tunnel entrance, compartments) and the forks.
    let ez = EYELET_Z;
    // Distal bulkhead: the retinaculum, the tunnel entrance and the compartments are its
    // eyelets; it ties both forks and the liner together.
    let blocks = bx([-60.0, -60.0, ez - 3.0], [60.0, 60.0, ez + 3.0]).and(&env_in);
    // Proximal bulkhead over the race (cables and the PRO shaft pass its middle).
    let rp = Pose { t: add(PRO_A, scale(pro_axis(), RACE_Z - SEAM_Z)), ..pf };
    let race_plate = cylinder([0.0, 0.0, 5.0], [0.0, 0.0, 8.5], RACE_R + 0.5).minus(&cylinder([0.0, 0.0, 3.0], [0.0, 0.0, 10.0], RACE_R - 6.0)).at(rp).and(&env_in);
    let forks = frame_forks_hand().and(&env_in);
    // Spine: two rails, radial and ulnar, from the bank to the forks (tie the forks in).
    // Fork arms reach out to the liner.
    let rails = union(vec![bx([FORK_X[0], -FORK_R, -26.0], [40.0, FORK_R, -10.0]), bx([-40.0, -FORK_R, -26.0], [-FORK_X[0], FORK_R, -10.0])]).and(&env_in);
    // Idler clevises: a post round each wheel's pin, tied to the shell.
    // Where the ties to the liner run into a unit window the seat hung free (FEA 2026-11-28 on
    // 9ca39ce2 draft: wfx_flexor seat 0.03, 48 mm), so each post also gets two ties found by
    // search: the two shortest rays (at least 40 deg apart) from the wheel centre to solid
    // shell or cradle that cross no unit body and no other wheel.
    let support = union(vec![shell.minus(&union(windows.clone())), union(mounts.clone())]);
    let body_u = union(bodies.clone());
    let all_idlers = idlers(a);
    let wheel_u = union(all_idlers.iter().map(|i| cylinder(sub(i.centre, scale(i.axis, 1.8)), add(i.centre, scale(i.axis, 1.8)), IDLER_R + 1.0)).collect());
    let mut posts = Vec::new();
    for idl in idlers(a) {
        let own = cylinder(sub(idl.centre, scale(idl.axis, 1.8)), add(idl.centre, scale(idl.axis, 1.8)), IDLER_R + 1.0);
        let mut rays: Vec<(f64, V3)> = Vec::new();
        for ti in 0..24 {
            for &dz in &[-3.0, -1.5, -0.6, -0.3, 0.0, 0.3] {
                let t = ti as f64 * std::f64::consts::TAU / 24.0;
                let d = unit([t.cos(), t.sin(), dz]);
                let mut s = 3.0;
                let mut hit = None;
                // A ray may start inside its own unit's body envelope (the wheel sits at the
                // spool): it fails only when it enters a body again after leaving.
                let mut out = body_u.d(add(idl.centre, scale(d, s))) >= 0.0;
                while s <= 22.0 {
                    let q = add(idl.centre, scale(d, s));
                    let inb = body_u.d(q) < 0.0;
                    if (inb && out) || (wheel_u.d(q) < 0.0 && own.d(q) > 0.0) {
                        break;
                    }
                    out |= !inb;
                    if support.d(q) < -0.8 {
                        hit = Some(s);
                        break;
                    }
                    s += 0.5;
                }
                if let Some(s) = hit {
                    rays.push((s, d));
                }
            }
        }
        rays.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut found: Vec<(f64, V3)> = Vec::new();
        for r in rays {
            if found.len() < 2 && found.iter().all(|f| dot(f.1, r.1) < 0.766) {
                found.push(r);
            }
        }
        if std::env::var("HK_TIES").is_ok() {
            eprintln!("idler {:?}: {:?}", idl.centre.map(|x| (x * 10.0).round() / 10.0), found.iter().map(|(s, d)| (*s, d.map(|x| (x * 100.0).round() / 100.0))).collect::<Vec<_>>());
        }
        let found_ties = union(found.iter().map(|(s, d)| capsule(idl.centre, add(idl.centre, scale(*d, s + 1.5)), 2.4)).collect());
        // Cheeks 2.6 mm thick, 4.5 mm radius round the 3 mm pin (FEA 2026-11-28: at 1.6 mm and
        // radius 2.6 the fdp_little seat hung on 1.1 mm of wall round the pin, SF 0.07).
        let half = 4.2;
        let pin = cylinder(sub(idl.centre, scale(idl.axis, half)), add(idl.centre, scale(idl.axis, half)), 4.5);
        let wheel_clear = cylinder(sub(idl.centre, scale(idl.axis, 1.6)), add(idl.centre, scale(idl.axis, 1.6)), IDLER_R + 0.8);
        let out_dir = unit([idl.centre[0], idl.centre[1], 0.0]);
        // Two ties to the liner (FEA 2026-11-28: the seat hung on one 1.8 mm tie): the radial one
        // at 2.4 mm and a strut out and down toward the elbow, under the arriving tendon.
        let strut = unit(add(scale(out_dir, 0.6), [0.0, 0.0, -0.8]));
        let tie = capsule(idl.centre, add(idl.centre, scale(out_dir, 30.0)), 2.4)
            .union(&capsule(idl.centre, add(idl.centre, scale(strut, 40.0)), 2.4))
            .union(&found_ties)
            .and(&env_in);
        // The cheeks stay 0.4 mm inside the sleeve (VF-4: the slimmer distal skin met the row C
        // cheeks).
        posts.push(pin.and(&forearm_outer(SEAM_Z - 4.0, 0.0).offset(-(SKIN_T + 0.4))).union(&tie).minus(&wheel_clear));
    }
    // Lane bulkhead at the bank end (FEA 2026-11-28: the strands turn at their lane ends toward
    // the tunnel and the retinaculum, and nothing held that turn: the wfx_flexor lane end sat
    // in air). A 5 mm plate with one PTFE eyelet per lane end; it also ties the posts' tops
    // (FEA VF-4: at 3 mm the opp and fdp_ring lane ends sat on 0.4 to 1.7 mm of wall).
    let zl = homes["radius"].point([0.0, 0.0, bank_end(a)])[2];
    let lane_plate = bx([-60.0, -60.0, zl - 2.5], [60.0, 60.0, zl + 2.5]).and(&env_in);
    // fdp_little_lane_bend (FEA: no surface within 10 mm, the cord in air): a lane clip, a
    // ring round the lane at the bend tied out to the shell.
    let mut clips = Vec::new();
    for t in tendons.iter().filter(|t| t.name == "fdp_little") {
        for b in &t.branches {
            for e in &b.elems {
                if let Elem::Site { link, p, name } = e {
                    if link == "radius" && name.ends_with("_lane_bend") {
                        let q = homes["radius"].point(*p);
                        let dir = unit([q[0], q[1], 0.0]);
                        clips.push(tube(sub(q, [0.0, 0.0, 3.0]), add(q, [0.0, 0.0, 3.0]), PTFE_R + 0.2, PTFE_R + 1.6).union(&capsule(add(q, scale(dir, PTFE_R + 1.0)), add(q, scale(dir, 14.0)), 1.5).and(&env_in)));
                    }
                }
            }
        }
    }
    let lane_clip = union(clips);
    let mut frame = union(vec![shell.minus(&union(windows)), union(mounts), race, race_plate, blocks, lane_plate, forks, rails, union(posts), lane_clip.clone()]);
    // Running clearance round the idler wheels, the series elastic springs and the
    // whiffletree rings (they move with their tendon).
    let mut clear = Vec::new();
    for idl in idlers(a) {
        clear.push(cylinder(sub(idl.centre, scale(idl.axis, 1.7)), add(idl.centre, scale(idl.axis, 1.7)), IDLER_R + 0.9));
    }
    // The unit leads run through the bank (frame cut round them, 0.4 clear).
    // Where a lead runs at a bank corner (r 30 and more) the cut is opened 3 mm outward, under
    // the sleeve (VF-4 DFM: the 2.4 mm cut left 0.1 to 0.3 mm skins of liner over the leads).
    let rad_out = |q: V3| { let r = (q[0] * q[0] + q[1] * q[1]).sqrt(); [q[0] * (r + 3.0) / r, q[1] * (r + 3.0) / r, q[2]] };
    let rxy = |q: V3| (q[0] * q[0] + q[1] * q[1]).sqrt();
    for (_, pts) in unit_leads(a) {
        for w in pts.windows(2) {
            clear.push(capsule(w[0], w[1], LEAD_R + 0.4));
            if rxy(w[0]) >= 30.0 && rxy(w[1]) >= 30.0 {
                clear.push(capsule(rad_out(w[0]), rad_out(w[1]), LEAD_R + 0.4));
                clear.push(capsule(scale(add(w[0], rad_out(w[0])), 0.5), scale(add(w[1], rad_out(w[1])), 0.5), LEAD_R + 0.4));
            }
        }
    }
    let sz = sea_z(a);
    for t in ["fdp_index", "fdp_middle", "fdp_ring", "fdp_little", "fpl"] {
        clear.push(cylinder([sea_x(t), SEA_Y, sz[0] - 1.0], [sea_x(t), SEA_Y, sz[1] + 6.0], 4.3));
    }
    clear.push(capsule([WHIFFLE_XY[0] - 6.0, WHIFFLE_XY[1], whiffle_z(a) - 4.0], [WHIFFLE_XY[0] + 6.0, WHIFFLE_XY[1], whiffle_z(a) + 12.0], 5.0));
    // Extension stop boss in front of the carpus lug (ext_stop_lug), cut to the lug by the
    // carpus sweep below, with the O-ring groove (an annulus round a 1.72 mm post whose top is
    // the boss face: lug, rim and post make the hard stop at 30 % squeeze).
    let (sf, st) = ext_stop_seat(m);
    // The boss stays 0.4 mm inside the sleeve skin (it met the sleeve at 0.3 mm, at the
    // static check's tolerance).
    let skin_band = forearm_outer(SEAM_Z - 4.0, 0.0).minus(&forearm_outer(SEAM_Z - 4.0, 0.0).offset(-(SKIN_T + 0.4)));
    frame = frame.union(&cylinder(sub(sf, scale(st, 2.5)), add(sf, scale(st, 7.0)), 0.5 * STOP_ORING.0 + STOP_ORING.1 + 1.3).minus(&skin_band));
    frame = frame.minus(&union(clear));
    // Clear the units, the windows, the carpus sweep and the tendons.
    let body_clear = union(bodies);
    frame = frame.minus(&body_clear);
    // Where a unit body passes just under the liner's outside it left a film of 0.05 to 0.2 mm
    // (VF-4 DFM on the faithful GLB): in the liner band the cut also runs 1.2 mm further out,
    // so the film opens into the window instead.
    let liner_band = {
        let e = env_in.clone();
        Shape::new(e.b, move |p| { let d = e.d(p); d.max(-1.7 - d) })
    };
    let films = union(us.iter().filter(|u| u.link == "radius").map(|u| {
        let dir = unit([u.base[0], u.base[1], 0.0]);
        let top = add(u.base, scale(u.axis, a.length()));
        cylinder(add(sub(u.base, scale(u.axis, 0.8)), scale(dir, 1.2)), add(add(top, scale(u.axis, 0.5)), scale(dir, 1.2)), r_env + 0.3)
    }).collect());
    frame = frame.minus(&films.and(&liner_band));
    for u in us.iter().filter(|u| u.link == "radius") {
        let dir = unit([u.base[0], u.base[1], 0.0]);
        let mid = add(u.base, scale(u.axis, 0.5 * (a.motor_l + a.stage_l)));
        let (lv, ins) = unit_lock(u);
        frame = frame.minus(&if ins {
            // Insert hole, open through the liner (under the sleeve) to press the insert and
            // reach the set screw.
            cylinder(add(mid, scale(lv, r_env - 1.0)), add(mid, scale(lv, r_env + 24.0)), LOCK_INSERT_HOLE_R)
        } else {
            cylinder(add(mid, scale(dir, r_env - 1.0)), add(mid, scale(dir, r_env + 5.0)), 1.7)
        });
    }
    // Without the stop lug: the lug and its fillet get the fine sweep below, which stops at
    // STOP_SEAT_DEG (the coarse one runs to -62 and would cut the boss face past the seat).
    let lug_zone = bx(sub(EXT_STOP_C, add(EXT_STOP_H, [1.6; 3])), add(EXT_STOP_C, add(EXT_STOP_H, [1.6; 3])));
    let carpus_link = to_link(homes, "carpus", &carpus_raw_hand_nolug());
    // The sweep comes out in the radius link frame and the frame is built in the hand frame:
    // it is put back in the hand frame (until 2026-11-28 it landed 274 mm off and cut nothing;
    // the raised dorsal ears then met the frame shell at -53 deg, ROM random_10). Smooth copies:
    // no cusps left as slivers in the shell (DFM).
    let gf = grid(&[("wrist_flex", linspace(WRIST_FLEX[0] - 2.0, WRIST_FLEX[1] + 2.0, 16))]);
    frame = frame.minus(&sweep_smooth(m, &carpus_link, "radius", "carpus", &gf, GAP, 1.5).at(homes["radius"]));
    // The lug's own fine sweep over the last 15 deg of extension (the coarse grid above steps
    // 8.9 deg, which would leave boss between two copies), then the O-ring groove.
    let gl = grid(&[("wrist_flex", linspace(STOP_SEAT_DEG, WRIST_FLEX[0] + 13.0, 34))]);
    let lug_link = to_link(homes, "carpus", &carpus_h.and(&lug_zone));
    frame = frame.minus(&sweep(m, &lug_link, "radius", "carpus", &gl, GAP).at(homes["radius"]));
    // and the lug over the rest of the range, coarse like the body.
    let gu = grid(&[("wrist_flex", linspace(WRIST_FLEX[0] + 13.0, WRIST_FLEX[1] + 2.0, 16))]);
    frame = frame.minus(&sweep_smooth(m, &lug_link, "radius", "carpus", &gu, GAP, 1.5).at(homes["radius"]));
    {
        let (ro, ri) = (0.5 * STOP_ORING.0 + STOP_ORING.1 + 0.1, 0.5 * STOP_ORING.0 - 0.03);
        frame = frame.minus(&tube(sub(sf, scale(st, 0.5)), add(sf, scale(st, STOP_GROOVE)), ri, ro));
    }
    // Pins: flexion pins pressed in the forks (2 x 3 x 12), screw holes, eyelets.
    frame = frame.minus(&cylinder([-21.0, 0.0, 0.0], [21.0, 0.0, 0.0], 0.5 * (FLEX_ROD_D + fits().0)));
    let mut eyelets = Vec::new();
    // Lane ends: the strand bends there, so the plate is cut along both segments.
    for t in tendons {
        for b in &t.branches {
            for (i, e) in b.elems.iter().enumerate() {
                if let Elem::Site { link, p, name } = e {
                    if link == "radius" && name.ends_with("_lane_end") {
                        let q = homes["radius"].point(*p);
                        eyelets.push(capsule(sub(q, [0.0, 0.0, 8.0]), q, PTFE_R + 0.2));
                        for k in [i.wrapping_sub(1), i + 1] {
                            if let Some(Elem::Site { link: l2, p: p2, .. }) = b.elems.get(k) {
                                if l2 == "radius" {
                                    let q2 = homes["radius"].point(*p2);
                                    let d = unit(sub(q2, q));
                                    eyelets.push(capsule(q, add(q, scale(d, 8.0)), PTFE_R + 0.2));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for t in tendons {
        for b in &t.branches {
            for e in &b.elems {
                if let Elem::Site { link, p, name } = e {
                    if link == "radius" && (name.contains("entrance") || name.contains("retinaculum") || name == "eyelet" || name.contains("compartment")) {
                        let q = homes["radius"].point(*p);
                        eyelets.push(cylinder(sub(q, [0.0, 0.0, 6.0]), add(q, [0.0, 0.0, 14.0]), PTFE_R + 0.2));
                    }
                }
            }
        }
    }
    // The lane runs through its clip.
    eyelets.push(channels(tendons, "radius", PTFE_R + 0.2).at(homes["radius"]).and(&lane_clip.offset(0.5)));
    frame = frame.minus(&union(eyelets));
    // Idler pins.
    for idl in idlers(a) {
        frame = frame.minus(&cylinder(sub(idl.centre, scale(idl.axis, 4.0)), add(idl.centre, scale(idl.axis, 4.0)), pr));
    }
    // Since the forearm grew 52 mm (row D) the frame is 280 mm long, over the 256 mm bed: it
    // splits at FRAME_SPLIT_Z, in the gap between row D and row A. The distal piece carries an
    // 8 mm spigot (a 1.6 mm band inside the liner, proximal of the split) that the elbow piece
    // takes with 0.15 mm clearance; two radial set screws lock it.
    let zs = FRAME_SPLIT_Z;
    // Bolted flange (FEA 2026-11-28: the set screws in the 1.6 mm liner were at SF 0.25): a 7 mm
    // ring inside the liner on each side of the split and four bosses between the row A
    // units and the lead corners; four M3x12 from the elbow side into heat-set inserts in the
    // distal bosses. The spigot stays for alignment, clear of the bosses.
    let lead_clear = union(unit_leads(a).iter().flat_map(|(_, pts)| pts.windows(2).map(|w| capsule(w[0], w[1], LEAD_R + 0.4)).collect::<Vec<_>>()).collect());
    let boss_pts: Vec<V3> = [35.0f64, 145.0, 215.0, 325.0].iter().map(|deg| {
        let dv = [deg.to_radians().cos(), deg.to_radians().sin(), 0.0];
        let (mut lo, mut hi) = (0.0, 60.0);
        for _ in 0..40 { let mid = 0.5 * (lo + hi); if env_in.d(add([0.0, 0.0, zs], scale(dv, mid))) < -4.6 { lo = mid } else { hi = mid } }
        add([0.0, 0.0, zs], scale(dv, lo))
    }).collect();
    let e3 = env_in.clone();
    let ring = Shape::new(e3.b, move |p| { let d = e3.d(p); d.max(-7.0 - d) }).and(&bx([-60.0, -60.0, zs - 3.5], [60.0, 60.0, zs + 3.0]));
    // FEA VF-4: the flange screws read SF under 2 on a 3.6 mm boss. The tapped (distal) boss
    // is now OD 12.7, trimmed only by the unit bodies and the leads; the elbow boss stays 7.2
    // (on c5098ade it was OD 12.7 too, and the spigot's notch round it, which the FEA reads as
    // the counterbore, grew to 13.3 mm and took the screws from SF 0.21 to 0.07).
    // FEA VF-4 (7e0462dd, SF 0.22 to 0.29): what the FEA read as the 7.7 mm counterbore was
    // the spigot's notch round the 7.2 mm elbow boss. The spigot now stops 1 mm short of a
    // 14 mm zone round each screw, so the elbow piece keeps a full boss there (OD 12, its
    // underside the face under the head), and the distal boss takes a brass heat-set insert
    // M3 x 4 (bought, OD 4.0 bore) instead of a 2.5 tapped hole in PETG.
    const BOSS_R: f64 = 6.35;
    const BOSS_LO_R: f64 = 6.0;
    let bosses_lo = union(boss_pts.iter().map(|c| cylinder([c[0], c[1], zs - 7.0], [c[0], c[1], zs], BOSS_LO_R)).collect()).and(&env_in);
    let bosses = bosses_lo.union(&union(boss_pts.iter().map(|c| cylinder([c[0], c[1], zs - 0.01], [c[0], c[1], zs + 7.0], BOSS_R)).collect()).and(&env_in));
    let flange = ring.union(&bosses).minus(&body_clear).minus(&lead_clear);
    let tap = union(boss_pts.iter().map(|c| cylinder([c[0], c[1], zs - 0.1], [c[0], c[1], zs + FLANGE_INSERT_L + 0.3], 2.0).union(&cylinder([c[0], c[1], zs], [c[0], c[1], zs + 6.0], 1.4))).collect());
    let through = union(boss_pts.iter().map(|c| cylinder([c[0], c[1], zs - 8.0], [c[0], c[1], zs + 0.1], 1.7)).collect());
    let frame = frame.union(&flange);
    let e2 = env_in.clone();
    let spigot = Shape::new(e2.b, move |p| { let d = e2.d(p) + 1.6; d.max(-1.6 - d) })
        .and(&bx([-60.0, -60.0, zs - 8.0], [60.0, 60.0, zs + 0.5]))
        .minus(&union(boss_pts.iter().map(|c| cylinder([c[0], c[1], zs - 9.0], [c[0], c[1], zs + 1.0], BOSS_LO_R + 1.0)).collect()))
        .minus(&body_clear)
        // Row D's idler mounts (TAB, idler centres near hand z -219) stay whole on the elbow piece.
        .minus(&union(idlers(a).iter().filter(|i| i.centre[2] < zs).map(|i| sphere(i.centre, 8.0)).collect()))
        .minus(&lead_clear);
    let frame_elbow = frame.and(&half_space([0.0, 0.0, zs], [0.0, 0.0, 1.0])).minus(&spigot.offset(0.15)).minus(&through);
    let frame = frame.and(&half_space([0.0, 0.0, zs], [0.0, 0.0, -1.0])).union(&spigot).minus(&tap);
    {
        let mut fe = PartDef::new("forearm_frame_elbow", "radius", "PETG", Look::Mech, to_link(homes, "radius", &frame_elbow), 0.45);
        fe.print = homes["radius"];
        fe.print_note = "standing, elbow end (race ring) down; row D cradle (TAB) open to the side; the spigot socket prints as a straight wall".into();
        fe.order = 4;
        fe.group = "forearm";
        for u in us.iter().filter(|u| u.link == "radius" && u.base[2] < zs) {
            let dir = unit([u.base[0], u.base[1], 0.0]);
            let mid = add(u.base, scale(u.axis, 0.5 * (a.motor_l + a.stage_l)));
            let (lv, ins) = unit_lock(u);
            if ins {
                fe.fasteners.push(Fastener { kind: "ISO 4026 M3x6 set screw (unit lock, in a heat-set insert in the cradle boss, onto the stage housing; no head under the sleeve)".into(), at: homes["radius"].inverse().point(add(mid, scale(lv, a.envelope_r() + LOCK_INSERT_R0 + LOCK_INSERT_L - 0.3))), dir: homes["radius"].inverse().vector(scale(lv, -1.0)), length_mm: 6.0, into: format!("unit_{}", u.name) });
                continue;
            }
            fe.fasteners.push(Fastener { kind: "ISO 4026 M3x6 set screw (unit lock, radial in the cradle boss onto the stage housing; no head under the sleeve)".into(), at: homes["radius"].inverse().point(add(mid, scale(dir, a.envelope_r() + 2.0))), dir: homes["radius"].inverse().vector(scale(dir, -1.0)), length_mm: 6.0, into: format!("unit_{}", u.name) });
        }
        let hub_top = add(PRO_A, scale(pro_axis(), RACE_Z - SEAM_Z + 6.5));
        fe.fasteners.push(Fastener { kind: "ISO 4762 M3x8 (frame hub on the PRO output, face spline lock)".into(), at: homes["radius"].inverse().point(hub_top), dir: homes["radius"].inverse().vector(scale(pro_axis(), -1.0)), length_mm: 8.0, into: "unit_PRO".into() });
        for c in &boss_pts {
            fe.fasteners.push(Fastener { kind: "ISO 4762 M3x12 (frame joint flange: elbow boss into a heat-set insert in the distal boss)".into(), at: homes["radius"].inverse().point([c[0], c[1], zs - 7.0]), dir: homes["radius"].inverse().vector([0.0, 0.0, 1.0]), length_mm: 12.0, into: "forearm_frame".into() });
        }
        out.push(fe);
    }
    // The frame's link frame (radius): hand frame at home -> radius link.
    let frame_l = to_link(homes, "radius", &frame);
    let mut f = PartDef::new("forearm_frame", "radius", "PETG", Look::Mech, frame_l, 0.45);
    let inv = homes["radius"];
    f.print = inv; // hand frame z up: elbow end on the bed
    f.print_note = "standing, elbow end (race ring) down; unit windows open to the sides; drill the fork pin holes 2.9".into();
    f.order = 5;
    f.group = "forearm";
    for u in us.iter().filter(|u| u.link == "radius" && u.base[2] > zs) {
        let dir = unit([u.base[0], u.base[1], 0.0]);
        let mid = add(u.base, scale(u.axis, 0.5 * (a.motor_l + a.stage_l)));
        f.fasteners.push(Fastener { kind: "ISO 4026 M3x6 set screw (unit lock, radial in the cradle boss onto the stage housing; no head under the sleeve)".into(), at: homes["radius"].inverse().point(add(mid, scale(dir, a.envelope_r() + 2.0))), dir: homes["radius"].inverse().vector(scale(dir, -1.0)), length_mm: 6.0, into: format!("unit_{}", u.name) });
    }
    f.print_note = "standing, wrist end up, split face (spigot) down on the bed; unit windows open to the sides; drill the fork pin holes 2.9".into();
    out.push(f);

    // ---- sleeve: one piece, slid over the frame from the elbow end.
    let sleeve_outer = forearm_outer(SLEEVE_Z[0], SLEEVE_Z[1]);
    // Open tube: the skin field comes from a longer outer surface, cut to length.
    let sl = forearm_outer(SLEEVE_Z[0] - 6.0, SLEEVE_Z[1] + 6.0);
    // The wrist end (z -22.5 to the end) is rebated 1 mm on the outside for the wrist skin,
    // which lies in it flush (VF-4: no collar at the wrist).
    let mut sleeve = Shape::new(sl.b, move |p| {
        let d = sl.d(p);
        (d + 1.0 * smoothstep(-23.5, -22.0, p[2])).max(-SKIN_T - d)
    })
    .and(&bx([-60.0, -60.0, SLEEVE_Z[0]], [60.0, 60.0, SLEEVE_Z[1]]));
    // Lip plane: square to the pronation axis, so the cap lip and the shoulder keep their
    // gap at every pronation angle.
    let lip_l = CAP_LIP_Z - SEAM_Z;
    let pax = pro_axis();
    // Round neck under the cap lip (it turns inside the cap with pronation): r 40..42 about
    // the pronation axis, joined to the oval by a 2 mm shoulder.
    let pfn = pro_frame();
    // The neck starts 0.7 mm above the seam (was 1.4): room for the flush rim screws below.
    let neck_tube = tube([0.0, 0.0, NECK_START], [0.0, 0.0, lip_l + 1.6], NECK_R - SKIN_T, NECK_R).at(pfn);
    let shoulder = sleeve_outer.and(&bx([-60.0, -60.0, lip_l + 0.6], [60.0, 60.0, lip_l + 2.6]).at(pfn)).minus(&cylinder([0.0, 0.0, -20.0], [0.0, 0.0, 40.0], NECK_R - SKIN_T).at(pfn));
    // The skin runs to the shoulder's lower face, 0.6 mm over the cap lip, its edge rounded
    // 0.6 (VF-4 renders: a 2 mm rounding here left a groove and a step between the sleeve
    // end and the cap; a sharp edge had meshed as a torn rim before).
    sleeve = sleeve.smooth_and(&half_space(add(PRO_A, scale(pax, lip_l + 0.6)), scale(pax, -1.0)), 0.6).smooth_union(&shoulder, 1.5).union(&neck_tube);
    // Rim screws: countersunk M2.5, flush with the neck under the cap lip (VF-4 renders: the
    // ISO 7380 heads stood proud at the seam).
    for s in [1.0, -1.0] {
        let at = pfn.point([0.0, s * NECK_R, RIM_SCREW_AX]);
        let d = pfn.vector([0.0, -s, 0.0]);
        sleeve = sleeve.minus(&cylinder(sub(at, scale(d, 0.5)), add(at, scale(d, 1.5)), 2.45)).minus(&cylinder(at, add(at, scale(d, 3.0)), 1.4));
    }
    // Wrist lip (hooks the frame's distal flange) is the end ring; Voronoi cooling over the
    // dorsal muscle bank.
    let region = {
        let o = sleeve_outer.clone();
        Shape::new(Aabb::new([-60.0, -10.0, -210.0], [60.0, 60.0, -112.0]), move |p| {
            let s = section(p[2]);
            let dors = (s.y0 + 0.30 * s.b) - p[1];
            let zr = (-208.0 - p[2]).max(p[2] + 114.0);
            dors.max(zr).max(o.d(p).abs() - 3.0)
        })
    };
    let size = |p: V3| 7.0 + 3.0 * smoothstep(-210.0, -112.0, p[2]);
    let mut lat = crate::voronoi::Lattice::new(&sleeve_outer, &region, &size, 23);
    // A ring of closed cells about one cell wide inside the region: every open cell is then
    // bounded by struts, never clipped by the region mask (clipped cells left slivers and a
    // torn band above the split, VF-4 review).
    lat.close_where(&|s: V3| {
        let sc = section(s[2]);
        s[1] < sc.y0 + 0.42 * sc.b || s[2] < -200.0 || s[2] > -121.0
    });
    let lat = Arc::new(lat);
    let holes = lat.holes(1.8, region.offset(-0.5));
    // Hole edges rounded (k 0.6) so the panel meets the skin without a raw cut.
    sleeve = sleeve.smooth_minus(&holes, 0.6);
    // Two M3 screw holes in the rim (hidden under the cap lip) into frame bosses.
    // The carpus swings into the sleeve's wrist end at full flexion: cut its sweep.
    sleeve = sleeve.minus(&sweep(m, &to_link(homes, "carpus", &carpus_h), "radius", "carpus", &gf, GAP).at(homes["radius"]));
    // Split at FRAME_SPLIT_Z (the sleeve is 260 mm long since row D, over the 256 mm bed):
    // the elbow piece keeps the inner half of the wall 6 mm past the split as a lap, the
    // distal piece the outer half, so the seam is a 0.1 mm line on the skin.
    let zs = FRAME_SPLIT_Z;
    // VF-4 review: the outer lip (distal piece) is 1.1 mm and the lap 0.8 mm (was 0.9 / 1.0:
    // the 0.9 mm outer skin meshed as a dented, torn band), and both seam edges are rounded.
    let half_in = sleeve_outer.offset(-(SKIN_T - 0.8));
    let lap = sleeve.and(&half_in.offset(0.0)).and(&bx([-60.0, -60.0, zs - 1.0], [60.0, 60.0, zs + 6.0]));
    let sleeve_elbow = sleeve.smooth_and(&half_space([0.0, 0.0, zs], [0.0, 0.0, 1.0]), 0.8).union(&lap);
    let sleeve = sleeve.smooth_and(&half_space([0.0, 0.0, zs], [0.0, 0.0, -1.0]), 0.8).minus(&lap.offset(0.1));
    {
        let mut se = PartDef::new("forearm_sleeve_elbow", "radius", "PETG", Look::Shell, to_link(homes, "radius", &sleeve_elbow), 0.3);
        se.print = homes["radius"];
        se.print_note = "standing, elbow end down; the lap (inner 0.8 mm of the wall, 6 mm) up".into();
        se.order = 69;
        se.group = "forearm";
        for s in [1.0, -1.0] {
            let pt = pfn.point([0.0, s * NECK_R, RIM_SCREW_AX]);
            se.fasteners.push(Fastener { kind: "ISO 7046 M2.5x6 countersunk (sleeve neck into a frame insert, flush, under the cap lip)".into(), at: homes["radius"].inverse().point(pt), dir: homes["radius"].inverse().vector(pfn.vector([0.0, -s, 0.0])), length_mm: 6.0, into: "forearm_frame_elbow".into() });
        }
        out.push(se);
    }
    let mut sv = PartDef::new("forearm_sleeve", "radius", "PETG", Look::Shell, to_link(homes, "radius", &sleeve), 0.3);
    sv.print = homes["radius"];
    sv.print_note = "standing, split end down (the widest section); a thin tapered tube, no support; Voronoi only on the dorsal bank; slides over the elbow piece's lap".into();
    sv.order = 70;
    sv.group = "forearm";
    out.push(sv);

    // ---- wrist skin (TPU, bends with the wrist)
    let ws_outer = wrist_skin_outer_hand();
    let wo = ws_outer.clone();
    let skin = Shape::new(wo.b, move |p| {
        let d = wo.d(p);
        // 1.0 mm over the sleeve's rebate (z under -14), 1.6 past the sleeve end.
        let t = 1.0 + 0.6 * smoothstep(-14.0, -10.0, p[2]);
        d.max(-t - d)
    })
    // VF-4 renders: the 1 mm skin's square proximal end meshed at 0.35 as a torn, streaked
    // rim. Its edges are rounded 0.4 and it meshes at 0.25.
    .smooth_and(&half_space([0.0, 0.0, -21.8], [0.0, 0.0, -1.0]), 0.4);
    let mut wsk = PartDef::new("wrist_skin", "radius", "TPU 95A", Look::Shell, to_link(homes, "radius", &skin), 0.25);
    wsk.flexible = true;
    wsk.print = homes["radius"];
    wsk.print_note = "standing, 2 walls, no infill: a soft sleeve with three creases; bends with the wrist".into();
    wsk.order = 75;
    wsk.group = "wrist";
    out.push(wsk);

    // ---- elbow cap (fixed): race outer groove, PRO cradle, gland, hidden 1/4-20 insert
    let cap_ax = pro_axis();
    let cs = CapSpec::load();
    let end_z = cap_end_z(&cs);
    let cap_side = cap_side_field(&cs);
    let cs2 = cap_side.clone();
    let cap_outer = Shape::new(cs2.b, move |p| {
        let d = cs2.d(p);
        // End edge rounded 3; lip edge rounded 0.6, as the sleeve's end (VF-4: a 3 mm round
        // there read as a groove at the seam).
        let e = -smin(-d, -(end_z - p[2]), 3.0);
        -smin(-e, -(dot(sub(p, PRO_A), cap_ax) - (CAP_LIP_Z - SEAM_Z)), 0.6)
    });
    let co = cap_outer.clone();
    let wall = cs.wall;
    let mut cap = Shape::new(co.b, move |p| {
        let d = co.d(p);
        d.max(-wall - d)
    });
    // End: open, a pocket for the aluminium end plate and a ledge over it with four M3
    // inserts in bosses. Race groove at the seam, lip over the sleeve neck.
    let slab = |z0: f64, z1: f64| bx([-60.0, -60.0, z0], [60.0, 60.0, z1]);
    cap = cap.minus(&cap_side.offset(-wall).and(&slab(end_z - 1.0, end_z + PLATE_T)));
    let ledge = cap_side.offset(-wall + 0.2).minus(&cap_side.offset(-wall - 4.0)).and(&slab(end_z + PLATE_T, end_z + PLATE_T + LEDGE_T));
    cap = cap.union(&ledge);
    // FEA VF-4 (7e0462dd, SF 0.65 to 0.83): the insert hole broke into the end plate's
    // pocket under the ledge. Each screw now has a full ring of OD 9 over the whole depth,
    // from the end face through the plate zone to the boss top; the insert M3 x 5.7 goes in
    // from the end face, the plate is notched round the rings and clamped by the washers.
    let rings = union(plate_screws(&cs).iter().map(|xy| cylinder([xy[0], xy[1], end_z], [xy[0], xy[1], end_z + PLATE_T + 5.0], PLATE_RING_R)).collect());
    for xy in plate_screws(&cs) {
        let c0 = [xy[0], xy[1], end_z + PLATE_T];
        // Boss 12.4 mm across, 5 tall, blended into the ledge (FEA: 300 N preload on the
        // 8 mm boss gave SF 0.17 to 0.26 at its root).
        cap = cap.smooth_union(&cylinder(c0, add(c0, [0.0, 0.0, 5.0]), 6.2).and(&cap_side.offset(-0.5)), 1.5);
    }
    cap = cap.union(&rings.and(&cap_outer));
    // (The blends must not creep into the end plate's pocket; the rings stay.)
    cap = cap.minus(&cap_side.offset(-wall).and(&slab(end_z - 1.0, end_z + PLATE_T)).minus(&rings));
    for xy in plate_screws(&cs) {
        let e0 = [xy[0], xy[1], end_z];
        cap = cap.minus(&cylinder(sub(e0, [0.0, 0.0, 0.5]), add(e0, [0.0, 0.0, PLATE_INSERT_L + 0.3]), 2.0)).minus(&cylinder(e0, add(e0, [0.0, 0.0, 9.5]), 1.6));
    }
    let cap_groove = Shape::new(Aabb::new([-RACE_R - 4.0, -RACE_R - 4.0, -4.0], [RACE_R + 4.0, RACE_R + 4.0, 4.0]), |p| {
        let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
        ((r - RACE_R).powi(2) + p[2].powi(2)).sqrt() - (0.5 * BALL_D + 0.1)
    });
    let race_out = cylinder([0.0, 0.0, -4.0], [0.0, 0.0, 3.0], RACE_R + 5.0).minus(&cylinder([0.0, 0.0, -5.0], [0.0, 0.0, 5.0], RACE_R + 1.2)).minus(&cap_groove);
    let race_place = Pose { t: add(PRO_A, scale(pro_axis(), RACE_Z - SEAM_Z)), ..pf };
    cap = cap.union(&race_out.at(race_place).and(&cap_outer));
    // Inside the lip: clear the sleeve neck and the frame's race ring (running gap).
    let frame_race_clear = cylinder([0.0, 0.0, -4.6], [0.0, 0.0, 14.0], RACE_R + 1.0).at(race_place);
    cap = cap.minus(&frame_race_clear).minus(&cylinder([0.0, 0.0, 0.4], [0.0, 0.0, CAP_LIP_Z - SEAM_Z + 2.0], NECK_R + 0.4).at(pro_frame()));
    // Lip filled inward to the neck's running gap, from under the race to the lip plane (FEA
    // VF-4 on a92a2dc6, 1 m drop SF 0.15: the lip was the 2.6 mm shell wall alone, with a
    // 1 mm slot between it and the race ring, and the M6 bore at its root). The outside is
    // unchanged.
    let lip_fill = tube([0.0, 0.0, -7.0], [0.0, 0.0, CAP_LIP_Z - SEAM_Z], NECK_R + 0.4, NECK_R + 8.0).at(pro_frame()).and(&cap_outer);
    cap = cap.union(&lip_fill.minus(&frame_race_clear));
    // PRO cradle: mount disc at the unit base, ring round the motor.
    let pro = us.iter().find(|u| u.name == "PRO").unwrap();
    let cradle = cylinder(sub(pro.base, scale(pro.axis, 2.6)), pro.base, r_env + 1.6).union(&tube(pro.base, add(pro.base, scale(pro.axis, 10.0)), r_env + 0.3, r_env + 2.2));
    // PRO spider over the driver bay (ROOF_Z): the cradle disc runs down to it and four
    // flat spokes tie it to the wall. The sectors between stay open: the lead bundle, the
    // supply cable and the bay air pass them, and the print support under the spider comes
    // out through them and the open lip.
    // The mount disc runs down to the spider as one 6.4 mm plug (FEA 2026-11-28: the 4 mm disc
    // over the spider gap took the M3 preload at SF 0.13).
    let cradle = cradle.union(&cylinder(sub(pro.base, scale(pro.axis, 6.4)), pro.base, r_env + 1.6));
    let spokes = union((0..4).map(|k| {
        let t = (45.0 + 90.0 * k as f64).to_radians();
        let (c, sn) = (t.cos(), t.sin());
        bx([0.0, -3.0, ROOF_Z[0]], [50.0, 3.0, ROOF_Z[1]]).at(Pose::from_axes([c, sn, 0.0], [-sn, c, 0.0], [0.0, 0.0, 1.0], [0.0; 3])).and(&cap_outer.offset(-1.0))
    }).collect());
    let roof = spokes.union(&cylinder([0.0, 0.0, ROOF_Z[0]], [0.0, 0.0, ROOF_Z[1]], r_env + 1.6));
    cap = cap.union(&cradle).union(&roof).minus(&cylinder(pro.base, add(pro.base, scale(pro.axis, a.length() + 1.0)), r_env + 0.3));
    // PRO mount screw: 3.4 mm clearance through the plug, head counterbore 6.2 from the bay.
    let sc0 = sub(pro.base, scale(pro.axis, 2.6));
    cap = cap.minus(&cylinder(sub(sc0, scale(pro.axis, 0.2)), add(pro.base, scale(pro.axis, 0.5)), 1.7))
        .minus(&cylinder(sub(pro.base, scale(pro.axis, 12.0)), sub(sc0, scale(pro.axis, 0.1)), 3.1));
    // (Gland, 1/4-20 nut and intake holes are in the bought end plate.)
    // Fan pockets (frames tied to the wall) and their exhaust grilles.
    for fb in FAN_BOXES {
        let s_y = if fb[0][1] < 0.0 { -1.0 } else { 1.0 };
        let (ylo, yhi) = if s_y < 0.0 { (fb[0][1] - 14.0, fb[1][1] + 1.6) } else { (fb[0][1] - 1.6, fb[1][1] + 14.0) };
        let frame = bx([fb[0][0] - 1.6, ylo, fb[0][2] - 1.6], [fb[1][0] + 1.6, yhi, fb[1][2] + 1.6]);
        cap = cap.union(&frame.and(&cap_outer.offset(-0.5)));
        cap = cap.minus(&bx([fb[0][0] - 0.2, fb[0][1] - 0.2, fb[0][2] - 0.2], [fb[1][0] + 0.2, fb[1][1] + 0.2, fb[1][2] + 0.2]));
        let fc = [0.5 * (fb[0][0] + fb[1][0]), 0.5 * (fb[0][2] + fb[1][2])];
        let (g0, g1) = if s_y < 0.0 { (-55.0, fb[0][1] + 0.1) } else { (fb[1][1] - 0.1, 55.0) };
        let slots = union((-2..=2).map(|i| bx([fc[0] + 4.0 * i as f64 - 1.2, g0, fc[1] - 9.0], [fc[0] + 4.0 * i as f64 + 1.2, g1, fc[1] + 9.0])).collect());
        cap = cap.minus(&slots);
    }
    let load = Pose { t: add(PRO_A, scale(pro_axis(), RACE_Z - SEAM_Z)), ..pf };
    // M6 insert of the ball loading plug: a 14 mm boss through the wall (inside the skin, clear
    // of the frame's race ring, the neck and the ball groove), FEA preload SF 0.18 on the bare
    // wall.
    let plug_boss = cylinder(load.point([RACE_R + 1.4, 0.0, 0.0]), load.point([RACE_R + 9.0, 0.0, 0.0]), 8.0)
        // 1.5 mm under the 8 mm bore (FEA VF-4: the bore broke through the boss at z 3 and left
        // a 0.1 mm sliver, the 1 m drop peaked there at SF 0.33). Over it the frame's race end
        // turns past at 0.3 mm (ROM random_38), so the top stays at z 3.
        .and(&bx([RACE_R + 1.2, -8.0, -5.5], [RACE_R + 9.5, 8.0, 3.0]).at(load))
        .and(&cap_outer)
        .minus(&frame_race_clear)
        .minus(&cylinder([0.0, 0.0, 0.4], [0.0, 0.0, CAP_LIP_Z - SEAM_Z + 2.0], NECK_R + 0.4).at(pro_frame()))
        .minus(&cap_groove.at(race_place));
    cap = cap.smooth_union(&plug_boss, 1.5).minus(&frame_race_clear).minus(&cap_groove.at(race_place));
    // The bore opens through the skin (VF-4 renders: a 0.5 mm skin over it showed as a dent,
    // and the M6 set screw needs the opening anyway).
    // VF-4 viaform-report: the M6 insert started 1.5 mm off the ball circle, inside the
    // groove (the balls ran into its end), and its upper edge met the sleeve neck. The bore,
    // the insert and the plug now sit PLUG_DZ under the race plane (the 5 mm balls still pass
    // the 8 mm bore) and the insert starts past the groove.
    cap = cap.minus(&cylinder(load.point([RACE_R - 1.0, 0.0, PLUG_DZ]), load.point([RACE_R + 14.0, 0.0, PLUG_DZ]), 4.0));
    let mut cp = PartDef::new("elbow_cap", "elbow", "PETG", Look::Shell, cap, 0.4);
    cp.print = Pose::ID;
    cp.print_note = "open end down (the plate pocket on the bed), lip up; support only inside: under the race groove and under the PRO spider, pulled out through the open end".into();
    cp.order = 1;
    cp.group = "forearm";
    cp.fasteners.push(Fastener { kind: "ISO 4762 M3x6 (PRO unit mount)".into(), at: sub(pro.base, scale(pro.axis, 2.6)), dir: pro.axis, length_mm: 6.0, into: "unit_PRO".into() });
    for xy in plate_screws(&cs) {
        cp.fasteners.push(Fastener { kind: "ISO 7380 M3x10 with a 3.2 x 12 x 1 washer (aluminium end plate, clamped at its notch, into an insert in the cap ring)".into(), at: [xy[0], xy[1], end_z - 1.0], dir: [0.0, 0.0, 1.0], length_mm: 10.0, into: "elbow_cap".into() });
    }
    cp.fasteners.push(Fastener { kind: "ISO 4026 M6x5 set screw (ball loading plug, into an M6 insert; its tip stops 0.3 mm outside the ball groove)".into(), at: load.point([PLUG_R1, 0.0, PLUG_DZ]), dir: load.vector([-1.0, 0.0, 0.0]), length_mm: 5.0, into: "elbow_cap".into() });
    out.push(cp);

    // ---- spools: single (FDP, FPL, EDC, EPL), double (loops: WFX, WDV, OPP), PRO coupler
    let mut spool_parts = Vec::new();
    for (name, double, wrist) in [("spool_single", false, false), ("spool_loop", true, false), ("spool_wrist", true, true)] {
        let r = if wrist { a.spool_r_wrist } else { a.spool_r };
        let mut sp = PartDef::new(name, "radius", "PETG", Look::Mech, spool_shape(a, double, r), 0.15);
        let to_rad = homes["radius"].inverse();
        sp.places = us
            .iter()
            .filter(|u| u.link == "radius" && u.looped == double && matches!(u.name, "WFX" | "WDV") == wrist)
            .map(|u| to_rad.then(&Pose { t: add(u.base, scale(u.axis, a.body_l())), ..Pose::ID }))
            .collect();
        sp.print_note = "groove axis vertical, flange down; 100 % infill (B4)".into();
        sp.order = 8;
        sp.group = "units";
        // One M3 per spool clamps its face spline on the stage output (C13 tensioner: loosen,
        // turn one tooth, tighten).
        for _ in 0..sp.places.len() {
            sp.fasteners.push(Fastener { kind: "ISO 4762 M3x10 (spool on the stage output, face spline lock)".into(), at: [0.0, 0.0, a.spool_w], dir: [0.0, 0.0, -1.0], length_mm: 10.0, into: "unit output".into() });
        }
        spool_parts.push(sp);
    }
    out.extend(spool_parts);
    let _ = homes;
    out
}

/// Spool on the stage output: a 5 mm radius drum (one or two grooves) between flanges,
/// a face spline (24 teeth) under it and a 3.4 mm screw hole. Local frame: base at z 0.
pub fn spool_shape(a: &Actuator, double: bool, r: f64) -> Shape {
    let w = a.spool_w;
    let body = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, w], r + 2.0);
    let g = |z0: f64, z1: f64| cylinder([0.0, 0.0, z0], [0.0, 0.0, z1], r + 3.0).minus(&cylinder([0.0, 0.0, z0 - 1.0], [0.0, 0.0, z1 + 1.0], r));
    let grooves = if double { g(1.0, 0.5 * w - 0.4).union(&g(0.5 * w + 0.4, w - 1.0)) } else { g(1.0, w - 1.0) };
    let spline = Shape::new(Aabb::new([-r - 2.0, -r - 2.0, -0.2], [r + 2.0, r + 2.0, 1.6]), move |p| {
        let th = p[1].atan2(p[0]);
        // Teeth on an annulus from 5.5 mm out (near the axis 24 teeth are under 1.4 mm pitch
        // and print as knife edges), crests and roots flattened; inside 5.5 mm a flat recess.
        let rho = (p[0] * p[0] + p[1] * p[1]).sqrt();
        let h = if rho < 5.5 { 0.8 } else { (0.4 + 0.45 * (24.0 * th).sin()).clamp(0.15, 0.65) };
        // Inside the hub only (0.6 mm short of the groove floor): the 1 mm bottom flange keeps
        // its full thickness (the spline used to run under it and leave 0.25 mm, DFM thin wall).
        // No clamp: a clamped field met the box top as a false surface 0.2 mm inside the hub.
        (p[2] - h).max((p[0] * p[0] + p[1] * p[1]).sqrt() - r + 0.6).max(-p[2] - 0.1)
    });
    body.minus(&grooves).minus(&spline.offset(-0.0)).minus(&cylinder([0.0, 0.0, -1.0], [0.0, 0.0, w + 1.0], 1.7))
}

/// The fit coupon (B1): holes 2.80 to 3.40 mm in 0.05 steps, vertical and horizontal.
pub fn fit_coupon() -> PartDef {
    let n = 13;
    let mut s = rbox([0.0, 0.0, 4.0], [0.5 * (n as f64) * 6.0 + 3.0, 10.0, 4.0], 1.0);
    for i in 0..n {
        let d = 2.80 + 0.05 * i as f64;
        let x = -0.5 * (n as f64 - 1.0) * 6.0 + 6.0 * i as f64;
        s = s.minus(&cylinder([x, -4.0, -1.0], [x, -4.0, 9.0], 0.5 * d));
        s = s.minus(&cylinder([x, 2.0, 4.0], [x, 11.0, 4.0], 0.5 * d));
        // Size notch count: one notch per 0.1 mm over 2.8 on the edge.
    }
    let mut p = PartDef::new("fit_coupon", "none", "PETG", Look::Mech, s, 0.2);
    p.assembled = false;
    p.places = vec![];
    p.print_note = "print first; find the 3 mm dowel's press and running holes, write the offsets to handkit/cad/fits.json".into();
    p.order = 0;
    p.group = "test";
    p
}

// ---------------------------------------------------------------- cord edges (FEA VF-4)

/// The cord edge radius each bend gets (FEA 2026-11-29: about half the bend sites read the
/// cord's own 1 mm, the edge was sharp where the cord turns; the requests ask R 3 to 6).
pub const CORD_EDGE_R: f64 = 6.0;
/// Thumb proximal palmar seats (sim item 21): the palmar-most y of a cord seat in the link
/// frame, 0.5 mm inside the thumb_proximal_pad face (y -7.9).
pub const TP_SEAT_Y: f64 = -7.4;

/// A bend of a tendon at a plain site, in the frame the part is built in: the site, the unit
/// legs, the half angle between them.
#[derive(Clone, Copy)]
pub struct Bend {
    pub p: V3,
    pub u1: V3,
    pub u2: V3,
}

impl Bend {
    fn alpha(&self) -> f64 {
        dot(self.u1, self.u2).clamp(-1.0, 1.0).acos()
    }
    /// Unit resultant (the way the cord pushes the part) and the bend axis.
    fn frame(&self) -> Option<(V3, V3)> {
        let r = add(self.u1, self.u2);
        let ax = cross(self.u1, self.u2);
        if norm(r) < 1e-6 || norm(ax) < 1e-6 {
            return None;
        }
        Some((unit(r), unit(ax)))
    }
    pub fn turn_deg(&self) -> f64 {
        180.0 - self.alpha().to_degrees()
    }
}

/// Every two-legged site of `link` in the home and power grasp poses (the FEA's tendon
/// poses), as viaform-fea reads the legs, placed by `to_frame` (link to the build frame).
pub fn bends(m: &Model, tendons: &[Tendon], link: &str, to_frame: Pose) -> Vec<(String, String, Bend)> {
    let mut v = Vec::new();
    for a in [zero(), power_grasp()] {
        let poses = m.poses(&a);
        for s in crate::tendons::site_legs(tendons, &poses, link) {
            if let [u1, u2] = s.legs.as_slice() {
                v.push((s.tendon.clone(), s.site.clone(), Bend { p: to_frame.point(s.p), u1: unit(to_frame.vector(*u1)), u2: unit(to_frame.vector(*u2)) }));
            }
        }
    }
    v
}

/// The gap from a bend's corner along its resultant to the first inside point of `s`
/// (None: no material within `reach`).
/// Material counts from 0.4 mm deep: the surfacing opens the finger parts by a 0.4 mm ball
/// (PartDef::open), so a roof thinner than 0.8 mm is not there in the STL the FEA reads.
pub fn bend_gap(s: &Shape, b: &Bend, reach: f64) -> Option<f64> {
    let (d, _) = b.frame()?;
    let deep = 0.4;
    let mut t = 0.0;
    while t <= reach + deep {
        if s.d(add(b.p, scale(d, t))) < -deep {
            return Some((t - deep).max(0.0));
        }
        t += 0.05;
    }
    None
}

/// The liner's seat of a bend rounded to `r`: the cord's centre line runs over an arc of
/// radius `r` tangent to both legs, the PTFE liner round it, so the material inside the bend
/// is a drum of radius r - PTFE_R on the arc's centre, `w` half wide along the bend axis.
/// `seat`: that drum (material to add where the cord has nothing under it); `relief`: the
/// material between the sharp corner and the drum (to cut where the edge is too close).
pub fn bend_seat(b: &Bend, r: f64, w: f64) -> Option<(Shape, Shape)> {
    let (d, ax) = b.frame()?;
    let sh = (0.5 * b.alpha()).sin();
    if sh > 1.0 - 1e-6 {
        return None;
    }
    let c = add(b.p, scale(d, r / sh));
    let rho = r - PTFE_R;
    let seat = cylinder(sub(c, scale(ax, w)), add(c, scale(ax, w)), rho);
    // Inner side of each leg: n1 is square to u1 in the bend plane, toward u2.
    let side = |u: V3, o: V3| {
        let n = unit(cross(ax, u));
        if dot(n, o) < 0.0 { scale(n, -1.0) } else { n }
    };
    let (n1, n2) = (side(b.u1, b.u2), side(b.u2, b.u1));
    let (p, rb) = (b.p, r / sh);
    let wr = PTFE_R + 0.3;
    let mut bb = Aabb::empty();
    bb.grow(sub(c, [rb; 3]));
    bb.grow(add(c, [rb; 3]));
    let relief = Shape::new(bb, move |x| {
        let q = sub(x, p);
        let a = -dot(q, n1);
        let bq = -dot(q, n2);
        let s = dot(q, ax).abs() - wr;
        let ball = norm(sub(x, c)) - rb;
        let v = sub(x, c);
        let perp = norm(sub(v, scale(ax, dot(v, ax))));
        a.max(bq).max(s).max(ball).max(rho - perp)
    });
    Some((seat, relief))
}

/// The drum radius viaform-fea reads at a bend of `s` (1 mm when nothing is under the cord).
pub fn bend_r(s: &Shape, b: &Bend) -> f64 {
    let sh = (0.5 * b.alpha()).sin();
    match bend_gap(s, b, 10.0) {
        Some(_) if sh > 1.0 - 1e-6 => 10.0,
        Some(g) => (g / (1.0 / sh - 1.0)).clamp(1.0, 10.0),
        None => 1.0,
    }
}

/// Rounds the cord edges of a part: at every bend of `bends` the corner is cut back to the
/// liner's seat of an arc of CORD_EDGE_R (relief) and the seat is added inside `clip` (a
/// pulley roof where the cord had nothing under it). A site is changed only when the drum
/// radius read after the change is larger than before (where the seat would leave the part
/// the edge stays as it is). Returns the part, the added seats (pads clear them) and a note
/// per site.
pub fn round_cord_edges(part: &Shape, bends: &[(String, String, Bend)], clip: Option<&Shape>, min_turn: f64) -> (Shape, Shape, Vec<String>) {
    let mut cur = part.clone();
    let mut adds = Vec::new();
    let mut notes = Vec::new();
    for (t, n, b) in bends {
        if b.turn_deg() < min_turn {
            continue;
        }
        let r0 = bend_r(&cur, b);
        if r0 >= CORD_EDGE_R - 1e-6 {
            continue;
        }
        let Some((seat, relief)) = bend_seat(b, CORD_EDGE_R, PTFE_R + 0.9) else { continue };
        let seat = match clip {
            Some(c) => seat.and(c),
            None => Shape::nothing(),
        };
        let cand = cur.union(&seat).minus(&relief);
        let r1 = bend_r(&cand, b);
        if r1 > r0 + 0.25 {
            notes.push(format!("{t} {n}: turn {:.0} deg, R {r0:.1} to {r1:.1}", b.turn_deg()));
            cur = cand;
            adds.push(seat);
        } else {
            notes.push(format!("{t} {n}: turn {:.0} deg, R {r0:.1} kept (no room: {r1:.1})", b.turn_deg()));
        }
    }
    (cur, union(adds), notes)
}
/// Heat-set insert of the TAB unit lock (FEA VF-4 on a92a2dc6: the set screw took 2.2 mm of
/// PETG thread in a 2.3 mm boss). M3 x 5.7 brass insert from LOCK_INSERT_R0 past the unit
/// envelope, in a boss of OD 7.6 run out to the liner.
pub const LOCK_INSERT_R0: f64 = 0.6;
pub const LOCK_INSERT_L: f64 = 5.7;
pub const LOCK_INSERT_HOLE_R: f64 = 2.0;
pub const LOCK_BOSS_R: f64 = 3.8;

/// Direction of a unit's lock screw (radial, from the unit axis) and whether it sits in a
/// heat-set insert. The TAB unit (row D, alone on the elbow piece) has only 2.3 mm to the liner
/// straight out; turned 45 deg about its axis it has 7 mm, room for the insert.
pub fn unit_lock(u: &Unit) -> (V3, bool) {
    let dir = unit([u.base[0], u.base[1], 0.0]);
    if u.name == "TAB" {
        let side = unit(cross(u.axis, dir));
        let th = 45f64.to_radians();
        (unit(add(scale(dir, th.cos()), scale(side, th.sin()))), true)
    } else {
        (dir, false)
    }
}
