//! Automatic load cases for a stress test: fixtures and loads inferred from the part's own
//! geometry (its bores, its extent) and whatever assembly data comes with it (joints and pins,
//! tendon and cable anchors, fasteners, impacts and drops). No person or model has to place
//! anything; every fixture and load chosen is listed ([`super::stress::Inferred`]) with the rule
//! that made it, so a person can check it.
//!
//! Rules, in order:
//! 1. Pins. The assembly's pins (or, without them, the bores found in the voxels, radius 0.6 to
//!    8 mm) become bores. The first pin whose role is `support` (else the longest bore) is held
//!    on its wall in every case.
//! 1d. Secondary holds (on by default, `secondary_holds`): every case but the screw preloads
//!    also holds the part's other pins (and, with fewer than two pins, its screw holes), and
//!    the pin, press and hit cases hold the tendon ends on the part (`tendon_ends`): a tendon's
//!    pull comes back through the joints it crosses and an actuator holds its position, so no
//!    case hangs the part on a single pin it could turn about. The solver then fails any case
//!    still held on one pin only whose displacement is mostly a turn about it, and any case
//!    whose solve does not converge (a mechanism), as ill posed.
//! 2. Every other pin takes a bearing load of the actuator's peak force in two directions across
//!    its axis: along the part (support to pin, the tendon or link pull) and across it (bending
//!    about the pin).
//! 3. Each anchor (tendon end, cable clamp) takes its force (else the actuator peak) along its
//!    direction, on a 1.5 mm patch. A cord wrapped on a drum of the part (`Anchor::wrap`) is a
//!    uniform pressure over its arc of contact on the drum's real surface (the wrap angle, the
//!    cord's width); a cord on a bought pin or a bearing riding one bears on the part's bores
//!    of that pin (cosine pressure over the half facing the load, the pin's length).
//! 4. Press: the press force on a 2 mm patch at the surface point farthest from the support,
//!    across the part (perpendicular to the support-to-tip line and to the support pin axis).
//! 5. Impacts and drops: each takes its peak force `F = (pi / 2) m v (1 + e) / t` (half-sine
//!    pulse of contact time `t` carrying the momentum change), on a patch of its contact radius
//!    at the same exposed point, across the part; a drop takes `v = sqrt(2 g h)`.
//! 6. Fasteners: each preload is reacted inside the clamped stack, never by the part's pins:
//!    under the head the bolt-head footprint pushes into the part and the clamped face at the
//!    part's far end is held; a part that holds the thread (or an insert) has its thread
//!    pulled toward the head and the clamped face toward the head held; a middle member is
//!    pressed between its two faces.
//!
//! No load or hold is ever moved onto the one surface node nearest it: a target that finds no
//! surface fails its case as ill posed (see [`super::stress::Target`]).
//! 7. Extra cases given in full are run as given (a CAD study's own load cases).
//!
//! A part with no pin and no bore is held on its bed face (the lowest solid layer in the build
//! frame), which the report says is a guess.

use serde::{Deserialize, Serialize};

use super::grid::unit;
use super::stress::{Case, Fixture, Inferred, Load, Target};
use super::voxelize::{Bore, Voxels};
use super::{Mesh, Region};

/// A pin through the part (a joint axis, a shaft), mesh frame mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    #[serde(default)]
    pub name: String,
    /// A point on the axis, at the middle of the pin's length in the part.
    pub center: [f64; 3],
    pub axis: [f64; 3],
    /// Bore radius, mm; none: the nearest bore found, else 1.5.
    #[serde(default)]
    pub radius: Option<f64>,
    /// Engaged length, mm; none: the nearest bore's, else 6.
    #[serde(default)]
    pub length: Option<f64>,
    /// "support" (the part hangs on it), "load" (it pushes on the part), or "auto".
    #[serde(default = "auto_role")]
    pub role: String,
    /// Force on this pin, N; none: the actuator peak.
    #[serde(default)]
    pub force: Option<f64>,
}

fn auto_role() -> String {
    "auto".into()
}

/// A tendon or cable end on the part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    #[serde(default)]
    pub name: String,
    pub point: [f64; 3],
    /// The pull's direction on the part.
    pub direction: [f64; 3],
    #[serde(default)]
    pub force: Option<f64>,
    /// Anchors with the same group load the part together, in one case (the sites one tendon
    /// passes on this part); none: a case of its own.
    #[serde(default)]
    pub group: Option<String>,
    /// The cord wraps a drum here: the load is its arc of contact, not a patch at `point`.
    #[serde(default)]
    pub wrap: Option<Wrap>,
    /// Unit directions of the cord's segments leaving the site (toward the previous and next
    /// sites). Two: the cord bends over the part there and loads its arc of contact on the
    /// surface (rule 3); one: the cord ends there and its knot bears on the face; none: a
    /// 1.5 mm patch at `point`.
    #[serde(default)]
    pub legs: Vec<[f64; 3]>,
}

/// A cord wrapped on a cylinder, mesh frame mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wrap {
    /// A point on the axis, in the cord's plane.
    pub center: [f64; 3],
    pub axis: [f64; 3],
    /// Radius the cord lies on, mm.
    pub radius: f64,
    /// Angle the cord turns through on the drum, degrees (180: both legs the same way).
    pub angle_deg: f64,
    /// The cylinder is a bought pin (or a bearing on one): the cord's pull goes through the pin
    /// into the part's bores.
    #[serde(default)]
    pub pin: Option<WrapPin>,
}

/// The bought pin a cord bears on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WrapPin {
    /// The pin's middle, on its axis.
    pub center: [f64; 3],
    pub length: f64,
    /// Pin radius, mm; none: the bore found on that axis, else the cord's radius.
    #[serde(default)]
    pub radius: Option<f64>,
    /// The part does not ring the pin (it passes by the part): the cord loads the part that
    /// holds the pin, not this one, and the site is noted as skipped.
    #[serde(default)]
    pub passes_by: bool,
}

/// A screw through the part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fastener {
    #[serde(default)]
    pub name: String,
    /// The head end of the hole, on the axis.
    pub base: [f64; 3],
    /// Into the part from the head.
    pub axis: [f64; 3],
    /// Clamped length, mm.
    pub length: f64,
    /// Hole radius, mm.
    #[serde(default = "hole_radius")]
    pub radius: f64,
    /// Preload, N; none: `AutoParams::fastener_preload`.
    #[serde(default)]
    pub preload: Option<f64>,
    /// A threaded insert in the part (the screw comes from another part): the part holds the
    /// thread whatever its geometry.
    #[serde(default)]
    pub insert: bool,
    /// A set screw (no head): it pushes out of the part onto another, so its thread is pulled
    /// back toward its entry and the part is held where the screw bears out.
    #[serde(default)]
    pub set_screw: bool,
}

fn hole_radius() -> f64 {
    1.6
}

/// A hit: a ball, a fall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub name: String,
    /// Mass that hits (or falls), kg.
    pub mass_kg: f64,
    /// Speed at contact, m/s; none with a height: a drop from it.
    #[serde(default)]
    pub speed: Option<f64>,
    /// Drop height, m.
    #[serde(default)]
    pub height_m: Option<f64>,
    /// Contact time, ms.
    pub contact_ms: f64,
    /// Coefficient of restitution.
    #[serde(default)]
    pub restitution: f64,
    /// Contact patch radius, mm.
    #[serde(default = "contact_radius")]
    pub contact_radius: f64,
    /// Where it hits (mesh frame); none: the exposed point farthest from the support.
    #[serde(default)]
    pub point: Option<[f64; 3]>,
    /// Direction of the force on the part; none: across the part.
    #[serde(default)]
    pub direction: Option<[f64; 3]>,
}

