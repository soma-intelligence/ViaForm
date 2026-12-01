//! Bought parts of HandKit R5: the 12 muscle units, idler bearings, steel dowels and rods,
//! race balls, series elastic springs, whiffletree rings, gland, inserts, FOC boards and
//! every screw (taken from the printed parts' fastener lists), each in its link frame.

use crate::geom::*;
use crate::layout::*;
use crate::model::*;
use crate::parts::*;
use crate::sdf::*;
use crate::tendons::Elem;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Kind {
    Actuator,
    Bearing,
    Pin,
    Screw,
    Spring,
    Insert,
    Gland,
    Board,
    Ring,
    Cable,
}

#[derive(Clone)]
pub struct Bought {
    pub name: String,
    pub link: String,
    pub kind: Kind,
    pub shape: Shape,
    pub res: f64,
    /// Mass of the whole item (g) and its source.
    pub mass_g: f64,
    pub source: String,
    /// How many physical pieces this item stands for (the race balls: 44).
    pub count: usize,
    pub spec: String,
    /// Insertion direction (link frame) for pins and screws.
    pub axis: Option<V3>,
    pub length_mm: Option<f64>,
    pub order: u32,
}

const STEEL: f64 = 7.85e-3;

fn pin(name: &str, link: &str, c: V3, axis: V3, len: f64, spec: &str, order: u32) -> Bought {
    rod(name, link, c, axis, len, 3.0, "ISO 8734 3 mm steel dowel, 7.85 g/cm3 by volume", spec, order)
}

/// A steel pin or rod of diameter `d`.
fn rod(name: &str, link: &str, c: V3, axis: V3, len: f64, d: f64, source: &str, spec: &str, order: u32) -> Bought {
    let a = unit(axis);
    let r = 0.5 * d;
    let (p0, p1) = (sub(c, scale(a, 0.5 * len)), add(c, scale(a, 0.5 * len)));
    let vol = std::f64::consts::PI * r * r * len;
    Bought { name: format!("pin_{name}"), link: link.into(), kind: Kind::Pin, shape: cylinder(p0, p1, r), res: 0.25, mass_g: STEEL * vol, source: source.into(), count: 1, spec: spec.into(), axis: Some(a), length_mm: Some(len), order }
}

/// A pin whose heads sit on the surface a ball can touch (termination anchors, DIP and PIP
/// pins in the middle's cheeks): each end is pulled in until it is 0.4 mm under the outer
/// surface of the parts on its link (pads included), so no head stands proud (render and sim
/// request 2026-11-28). Never longer than asked, never under 4 mm.
fn pin_flush(h: &Hand, name: &str, link: &str, c: V3, axis: V3, len: f64, spec: &str, order: u32) -> Bought {
    let a = unit(axis);
    let own: Vec<&crate::parts::PartDef> = h.parts.iter().filter(|p| p.link == link && p.assembled).collect();
    let d = |q: V3| own.iter().map(|p| p.shape.d(q)).fold(f64::INFINITY, f64::min);
    // The axis itself runs in the bore, so the test samples a 2.2 mm ring round it: the end is
    // under the skin when at least 3 of 4 ring points are 0.4 mm inside.
    let u0 = unit(cross(a, if a[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }));
    let u1 = cross(a, u0);
    let inside = |q: V3| [u0, u1, scale(u0, -1.0), scale(u1, -1.0)].iter().filter(|u| d(add(q, scale(**u, 2.2))) <= -0.4).count() >= 3;
    let end = |sgn: f64| -> f64 {
        let mut t = 0.5 * len;
        while t > 2.0 && !inside(add(c, scale(a, sgn * t))) { t -= 0.1; }
        t
    };
    let (t0, t1) = (end(-1.0), end(1.0));
    let l = (t0 + t1).max(4.0);
    let cc = add(c, scale(a, 0.5 * (t1 - t0)));
    pin(name, link, cc, a, (l * 10.0).floor() / 10.0, spec, order)
}

/// Lead mass per metre for one unit (3 x 18 AWG silicone and a 6-way ribbon).
pub const LEAD_G_PER_M: f64 = 35.0;

