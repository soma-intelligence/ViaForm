//! Where everything sits (R5): the 12 muscle units at their human muscles' places, the tendon
//! lanes through the muscle bank, the idlers, the wrist (carpus, carpal tunnel, extensor
//! retinaculum) and every tendon route from spool to insertion.
//!
//! All numbers are hand frame at home (mm) unless a name says local.

use std::collections::BTreeMap;

use crate::geom::*;
use crate::model::*;
use crate::tendons::*;

// ---------------------------------------------------------------- wrist and carpus

/// Frame wrist forks: |x| from FORK_X[0] to FORK_X[1], flexion pins on the x axis.
pub const FORK_X: [f64; 2] = [14.2, 20.0];
pub const FORK_R: f64 = 6.0;
/// Wrist flexion rod diameter (mm). 4 mm hardened ground rod (2026-11-28): the flexors
/// bear on it bare over the 20 mm carpal tunnel (about 380 N), which puts a 3 mm rod at
/// about 700 MPa bending; 4 mm is about 300 MPa.
pub const FLEX_ROD_D: f64 = 4.0;
/// Carpus body half width and its y / z extent.
pub const CARPUS_HX: f64 = 13.6;
/// The top is at the dorsal rod's centre (2026-11-28, FEA carpus wfx_extensor 0.48): the rod
/// sits half sunk in the body, and 5.2 mm of wall stands between the clevis slot and its groove.
pub const CARPUS_Y: [f64; 2] = [-4.0, 18.5];
pub const CARPUS_Z: [f64; 2] = [-7.0, 11.0];
/// Dev clevis (carpus plates) and the palm tongue between them.
pub const CLEVIS_SLOT_Y: [f64; 2] = [6.0, 11.6];
pub const DEV_TONGUE_R: f64 = 6.5;
/// Carpal tunnel: steel floor and roof rods along x (3 mm dowels), walls at |x| 10.
pub const TUNNEL_HX: f64 = 10.0;
/// EDC central slip pin on the middle phalanx (link frame): 7 mm distal of the PIP, in a
/// dorsal tubercle.
pub const CENTRAL_SLIP: [f64; 3] = [0.0, 5.6, 7.0];
/// TAB adductor redirect pin: share of the way from the palm entry to the old channel end.
pub const TAB_REDIRECT_T: f64 = 0.45;
pub const ROOF_ROD: [f64; 2] = [-16.4, 1.0];
pub const EAR_Y: f64 = -18.0;
/// Dorsal carpal rod: extensors wrap it in wrist flexion; WFX dorsal anchor.
pub const DORSAL_ROD: [f64; 2] = [18.5, 0.0];
/// Frame eyelet plane (the extensor retinaculum and the carpal tunnel entrance): far
/// enough from the flexion axis that the carpus sweeps clear of it.
pub const EYELET_Z: f64 = -27.0;
/// Palm side of the carpal tunnel (tendons enter the palm channels here).
pub const PALM_ENTRY_Z: f64 = 17.0;
/// Palm side of the tunnel, y: -7 (was -11) since the flexors come down from the wrist
/// flexion rod (sim item 16); the bend there stays near the old one (FEA palm FDP index).
pub const TUNNEL_EXIT_Y: f64 = -7.0;
/// TAB drum on the trapezium: groove bottom radius and the two grooves' offset along the
/// abduction pin (either side of the trapezium bar).
pub const TAB_DRUM_R: f64 = 7.0;
pub const TAB_GROOVE_Y: f64 = 4.65;

// ---------------------------------------------------------------- muscle units

#[derive(Clone, Debug)]
pub struct Unit {
    pub id: u32,
    pub name: &'static str,
    pub muscle: &'static str,
    pub place: &'static str,
    pub link: &'static str,
    /// Motor base centre (encoder end) and the unit axis (toward the output).
    pub base: V3,
    pub axis: V3,
    /// Two strands from one spool (closed loop) instead of one tendon.
    pub looped: bool,
    pub lane: Option<usize>,
}

impl Unit {
    /// Spool radius: 8.5 mm for fingers and thumb, 6 mm for the wrist and pronation units.
    pub fn spool_r(&self, a: &Actuator) -> f64 {
        if matches!(self.name, "WFX" | "WDV" | "PRO") { a.spool_r_wrist } else { a.spool_r }
    }
    pub fn spool_centre(&self, a: &Actuator) -> V3 {
        add(self.base, scale(self.axis, a.body_l() + 0.5 * a.spool_w))
    }
}

/// Station motor-base z (encoder end) for stations A, B, C, from the unit length in
/// handkit/actuator.json: row A starts over the elbow cap lip, rows 8 mm apart (the idler wheels sit over the spool, the unit leads run in the gap).
/// Rows A and B hold four units in a diamond, row C two side by side, row D (proximal of A) TAB.
pub const STATION_A_Z: f64 = -211.0;
pub const STATION_GAP: f64 = 8.0;
/// Index 3 is row D, one unit length plus the gap proximal of row A (by the elbow): TAB alone
/// on the dorsal slot since the forearm grew 52 mm (2026-11-27).
pub fn station_z(a: &Actuator) -> [f64; 4] {
    let p = a.length() + STATION_GAP;
    [STATION_A_Z, STATION_A_Z + p, STATION_A_Z + 2.0 * p, STATION_A_Z - p]
}
/// Distal end of the muscle bank (lane ends), hand frame z.
pub fn bank_end(a: &Actuator) -> f64 {
    station_z(a)[2] + a.length() + 4.0
}
/// Series elastic springs (FDP x 4, FPL): a palmar row between the bank and the tunnel
/// entrance, x by tendon (radial to ulnar), y, and the z span.
pub const SEA_Y: f64 = -10.0;
pub const SEA_LEN: f64 = 25.0;
pub fn sea_x(tendon: &str) -> f64 {
    match tendon {
        "fpl" => 17.2,
        "fdp_index" => 8.6,
        "fdp_middle" => 0.0,
        "fdp_ring" => -8.6,
        _ => -17.2,
    }
}
pub fn sea_z(a: &Actuator) -> [f64; 2] {
    let z0 = bank_end(a) + 3.0;
    [z0, z0 + SEA_LEN]
}
/// Diamond slots: radial, ulnar, dorsal, palmar; then row C's radial and ulnar slots.
/// Slot 6 (row C, dorsal centre) carried TAB until 2026-11-27; TAB now sits on the dorsal
/// slot (2) of row D by the elbow, and slot 6 is unused.
pub const SLOT: [[f64; 2]; 7] = [[28.5, 1.0], [-28.5, 1.0], [0.0, 19.5], [0.0, -17.5], [17.0, 0.8], [-17.0, 0.8], [0.0, 29.7]];
/// Row B (the mid forearm, 115 to 159 mm from the wrist) packs its diamond tighter than row A
/// so the forearm can taper toward the 90 x 70 mid-forearm section: radial and ulnar units
/// 0.5 mm further in, dorsal and palmar 0.1 mm in, neighbours 2.5 mm apart (row A: 3.0) and
/// 1.0 mm between each unit and the sleeve's inside (row A: about 1.8).
/// VF-4 (2026-11-29): radial and ulnar 1 mm further in again (x 27), so the skin can taper
/// to 88 x 70 at s 120 just distal of the bodies.
pub const SLOT_B: [[f64; 2]; 4] = [[27.0, 1.0], [-27.0, 1.0], [0.0, 19.4], [0.0, -17.4]];
/// The (x, y) of a diamond slot in station `s` (0 A, 1 B, 2 C).
pub fn slot_xy(slot: usize, s: usize) -> [f64; 2] {
    if s == 1 && slot < 4 { SLOT_B[slot] } else { SLOT[slot] }
}