fn contact_radius() -> f64 {
    4.0
}

impl Hit {
    /// Impact speed, m/s.
    pub fn speed(&self) -> f64 {
        self.speed.unwrap_or_else(|| (2.0 * 9.81 * self.height_m.unwrap_or(0.0)).sqrt())
    }

    /// Peak force of a half-sine pulse that carries the momentum change, N.
    pub fn peak_force(&self) -> f64 {
        std::f64::consts::FRAC_PI_2 * self.mass_kg * self.speed() * (1.0 + self.restitution) / (self.contact_ms.max(1e-3) * 1e-3)
    }
}

/// Magnitudes the rules use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoParams {
    /// Peak actuator (tendon) force, N.
    pub actuator_force: f64,
    /// Press force at the farthest point, N (0: no press case).
    pub press_force: f64,
    pub hits: Vec<Hit>,
    pub fastener_preload: f64,
    /// Find bores in the voxels when no pin is given.
    pub detect_bores: bool,
    /// Pins found or given beyond this many take no load cases (the nearest to the support do).
    pub max_pins: usize,
    /// Depth of the far end held when every pin loads the part (rule 1b), mm.
    pub end_depth: f64,
    /// Where presses and hits land when they name no point: "farthest" (the surface point
    /// farthest from the support: an exposed part) or "between_pins" (the middle of the part's
    /// face that takes the load, half way between its support and its farthest load pin: a core
    /// under a shell or pad that hands the contact on along its length).
    pub contact_at: String,
    /// Moments about given pins (a joint driven at stall): the pin takes the torque, the part
    /// held at its support (or, when that pin is the support, at its farthest other pin).
    pub torques: Vec<PinTorque>,
    /// Hold the part's other pins (and, with fewer than two pins, its screw holes) as well as
    /// its support in every case but the screw preloads, and its tendon ends in the pin, press
    /// and hit cases (rule 1d): a tendon's pull comes back through every joint it crosses, the
    /// next link is held by its own tendons, and one pin alone would let the part turn about it.
    #[serde(default = "yes")]
    pub secondary_holds: bool,
    /// Width of a cord's contact on a drum, mm (a flattened braid).
    pub cord_width: f64,
}

fn yes() -> bool {
    true
}

/// A torque on a pin, N mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinTorque {
    /// The pin's name (as in `AutoInput::pins`).
    pub pin: String,
    pub moment: f64,
    #[serde(default)]
    pub name: String,
}

impl Default for AutoParams {
    fn default() -> Self {
        Self { actuator_force: 60.0, press_force: 20.0, hits: Vec::new(), fastener_preload: 300.0, detect_bores: true, max_pins: 4, end_depth: 5.0, contact_at: "farthest".into(), torques: Vec::new(), secondary_holds: true, cord_width: 2.0 }
    }
}

/// The assembly data of one part, mesh frame mm.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoInput {
    pub pins: Vec<Pin>,
    pub anchors: Vec<Anchor>,
    pub fasteners: Vec<Fastener>,
    pub params: AutoParams,
    /// Cases given in full, run as they are (their fixtures, or the inferred support).
    pub extra_cases: Vec<Case>,
    /// Parts this one rests on (a shell on its core, a pad on its shell): the touching surface
    /// is held in every case, and hits and presses push the part onto them (rule 1c).
    pub contacts: Vec<Contact>,
    /// Where tendons end on the part (their insertion): the actuator holds its position, so
    /// each end holds the part in the pin, press and hit cases (rule 1d).
    pub tendon_ends: Vec<TendonEnd>,
}

/// A tendon's insertion on the part, mesh frame mm.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TendonEnd {
    pub name: String,
    pub point: [f64; 3],
}

/// Another part this one rests on: points over its surface in this part's mesh frame, mm.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contact {
    pub name: String,
    pub points: Vec<[f64; 3]>,
    /// How close this part's surface must be to count as touching, mm (default 0.6).
    pub reach: Option<f64>,
}