pub fn bought(h: &Hand) -> Vec<Bought> {
    let a = &h.act;
    let homes = &h.homes;
    let mut v: Vec<Bought> = Vec::new();
    let to = |link: &str, p: V3| homes[link].inverse().point(p);
    let tov = |link: &str, d: V3| homes[link].inverse().vector(d);
    // Muscle units.
    for u in units(a) {
        let (b0, b1) = (u.base, add(u.base, scale(u.axis, a.body_l())));
        let shape = cylinder(to(u.link, b0), to(u.link, b1), 0.5 * a.motor_d);
        let order = if u.link == "elbow" { 2 } else { 6 };
        v.push(Bought { name: format!("actuator_{}", u.name), link: u.link.into(), kind: Kind::Actuator, shape, res: 0.6, mass_g: a.unit_mass_g, source: a.source.clone(), count: 1, spec: format!("muscle unit {} ({}): {} mm motor x {} mm, {}:1 stage, {} mm spool radius", u.name, u.muscle, a.motor_d, a.motor_l, a.ratio, a.spool_r), axis: Some(tov(u.link, u.axis)), length_mm: Some(a.body_l()), order });
    }
    // Idlers: MR63ZZ on a 3 mm dowel. Each end of the dowel stops 0.6 mm short of another
    // idler's wheel or dowel, a unit lead or a spool (VF-4 viaform-report: the OPP opponens and
    // reposition idlers sit 5.4 mm apart on crossing axes, and the 8 mm dowels ran 1.3 mm into
    // the other wheel and 0.4 mm into the OPP spool); at most 4 mm a side, at least 1.5 (just
    // past the wheel: where the other wheel leaves no room the dowel is pressed in the far
    // cheek only and carries the wheel overhung). The
    // test keeps 0.6 mm (the meshes are within 0.3 of the fields).
    let all_idl = idlers(a);
    let wheels: Vec<Shape> = all_idl.iter().map(|i| tube(sub(i.centre, scale(i.axis, 1.25)), add(i.centre, scale(i.axis, 1.25)), 1.5, IDLER_R).union(&cylinder(sub(i.centre, scale(i.axis, 2.6)), add(i.centre, scale(i.axis, 2.6)), 1.5))).collect();
    let leads_h = union(unit_leads(a).iter().flat_map(|(_, pts)| pts.windows(2).map(|w| capsule(w[0], w[1], LEAD_R)).collect::<Vec<_>>()).collect());
    let spools_h = union(units(a).iter().filter(|u| u.link == "radius").map(|u| {
        spool_shape(a, u.looped, u.spool_r(a)).at(Pose { t: add(u.base, scale(u.axis, a.body_l())), ..Pose::ID })
    }).collect());
    for (k, idl) in all_idl.iter().enumerate() {
        let others = union(wheels.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, w)| w.clone()).collect());
        let u0 = unit(cross(idl.axis, if idl.axis[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }));
        let u1 = cross(idl.axis, u0);
        let ring = [[0.0; 3], u0, u1, scale(u0, -1.0), scale(u1, -1.0), scale(add(u0, u1), 0.7071), scale(sub(u0, u1), 0.7071), scale(add(u0, u1), -0.7071), scale(sub(u1, u0), 0.7071)];
        let blocked = |q: V3| ring.iter().any(|r| {
            let x = add(q, scale(*r, 1.5));
            others.d(x) < 0.6 || leads_h.d(x) < 0.6 || spools_h.d(x) < 0.6
        });
        let end = |sgn: f64| -> f64 {
            let mut t = 1.3;
            while t < 4.0 && !blocked(add(idl.centre, scale(idl.axis, sgn * (t + 0.1)))) { t += 0.1; }
            t.max(1.5)
        };
        let (t0, t1) = (end(-1.0), end(1.0));
        let l = ((t0 + t1) * 10.0).floor() / 10.0;
        let cc = add(idl.centre, scale(idl.axis, 0.5 * (t1 - t0)));
        let c = to("radius", idl.centre);
        let ax = tov("radius", idl.axis);
        let shape = tube(sub(c, scale(ax, 1.25)), add(c, scale(ax, 1.25)), 1.5, IDLER_R);
        let t = idl.name.trim_start_matches("idler_").to_string();
        v.push(Bought { name: format!("bearing_mr63_{t}"), link: "radius".into(), kind: Kind::Bearing, shape, res: 0.15, mass_g: 0.5, source: "MR63ZZ 3 x 6 x 2.5 mm, catalogue 0.5 g".into(), count: 1, spec: "MR63ZZ".into(), axis: Some(ax), length_mm: Some(2.5), order: 7 });
        v.push(pin(&format!("idler_{t}"), "radius", to("radius", cc), ax, l, &format!("3 x {l:.1} mm, through both clevis cheeks (cut from 3 x 8)"), 7));
    }
    // Finger pins.
    for d in FINGERS.iter() {
        let n = d.name;
        let w = d.w_pip;
        v.push(pin(&format!("{n}_mcp"), &format!("{n}_proximal"), [0.0; 3], [1.0, 0.0, 0.0], (w + 2.0).round(), "rocking MCP pin, pressed in the phalanx", 31));
        v.push(pin_flush(h, &format!("{n}_pip"), &format!("{n}_middle"), [0.0; 3], [1.0, 0.0, 0.0], w.round(), "PIP pin, pressed in the middle's cheeks", 30));
        v.push(pin_flush(h, &format!("{n}_dip"), &format!("{n}_middle"), [0.0, 0.0, d.mp], [1.0, 0.0, 0.0], (0.92 * w).round(), "DIP pin, pressed in the middle's cheeks", 30));
        v.push(pin_flush(h, &format!("{n}_fdp_anchor"), &format!("{n}_distal"), [0.0, -4.2, 5.5], [1.0, 0.0, 0.0], (w - 4.0).round(), "FDP termination pin (drum wrap + loop)", 30));
        v.push(pin_flush(h, &format!("{n}_slip_anchor"), &format!("{n}_middle"), CENTRAL_SLIP, [1.0, 0.0, 0.0], 10.0, "EDC central slip termination pin, in the dorsal tubercle", 30));
        let kn = rel(&h.model, "palm", &format!("{n}_knuckle"), &zero());
        v.push(pin(&format!("{n}_sagittal"), "palm", kn.point([0.0, 8.2, -9.0]), kn.vector([1.0, 0.0, 0.0]), 10.0, "extensor hood (sagittal band) pin", 21));
    }
    // Thumb pins.
    let tw = THUMB.w_pip;
    // 1 mm under the fork width + 2 (VF-4 viaform-report: its end stood 0.2 mm into the palm
    // pad at home).
    v.push(pin("thumb_cmc", "thumb_metacarpal", [0.0; 3], [1.0, 0.0, 0.0], (tw + 2.0).round() - 1.0, "thumb CMC flexion pin (pressed in the metacarpal fork, running in the trapezium)", 40));
    let ab = rel(&h.model, "palm", "thumb_cmc", &zero());
    v.push(pin("thumb_cmc_abd", "palm", ab.t, ab.vector([0.0, 1.0, 0.0]), 20.0, "thumb CMC abduction pin (pressed in the palm, running in the trapezium; the TAB drum turns on it)", 39));
    v.push(pin("thumb_mcp", "thumb_proximal", [0.0; 3], [1.0, 0.0, 0.0], tw.round(), "thumb MCP pin", 41));
    v.push(pin_flush(h, "thumb_ip", "thumb_distal", [0.0; 3], thumb_ip_axis(), (0.95 * tw).round(), "thumb IP pin (7 deg tilt)", 42));
    v.push(pin("thumb_epl", "thumb_metacarpal", [0.0, 7.5, THUMB.mc - 3.0], [1.0, 0.0, 0.0], 6.0, "EPL redirect pin over the MCP head", 40));
    v.push(pin_flush(h, "thumb_fpl_anchor", "thumb_distal", [0.0, -4.5, 6.0], [1.0, 0.0, 0.0], (tw - 4.0).round(), "FPL termination pin", 42));
    // MCP ligament: the deep transverse metacarpal ligament, a 2 mm silicone cord (Shore 70A)
    // across the palmar side of the four MCP heads, its loops on the phalanx bases' palmar hooks.
    // Since 2026-11-28 it holds a rest spread (ABD_REST_DEG: ring 5, little 18 deg): the hooks
    // sit where the phalanx bases are at that spread (2 mm distal of the abduction axis, so the
    // cord has a lever about it), and the little finger's ulnar loop runs on to a hook post
    // on the palm's ulnar edge; with the cord taut the strands either side of each hook balance
    // at the rest spread.
    {
        let hk = ligament_hooks(&h.model);
        let mut band: Vec<Shape> = (0..3).map(|f| capsule(to("palm", hk[f]), to("palm", hk[f + 1]), 1.0)).collect();
        band.push(capsule(to("palm", hk[3]), to("palm", ulnar_ligament_post()), 1.0));
        v.push(Bought { name: "mcp_ligament".into(), link: "palm".into(), kind: Kind::Cable, shape: union(band), res: 0.25, mass_g: 0.6, source: "2 mm silicone cord, Shore 70A, about 110 mm with the four loops (passive abduction centring)".into(), count: 1, spec: "MCP ligament cord (2 mm silicone, four loops on the phalanx hooks)".into(), axis: None, length_mm: Some(110.0), order: 35 });
    }
    // Wrist extension stop: an O-ring in the frame boss groove, struck by the carpus lug.
    {
        let (sf, st) = ext_stop_seat(&h.model);
        let (id, cs) = STOP_ORING;
        v.push(Bought { name: "wrist_ext_stop_oring".into(), link: "radius".into(), kind: Kind::Ring, shape: union((0..STOP_N).map(|k| tube(to("radius", add(sf, scale(st, STOP_GROOVE - cs * (k + 1) as f64))), to("radius", add(sf, scale(st, STOP_GROOVE - cs * k as f64))), 0.5 * id, 0.5 * id + cs)).collect()), res: 0.1, mass_g: 0.18, source: "O-ring AS568-104, NBR 90 Shore A (ID 1.78 x CS 2.62 mm, OD 7.02)".into(), count: STOP_N, spec: "wrist extension stop bumper: two rings stacked on the frame boss post (in series, no washer), the stack 1.57 mm proud (30 % of its height); the carpus lug meets it past -60 deg and lands on the boss rim and post about 6 deg later (assembly.json wrist_extension_stop)".into(), axis: Some(st), length_mm: None, order: 16 });
    }
    // Wrist pins and carpal rods.
    // One through rod (sim item 16): pressed in both frame forks, running in the carpus,
    // and the bearing of the finger and thumb flexors in the carpal tunnel at the axis.
    v.push(rod("wrist_flex", "radius", to("radius", [0.0, 0.0, 0.0]), [1.0, 0.0, 0.0], 43.0, FLEX_ROD_D, "4 mm hardened ground rod (h6, 58 HRC class, e.g. ISO 8734 4 x 45 cut to 43), 7.85 g/cm3 by volume", "wrist flexion rod, 4 x 43 mm hardened steel: pressed in the frame forks, running in the carpus, flexor bearing in the carpal tunnel (380 N over 20 mm: about 300 MPa)", 16));
    // The deviation pin starts above the tunnel roof (y 3.4; the flexors pass under it).
    v.push(pin("wrist_dev", "carpus", to("carpus", [0.0, 10.95, DEV_OFFSET]), [0.0, 1.0, 0.0], 15.0, "wrist deviation pin, pressed in the carpus, running in the palm tongue", 22));
    for (nm, y, z) in [("carpal_roof", ROOF_ROD[0], ROOF_ROD[1]), ("dorsal_carpal", DORSAL_ROD[0], DORSAL_ROD[1])] {
        v.push(pin(nm, "carpus", to("carpus", [0.0, y, z]), [1.0, 0.0, 0.0], 28.0, "3 x 28 mm steel rod (tendon bearing surface)", 15));
    }
    // Palm redirect and anchor pins (OPP loop, WDV anchors).
    let mut seen = std::collections::BTreeSet::new();
    for t in &h.tendons {
        for b in &t.branches {
            for e in &b.elems {
                if let Elem::Site { link, p, name } = e {
                    if link == "palm" && (name == "redirect_pin" || name == "palm_anchor") && seen.insert(format!("{}_{}", t.name, name)) {
                        v.push(pin(&format!("{}_{}", t.name, name), "palm", *p, [0.0, 1.0, 0.0], 8.0, "tendon redirect / anchor pin", 21));
                    }
                }
            }
        }
    }
    // TAB adductor redirect pin: outside the thumb metacarpal sweep, square to the strand's bend.
    if let Some((q, ax)) = tab_redirect_pin(&h.model, &h.tendons) {
        v.push(pin("tab_adductor_tab_redirect", "palm", q, ax, 6.0, "TAB adductor redirect pin, in the palm rib outside the thumb metacarpal sweep", 21));
    }
    // Race balls (44 x 5 mm) between the elbow cap and the frame.
    {
        let z = pro_axis();
        let x = unit(cross([0.0, 1.0, 0.0], z));
        let y = cross(z, x);
        let rp = Pose::from_axes(x, y, z, add(PRO_A, scale(z, RACE_Z - SEAM_Z)));
        let balls: Vec<Shape> = (0..N_BALLS).map(|k| {
            let t = k as f64 * std::f64::consts::TAU / N_BALLS as f64;
            sphere(rp.point([RACE_R * t.cos(), RACE_R * t.sin(), 0.0]), 0.5 * BALL_D)
        }).collect();
        let m1 = STEEL * 4.0 / 3.0 * std::f64::consts::PI * (0.5 * BALL_D).powi(3);
        v.push(Bought { name: "bearing_race_balls".into(), link: "elbow".into(), kind: Kind::Bearing, shape: union(balls), res: 0.3, mass_g: m1 * N_BALLS as f64, source: "5 mm G10 steel balls, 0.51 g each".into(), count: N_BALLS, spec: format!("{N_BALLS} x 5 mm steel ball (pronation race)"), axis: None, length_mm: None, order: 3 });
    }
    // Series elastic springs on the flexors (FDP x 4, FPL): one palmar row between the bank and the tunnel.
    let us = units(a);
    for s in strands().iter().filter(|s| s.tendon.starts_with("fdp") || s.tendon == "fpl") {
        let _ = &us;
        let sz = sea_z(a);
        let (p0, p1) = ([sea_x(s.tendon), SEA_Y, sz[0]], [sea_x(s.tendon), SEA_Y, sz[1]]);
        v.push(Bought { name: format!("spring_sea_{}", s.tendon), link: "radius".into(), kind: Kind::Spring, shape: tube(to("radius", p0), to("radius", p1), 2.6, 4.0), res: 0.25, mass_g: 4.0, source: "compression spring, shot-peened music wire 1.4 mm, 8.0 OD, 10.9 active coils, squared and ground, 25 free, 12.5 N/mm, on a sliding PTFE sleeve with a travel stop 1 mm before coil bind (series elastic)".into(), count: 1, spec: format!("{SEA_K_N_PER_MM} N/mm, {SEA_PRELOAD_N} N preload, {SEA_TRAVEL_MM} mm travel to the stop at {SEA_STOP_N:.0} N"), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(SEA_LEN), order: 9 });
    }
    // Whiffletree rings (EDC): root and the two second-level rings.
    for (nm, dx, dz) in [("root", 0.0, 0.0), ("radial", 4.5, 8.0), ("ulnar", -4.5, 8.0)] {
        let c = [WHIFFLE_XY[0] + dx, WHIFFLE_XY[1], whiffle_z(a) + dz];
        v.push(Bought { name: format!("ring_whiffle_{nm}"), link: "radius".into(), kind: Kind::Ring, shape: tube(to("radius", sub(c, [0.0, 0.6, 0.0])), to("radius", add(c, [0.0, 0.6, 0.0])), 2.5, 3.6), res: 0.15, mass_g: 0.3, source: "stainless split ring 8 mm".into(), count: 1, spec: "EDC whiffletree ring".into(), axis: None, length_mm: None, order: 9 });
    }
    // Elbow cap electronics (handkit/actuator.json "elbow_cap"), the end plate and its
    // hardware.
    let cs = CapSpec::load();
    let end_z = cap_end_z(&cs);
    let lay = bay_layers(&cs);
    {
        let (gx, gy) = (GLAND_XY[0], GLAND_XY[1]);
        let shape = cylinder([gx, gy, end_z - 0.2], [gx, gy, end_z + PLATE_T + 6.0], 10.0)
            .union(&cylinder([gx, gy, end_z + PLATE_T + 0.2], [gx, gy, end_z + PLATE_T + 5.0], 13.9))
            .union(&cylinder([gx, gy, end_z - 24.0], [gx, gy, end_z - 0.2], 13.0));
        v.push(Bought { name: "gland_m20".into(), link: "elbow".into(), kind: Kind::Gland, shape, res: 0.4, mass_g: 9.0, source: "M20 x 1.5 nylon cable gland with lock nut, 6-12 mm clamp, catalogue about 9 g".into(), count: 1, spec: format!("M20 cable gland in the end plate: 12 V pair (10 AWG), USB-C, e-stop loop, about {:.0} mm bundle (actuator.json)", cs.cable_od), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(12.0), order: 2 });
    }
    {
        let plate = cap_side_field(&cs).offset(-(cs.wall + 0.3)).and(&bx([-60.0, -60.0, end_z], [60.0, 60.0, end_z + PLATE_T]));
        let mut holes = vec![cylinder([GLAND_XY[0], GLAND_XY[1], end_z - 1.0], [GLAND_XY[0], GLAND_XY[1], end_z + PLATE_T + 1.0], 10.25), cylinder([INSERT_XY[0], INSERT_XY[1], end_z - 1.0], [INSERT_XY[0], INSERT_XY[1], end_z + PLATE_T + 1.0], 3.3)];
        // Notched round the cap's screw rings (VF-4); the screws' washers clamp the notch edge.
        for xy in plate_screws(&cs) {
            holes.push(cylinder([xy[0], xy[1], end_z - 1.0], [xy[0], xy[1], end_z + PLATE_T + 1.0], PLATE_RING_R + 0.3));
        }
        for x in [-10.0, -3.0, 4.0, 11.0] {
            for y in [-27.0, -20.0, 20.0, 27.0] {
                holes.push(cylinder([x, y, end_z - 1.0], [x, y, end_z + PLATE_T + 1.0], 2.5));
            }
        }
        let area = std::f64::consts::PI * 2.5 * 2.5 * 16.0;
        let shape = plate.minus(&union(holes));
        let vol = std::f64::consts::PI * (CAP_END_R - cs.wall).powi(2) * PLATE_T;
        v.push(Bought { name: "end_plate_al".into(), link: "elbow".into(), kind: Kind::Board, shape, res: 0.4, mass_g: 2.68e-3 * vol * 0.93, source: "5 mm 5052 aluminium, waterjet or laser cut from the CAD outline (2.68 g/cm3)".into(), count: 1, spec: format!("elbow cap end plate: M20 gland hole, 1/4-20 PEM nut, 4 x M3, 16 x 5 mm intake holes ({area:.0} mm2)"), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(PLATE_T), order: 30 });
    }
    v.push(Bought { name: "nut_quarter20_pem".into(), link: "elbow".into(), kind: Kind::Insert, shape: cylinder([INSERT_XY[0], INSERT_XY[1], end_z + 0.5], [INSERT_XY[0], INSERT_XY[1], end_z + PLATE_T + 2.5], 5.5), res: 0.3, mass_g: 3.0, source: "PEM S-0420-2 style 1/4-20 self-clinching nut, steel, for 5 mm aluminium".into(), count: 1, spec: "hidden 1/4-20 mount (tripod or arm): flush on the outside of the end plate".into(), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(PLATE_T + 2.0), order: 29 });
    for (i, xy) in plate_screws(&cs).iter().enumerate() {
        let c0 = [xy[0], xy[1], end_z];
        v.push(Bought { name: format!("insert_m3_plate_{}", i + 1), link: "elbow".into(), kind: Kind::Insert, shape: cylinder(c0, add(c0, [0.0, 0.0, PLATE_INSERT_L]), 2.0), res: 0.2, mass_g: 0.5, source: "M3 x 5.7 brass heat-set insert".into(), count: 1, spec: "M3 heat-set insert (end plate screw, in the cap ring, pressed from the end face)".into(), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(PLATE_INSERT_L), order: 2 });
        v.push(Bought { name: format!("washer_m3_plate_{}", i + 1), link: "elbow".into(), kind: Kind::Insert, shape: tube(sub(c0, [0.0, 0.0, 1.0]), c0, 1.6, 6.0), res: 0.2, mass_g: 0.8, source: "M3 large washer 3.2 x 12 x 1 mm, stainless".into(), count: 1, spec: "end plate washer: bears on the cap ring and the plate's notch edge".into(), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(1.0), order: 30 });
    }
    for (i, c) in stack_centres(&cs).iter().enumerate() {
        let h = 0.5 * cs.stack_h;
        v.push(Bought { name: format!("driver_stack_{:02}", i + 1), link: "elbow".into(), kind: Kind::Board, shape: cylinder(sub(*c, [0.0, 0.0, h]), add(*c, [0.0, 0.0, h]), 0.5 * cs.stack_d), res: 0.4, mass_g: cs.stack_mass_g, source: "HK-MD stack (handkit/pcb), actuator.json elbow_cap".into(), count: 1, spec: format!("HK-MD-L + HK-MD-P, {:.0} mm x {:.1} mm", cs.stack_d, cs.stack_h), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(cs.stack_h), order: 28 });
    }
    {
        let l = lay[1];
        let shape = cap_side_field(&cs).offset(-(cs.wall + 1.0)).and(&bx([-60.0, -60.0, l[1] + 0.5], [60.0, 60.0, l[0] - 0.5]));
        v.push(Bought { name: "reserve_bank_hub_fuses".into(), link: "elbow".into(), kind: Kind::Board, shape, res: 0.6, mass_g: cs.bank_mass_g, source: "actuator.json elbow_cap mass_g_estimate (bank, chopper, hub and fuses, bus board and wiring)".into(), count: 1, spec: format!("bank / hub / fuse layer envelope, {:.0} mm (6 x 3300 uF, 1 ohm chopper, {} x 10 A fuses, Pico 2 hub)", l[0] - l[1], cs.stacks), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(l[0] - l[1]), order: 29 });
    }
    // Lead channels through the driver bay: the harness envelopes (cables, so the interference
    // check holds them clear of the stacks and the cap wall). Their copper is in the bank
    // layer's wiring mass.
    for (i, (xy, r)) in bay_lead_channels(&cs).iter().enumerate() {
        let (z0, z1) = (lay[0][1] + 0.6, BAY_TOP_Z - 0.5);
        let what = if *r > 4.0 { "ribbons (RS-485 chain and encoder ribbons)" } else { "phase leads and 12 V pairs" };
        v.push(Bought { name: format!("lead_bay_channel_{}", i + 1), link: "elbow".into(), kind: Kind::Cable, shape: cylinder([xy[0], xy[1], z0], [xy[0], xy[1], z1], *r), res: 0.4, mass_g: 0.001, source: "harness envelope (wiring mass in reserve_bank_hub_fuses)".into(), count: 1, spec: format!("driver bay lead channel, {:.1} mm, {what}", 2.0 * r), axis: Some([0.0, 0.0, 1.0]), length_mm: Some(z1 - z0), order: 28 });
    }
    for (i, fb) in FAN_BOXES.iter().enumerate() {
        v.push(Bought { name: format!("fan_2507_{}", ["palmar", "dorsal"][i]), link: "elbow".into(), kind: Kind::Board, shape: bx(fb[0], fb[1]), res: 0.4, mass_g: 5.0, source: "25 x 25 x 7 mm 12 V fan, about 2 CFM (0.94 L/s)".into(), count: 1, spec: "cooling fan, exhaust out of the cap grille (pulls the forearm and the driver bay)".into(), axis: Some([0.0, if i == 0 { -1.0 } else { 1.0 }, 0.0]), length_mm: None, order: 1 });
    }
    // Unit leads (3 phase leads and one ribbon per unit) and the elbow-side bundle.
    for (name, pts) in unit_leads(a) {
        let sh = union(pts.windows(2).map(|w| capsule(to("radius", w[0]), to("radius", w[1]), LEAD_R)).collect());
        let l = polyline_len(&pts);
        v.push(Bought { name: format!("lead_{name}"), link: "radius".into(), kind: Kind::Cable, shape: sh, res: 0.3, mass_g: LEAD_G_PER_M * l * 1e-3, source: "3 x 18 AWG silicone phase lead (2.0 mm OD) + 6-way 1.27 mm ribbon, about 35 g/m together".into(), count: 1, spec: format!("unit {name} leads, motor base to the race opening, {l:.0} mm (plus the shared service loop)"), axis: None, length_mm: Some(l), order: 4 });
    }
    {
        let (arc, drop) = elbow_bundle(BAY_TOP_Z + BUNDLE_R + 0.2);
        let sh = union(arc.windows(2).chain(drop.windows(2)).map(|w| capsule(w[0], w[1], BUNDLE_R)).collect());
        let l = polyline_len(&arc) + polyline_len(&drop);
        let n = unit_leads(a).len() + 1;
        v.push(Bought { name: "lead_bundle_elbow".into(), link: "elbow".into(), kind: Kind::Cable, shape: sh, res: 0.3, mass_g: LEAD_G_PER_M * l * 1e-3 * n as f64, source: "the unit leads, gathered: service loop and drop to the driver stacks".into(), count: 1, spec: format!("lead bundle, pronation service loop (270 deg at r {LEAD_LOOP_R} mm) and drop to the drivers, {l:.0} mm"), axis: None, length_mm: Some(l), order: 3 });
    }
    {
        let z = pro_axis();
        let x = unit(cross([0.0, 1.0, 0.0], z));
        let y = cross(z, x);
        let rp = Pose::from_axes(x, y, z, add(PRO_A, scale(z, RACE_Z - SEAM_Z)));
        v.push(Bought { name: "insert_m6_loading".into(), link: "elbow".into(), kind: Kind::Insert, shape: cylinder(rp.point([PLUG_R0, 0.0, PLUG_DZ]), rp.point([PLUG_R1, 0.0, PLUG_DZ]), 4.0), res: 0.3, mass_g: 1.6, source: "M6 x 5 brass heat-set insert (short series)".into(), count: 1, spec: "M6 insert for the ball loading plug, clear of the ball groove".into(), axis: Some(rp.vector([-1.0, 0.0, 0.0])), length_mm: Some(PLUG_R1 - PLUG_R0), order: 4 });
    }
    for (i, s) in [1.0, -1.0].iter().enumerate() {
        let pf = pro_frame();
        let p = pf.point([0.0, s * (NECK_R - SKIN_T), RIM_SCREW_AX]);
        let q = pf.point([0.0, s * (NECK_R - SKIN_T - 4.0), RIM_SCREW_AX]);
        v.push(Bought { name: format!("insert_m3_sleeve_{}", i + 1), link: "radius".into(), kind: Kind::Insert, shape: cylinder(to("radius", p), to("radius", q), 1.75), res: 0.2, mass_g: 0.3, source: "M2.5 x 4 brass heat-set insert".into(), count: 1, spec: "M2.5 heat-set insert (sleeve neck screw)".into(), axis: Some(tov("radius", pf.vector([0.0, -s, 0.0]))), length_mm: Some(4.0), order: 5 });
    }
    // Brass heat-set inserts in the frame flange's distal bosses (FEA VF-4: the 2.5 tapped
    // PETG and the spigot notch round the screw), pressed in from the split face.
    if let Some(fe) = h.parts.iter().find(|p| p.name == "forearm_frame_elbow") {
        for (i, f) in fe.fasteners.iter().filter(|f| f.kind.contains("frame joint flange")).enumerate() {
            let d = unit(f.dir);
            let c0 = add(f.at, scale(d, 7.0));
            v.push(Bought { name: format!("insert_m3_flange_{}", i + 1), link: "radius".into(), kind: Kind::Insert, shape: cylinder(c0, add(c0, scale(d, FLANGE_INSERT_L)), 2.0), res: 0.2, mass_g: 0.4, source: "M3 x 4 brass heat-set insert".into(), count: 1, spec: "M3 heat-set insert (frame joint flange, distal boss)".into(), axis: Some(d), length_mm: Some(FLANGE_INSERT_L), order: 5 });
        }
    }
    // Heat-set insert of the TAB unit lock (see parts::unit_lock).
    if let Some(fe) = h.parts.iter().find(|p| p.name == "forearm_frame_elbow") {
        for f in fe.fasteners.iter().filter(|f| f.kind.contains("unit lock, in a heat-set insert")) {
            let d = unit(f.dir);
            let c1 = sub(f.at, scale(d, 0.3));
            v.push(Bought { name: "insert_m3_lock_tab".into(), link: "radius".into(), kind: Kind::Insert, shape: cylinder(c1, add(c1, scale(d, crate::parts::LOCK_INSERT_L)), 2.0), res: 0.2, mass_g: 0.5, source: "M3 x 5.7 brass heat-set insert".into(), count: 1, spec: "M3 heat-set insert (TAB unit lock set screw, cradle boss)".into(), axis: Some(d), length_mm: Some(crate::parts::LOCK_INSERT_L), order: 5 });
        }
    }
    // Screws, from the printed parts' fastener lists.
    for p in &h.parts {
        let multi = p.places.len() > 1 && p.fasteners.len() == p.places.len();
        for (i, f) in p.fasteners.iter().enumerate() {
            let place = if multi { p.places[i] } else { p.places.first().copied().unwrap_or(Pose::ID) };
            let at = place.point(f.at);
            let d = unit(place.vector(f.dir));
            // Countersunk heads sit in the part, flush with its face.
            let head = if f.kind.contains("set screw") { Shape::nothing() } else if f.kind.contains("countersunk") { cylinder(at, add(at, scale(d, 1.5)), 2.35) } else { cylinder(sub(at, scale(d, 3.0)), at, 2.75) };
            let shank = cylinder(at, add(at, scale(d, f.length_mm)), if f.kind.contains("M2.5") { 1.25 } else { 1.5 });
            let m_g = if f.kind.contains("M6") { 1.2 } else { 0.35 + 0.055 * f.length_mm };
            v.push(Bought { name: format!("screw_{}_{}", p.name, i + 1), link: p.link.clone(), kind: Kind::Screw, shape: shank.union(&head), res: 0.25, mass_g: m_g, source: "ISO steel screw, catalogue mass".into(), count: 1, spec: f.kind.clone(), axis: Some(d), length_mm: Some(f.length_mm), order: p.order + 1 });
        }
    }
    v
}