/// Tendon lanes between the diamond slots (palmar radial, palmar ulnar, dorsal radial,
/// dorsal ulnar).
pub const LANE_NAMES: [&str; 4] = ["palmar_radial", "palmar_ulnar", "dorsal_radial", "dorsal_ulnar"];
pub const LANES: [[f64; 2]; 4] = [[21.5, -20.5], [-21.5, -20.5], [21.5, 22.5], [-21.5, 22.5]];

pub fn units(a: &Actuator) -> Vec<Unit> {
    let sz = station_z(a);
    let z = |s: usize| sz[s];
    let at = |slot: usize, s: usize| { let q = slot_xy(slot, s); [q[0], q[1], z(s)] };
    let ax = [0.0, 0.0, 1.0];
    vec![
        Unit { id: 1, name: "FDP2", muscle: "flexor digitorum profundus, index", place: "deep palmar layer, belly, radial", link: "radius", base: at(0, 1), axis: ax, looped: false, lane: Some(0) },
        Unit { id: 2, name: "FDP3", muscle: "flexor digitorum profundus, middle", place: "deep palmar layer, belly, centre", link: "radius", base: at(3, 1), axis: ax, looped: false, lane: Some(1) },
        Unit { id: 3, name: "FDP4", muscle: "flexor digitorum profundus, ring", place: "deep palmar layer, belly, ulnar", link: "radius", base: at(1, 1), axis: ax, looped: false, lane: Some(3) },
        Unit { id: 4, name: "FDP5", muscle: "flexor digitorum profundus, little", place: "deep palmar layer, proximal, ulnar (on the ulna)", link: "radius", base: at(1, 0), axis: ax, looped: false, lane: Some(1) },
        Unit { id: 5, name: "EDC", muscle: "extensor digitorum", place: "dorsal, proximal", link: "radius", base: at(2, 0), axis: ax, looped: false, lane: Some(3) },
        Unit { id: 6, name: "FPL", muscle: "flexor pollicis longus", place: "deep radial palmar, distal belly (on the radius)", link: "radius", base: at(4, 2), axis: ax, looped: false, lane: Some(0) },
        Unit { id: 7, name: "EPL", muscle: "extensor pollicis longus", place: "deep dorsal, mid-forearm", link: "radius", base: at(2, 1), axis: ax, looped: false, lane: Some(2) },
        Unit { id: 8, name: "OPP", muscle: "abductor pollicis longus with the opponens action (thumb CMC)", place: "deep dorsal radial, distal belly", link: "radius", base: at(5, 2), axis: ax, looped: true, lane: Some(3) },
        Unit { id: 9, name: "WFX", muscle: "flexor carpi radialis + ulnaris against extensor carpi radialis + ulnaris", place: "superficial palmar, proximal", link: "radius", base: at(3, 0), axis: ax, looped: true, lane: Some(0) },
        Unit { id: 10, name: "WDV", muscle: "extensor carpi radialis longus + flexor carpi radialis against extensor + flexor carpi ulnaris", place: "radial, proximal (the mobile wad)", link: "radius", base: at(0, 0), axis: ax, looped: true, lane: Some(2) },
        Unit { id: 12, name: "TAB", muscle: "abductor pollicis brevis against adductor pollicis (thumb CMC abduction, the second thumb base axis)", place: "dorsal, proximal, by the elbow (row D)", link: "radius", base: at(2, 3), axis: ax, looped: true, lane: Some(2) },
        Unit { id: 11, name: "PRO", muscle: "pronator teres / supinator", place: "at the elbow, on the pronation axis (elbow cap)", link: "elbow", base: add(PRO_A, scale(pro_axis(), PRO_OUTPUT_FROM_A - a.body_l())), axis: pro_axis(), looped: false, lane: None },
    ]
}

/// The PRO output face (where the frame hub couples) along the pronation axis from PRO_A.
pub const PRO_OUTPUT_FROM_A: f64 = -1.0;

/// A strand's spot at its idler: its lane spot; row C strands (no unit distal to them, and
/// the forearm narrows there) sit 5 mm further in, then where the lane ends (see lane_ends).
pub fn strand_spot(s: &Strand, u: &Unit, a: &Actuator) -> [f64; 2] {
    if is_row_c(u, a) { lane_end_spot(s.tendon, a) } else { strand_spot0(s, u, a) }
}

fn is_row_c(u: &Unit, a: &Actuator) -> bool {
    (u.base[2] - station_z(a)[2]).abs() < 1.0
}

fn strand_spot0(s: &Strand, u: &Unit, a: &Actuator) -> [f64; 2] {
    let p = lane_spot(s.lane, s.k);
    if is_row_c(u, a) {
        let d = unit([LANES[s.lane][0], LANES[s.lane][1], 0.0]);
        [p[0] - 5.0 * d[0], p[1] - 5.0 * d[1]]
    } else {
        p
    }
}