/// The inferred cases and what they are made of.
pub struct Inference {
    pub cases: Vec<Case>,
    pub inferred: Vec<Inferred>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn d2(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = sub(a, b);
    dot(d, d)
}
fn fmt3(p: [f64; 3]) -> String {
    format!("({:.1}, {:.1}, {:.1})", p[0], p[1], p[2])
}

/// A unit vector across `axis` (any, when `prefer` is along it).
fn across(axis: [f64; 3], prefer: [f64; 3]) -> [f64; 3] {
    let a = unit(axis);
    let p = sub(prefer, scale(a, dot(prefer, a)));
    if dot(p, p) > 1e-12 {
        return unit(p);
    }
    let pick = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    unit(sub(pick, scale(a, dot(pick, a))))
}

/// A resolved pin: the bore it sits in.
struct Seat {
    name: String,
    bore: Bore,
    role: String,
    force: Option<f64>,
    from: String,
    /// False for a given pin with no bore found and no solid within its radius plus 1.5 voxels
    /// of its axis: the axis only passes by the part (a joint of a neighbour).
    seated: bool,
}

/// Infers the cases for one part.
pub fn infer(mesh: &Mesh, vox: &Voxels, bores: &[Bore], input: &AutoInput) -> Result<Inference, String> {
    let p = &input.params;
    let g = &vox.grid;
    let h = g.h;
    let mut inferred = Vec::new();
    let mut note = |case: &str, kind: &str, what: String, rule: &str| inferred.push(Inferred { case: case.into(), kind: kind.into(), what, rule: rule.into() });

    // Pins as seats in bores.
    let mut seats: Vec<Seat> = Vec::new();
    for pin in &input.pins {
        let a = unit(pin.axis);
        // The nearest found bore along the same axis whose axis passes within 2 mm.
        let near = bores
            .iter()
            .filter(|b| dot(b.axis, a).abs() > 0.95)
            .map(|b| {
                let d = sub(pin.center, b.base);
                let off = sub(d, scale(b.axis, dot(d, b.axis)));
                (b, dot(off, off).sqrt())
            })
            .filter(|(_, d)| *d < 2.0)
            .min_by(|x, y| x.1.total_cmp(&y.1));
        let radius = pin.radius.or(near.map(|n| n.0.radius)).unwrap_or(1.5);
        let length = pin.length.or(near.map(|n| n.0.length)).unwrap_or(6.0);
        let base = sub(pin.center, scale(a, length / 2.0));
        seats.push(Seat {
            name: if pin.name.is_empty() { format!("pin {}", seats.len() + 1) } else { pin.name.clone() },
            bore: Bore { base, axis: a, radius, length },
            role: pin.role.clone(),
            force: pin.force,
            from: if near.is_some() { "assembly pin, snapped to the bore found in the part".into() } else { "assembly pin (no bore found there: radius and length assumed)".into() },
            seated: near.is_some() || {
                // No bore found (a coarse voxel misses a small hole, a drilled hole is printed
                // solid): seated when solid lies within reach of the axis along the seat.
                let reach = radius + 1.5 * h;
                g.elements_touching(&Region::Cylinder { base, axis: a, radius: reach, length }).iter().any(|&e| vox.solid[e])
            },
        });
    }
    if input.pins.is_empty() && p.detect_bores {
        for (i, b) in bores.iter().enumerate() {
            seats.push(Seat { name: format!("bore {}", i + 1), bore: *b, role: "auto".into(), force: None, from: "bore found in the voxels".into(), seated: true });
        }
    }
    // The support: a support pin; with only load pins, the far end of the part (rule 1b);
    // else the longest bore.
    let only_loads = !seats.is_empty() && seats.iter().all(|s| s.role == "load");
    let support_ix = seats.iter().position(|s| s.role == "support").or(if seats.is_empty() || only_loads { None } else { Some(0) });
    let (support, support_point, support_axis): (Fixture, [f64; 3], [f64; 3]) = match support_ix {
        Some(i) => {
            let s = &seats[i];
            note("all", "fixture", format!("{} held on its wall: axis {} through {}, radius {:.2} mm, length {:.1} mm", s.name, fmt3(s.bore.axis), fmt3(s.bore.center()), s.bore.radius, s.bore.length), &format!("rule 1 ({})", s.from));
            (Fixture { name: s.name.clone(), target: Target::bore(&s.bore), fix: [true; 3], optional: false }, s.bore.center(), s.bore.axis)
        }
        None if only_loads => {
            // The end of the part farthest from its load pins, held over `end_depth`.
            let c: [f64; 3] = {
                let n = seats.len() as f64;
                std::array::from_fn(|a| seats.iter().map(|s| s.bore.center()[a]).sum::<f64>() / n)
            };
            let surf = super::voxelize::surface_nodes(g, &vox.solid);
            let far = (0..g.nodes()).filter(|&v| surf[v]).map(|v| g.node_position(v)).max_by(|a, b| {
                let (da, db) = (sub(*a, c), sub(*b, c));
                dot(da, da).total_cmp(&dot(db, db))
            }).ok_or("the part has no surface")?;
            let n = unit(sub(far, c));
            // An end is a face across the part: a direction within 25 deg of a grid axis (the
            // print frame's) is snapped to it, so the plane takes the whole end, not the one rim
            // corner the farthest point sits on.
            let n = match (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())) {
                Some(k) if n[k].abs() > 25f64.to_radians().cos() => {
                    let mut e = [0.0; 3];
                    e[k] = n[k].signum();
                    e
                }
                _ => n,
            };
            // Back the plane off to the farthest projection.
            let top = (0..g.nodes()).filter(|&v| surf[v]).map(|v| dot(sub(g.node_position(v), c), n)).fold(f64::NEG_INFINITY, f64::max);
            let point = [c[0] + n[0] * top, c[1] + n[1] * top, c[2] + n[2] * top];
            let depth = p.end_depth.max(1.5 * h);
            note("all", "fixture", format!("far end held: surface within {depth:.1} mm of the plane through {} facing {}", fmt3(point), fmt3(n)), "rule 1b: the part's pins all load it, so it is held at its other end (where it mounts)");
            (Fixture { name: "far end".into(), target: Target::Slab { point, normal: n, depth }, fix: [true; 3], optional: false }, point, across(n, [0.0, 0.0, 1.0]))
        }
        None if input.contacts.iter().any(|c| !c.points.is_empty()) => {
            // Rule 1c alone: the part rests on others and has no pin of its own (a pad).
            let pts: Vec<[f64; 3]> = input.contacts.iter().flat_map(|c| c.points.iter().copied()).collect();
            let reach = input.contacts.iter().filter_map(|c| c.reach).fold(0.6, f64::max);
            let names: Vec<&str> = input.contacts.iter().map(|c| c.name.as_str()).collect();
            note("all", "fixture", format!("surface within {reach:.1} mm of {} held ({} points sampled on it)", names.join(", "), pts.len()), "rule 1c (no pin: the part is held where it rests on its link's stiffer parts)");
            let n = pts.len().max(1) as f64;
            let c: [f64; 3] = std::array::from_fn(|a| pts.iter().map(|p| p[a]).sum::<f64>() / n);
            (Fixture { name: "rests on".into(), target: Target::Near { points: pts, reach }, fix: [true; 3], optional: false }, c, [0.0, 0.0, 1.0])
        }
        None => {
            // The bed face: the lowest solid layer.
            let kmin = (0..g.elements()).filter(|&e| vox.solid[e]).map(|e| g.element_ijk(e)[2]).min().ok_or("the part has no solid voxels")?;
            let z = g.origin[2] + kmin as f64 * h;
            let region = Region::Box { min: [g.origin[0] - 1.0, g.origin[1] - 1.0, z - 0.25 * h], max: [g.origin[0] + g.n[0] as f64 * h + 1.0, g.origin[1] + g.n[1] as f64 * h + 1.0, z + 0.25 * h] };
            let c = solid_centroid(vox);
            note("all", "fixture", format!("bed face held (z = {z:.2} mm)"), "rule 1 fallback: no pin and no bore, the part is held on the face it is printed on (a guess)");
            (Fixture { name: "bed face".into(), target: Target::Region { region }, fix: [true; 3], optional: false }, [c[0], c[1], z], [0.0, 0.0, 1.0])
        }
    };
    // The exposed point: the surface farthest from the support.
    let surface = super::voxelize::surface_nodes(g, &vox.solid);
    let tip = (0..g.nodes()).filter(|&v| surface[v]).map(|v| g.node_position(v)).max_by(|a, b| {
        let da = sub(*a, support_point);
        let db = sub(*b, support_point);
        dot(da, da).total_cmp(&dot(db, db))
    });
    let tip = tip.ok_or("the part has no surface")?;
    let along = unit(sub(tip, support_point));
    let across_dir = {
        let c = cross(support_axis, along);
        if dot(c, c) > 1e-9 { unit(c) } else { across(along, [0.0, 0.0, 1.0]) }
    };
    let mut cases = Vec::new();
    let mut held = vec![support.clone()];
    // Rule 1c: the parts this one rests on hold the surface that touches them.
    let rest: Vec<[f64; 3]> = input.contacts.iter().flat_map(|c| c.points.iter().copied()).collect();
    let rests_only = support.name == "rests on";
    for c in input.contacts.iter().filter(|c| !c.points.is_empty() && !rests_only) {
        let reach = c.reach.unwrap_or(0.6);
        note("all", "fixture", format!("surface within {reach:.1} mm of {} held ({} points sampled on it)", if c.name.is_empty() { "the part beneath" } else { &c.name }, c.points.len()), "rule 1c (the part rests on another part of its link)");
        held.push(Fixture { name: if c.name.is_empty() { "rests on".into() } else { format!("rests on {}", c.name) }, target: Target::Near { points: c.points.clone(), reach }, fix: [true; 3], optional: false });
    }
    // Rule 1d: secondary holds for the cases a tendon or a joint torque loads: the other pins
    // (the joints a tendon crosses hand its pull back to the next link), and with fewer than
    // two pins the screw holes (where the part is fastened to its neighbours).
    let mut secondary: Vec<(Option<usize>, Fixture)> = Vec::new();
    if p.secondary_holds {
        let mut pins: Vec<usize> = (0..seats.len()).filter(|&i| Some(i) != support_ix && seats[i].seated).collect();
        if input.pins.is_empty() {
            pins.sort_by(|&a, &b| d2(seats[a].bore.center(), support_point).total_cmp(&d2(seats[b].bore.center(), support_point)));
            pins.truncate(p.max_pins);
        }
        for i in pins {
            let s = &seats[i];
            note("all but preloads", "fixture", format!("{} also held on its wall (centre {}, radius {:.2} mm)", s.name, fmt3(s.bore.center()), s.bore.radius), "rule 1d (secondary hold: another pin of the part)");
            secondary.push((Some(i), Fixture { name: format!("{} (secondary)", s.name), target: Target::bore(&s.bore), fix: [true; 3], optional: true }));
        }
        if seats.iter().filter(|s| s.seated).count() < 2 {
            for (i, fz) in input.fasteners.iter().enumerate() {
                let a = unit(fz.axis);
                let name = if fz.name.is_empty() { format!("fastener {}", i + 1) } else { fz.name.clone() };
                note("all but preloads", "fixture", format!("{name} hole wall held (from {} along {}, {:.1} mm, radius {:.2} mm)", fmt3(fz.base), fmt3(a), fz.length, fz.radius), "rule 1d (secondary hold: a screw that fastens the part, with fewer than two pins)");
                let region = Region::Tube { base: fz.base, axis: a, inner: (fz.radius - 0.5 * h).max(0.0), outer: fz.radius + h, length: fz.length };
                secondary.push((None, Fixture { name: format!("{name} hole (secondary)"), target: Target::Region { region }, fix: [true; 3], optional: true }));
            }
        }
    }
    // Tendon ends: held in the pin, press and hit cases (not in the tendon cases, which pull
    // on them).
    let mut ends: Vec<Fixture> = Vec::new();
    if p.secondary_holds {
        for t in &input.tendon_ends {
            note("pins, presses and hits", "fixture", format!("{} end held at {} (1.5 mm)", t.name, fmt3(t.point)), "rule 1d (secondary hold: a tendon ends on the part and its actuator holds position)");
            ends.push(Fixture { name: format!("{} end (secondary)", t.name), target: Target::Near { points: vec![t.point], reach: 1.5 }, fix: [true; 3], optional: true });
        }
    }
    let held_with = |skip: Option<usize>| -> Vec<Fixture> {
        let mut f = held.clone();
        f.extend(secondary.iter().filter(|(i, _)| skip.is_none() || *i != skip).map(|(_, x)| x.clone()));
        f
    };
    let held_all = |skip: Option<usize>| -> Vec<Fixture> {
        let mut f = held_with(skip);
        f.extend(ends.iter().cloned());
        f
    };
    // With a part beneath, a hit or press pushes this one onto it.
    let onto = |at: [f64; 3]| -> Option<[f64; 3]> {
        let q = rest.iter().copied().min_by(|a, b| dot(sub(*a, at), sub(*a, at)).total_cmp(&dot(sub(*b, at), sub(*b, at))))?;
        let d = sub(q, at);
        (dot(d, d) > 0.09).then(|| unit(d))
    };
    // Where contacts land.
    let far_pin = seats.iter().enumerate().filter(|(i, _)| Some(*i) != support_ix).map(|(_, s)| s.bore.center()).max_by(|a, b| {
        let (da, db) = (sub(*a, support_point), sub(*b, support_point));
        dot(da, da).total_cmp(&dot(db, db))
    });
    let contact = match (p.contact_at.as_str(), far_pin) {
        ("between_pins", Some(fp)) => {
            let mid: [f64; 3] = std::array::from_fn(|a| 0.5 * (support_point[a] + fp[a]));
            let line = unit(sub(fp, support_point));
            (0..g.nodes())
                .filter(|&v| surface[v])
                .map(|v| g.node_position(v))
                .filter(|q| dot(sub(*q, mid), line).abs() < 4.0)
                .max_by(|a, b| dot(sub(*a, mid), scale(across_dir, -1.0)).total_cmp(&dot(sub(*b, mid), scale(across_dir, -1.0))))
                .unwrap_or(tip)
        }
        _ => tip,
    };
    // A case that would still hang on one pin: the tendon cases also hold the object the part
    // closes on (a patch at the contact point: the rigid object of the impact transient), the
    // others the part's tendon sites (the tendons under tension hold it there).
    let lone = |f: &[Fixture]| p.secondary_holds && f.len() == 1 && matches!(f[0].target, Target::Bore { .. });
    let mut sites: Vec<[f64; 3]> = Vec::new();
    for a in &input.anchors {
        if sites.iter().all(|q| d2(*q, a.point) > 1.0) {
            sites.push(a.point);
        }
    }
    let site_hold = Fixture { name: "tendon sites (secondary)".into(), target: Target::Near { points: sites.clone(), reach: 1.5 }, fix: [true; 3], optional: true };
    let object_hold = Fixture { name: "object at the contact point (secondary)".into(), target: Target::Patch { center: contact, radius: 3.0 }, fix: [true; 3], optional: true };
    let contact_rule = if contact == tip { "farthest surface point from the support, across the part" } else { "middle of the loaded face between the support and the far pin, across the part (a core under a shell)" };

    // Rule 2: the other pins.
    let mut others: Vec<&Seat> = seats.iter().enumerate().filter(|(i, _)| Some(*i) != support_ix).map(|(_, s)| s).collect();
    others.sort_by(|a, b| {
        let da = sub(a.bore.center(), support_point);
        let db = sub(b.bore.center(), support_point);
        dot(da, da).total_cmp(&dot(db, db))
    });
    for s in others.iter().filter(|s| !s.seated) {
        note(&s.name, "skipped", format!("{} takes no load: no bore in the part along its axis (it passes by the part)", s.name), "rule 2 (an unseated pin)");
    }
    others.retain(|s| s.seated);
    others.truncate(p.max_pins);
    for s in others {
        let si = seats.iter().position(|x| std::ptr::eq(x, s));
        let f = s.force.unwrap_or(p.actuator_force);
        let d_along = across(s.bore.axis, sub(s.bore.center(), support_point));
        let d_across = unit(cross(s.bore.axis, d_along));
        for (tag, d) in [("along", d_along), ("across", d_across)] {
            let name = format!("{} bearing {tag}", s.name);
            note(&name, "load", format!("{f:.0} N bearing on {} (centre {}, radius {:.2} mm) toward {}", s.name, fmt3(s.bore.center()), s.bore.radius, fmt3(d)), &format!("rule 2 ({}); force: {}", s.from, if s.force.is_some() { "given" } else { "actuator peak" }));
            let mut fixtures = held_all(si);
            if lone(&fixtures) && !sites.is_empty() {
                note(&name, "fixture", format!("{} tendon sites held (1.5 mm)", sites.len()), "rule 1d (one pin left: the tendons crossing the part hold it)");
                fixtures.push(site_hold.clone());
            }
            cases.push(Case { name, note: format!("pin load, {tag} the part"), fixtures, loads: vec![Load::Bearing { target: Target::bore(&s.bore), force: scale(d, f) }], acceleration: None });
        }
    }
    // Rule 3: anchors, grouped (one tendon's sites on the part pull together).
    let mut groups: Vec<(String, Vec<Load>, Vec<String>)> = Vec::new();
    for (i, a) in input.anchors.iter().enumerate() {
        let f = a.force.unwrap_or(p.actuator_force);
        let name = if a.name.is_empty() { format!("anchor {}", i + 1) } else { a.name.clone() };
        let d = unit(a.direction);
        let case = a.group.clone().unwrap_or_else(|| name.clone());
        if a.wrap.as_ref().and_then(|w| w.pin.as_ref()).is_some_and(|q| q.passes_by) {
            note(&case, "skipped", format!("{name}: {f:.0} N takes no load here: the part does not ring the bought pin (it passes by the part)"), "rule 3 (a pin held by another part)");
            continue;
        }
        let (load, what) = anchor_load(a, f, d, &name, bores, p, vox);
        match groups.iter_mut().find(|g| g.0 == case) {
            Some(g) => {
                g.1.push(load);
                g.2.push(what);
            }
            None => groups.push((case, vec![load], vec![what])),
        }
    }
    for (name, loads, whats) in groups {
        for w in &whats {
            note(&name, "load", w.clone(), "rule 3 (assembly anchor or tendon site)");
        }
        let mut fixtures = held_with(None);
        if lone(&fixtures) {
            note(&name, "fixture", format!("3 mm patch at {} held", fmt3(contact)), "rule 1d (one pin only: the part closes on an object there, the impact transient's rigid object)");
            fixtures.push(object_hold.clone());
        }
        cases.push(Case { name, note: "tendon or cable at peak force".into(), fixtures, loads, acceleration: None });
    }
    // Rule 4: press.
    if p.press_force > 0.0 {
        let across_dir = onto(contact).unwrap_or(across_dir);
        let name = format!("press {:.0} N", p.press_force);
        note(&name, "load", format!("{:.0} N on a 2 mm patch at {} toward {}", p.press_force, fmt3(contact), fmt3(across_dir)), &format!("rule 4 ({contact_rule})"));
        let mut fixtures = held_all(None);
        if lone(&fixtures) && !sites.is_empty() {
            note(&name, "fixture", format!("{} tendon sites held (1.5 mm)", sites.len()), "rule 1d (one pin only: the tendons crossing the part hold it)");
            fixtures.push(site_hold.clone());
        }
        cases.push(Case { name, note: "press".into(), fixtures, loads: vec![Load::Force { target: Target::Patch { center: contact, radius: 2.0 }, force: scale(across_dir, p.press_force) }], acceleration: None });
    }
    // Rule 5: hits.
    for hit in &p.hits {
        let f = hit.peak_force();
        let at = hit.point.unwrap_or(contact);
        let d = hit.direction.map(unit).or_else(|| onto(at)).unwrap_or(across_dir);
        note(&hit.name, "load", format!("{f:.0} N peak on a {:.1} mm patch at {} toward {} ({:.3} kg at {:.2} m/s, {:.1} ms contact, e = {:.2})", hit.contact_radius, fmt3(at), fmt3(d), hit.mass_kg, hit.speed(), hit.contact_ms, hit.restitution), &format!("rule 5 (half-sine impulse, quasi-static peak; {contact_rule})"));
        let mut fixtures = held_all(None);
        if lone(&fixtures) && !sites.is_empty() {
            note(&hit.name, "fixture", format!("{} tendon sites held (1.5 mm)", sites.len()), "rule 1d (one pin only: the tendons crossing the part hold it)");
            fixtures.push(site_hold.clone());
        }
        cases.push(Case {
            name: hit.name.clone(),
            note: format!("impact, quasi-static peak force {f:.0} N"),
            fixtures,
            loads: vec![Load::Force { target: Target::Patch { center: at, radius: hit.contact_radius.max(h) }, force: scale(d, f) }],
            acceleration: None,
        });
    }
    // Rule 6: fasteners, each reacted inside its clamped stack.
    for (i, fz) in input.fasteners.iter().enumerate() {
        let name = if fz.name.is_empty() { format!("fastener {} preload", i + 1) } else { format!("{} preload", fz.name) };
        match preload_case(vox, bores, fz, p.fastener_preload, &name) {
            Ok((case, what)) => {
                note(&name, "load", what, "rule 6 (assembly fastener, reacted on the clamped face)");
                cases.push(case);
            }
            Err(why) => note(&name, "skipped", why, "rule 6"),
        }
    }
    // Rule 2b: torques on pins.
    for tq in &p.torques {
        let Some(ti) = seats.iter().position(|s| s.name == tq.pin) else {
            note(&tq.pin, "skipped", format!("torque {:.0} N mm: no pin named {}", tq.moment, tq.pin), "rule 2b");
            continue;
        };
        let s = &seats[ti];
        let fixtures = if Some(ti) == support_ix {
            let other = seats.iter().enumerate().filter(|(i, _)| *i != ti).max_by(|a, b| {
                let (da, db) = (sub(a.1.bore.center(), s.bore.center()), sub(b.1.bore.center(), s.bore.center()));
                dot(da, da).total_cmp(&dot(db, db))
            });
            match other {
                Some((_, o)) => vec![Fixture { name: o.name.clone(), target: Target::bore(&o.bore), fix: [true; 3], optional: false }],
                None => {
                    note(&tq.pin, "skipped", format!("torque on {}: it is the only pin and the support", s.name), "rule 2b");
                    continue;
                }
            }
        } else {
            held_with(Some(ti))
        };
        let name = if tq.name.is_empty() { format!("{} torque", s.name) } else { tq.name.clone() };
        note(&name, "load", format!("{:.0} N mm about {} (axis {}), held at {}", tq.moment, s.name, fmt3(s.bore.axis), fixtures[0].name), "rule 2b (joint torque at stall)");
        cases.push(Case { name, note: "joint torque".into(), fixtures, loads: vec![Load::Torque { target: Target::bore(&s.bore), center: s.bore.center(), axis: s.bore.axis, moment: tq.moment }], acceleration: None });
    }
    // Rule 7: given cases.
    for c in &input.extra_cases {
        let mut c = c.clone();
        if c.fixtures.is_empty() {
            c.fixtures = held.clone();
        }
        note(&c.name, "case", format!("{} loads, {} fixtures", c.loads.len(), c.fixtures.len()), "rule 7 (given in full)");
        cases.push(c);
    }
    let _ = mesh;
    Ok(Inference { cases, inferred })
}