/// Lane guide tube (3.2 mm OD) inside the sleeve wall (SKIN_T 2 mm) with 0.2 mm to spare.
pub const LANE_INSET: f64 = 3.8;
/// Two lane tubes on one ray of a lane keep this much between centres.
pub const LANE_GAP: f64 = 3.4;
/// How far a row C spot may give way to an outer strand on its ray.
pub const ROW_C_GIVE: f64 = 0.0;

/// Where each strand leaves the bank (x, y at bank_end). VF-4 second pass (2026-11-29): the
/// skin narrows to 70 x 52 at s 60, so the lanes (laid out for the old 96 x 77 forearm) would
/// poke through it. Each spot moves in along its lane's direction just enough to sit
/// LANE_INSET inside the section there; spots on one ray of a lane stay LANE_GAP apart (the
/// inner one gives way). Rows A, B and D bend in from row C's base on; row C strands start
/// at the new spot (their idler moves with it).
pub fn lane_ends(a: &Actuator) -> Vec<(&'static str, [f64; 2])> {
    let us = units(a);
    let z = bank_end(a);
    let sec = section(z);
    let inside = |q: [f64; 2]| -> bool {
        ((q[0] - sec.x0).abs() / (sec.a - LANE_INSET)).powf(sec.n) + ((q[1] - sec.y0).abs() / (sec.b - LANE_INSET)).powf(sec.n) <= 1.0
    };
    // (tendon, lane, tangent offset, radial depth after the fit, row C)
    let mut rows: Vec<(&'static str, usize, f64, f64, bool)> = Vec::new();
    for s in strands() {
        let u = us.iter().find(|u| u.name == s.unit).unwrap();
        let p = strand_spot0(&s, u, a);
        let d = unit([LANES[s.lane][0], LANES[s.lane][1], 0.0]);
        let (r, t) = (p[0] * d[0] + p[1] * d[1], -p[0] * d[1] + p[1] * d[0]);
        let at = |r: f64| [r * d[0] - t * d[1], r * d[1] + t * d[0]];
        let mut rr = r;
        while !inside(at(rr)) && rr > r - 15.0 {
            rr -= 0.05;
        }
        rows.push((s.tendon, s.lane, t, rr, is_row_c(u, a)));
    }
    // Outermost first on each ray; an inner spot keeps LANE_GAP below the one outside it. A
    // row C spot carries its idler right by its own spool (0.9 mm in already touches it), so
    // it gives way at most ROW_C_GIVE; the outer strand stops short instead (EDC: its cord
    // still clears the sleeve's inside by about 0.3 mm).
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&i, &j| rows[j].3.partial_cmp(&rows[i].3).unwrap());
    for (n, &i) in order.iter().enumerate() {
        for &j in &order[..n] {
            if rows[j].1 == rows[i].1 && (rows[j].2 - rows[i].2).abs() < 1.0 {
                let want = rows[i].3.min(rows[j].3 - LANE_GAP);
                let lim = rows[i].3 - ROW_C_GIVE;
                if rows[i].4 && want < lim {
                    rows[i].3 = lim;
                    rows[j].3 = lim + LANE_GAP;
                } else {
                    rows[i].3 = want;
                }
            }
        }
    }
    rows.iter()
        .map(|&(n, l, t, r, _)| {
            let d = unit([LANES[l][0], LANES[l][1], 0.0]);
            (n, [r * d[0] - t * d[1], r * d[1] + t * d[0]])
        })
        .collect()
}

pub fn lane_end_spot(tendon: &str, a: &Actuator) -> [f64; 2] {
    lane_ends(a).into_iter().find(|e| e.0 == tendon).unwrap().1
}

/// Spots in a lane: k = -1, 0, +1 along the skin tangent, 3 = inward.
pub fn lane_spot(lane: usize, k: i32) -> [f64; 2] {
    let c = LANES[lane];
    let d = unit([c[0], c[1], 0.0]);
    let t = [-d[1], d[0]];
    match k {
        3 => [c[0] - 4.0 * d[0], c[1] - 4.0 * d[1]],
        _ => [c[0] + 4.2 * k as f64 * t[0], c[1] + 4.2 * k as f64 * t[1]],
    }
}

/// Idler wheels: MR63ZZ (3 x 6 x 2.5 mm) on a 3 mm dowel; the tendon arrives level from the
/// spool and leaves along +z at its lane spot.
pub const IDLER_R: f64 = 3.0;

#[derive(Clone, Debug)]
pub struct Idler {
    pub name: String,
    pub centre: V3,
    pub axis: V3,
    /// The tendon arrives along `u` (level) and leaves along +z.
    pub u: V3,
}

/// Every strand of the forearm: (tendon name, unit, lane, spot k, spool side for loops).
pub struct Strand {
    pub tendon: &'static str,
    pub unit: &'static str,
    pub lane: usize,
    pub k: i32,
    /// +1 / -1: which tangent of the spool (wound one way or the other).
    pub side: f64,
    /// Where it leaves the bank toward the wrist (hand frame), and the eyelet.
    pub eyelet: V3,
}