/// The load of one anchor: a patch at its point, the arc of contact of a cord on a drum, or a
/// pin bearing on the part's bores.
fn anchor_load(a: &Anchor, f: f64, d: [f64; 3], name: &str, bores: &[Bore], p: &AutoParams, vox: &Voxels) -> (Load, String) {
    let h = vox.grid.h;
    let force = scale(d, f);
    let Some(w) = &a.wrap else {
        if let Some(l) = site_contact(vox, a.point, &a.legs, force, p.cord_width) {
            return (l.0, format!("{name}: {f:.0} N toward {} {}", fmt3(d), l.1));
        }
        return (Load::Force { target: Target::Patch { center: a.point, radius: 1.5 }, force }, format!("{name}: {f:.0} N at {} toward {}", fmt3(a.point), fmt3(d)));
    };
    let ax = unit(w.axis);
    if let Some(pin) = &w.pin {
        // The pull goes through the bought pin into the bores along its length.
        let near = bores
            .iter()
            .filter(|b| dot(b.axis, ax).abs() > 0.95)
            .map(|b| {
                let q = sub(pin.center, b.base);
                let off = sub(q, scale(b.axis, dot(q, b.axis)));
                (b.radius, dot(off, off).sqrt())
            })
            .filter(|x| x.1 < 1.0)
            .min_by(|x, y| x.1.total_cmp(&y.1));
        let radius = near.map(|x| x.0).or(pin.radius).unwrap_or(w.radius);
        let length = pin.length.max(2.0 * h);
        let base = sub(pin.center, scale(ax, length / 2.0));
        let what = format!("{name}: {f:.0} N toward {} through the bought pin at {} (axis {}, radius {radius:.2} mm, {length:.1} mm), cosine bearing on its bores", fmt3(d), fmt3(pin.center), fmt3(ax));
        return (Load::Bearing { target: Target::Bore { base, axis: ax, radius, length }, force }, what);
    }
    // A drum of the part: the cord lies on the side away from its resultant.
    let across_f = sub(d, scale(ax, dot(d, ax)));
    if dot(across_f, across_f) < 1e-6 {
        return (Load::Force { target: Target::Patch { center: a.point, radius: 1.5 }, force }, format!("{name}: {f:.0} N at {} toward {} (along the drum axis: a patch)", fmt3(a.point), fmt3(d)));
    }
    let toward = scale(unit(across_f), -1.0);
    let min_half = (1.0f64.max(h) / w.radius.max(h)).to_degrees();
    let half = (0.5 * w.angle_deg).clamp(min_half, 90.0);
    let width = p.cord_width.max(h);
    let what = format!("{name}: {f:.0} N toward {} as a pressure over the arc of contact on the drum (axis {} through {}, radius {:.2} mm, {:.0} deg of wrap, {width:.1} mm wide)", fmt3(d), fmt3(ax), fmt3(w.center), w.radius, 2.0 * half);
    (Load::Wrap { target: Target::Arc { center: w.center, axis: ax, radius: w.radius, width, toward, half_angle: half }, force }, what)
}

/// The contact of a cord at a plain site (no drum or pin in the assembly), on the part's real
/// surface, for the resultant `force` on the part and a cord `width` wide.
///
/// Two legs `u1`, `u2` (the cord bends over the part there): the bend is a virtual drum, the
/// circle tangent to both legs that touches the surface. Its centre lies on the legs' bisector
/// at R / sin(a / 2) from the corner where the legs meet (a the angle between the legs) and
/// its rim at R (1 / sin(a / 2) - 1) from it; that gap is measured by marching from the corner
/// along the resultant to the first solid voxel (within 10 mm; past that the arc finds no
/// surface and the case fails), so a rounded lip gives its own radius and a sharp edge
/// the smallest one (the cord's own radius, half its width, at least a voxel; at most 10 mm).
/// The load is a [`Load::Wrap`] pressure over that arc of contact, the cord turning through
/// 180 deg - a. One leg (the cord ends there): its knot bears on the face, a patch of radius
/// `width` (a knot or crimp twice the cord across). The returned text says what was placed.
/// None without legs, or for two legs that do not bend (no resultant across them).
pub fn site_contact(vox: &Voxels, point: [f64; 3], legs: &[[f64; 3]], force: [f64; 3], width: f64) -> Option<(Load, String)> {
    let h = vox.grid.h;
    let d = unit(force);
    match legs {
        [u] => {
            let r = width.max(h);
            if dot(unit(*u), d) < 0.5 {
                return None;
            }
            Some((Load::Force { target: Target::Patch { center: point, radius: r }, force }, format!("at {}: the cord ends there, its knot bears on a {r:.1} mm patch of the face", fmt3(point))))
        }
        [u1, u2] => {
            let (u1, u2) = (unit(*u1), unit(*u2));
            let alpha = dot(u1, u2).clamp(-1.0, 1.0).acos();
            let axis = cross(u1, u2);
            if dot(axis, axis) < 1e-8 || alpha < 1e-3 {
                return None;
            }
            let axis = unit(axis);
            // The gap from the corner to the surface along the bisector (0 when the corner is
            // in the material: the site sits on an edge).
            let step = 0.25 * h;
            let reach = 10.0;
            let mut gap = None;
            let mut t = 0.0;
            while t <= reach {
                if solid_at(vox, std::array::from_fn(|k| point[k] + d[k] * t)) {
                    gap = Some(t);
                    break;
                }
                t += step;
            }
            // No material within reach: the arc is placed at the corner and finds no surface,
            // so the case fails as ill posed (it is not moved onto a node).
            let gap = gap.unwrap_or(0.0);
            let sh = (0.5 * alpha).sin();
            let r_min = (0.5 * width).max(h);
            let r = if sh > 1.0 - 1e-6 { 10.0 } else { (gap / (1.0 / sh - 1.0)).clamp(r_min, 10.0) };
            let center: [f64; 3] = std::array::from_fn(|k| point[k] + d[k] * (gap + r));
            let turn = std::f64::consts::PI - alpha;
            let min_half = (1.0f64.max(h) / r).to_degrees();
            let half = (0.5 * turn.to_degrees()).clamp(min_half, 90.0);
            let w = width.max(h);
            Some((
                Load::Wrap { target: Target::Arc { center, axis, radius: r, width: w, toward: scale(d, -1.0), half_angle: half }, force },
                format!("at {} as a pressure over the arc of contact on the surface (the cord turns {:.0} deg, radius {r:.2} mm from the surface, {w:.1} mm wide)", fmt3(point), turn.to_degrees()),
            ))
        }
        _ => None,
    }
}

/// Whether the voxel holding `p` is solid.
fn solid_at(vox: &Voxels, p: [f64; 3]) -> bool {
    let g = &vox.grid;
    let mut ijk = [0usize; 3];
    for a in 0..3 {
        let x = ((p[a] - g.origin[a]) / g.h).floor();
        if x < 0.0 || x >= g.n[a] as f64 {
            return false;
        }
        ijk[a] = x as usize;
    }
    vox.solid[g.element(ijk[0], ijk[1], ijk[2])]
}