pub fn strands() -> Vec<Strand> {
    let e = EYELET_Z;
    vec![
        Strand { tendon: "fdp_index", unit: "FDP2", lane: 0, k: 3, side: 1.0, eyelet: [4.5, -11.0, e] },
        Strand { tendon: "fdp_middle", unit: "FDP3", lane: 1, k: 3, side: -1.0, eyelet: [0.8, -11.0, e] },
        Strand { tendon: "fdp_ring", unit: "FDP4", lane: 3, k: -1, side: 1.0, eyelet: [-2.9, -11.0, e] },
        Strand { tendon: "fdp_little", unit: "FDP5", lane: 1, k: -1, side: 1.0, eyelet: [-6.6, -11.0, e] },
        Strand { tendon: "fpl", unit: "FPL", lane: 0, k: 0, side: 1.0, eyelet: [8.2, -11.5, e] },
        Strand { tendon: "wfx_flexor", unit: "WFX", lane: 0, k: -1, side: 1.0, eyelet: [0.0, -15.0, e] },
        Strand { tendon: "wfx_extensor", unit: "WFX", lane: 0, k: 1, side: -1.0, eyelet: [-4.0, 16.0, e] },
        Strand { tendon: "wdv_radial", unit: "WDV", lane: 2, k: -1, side: 1.0, eyelet: [24.0, 0.0, e] },
        Strand { tendon: "wdv_ulnar", unit: "WDV", lane: 2, k: 1, side: -1.0, eyelet: [-24.0, 0.0, e] },
        Strand { tendon: "edc", unit: "EDC", lane: 3, k: 1, side: 1.0, eyelet: [0.0, 0.0, 0.0] },
        Strand { tendon: "epl", unit: "EPL", lane: 2, k: 3, side: 1.0, eyelet: [10.5, 15.0, e] },
        Strand { tendon: "opp_opponens", unit: "OPP", lane: 3, k: 1, side: 1.0, eyelet: [21.0, 7.0, e] },
        Strand { tendon: "opp_reposition", unit: "OPP", lane: 3, k: -1, side: -1.0, eyelet: [19.0, 10.0, e] },
        Strand { tendon: "tab_abductor", unit: "TAB", lane: 2, k: 0, side: 1.0, eyelet: [14.0, 11.0, e] },
        Strand { tendon: "tab_adductor", unit: "TAB", lane: 3, k: 3, side: -1.0, eyelet: [16.5, 13.5, e] },
    ]
}

/// Whiffletree (EDC): the unit's line ends on a steel ring; the second level rings feed
/// index + middle and ring + little. Fixed reference sites for the MuJoCo pulley branches.
pub fn whiffle_z(a: &Actuator) -> f64 {
    bank_end(a) + 12.0
}
pub const WHIFFLE_XY: [f64; 2] = [-4.0, 14.5];
/// Extensor tendon x at the retinaculum, index to little.
pub const EXT_X: [f64; 4] = [6.5, 2.0, -2.5, -7.0];

/// Spool exit tangent point and the idler for a strand.
pub fn strand_geometry(s: &Strand, u: &Unit, a: &Actuator) -> (V3, Idler) {
    let sc = u.spool_centre(a);
    let spot = strand_spot(s, u, a);
    // Leaves +z at the spot; the wheel centre is IDLER_R back along the incoming direction
    // and IDLER_R above the spool plane.
    let to = [spot[0] - sc[0], spot[1] - sc[1], 0.0];
    let d = norm(to);
    let dir = unit(to);
    // Tangent from the spool circle toward the wheel's bottom point (about the spot): the
    // strand leaves the spool on side `s.side`.
    let sr = u.spool_r(a);
    let al = (sr / d).asin();
    let ang = dir[1].atan2(dir[0]) + s.side * al;
    let uvec = [ang.cos(), ang.sin(), 0.0];
    // Tangent point on the spool: perpendicular to u on the `side`.
    let n = [-uvec[1] * s.side, uvec[0] * s.side, 0.0];
    let tp = add(sc, scale(n, -sr));
    let tp = [tp[0], tp[1], sc[2]];
    let centre = [spot[0] - IDLER_R * uvec[0], spot[1] - IDLER_R * uvec[1], sc[2] + IDLER_R];
    let axis = unit(cross(uvec, [0.0, 0.0, 1.0]));
    (tp, Idler { name: format!("idler_{}", s.tendon), centre, axis, u: uvec })
}

pub fn idlers(a: &Actuator) -> Vec<Idler> {
    let us = units(a);
    strands().iter().map(|s| strand_geometry(s, us.iter().find(|u| u.name == s.unit).unwrap(), a).1).collect()
}

/// The lane route of a strand through the stations after its own: (x, y) stays at its spot.
fn lane_sites<'a>(r: Route<'a>, s: &Strand, u: &Unit, a: &Actuator) -> Route<'a> {
    let us = units(a);
    let st = station_z(a).iter().position(|z| (z - u.base[2]).abs() < 1.0).unwrap_or(0);
    let (tp, idl) = strand_geometry(s, u, a);
    let spot = strand_spot(s, u, a);
    let _ = us;
    let mut r = r
        .site(&format!("{}_spool", s.tendon), "radius", tp)
        .wrap(&format!("{}_idler", s.tendon), "radius", idl.centre, idl.axis, IDLER_R, sub(scale(idl.u, 1.0), [0.0, 0.0, 1.0]));
    // Lane: one site after the idler and one at the end of the bank.
    r = r.site(&format!("{}_lane_{}", s.tendon, st), "radius", [spot[0], spot[1], idl.centre[2] + 4.0]);
    let end = lane_end_spot(s.tendon, a);
    if norm([end[0] - spot[0], end[1] - spot[1], 0.0]) > 0.01 {
        // Straight past row C's units, then in toward the narrower distal forearm.
        r = r.site(&format!("{}_lane_bend", s.tendon), "radius", [spot[0], spot[1], station_z(a)[2]]);
    }
    r.site(&format!("{}_lane_end", s.tendon), "radius", [end[0], end[1], bank_end(a)])
}

// ---------------------------------------------------------------- tendon routes

pub fn finger_sites<'a>(r: Route<'a>, n: &str, d: &Digit, flexor: bool) -> Route<'a> {
    let (px, md, ds) = (format!("{n}_proximal"), format!("{n}_middle"), format!("{n}_distal"));
    let x = [1.0, 0.0, 0.0];
    if flexor {
        r.wrap_local("A1", &px, [0.0; 3], x, 9.0, [0.0, -1.0, 0.0])
            .site_local("A2_in", &px, [0.0, -6.8, 8.0])
            .site_local("A2_out", &px, [0.0, -6.8, d.pp - 8.5])
            .wrap_local("A3", &md, [0.0; 3], x, 6.6, [0.0, -1.0, 0.0])
            .site_local("A4_in", &md, [0.0, -5.6, 6.0])
            .site_local("A4_out", &md, [0.0, -5.6, d.mp - 6.5])
            .wrap_local("DIP_palmar", &ds, [0.0; 3], x, 4.6, [0.0, -1.0, 0.0])
            .site_local("insertion", &ds, [0.0, -4.2, 5.5])
    } else {
        r.wrap_local("hood_arc", &px, [0.0; 3], x, 8.0, [0.0, 1.0, 0.0])
            .site_local("ext_in", &px, [0.0, 6.6, 7.0])
            .site_local("ext_out", &px, [0.0, 6.2, d.pp - 8.0])
            .wrap_local("PIP_dorsal_drum", &md, [0.0; 3], x, 6.4, [0.0, 1.0, 0.0])
            .site_local("central_slip", &md, CENTRAL_SLIP)
    }
}