/// The preload case of one fastener (rule 6). Along the screw from its head end, the part's
/// material round the hole tells which member it is:
/// - it starts at the head: the bolt-head footprint pushes into it; the clamped face at its far
///   end is held, or the thread near the tip when the screw ends in it;
/// - it starts past the head and the screw ends in it (or it holds an insert): the thread is
///   pulled toward the head and the clamped face toward the head is held;
/// - it starts past the head and the screw goes through: a middle member, pressed between its
///   two faces.
/// The preload is self-equilibrated in the stack: no pin of the part reacts it.
fn preload_case(vox: &Voxels, bores: &[Bore], fz: &Fastener, default_preload: f64, name: &str) -> Result<(Case, String), String> {
    let g = &vox.grid;
    let h = g.h;
    let f = fz.preload.unwrap_or(default_preload);
    let a = unit(fz.axis);
    let len = fz.length.max(h);
    // The hole's wall: a bore found on the axis (an insert's pocket), else the screw's hole.
    let r = bores
        .iter()
        .filter(|b| dot(b.axis, a).abs() > 0.95)
        .filter_map(|b| {
            let q = sub(fz.base, b.base);
            let off = sub(q, scale(b.axis, dot(q, b.axis)));
            (dot(off, off).sqrt() < 1.0 && b.radius >= fz.radius - 0.5 * h && b.radius <= fz.radius + 3.0).then_some(b.radius)
        })
        .fold(fz.radius, f64::max);
    let (e1, e2) = {
        let t = across(a, [0.0, 0.0, 1.0]);
        (t, unit(cross(a, t)))
    };
    let at = |s: f64| -> [f64; 3] { std::array::from_fn(|k| fz.base[k] + a[k] * s) };
    let rho = r + h.max(0.6);
    // The share of the turn round the hole that is material, at `s` along the screw.
    let ring = |s: f64| (0..16).filter(|&k| {
        let t = k as f64 * std::f64::consts::TAU / 16.0;
        let c = at(s);
        solid_at(vox, std::array::from_fn(|i| c[i] + rho * (t.cos() * e1[i] + t.sin() * e2[i])))
    }).count() as f64 / 16.0;
    let step = 0.5 * h;
    let n = ((len + 2.0) / step).ceil() as usize;
    let rows: Vec<(f64, f64)> = (0..=n).map(|i| -1.0 + i as f64 * step).map(|s| (s, ring(s))).collect();
    // A seat: the material rings the hole on most of its turn. Material on a small share only
    // (a notch round the other part's boss, a pocket round a bought plate) is beside the screw,
    // not under its head nor round its thread.
    let seat: Vec<f64> = rows.iter().filter(|x| x.1 >= 0.5).map(|x| x.0).collect();
    let beside: Vec<&(f64, f64)> = rows.iter().filter(|x| x.1 > 0.0 && x.1 < 0.5).collect();
    let (Some(&s0), Some(&s1)) = (seat.first(), seat.last()) else {
        if let Some(m) = beside.iter().map(|x| x.1).reduce(f64::max) {
            return Err(format!("{name}: material beside the hole on {:.0} % of its turn at most along the screw ({} along {}, {len:.1} mm), no ring round it: the screw passes this part (a notch or a pocket round another part)", 100.0 * m, fmt3(fz.base), fmt3(a)));
        }
        return Err(format!("{name}: no material round the hole along the screw ({} along {}, {len:.1} mm): not this part's", fmt3(fz.base), fmt3(a)));
    };
    // The head bears on the first seat when it is at the head end: within a voxel and a mm, or
    // a quarter of the screw (the screw's centre and length from the CAD place its head end
    // to within a head height).
    let head_here = !fz.insert && s0 <= (1.0 + h).max(0.25 * len);
    let tip_inside = fz.insert || s1 >= len - h;
    let open_before: Vec<f64> = beside.iter().filter(|x| x.0 < s0).map(|x| x.0).collect();
    // A face of the part across the screw at `s`: the surface in a band of three voxels.
    let face = |s: f64, inner: f64, outer: f64| Target::Region { region: Region::Tube { base: at(s - 1.5 * h), axis: a, inner: inner.max(0.0), outer, length: 3.0 * h } };
    let thread = |from: f64, to: f64| {
        let from = from.min(to - 2.0 * h);
        Target::Region { region: Region::Tube { base: at(from), axis: a, inner: (r - 0.5 * h).max(0.0), outer: r + h, length: to - from } }
    };
    let head = r * 1.75 + 0.5 * h;
    let clamp = r + 2.5;
    if fz.set_screw {
        let end = s1.min(len);
        let what = format!("{f:.0} N preload, hole at {} along {} ({len:.1} mm, wall radius {r:.2} mm, ring round the hole from {s0:.1} to {s1:.1} mm along it): set screw, no head: the thread pulled back toward the entry, the face where the screw bears out held", fmt3(fz.base), fmt3(a));
        let case = Case {
            name: name.to_string(),
            note: "screw preload".into(),
            fixtures: vec![Fixture { name: "clamped face".into(), target: face(s1, r + 0.5 * h, clamp), fix: [true; 3], optional: false }],
            loads: vec![Load::Force { target: thread(s0, end), force: scale(a, -f) }],
            acceleration: None,
        };
        return Ok((case, what));
    }
    let (load, dir, hold, how) = match (head_here, tip_inside) {
        (true, false) => (face(s0, r - 0.5 * h, head), a, face(s1, r + 0.5 * h, clamp), "bolt-head footprint pushing in, clamped face at the far end held"),
        (true, true) => {
            let eng = (4.0 * r).min(s1 - s0 - 3.0 * h).max(2.0 * h);
            (face(s0, r - 0.5 * h, head), a, thread(s1 - eng, s1), "bolt-head footprint pushing in, the thread near the tip held (head and thread in this part)")
        }
        (false, true) => {
            let end = s1.min(len);
            (thread((s0 + 2.0 * h).min(end), end), scale(a, -1.0), face(s0, r + 0.5 * h, clamp), "thread (or insert) pulled toward the head, clamped face toward the head held")
        }
        (false, false) => (face(s1, r + 0.5 * h, clamp), scale(a, -1.0), face(s0, r + 0.5 * h, clamp), "a middle member: the far face pushed back, the face toward the head held"),
    };
    let side = match (open_before.first(), open_before.last()) {
        (Some(a0), Some(a1)) => format!("; material beside the hole, not round it, from {a0:.1} to {a1:.1} mm (no seat there)"),
        _ => String::new(),
    };
    let what = format!("{f:.0} N preload, hole at {} along {} ({len:.1} mm, wall radius {r:.2} mm, ring round the hole from {s0:.1} to {s1:.1} mm along it{side}): {how}", fmt3(fz.base), fmt3(a));
    let case = Case {
        name: name.to_string(),
        note: "screw preload".into(),
        fixtures: vec![Fixture { name: "clamped face".into(), target: hold, fix: [true; 3], optional: false }],
        loads: vec![Load::Force { target: load, force: scale(dir, f) }],
        acceleration: None,
    };
    Ok((case, what))
}