pub fn tendons(m: &Model, a: &Actuator) -> Vec<Tendon> {
    let homes = m.poses(&zero());
    let us = units(a);
    let st = strands();
    let strand = |name: &str| st.iter().find(|s| s.tendon == name).unwrap();
    let unit_of = |s: &Strand| us.iter().find(|u| u.name == s.unit).unwrap().clone();
    let x = [1.0, 0.0, 0.0];
    let mut out = Vec::new();
    fn roof<'a>(r: Route<'a>, tx: f64) -> Route<'a> {
        let x = [1.0, 0.0, 0.0];
        // Carpal tunnel at the wrist flexion axis (sim item 16): the flexors run over the
        // through flexion rod (4 mm steel, coaxial with wrist_flex), from the eyelet up to
        // the rod and down to the palm, so over the whole wrist range their moment arm is the
        // rod radius (2 mm): the grip no longer flexes the wrist.
        r.wrap("wrist_axis_rod", "radius", [tx, 0.0, 0.0], x, 0.5 * FLEX_ROD_D, [0.0, 0.906, 0.423])
    }
    fn dorsal<'a>(r: Route<'a>, tx: f64) -> Route<'a> {
        r.wrap("dorsal_carpal_rod", "carpus", [tx, DORSAL_ROD[0], DORSAL_ROD[1]], [1.0, 0.0, 0.0], 1.5, [0.0, 1.0, 0.0])
    }
    // Flexor digitorum profundus, one per finger.
    for (fi, d) in FINGERS.iter().enumerate() {
        let n = d.name;
        let s = strand(&format!("fdp_{n}"));
        let u = unit_of(s);
        let kn = homes[&format!("{n}_knuckle")];
        let mut r = lane_sites(Route::new(&homes), s, &u, a);
        let sz = sea_z(a);
        r = r.site("sea_in", "radius", [sea_x(s.tendon), SEA_Y, sz[0]]).site("sea_out", "radius", [sea_x(s.tendon), SEA_Y, sz[1]]).site("tunnel_entrance", "radius", s.eyelet);
        r = roof(r, s.eyelet[0]);
        let px = s.eyelet[0] * 1.15;
        r = r.site("tunnel_exit", "palm", [px, TUNNEL_EXIT_Y, PALM_ENTRY_Z]);
        r = r.site("palm_channel", "palm", kn.point([0.0, -9.5, -26.0]));
        r = r.site("A1_mouth", "palm", kn.point([0.0, -10.0, -9.0]));
        r = finger_sites(r, n, d, true);
        out.push(Tendon {
            name: format!("fdp_{n}"),
            unit: Some(s.unit.into()),
            role: "flexor: flexes MCP, PIP and DIP (through the ORL) of one finger".into(),
            branches: vec![Branch { elems: r.done(), divisor: 1.0 }],
            sea_k: Some(SEA_K_N_PER_MM),
            note: format!("PTFE-lined palm channel and A1 to A4 pulleys; series elastic at the spool exit; {} finger", ["index", "middle", "ring", "little"][fi]),
        });
    }
    // EDC: one unit, whiffletree of two steel ring levels: MuJoCo pulley branches, root
    // branch divisor 1, each finger branch divisor 4 (a quarter of the travel, a quarter of
    // the tension).
    {
        let s = strand("edc");
        let u = unit_of(s);
        let root = lane_sites(Route::new(&homes), s, &u, a).site("whiffletree", "radius", [WHIFFLE_XY[0], WHIFFLE_XY[1], whiffle_z(a)]).done();
        let mut branches = vec![Branch { elems: root, divisor: 1.0 }];
        for (fi, d) in FINGERS.iter().enumerate() {
            let n = d.name;
            let kn = homes[&format!("{n}_knuckle")];
            let ex = EXT_X[fi];
            let mut r = Route::new(&homes).site("whiffletree", "radius", [WHIFFLE_XY[0], WHIFFLE_XY[1], whiffle_z(a)]).site("retinaculum", "radius", [ex, 15.5, EYELET_Z]);
            r = dorsal(r, ex);
            r = r.site("dorsal_entry", "palm", [ex * 1.3, 12.0, PALM_ENTRY_Z]);
            r = r.site("dorsal_channel", "palm", kn.point([0.0, 9.0, -28.0]));
            r = r.wrap("sagittal_pin", "palm", kn.point([0.0, 8.2, -9.0]), kn.vector(x), 1.5, kn.vector([0.0, 1.0, 0.0]));
            r = r.site("hood_entry", "palm", kn.point([0.0, 9.5, -5.0]));
            r = finger_sites(r, n, d, false);
            branches.push(Branch { elems: r.done(), divisor: 4.0 });
        }
        out.push(Tendon {
            name: "edc".into(),
            unit: Some("EDC".into()),
            role: "extensor: extends MCP and PIP of all four fingers (DIP through the ORL)".into(),
            branches,
            sea_k: None,
            note: "two-level steel-ring whiffletree in the distal forearm; per-finger slack take-up spring (k 0.3 N/mm) at each ring".into(),
        });
    }
    // Thumb.
    let t_home = homes["thumb_metacarpal"];
    let cmc = homes["thumb_metacarpal"];
    {
        let s = strand("fpl");
        let u = unit_of(s);
        let sz = sea_z(a);
        let mut r = lane_sites(Route::new(&homes), s, &u, a).site("sea_in", "radius", [sea_x(s.tendon), SEA_Y, sz[0]]).site("sea_out", "radius", [sea_x(s.tendon), SEA_Y, sz[1]]).site("tunnel_entrance", "radius", s.eyelet);
        r = roof(r, s.eyelet[0]);
        r = r.site("tunnel_exit", "palm", [10.0, TUNNEL_EXIT_Y, PALM_ENTRY_Z]);
        r = r.site("thenar_channel", "palm", cmc.point([0.0, -7.5, -10.0]));
        r = r.wrap_local("CMC_palmar", "thumb_metacarpal", [0.0; 3], x, 7.0, [0.0, -1.0, 0.0]);
        r = r.site_local("mc_in", "thumb_metacarpal", [0.0, -6.5, 9.0]).site_local("mc_out", "thumb_metacarpal", [0.0, -6.5, THUMB.mc - 8.5]);
        r = r.wrap_local("MCP_palmar", "thumb_proximal", [0.0; 3], x, 7.5, [0.0, -1.0, 0.0]);
        // TP_FPL_Y deep in the proximal phalanx (sim item 21): the R 6 seats then stay 0.5 mm
        // inside the pad face; the MCP and IP moment arms stay those of the wraps.
        r = r.site_local("pp_in", "thumb_proximal", [0.0, TP_FPL_Y, 7.0]).site_local("pp_out", "thumb_proximal", [0.0, TP_FPL_Y, THUMB.pp - 7.5]);
        r = r.wrap_local("IP_palmar", "thumb_distal", [0.0; 3], thumb_ip_axis(), 5.5, [0.0, -1.0, 0.0]);
        r = r.site_local("insertion", "thumb_distal", [0.0, -4.5, 6.0]);
        out.push(Tendon { name: "fpl".into(), unit: Some("FPL".into()), role: "flexor: flexes thumb IP and MCP".into(), branches: vec![Branch { elems: r.done(), divisor: 1.0 }], sea_k: Some(SEA_K_N_PER_MM), note: "through the radial side of the carpal tunnel and the thenar channel".into() });
    }
    {
        let s = strand("epl");
        let u = unit_of(s);
        let mut r = lane_sites(Route::new(&homes), s, &u, a).site("bank_to_retinaculum", "radius", [s.eyelet[0], 17.0, bank_end(a) + 5.0]).site("retinaculum", "radius", s.eyelet);
        // Over the dorsal rod 1.8 mm inside the radial ear (x 10.2 to 13.6): at the eyelet's
        // x 10.5 the strand ran through the ear itself (FEA carpus SF 0.31 there).
        r = dorsal(r, 8.4);
        r = r.site("dorsal_entry", "palm", [13.0, 12.0, PALM_ENTRY_Z]);
        r = r.site("thumb_dorsal_channel", "palm", cmc.point([0.0, 9.0, -9.0]));
        r = r.wrap_local("CMC_dorsal", "thumb_metacarpal", [0.0; 3], x, 7.0, [0.0, 1.0, 0.0]);
        r = r.site_local("mc_in", "thumb_metacarpal", [0.0, 6.5, 9.0]).site_local("mc_out", "thumb_metacarpal", [0.0, 6.5, THUMB.mc - 7.0]);
        r = r.wrap_local("mc_head_pin", "thumb_metacarpal", [0.0, 7.5, THUMB.mc - 3.0], x, 1.5, [0.0, 1.0, 0.0]);
        r = r.wrap_local("MCP_dorsal", "thumb_proximal", [0.0; 3], x, 8.0, [0.0, 1.0, 0.0]);
        r = r.site_local("pp_in", "thumb_proximal", [0.0, 6.3, 7.0]).site_local("pp_out", "thumb_proximal", [0.0, 6.0, THUMB.pp - 7.0]);
        r = r.wrap_local("IP_dorsal_drum", "thumb_distal", [0.0; 3], thumb_ip_axis(), 6.0, [0.0, 1.0, 0.0]);
        r = r.site_local("insertion", "thumb_distal", [0.0, 5.6, 3.0]);
        out.push(Tendon { name: "epl".into(), unit: Some("EPL".into()), role: "extensor: extends thumb IP, MCP and CMC".into(), branches: vec![Branch { elems: r.done(), divisor: 1.0 }], sea_k: None, note: "turns round a steel pin at Lister's tubercle (the retinaculum eyelet)".into() });
    }
    // OPP: one spool, two strands round a drum on the metacarpal base (the CMC pin axis).
    for (k, (tname, side)) in [("opp_opponens", -1.0), ("opp_reposition", 1.0)].iter().enumerate() {
        let s = strand(tname);
        let u = unit_of(s);
        let mut r = lane_sites(Route::new(&homes), s, &u, a).site("bank_to_wrist", "radius", [s.eyelet[0], s.eyelet[1] + 4.0, bank_end(a) + 5.0]).site("first_compartment", "radius", s.eyelet);
        r = r.site("radial_entry", "palm", [21.0 - 2.0 * k as f64, 7.0, PALM_ENTRY_Z]);
        // Redirect pins in the palm on either side of the drum.
        r = r.site("redirect_pin", "palm", t_home.point([-8.0, side * 12.0, -10.0]));
        r = r.wrap_local("cmc_drum", "thumb_metacarpal", [-8.0, 0.0, 0.0], x, 7.0, [0.0, *side, 0.0]);
        r = r.site_local("drum_anchor", "thumb_metacarpal", [-8.0, side * 2.0, 6.8]);
        out.push(Tendon {
            name: tname.to_string(),
            unit: Some("OPP".into()),
            role: if k == 0 { "thumb CMC opposition (flexion across the palm)".into() } else { "thumb CMC reposition (APL side)".into() },
            branches: vec![Branch { elems: r.done(), divisor: 1.0 }],
            sea_k: None,
            note: "closed loop from one spool round a 7 mm drum on the metacarpal base".into(),
        });
    }
    // TAB: one spool, two strands round the trapezium drum (the abduction pin axis, y of the
    // thumb_cmc frame), in two grooves 4.65 mm either side of the trapezium bar.
    for (k, (tname, side)) in [("tab_abductor", -1.0f64), ("tab_adductor", 1.0f64)].iter().enumerate() {
        let s = strand(tname);
        let u = unit_of(s);
        let yg = TAB_GROOVE_Y * side;
        let entry = if k == 0 { [14.0, 8.0, PALM_ENTRY_Z] } else { [16.5, 11.0, PALM_ENTRY_Z] };
        let mut r = lane_sites(Route::new(&homes), s, &u, a).site("bank_to_wrist", "radius", [s.eyelet[0], s.eyelet[1] + 4.0, bank_end(a) + 5.0]).site("first_compartment", "radius", s.eyelet);
        r = r.site("radial_entry", "palm", entry);
        // Channel end in the palm, on the drum's tangent line 6.4 mm before the tangent point.
        let c45 = std::f64::consts::FRAC_1_SQRT_2;
        let tp = [-side * c45 * TAB_DRUM_R, yg, side * c45 * TAB_DRUM_R];
        let ch = homes["thumb_cmc"].point([tp[0] - 6.4 * c45, yg, tp[2] - 6.4 * c45]);
        if k == 0 {
            r = r.site("tab_channel", "palm", ch);
        } else {
            // Adductor: the channel end 6.4 mm before the tangent point lies inside the thumb
            // metacarpal's sweep (no palm can hold it, FEA SF 0). The strand turns instead
            // on a 3 mm steel redirect pin where its channel leaves solid palm (45 % of the
            // way from the entry), in a rib outside the sweep (parts.rs), then runs free to
            // the drum: the drum lever (7 mm) is unchanged.
            let e = entry;
            let q = [e[0] + TAB_REDIRECT_T * (ch[0] - e[0]), e[1] + TAB_REDIRECT_T * (ch[1] - e[1]), e[2] + TAB_REDIRECT_T * (ch[2] - e[2])];
            r = r.site("tab_redirect", "palm", q);
        }
        // Tangent on the drum side `side` (x-z plane of thumb_cmc), anchor 165 deg further round.
        r = r.wrap_local("tab_drum", "thumb_cmc", [0.0, yg, 0.0], [0.0, 1.0, 0.0], TAB_DRUM_R, [-side * c45, 0.0, side * c45]);
        let ang: f64 = if *side > 0.0 { -30.0f64 } else { 120.0f64 };
        r = r.site_local("drum_anchor", "thumb_cmc", [TAB_DRUM_R * ang.to_radians().cos(), yg, TAB_DRUM_R * ang.to_radians().sin()]);
        out.push(Tendon {
            name: tname.to_string(),
            unit: Some("TAB".into()),
            role: if k == 0 { "thumb CMC abduction: swings the thumb out beside the palm (abductor pollicis)".into() } else { "thumb CMC adduction: brings the thumb back in front of the palm (adductor pollicis)".into() },
            branches: vec![Branch { elems: r.done(), divisor: 1.0 }],
            sea_k: None,
            note: "closed loop from one spool round a 7 mm drum on the trapezium (abduction pin)".into(),
        });
    }
    // Wrist pair.
    {
        let s = strand("wfx_flexor");
        let u = unit_of(s);
        let r = lane_sites(Route::new(&homes), s, &u, a).site("bank_to_tunnel", "radius", [0.0, -15.5, bank_end(a) + 5.0]).site("tunnel_entrance", "radius", s.eyelet).site("roof_rod_anchor", "carpus", [0.0, -14.6, ROOF_ROD[1]]);
        out.push(Tendon { name: "wfx_flexor".into(), unit: Some("WFX".into()), role: "wrist flexion (flexor carpi radialis + ulnaris)".into(), branches: vec![Branch { elems: r.done(), divisor: 1.0 }], sea_k: None, note: "anchored round the carpal roof rod (on the carpus: pure flexion, no deviation coupling)".into() });
        let s = strand("wfx_extensor");
        let u = unit_of(s);
        let r = lane_sites(Route::new(&homes), s, &u, a).site("bank_to_retinaculum", "radius", [-3.0, 17.5, bank_end(a) + 5.0]).site("retinaculum", "radius", s.eyelet).site("dorsal_rod_anchor", "carpus", [-9.0, DORSAL_ROD[0] - 1.4, DORSAL_ROD[1] - 1.0]);
        out.push(Tendon { name: "wfx_extensor".into(), unit: Some("WFX".into()), role: "wrist extension (extensor carpi radialis brevis + ulnaris)".into(), branches: vec![Branch { elems: r.done(), divisor: 1.0 }], sea_k: None, note: "anchored round the dorsal carpal rod".into() });
        for (tname, sx) in [("wdv_radial", 1.0), ("wdv_ulnar", -1.0)] {
            let s = strand(tname);
            let u = unit_of(s);
            let r = lane_sites(Route::new(&homes), s, &u, a).site("bank_to_wrist", "radius", [sx * 25.0, 2.0, bank_end(a) + 4.0]).site("eyelet", "radius", s.eyelet).site("palm_anchor", "palm", [sx * 24.0, 0.0, 15.0]);
            out.push(Tendon { name: tname.into(), unit: Some("WDV".into()), role: if sx > 0.0 { "wrist radial deviation".into() } else { "wrist ulnar deviation".into() }, branches: vec![Branch { elems: r.done(), divisor: 1.0 }], sea_k: None, note: "crosses the flexion axis line (no flexion coupling), anchored on the palm base".into() });
        }
    }
    // Oblique retinacular loops (passive): two crossed strands from a 3.15 mm groove on the
    // proximal phalanx head to a 4.5 mm groove on the distal base: DIP = 0.7 PIP.
    for d in FINGERS.iter() {
        let n = d.name;
        let (px, md, ds) = (format!("{n}_proximal"), format!("{n}_middle"), format!("{n}_distal"));
        let mut branches = Vec::new();
        for sgn in [1.0, -1.0] {
            let r = Route::new(&homes)
                .site_local("pip_groove", &px, [0.0, sgn * 3.15, d.pp - 0.8])
                .site_local("cross", &md, [0.0, 0.0, 0.5 * d.mp])
                .site_local("dip_groove", &ds, [0.0, -sgn * 4.5, 0.8]);
            branches.push(Branch { elems: r.done(), divisor: 1.0 });
        }
        out.push(Tendon {
            name: format!("orl_{n}"),
            unit: None,
            role: "oblique retinacular link: DIP = 0.7 PIP (passive crossed loop, 0.7 mm UHMWPE braid)".into(),
            branches,
            sea_k: None,
            note: "the loop is an equality constraint in the sim (q_dip = 0.7 q_pip); the strands are drawn for the render".into(),
        });
    }
    out
}

/// Muscle unit pull and speed summary at the spool.
pub fn unit_summary(a: &Actuator) -> serde_json::Value {
    serde_json::json!({
        "actuator": a,
        "peak_pull_n": a.pull_n(a.peak_nm),
        "continuous_pull_n": a.pull_n(a.cont_nm),
        "no_load_tendon_speed_mm_s": a.speed_mm_s(),
        "pro_output_peak_nm": a.peak_nm * a.ratio * 0.85,
        "pro_no_load_deg_s": a.no_load_rpm / a.ratio * 6.0,
    })
}

pub fn homes(m: &Model) -> BTreeMap<String, Pose> {
    m.poses(&zero())
}

// ---------------------------------------------------------------- unit leads (R5)

/// Unit leads (3 phase leads and one 6-way ribbon per unit, actuator.json), modelled as a
/// 4 mm round bundle per unit: from under the motor base along the gap below the row, out
/// to a corner of the bank (r LEAD_CORNER_R, clear of the tendon lanes), down past the rows
/// below, in to r LEAD_LOOP_R over the race plate and through its opening. On the elbow
/// side one bundle makes the pronation service loop (an arc at r LEAD_LOOP_R, 270 deg, over
/// the fans) and drops to the driver bay roof.
pub const LEAD_R: f64 = 2.0;
/// Depth of the leads' run under their motor base (between the base and the spool screw
/// heads of the row below, 0.5 mm clear of each).
pub const LEAD_GAP_DROP: f64 = 2.5;
/// FPL depth in the thumb proximal phalanx (link frame y, sim item 21): the liner (PTFE_R
/// 1.15) plus the 0.8 mm roof the FEA reads stays inside parts::TP_SEAT_Y with 0.25 mm spare.
pub const TP_FPL_Y: f64 = -5.2;
pub const LEAD_CORNER_R: f64 = 33.5;
/// 24 since the race shrank 4 mm (VF-4, 2026-11-29): the loop passes the race plate opening.
pub const LEAD_LOOP_R: f64 = 24.0;
pub const LEAD_LOW_Z: f64 = -266.0;
pub const LEAD_LOOP_Z: f64 = -278.0;
pub const BUNDLE_R: f64 = 3.0;
/// Elbow-side bundle drop, hand frame x (ulnar side, clear of the fans and the gland).
pub const BUNDLE_DROP_ANGLE_DEG: f64 = 180.0;