fn solid_centroid(vox: &Voxels) -> [f64; 3] {
    let g = &vox.grid;
    let mut s = [0.0; 3];
    let mut n = 0.0;
    for e in (0..g.elements()).filter(|&e| vox.solid[e]) {
        let c = g.element_center(e);
        for a in 0..3 {
            s[a] += c[a];
        }
        n += 1.0;
    }
    if n > 0.0 { scale(s, 1.0 / n) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::stress::{Options, PrintMaterial, Setup, stress_test};
    use crate::solid::voxelize::{block_with_hole, box_mesh, weld};

    /// A link with two holes (a phalanx): the auto mode holds one, loads the other both ways,
    /// presses the tip and hits it, and lists each choice.
    #[test]
    fn auto_mode_on_a_two_hole_link() {
        let a = block_with_hole([0.0; 3], [12.0, 10.0, 6.0], 5.0, 5.0, 1.6, 32);
        let b = block_with_hole([12.0, 0.0, 0.0], [30.0, 10.0, 6.0], 24.0, 5.0, 1.6, 32);
        let mut tris = Vec::new();
        for m in [&a, &b] {
            for t in m.indices.chunks_exact(3) {
                tris.push(std::array::from_fn(|v| {
                    let i = 3 * t[v] as usize;
                    [m.positions[i], m.positions[i + 1], m.positions[i + 2]]
                }));
            }
        }
        let mesh = weld(&tris);
        let input = AutoInput {
            params: AutoParams { hits: vec![Hit { name: "ball".into(), mass_kg: 0.058, speed: Some(9.0), height_m: None, contact_ms: 5.0, restitution: 0.5, contact_radius: 3.0, point: None, direction: None }], ..AutoParams::default() },
            ..AutoInput::default()
        };
        let r = stress_test(&mesh, &PrintMaterial::preset("PETG").unwrap(), &Setup::Auto(input), &Options { voxel: Some(0.4), ..Options::default() }).unwrap();
        let rep = &r.report;
        assert!(rep.bores.len() >= 2, "{:?}", rep.bores);
        let names: Vec<&str> = rep.cases.iter().map(|c| c.name.as_str()).collect();
        assert!(names.iter().any(|n| n.contains("bearing along")), "{names:?}");
        assert!(names.iter().any(|n| n.contains("bearing across")));
        assert!(names.iter().any(|n| n.starts_with("press")));
        assert!(names.contains(&"ball"));
        assert!(rep.inferred.iter().any(|i| i.kind == "fixture" && i.rule.starts_with("rule 1")));
        assert!(rep.inferred.iter().filter(|i| i.kind == "load").count() >= 4);
        // Ball: pi/2 x 0.058 x 9 x 1.5 / 0.005 = 246 N.
        let ball = rep.cases.iter().find(|c| c.name == "ball").unwrap();
        assert!((ball.applied.iter().map(|x| x * x).sum::<f64>().sqrt() - 246.0).abs() < 2.0, "{:?}", ball.applied);
        assert!(rep.cases.iter().all(|c| c.safety_factor.is_finite() && c.safety_factor > 0.0));
    }

    #[test]
    fn no_bore_holds_the_bed_face() {
        let mesh = box_mesh([0.0; 3], [8.0, 8.0, 20.0]);
        let r = stress_test(&mesh, &PrintMaterial::preset("PETG").unwrap(), &Setup::Auto(AutoInput::default()), &Options { voxel: Some(0.5), ..Options::default() }).unwrap();
        assert!(r.report.inferred.iter().any(|i| i.what.starts_with("bed face")));
        // The press lands on the top, across: the tower bends.
        let press = &r.report.cases[0];
        assert!(press.name.starts_with("press"));
        assert!(press.critical_at[2] < 4.0, "{:?}", press.critical_at);
    }

    #[test]
    fn hit_forces() {
        let drop = Hit { name: "drop".into(), mass_kg: 1.0, speed: None, height_m: Some(1.0), contact_ms: 5.0, restitution: 0.0, contact_radius: 5.0, point: None, direction: None };
        assert!((drop.speed() - 4.429).abs() < 0.01);
        assert!((drop.peak_force() - std::f64::consts::FRAC_PI_2 * 4.429 / 0.005).abs() < 5.0);
    }

    /// A plate resting on a part beneath: the touching face is held, a hit pushes onto it.
    #[test]
    fn a_part_rests_on_the_part_beneath() {
        let plate = box_mesh([0.0; 3], [20.0, 10.0, 2.0]);
        let points: Vec<[f64; 3]> = (0..=40).flat_map(|i| (0..=20).map(move |j| [i as f64 * 0.5, j as f64 * 0.5, -0.05])).collect();
        let params = AutoParams { press_force: 20.0, hits: vec![Hit { name: "ball".into(), mass_kg: 0.058, speed: Some(9.0), height_m: None, contact_ms: 6.0, restitution: 0.3, contact_radius: 4.0, point: Some([10.0, 5.0, 2.0]), direction: None }], ..AutoParams::default() };
        let input = AutoInput { contacts: vec![Contact { name: "core".into(), points, reach: None }], params, ..AutoInput::default() };
        let r = stress_test(&plate, &PrintMaterial::preset("PETG").unwrap(), &Setup::Auto(input), &Options { voxel: Some(0.5), ..Options::default() }).unwrap();
        assert!(r.report.inferred.iter().any(|i| i.rule.starts_with("rule 1c")), "{:?}", r.report.inferred);
        let ball = r.report.cases.iter().find(|c| c.name == "ball").unwrap();
        assert!(ball.applied[2] < -100.0, "pushed down onto the core: {:?}", ball.applied);
        // Held over its whole face, a 2 mm plate barely moves under a 178 N ball.
        assert!(ball.max_displacement < 0.05, "{}", ball.max_displacement);
    }

    #[test]
    fn a_tendon_case_holds_every_pin_and_a_lone_pin_is_ill_posed() {
        // A 40 mm bar on two pins; a tendon site pulls across its middle. With the secondary
        // holds the tendon case holds both pins and is well posed; without them it hangs on the
        // support pin alone, turns about it, and fails as ill posed.
        let bar = box_mesh([0.0; 3], [40.0, 8.0, 4.0]);
        // The pins sit in solid (a hole printed solid and drilled): seated. A third pin 12 mm
        // beside the bar only passes by and takes nothing.
        let pin = |name: &str, x: f64, role: &str| Pin { name: name.into(), center: [x, 4.0, 2.0], axis: [0.0, 0.0, 1.0], radius: Some(1.0), length: Some(4.0), role: role.into(), force: Some(50.0) };
        let anchor = Anchor { name: "site".into(), point: [20.0, 8.0, 2.0], direction: [0.0, -1.0, 0.0], force: Some(60.0), group: Some("tendon t 60 N".into()), wrap: None, legs: Vec::new() };
        // A cord over a bought pin the bar does not ring: noted, not loaded on the bar.
        let idler = Anchor {
            name: "idler".into(),
            point: [20.0, 0.0, 2.0],
            direction: [0.0, 1.0, 0.0],
            force: Some(80.0),
            group: Some("tendon u 80 N".into()),
            wrap: Some(Wrap { center: [20.0, -1.5, 2.0], axis: [0.0, 0.0, 1.0], radius: 1.5, angle_deg: 90.0, pin: Some(WrapPin { center: [20.0, -1.5, 2.0], length: 4.0, radius: Some(1.5), passes_by: true }) }),
            legs: Vec::new(),
        };
        let hit = Hit { name: "ball".into(), mass_kg: 0.05, speed: Some(5.0), height_m: None, contact_ms: 6.0, restitution: 0.3, contact_radius: 2.0, point: Some([30.0, 8.0, 2.0]), direction: Some([0.0, -1.0, 0.0]) };
        let input = |secondary: bool| AutoInput {
            pins: vec![pin("root", 4.0, "support"), pin("tip", 36.0, "load"), Pin { name: "passer".into(), center: [20.0, 20.0, 2.0], axis: [1.0, 0.0, 0.0], radius: Some(1.0), length: Some(40.0), role: "load".into(), force: Some(50.0) }],
            anchors: vec![anchor.clone(), idler.clone()],
            tendon_ends: vec![TendonEnd { name: "t".into(), point: [38.0, 8.0, 2.0] }],
            params: AutoParams { press_force: 0.0, hits: vec![hit.clone()], secondary_holds: secondary, ..AutoParams::default() },
            ..AutoInput::default()
        };
        let petg = PrintMaterial::preset("PETG").unwrap();
        let opts = Options { voxel: Some(0.5), ..Options::default() };
        let with = stress_test(&bar, &petg, &Setup::Auto(input(true)), &opts).unwrap();
        let t = with.report.cases.iter().find(|c| c.name == "tendon t 60 N").unwrap();
        assert!(t.ill_posed.is_none(), "{:?}", t.ill_posed);
        assert!(with.report.inferred.iter().any(|i| i.rule.starts_with("rule 1d") && i.what.starts_with("tip also held")), "{:?}", with.report.inferred);
        assert!(with.report.inferred.iter().any(|i| i.rule.starts_with("rule 1d") && i.what.starts_with("t end held")));
        assert!(with.report.inferred.iter().any(|i| i.kind == "skipped" && i.case == "passer"));
        assert!(!with.report.cases.iter().any(|c| c.name.starts_with("passer")));
        assert!(with.report.inferred.iter().any(|i| i.kind == "skipped" && i.case == "tendon u 80 N"), "{:?}", with.report.inferred);
        assert!(!with.report.cases.iter().any(|c| c.name == "tendon u 80 N"));
        let ball = with.report.cases.iter().find(|c| c.name == "ball").unwrap();
        assert!(ball.ill_posed.is_none(), "{:?}", ball.ill_posed);
        let without = stress_test(&bar, &petg, &Setup::Auto(input(false)), &opts).unwrap();
        let t1 = without.report.cases.iter().find(|c| c.name == "tendon t 60 N").unwrap();
        assert!(t1.ill_posed.as_deref().is_some_and(|w| w.contains("one pin")), "pivot share {} {:?}", t1.pivot_share, t1.ill_posed);
        assert!(t1.max_displacement > 5.0 * t.max_displacement, "{} {}", t1.max_displacement, t.max_displacement);
        assert!(!without.report.passed);
        // One pin only (a distal phalanx): the tendon case holds the object the part closes on.
        let mut one = input(true);
        one.pins.truncate(1);
        let alone = stress_test(&bar, &petg, &Setup::Auto(one), &opts).unwrap();
        let t2 = alone.report.cases.iter().find(|c| c.name == "tendon t 60 N").unwrap();
        assert!(t2.ill_posed.is_none(), "{:?}", t2.ill_posed);
        assert!(alone.report.inferred.iter().any(|i| i.rule.starts_with("rule 1d (one pin only: the part closes")), "{:?}", alone.report.inferred);
    }
}