/// Corner of the bank for a unit's lead: 10 deg off the lane diagonal (away from the lane's
/// tendons), on the unit's side.
fn corner_deg(slot: usize, row: usize) -> f64 {
    match (slot, row) {
        (0, _) => 55.0,
        (1, _) => 125.0,
        (2, 0) => 55.0,
        (2, _) => 125.0,
        (3, 0) => 305.0,
        (3, _) => 235.0,
        (4, _) => 305.0,
        (6, _) => 125.0,
        _ => 235.0,
    }
}

fn polar(r: f64, deg: f64, z: f64) -> V3 {
    let t = deg.to_radians();
    [r * t.cos(), r * t.sin(), z]
}

/// One polyline (hand frame, home) per forearm unit: (unit name, points).
pub fn unit_leads(a: &Actuator) -> Vec<(&'static str, Vec<V3>)> {
    let sz = station_z(a);
    units(a)
        .into_iter()
        .filter(|u| u.link == "radius")
        .map(|u| {
            let row = sz.iter().position(|z| (z - u.base[2]).abs() < 1.0).unwrap_or(0);
            let slot = (0..7).position(|k| { let s = slot_xy(k, row); (s[0] - u.base[0]).abs() < 0.1 && (s[1] - u.base[1]).abs() < 0.1 }).unwrap_or(0);
            let deg = corner_deg(slot, row);
            let mut pts = Vec::new();
            if row == 3 {
                pts.push([u.base[0], u.base[1], LEAD_LOW_Z]);
            } else {
                // 2.5 mm under the motor base, not mid gap (VF-4 viaform-report: at mid gap the
                // 4 mm lead ran 1 mm into the M3 head on the spool of the unit below, whose top
                // is 5 mm under this base).
                let zg = u.base[2] - LEAD_GAP_DROP;
                pts.push([u.base[0], u.base[1], zg]);
                // The FPL lead runs 1 mm further in (the forearm tapers over its corner); the
                // others keep the corner radius, clear of the wrist idler bearings.
                // Row C leads (FPL, OPP) start at s 111 where the skin tapers to 85 x 67 since
                // VF-4 (2026-11-29): they leave 2.5 mm further in and reach r 32.5 (the old FPL
                // corner, clear of the row A idlers) 16 mm proximal.
                if row == 2 {
                    pts.push(polar(LEAD_CORNER_R - 2.5, deg, zg));
                    pts.push(polar(LEAD_CORNER_R - 1.0, deg, zg - 16.0));
                    pts.push(polar(LEAD_CORNER_R - 1.0, deg, LEAD_LOW_Z));
                } else {
                    pts.push(polar(LEAD_CORNER_R, deg, zg));
                    pts.push(polar(LEAD_CORNER_R, deg, LEAD_LOW_Z));
                }
            }
            pts.push(polar(LEAD_LOOP_R, deg, LEAD_LOW_Z));
            pts.push(polar(LEAD_LOOP_R, deg, LEAD_LOOP_Z));
            (u.name, pts)
        })
        .collect()
}

/// Elbow-side bundle: the service loop arc from 45 deg to 315 deg through 180 deg, then the
/// drop at 180 deg to the driver bay roof (z `roof_z`).
pub fn elbow_bundle(roof_z: f64) -> (Vec<V3>, Vec<V3>) {
    let arc: Vec<V3> = (0..=18).map(|i| polar(LEAD_LOOP_R, 45.0 + 15.0 * i as f64, LEAD_LOOP_Z)).collect();
    let drop = vec![polar(LEAD_LOOP_R, BUNDLE_DROP_ANGLE_DEG, LEAD_LOOP_Z), polar(LEAD_LOOP_R, BUNDLE_DROP_ANGLE_DEG, roof_z)];
    (arc, drop)
}

pub fn polyline_len(p: &[V3]) -> f64 {
    p.windows(2).map(|w| norm(sub(w[1], w[0]))).sum()
}
