//! The forearm (SPEC revision R2): a grown PETG spine holding 11 STS3215 flexion servos and 5
//! SC09 abduction servos in two rows, the 2 wrist STS3215, the wrist fork, the carrier board
//! and the base flange; the wrist cross, the two-groove spools (one design per servo kind),
//! the two sheath stop bars, the two wrist horn arms and four Voronoi covers. Hand frame (the
//! forearm link).

use std::sync::Arc;

use crate::geom::*;
use crate::model::*;
use crate::parts::*;
use crate::sdf::*;
use crate::voronoi::Lattice;

/// Servo kinds in the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Feetech STS3215 (flexion): 45.2 x 24.7 x 35 mm, shaft along x (outward).
    Sts,
    /// Feetech SCS0009 (abduction): 23.2 x 12.0 x 25.5 mm, shaft along x (outward).
    Sc09,
}

/// Every row servo shares one shaft height, so a stop bar runs straight over a row.
pub const SHAFT_Y: f64 = 8.0;
/// The first bay's wrist-side face; bays run toward the elbow.
pub const ROW_TOP: f64 = -104.0;
/// The spine is printed in two halves (it is longer than a 256 bed's diagonal allows); they
/// bolt through a 10 mm double bulkhead after the third flexion bay of each row.
pub const SPLIT_AFTER: usize = 3;
pub const SPLIT_GAP: f64 = 10.0;
pub const SPLIT_Z: f64 = ROW_TOP - SPLIT_AFTER as f64 * 27.9 - 0.5 * SPLIT_GAP;
/// Bulkhead bolts (x, y): ISO 4762 M3 from the wrist half into nut traps in the elbow half.
pub const SPLIT_BOLTS: [[f64; 2]; 4] = [[44.0, SHAFT_Y], [-44.0, SHAFT_Y], [16.0, -28.0], [-16.0, -28.0]];

impl Kind {
    /// Body across the forearm, from the web (x0) to the shaft face (x1), for the radial row.
    pub fn body_x(self) -> [f64; 2] {
        match self {
            Kind::Sts => [2.0, 37.0],
            Kind::Sc09 => [2.5, 28.0],
        }
    }
    /// Body along y (the shaft sits near the dorsal end).
    pub fn body_y(self) -> [f64; 2] {
        match self {
            Kind::Sts => [SHAFT_Y - 33.8, SHAFT_Y + 11.4],
            Kind::Sc09 => [SHAFT_Y - 17.4, SHAFT_Y + 5.8],
        }
    }
    /// Body thickness along the forearm, and the bay pitch.
    pub fn thick(self) -> f64 {
        match self {
            Kind::Sts => 24.7,
            Kind::Sc09 => 12.0,
        }
    }
    pub fn pitch(self) -> f64 {
        match self {
            Kind::Sts => 27.9,
            Kind::Sc09 => 18.0,
        }
    }
    /// Horn face (spool seat) across the forearm.
    pub fn spool_face_x(self) -> f64 {
        match self {
            Kind::Sts => 40.0,
            Kind::Sc09 => 28.6,
        }
    }
    /// Groove centres from the horn face.
    pub fn grooves(self) -> [f64; 2] {
        match self {
            Kind::Sts => [3.8, 6.6],
            Kind::Sc09 => [2.2, 5.0],
        }
    }
    pub fn spool_len(self) -> f64 {
        match self {
            Kind::Sts => 8.0,
            Kind::Sc09 => 7.2,
        }
    }
    pub fn part(self) -> &'static str {
        match self {
            Kind::Sts => "spool_sts3215",
            Kind::Sc09 => "spool_sc09",
        }
    }
}

/// SC09 ear seat (the ears' lower face) and the ear screw holes' y.
pub const SC09_EAR_X: f64 = 18.5;
pub const SC09_EAR_HOLES_Y: [f64; 2] = [SHAFT_Y + 8.1, SHAFT_Y - 19.7];
pub const FLANGE_R: f64 = 8.7;
/// STS3215 output horn disc (aluminium, supplied) radius.
pub const STS_HORN_R: f64 = 11.0;
/// Wrist ST3215 bays: W1 (wrist_flex, shaft +Y) radial, W2 (wrist_dev, shaft -Y) ulnar.
pub const ST_X: [f64; 2] = [1.8, 26.5];
pub const ST_Y: f64 = 17.5;
pub const ST_Z: [f64; 2] = [-96.0, -50.8];
pub const ST_SHAFT_Z: f64 = -62.2;
pub const HORN_TOP: f64 = 6.0;
pub const W1_ARM: f64 = 20.0;
pub const W2_ARM: f64 = 15.0;
/// Ball stud on the cross (W1) and on the palm (W2), hand frame at home.
pub const W1_LEVER_BALL: V3 = [0.0, 20.0, -4.0];
pub const W2_LEVER_BALL: V3 = [-31.0, 0.0, 0.0];
/// PCB: board back face plane (its parts hang palmar) and the outline along z and x.
pub const PCB_BACK_Y: f64 = -31.0;
pub const PCB_Z: [f64; 2] = [-302.0, -212.0];
pub const PCB_X: [f64; 2] = [-30.0, 30.0];
pub const SPINE_Z: [f64; 2] = [-326.0, -14.0];
/// Sheath seats in the stop bars (R3, C5): the steel spring (3.2 mm) bears on a 3.4 mm
/// counterbore 2 mm deep, the PTFE liner (2 mm) goes on 2 mm more, then the tendon's hole.
pub const SPRING_SEAT_D: f64 = 3.4;
pub const LINER_SEAT_D: f64 = 2.1;
/// Stop bars: over each row, a sheath seat over each spool exit.
pub const BAR_Y: [f64; 2] = [21.5, 26.5];
pub const BAR_X: [f64; 2] = [12.0, 49.0];
/// Two 40 x 40 x 10 mm 5 V fans (R3, D3) in the palmar cover under the flexion rows, blowing
/// into the bays: centre (x, z) and the fan's palmar face y.
pub const FANS: [[f64; 2]; 2] = [[21.0, -136.0], [-21.0, -136.0]];
pub const FAN_Y: f64 = -38.6;
pub const FAN_SIZE: f64 = 40.0;
pub const FAN_T: f64 = 10.0;
pub const FAN_HOLE: f64 = 16.0;
/// Cover tabs at the seam (y = 2): z stations and how far out they reach.
pub const TAB_Z: [f64; 3] = [SPINE_Z[0] + 8.0, -100.0, -30.0];
pub fn tab_x(z: f64) -> f64 {
    if z > -60.0 { 29.0 } else { 49.0 }
}

/// One tendon's run in the forearm (hand frame): the sheath end in the plate, the tendon's
/// exit on the plate's elbow face, the top of its guide hole in the stop bar and the tangent
/// point on its spool groove.
#[derive(Clone, Copy, Debug)]
pub struct TendonRun {
    pub id: u32,
    pub groove: usize,
    pub row: f64,
    pub seat: V3,
    pub exit: V3,
    pub guide: V3,
    pub spool: V3,
}

/// Every flexion and abduction tendon's run in the forearm: the sheath ends in its stop bar
/// seat right over the spool exit and the tendon drops straight onto the groove.
pub fn tendon_runs() -> Vec<TendonRun> {
    let mut out = Vec::new();
    for b in bays() {
        for (g, e) in b.spool_exits().iter().enumerate() {
            out.push(TendonRun {
                id: b.id,
                groove: g,
                row: b.row,
                seat: [e[0], BAR_Y[0] + 2.0, e[2]],
                exit: [e[0], BAR_Y[0], e[2]],
                guide: [e[0], BAR_Y[1], e[2]],
                spool: *e,
            });
        }
    }
    out
}

/// One servo bay in a row.
#[derive(Clone, Copy, Debug)]
pub struct Bay {
    pub id: u32,
    pub kind: Kind,
    /// +1 radial, -1 ulnar.
    pub row: f64,
    /// Bay centre along the forearm.
    pub z: f64,
}

/// Rows from the wrist end: the flexion STS3215 first, then the abduction SC09. Radial: index,
/// middle abduction and thumb; ulnar: middle flexion, ring and little (as the palm's sheath
/// clusters).
pub fn bays() -> Vec<Bay> {
    let rows: [(f64, [&[u32]; 2]); 2] = [(1.0, [&[2, 3, 13, 15, 16], &[1, 4, 14]]), (-1.0, [&[5, 6, 8, 9, 11, 12], &[7, 10]])];
    let mut v = Vec::new();
    for (row, [sts, sc]) in rows {
        let mut top = ROW_TOP;
        let mut n = 0;
        for (kind, ids) in [(Kind::Sts, sts), (Kind::Sc09, sc)] {
            for id in ids {
                if n == SPLIT_AFTER {
                    top -= SPLIT_GAP;
                }
                n += 1;
                let gap = kind.pitch() - kind.thick();
                v.push(Bay { id: *id, kind, row, z: top - 0.5 * gap - 0.5 * kind.thick() });
                top -= kind.pitch();
            }
        }
    }
    v
}

pub fn bay_of(id: u32) -> Bay {
    *bays().iter().find(|b| b.id == id).unwrap_or_else(|| panic!("no bay for servo {id}"))
}

impl Bay {
    /// The body box (hand frame), with a clearance.
    pub fn body(&self, c: f64) -> Shape {
        let [x0, x1] = self.kind.body_x();
        let [y0, y1] = self.kind.body_y();
        let (a, b) = (self.row * x0, self.row * x1);
        let h = 0.5 * self.kind.thick();
        bx([a.min(b) - c, y0 - c, self.z - h - c], [a.max(b) + c, y1 + c, self.z + h + c])
    }
    /// Spool frame: z along the shaft (outward) from the horn face, x along +z hand.
    pub fn spool_pose(&self) -> Pose {
        let z = [self.row, 0.0, 0.0];
        let x = [0.0, 0.0, 1.0];
        let y = cross(z, x);
        Pose::from_axes(x, y, z, [self.row * self.kind.spool_face_x(), SHAFT_Y, self.z])
    }
    /// Where each tendon leaves its spool (going +Y): groove 0 (flexor) on the wrist side,
    /// groove 1 (extensor) on the elbow side.
    pub fn spool_exits(&self) -> [V3; 2] {
        let f = self.kind.spool_face_x();
        let g = self.kind.grooves();
        [[self.row * (f + g[0]), SHAFT_Y, self.z + SPOOL_R], [self.row * (f + g[1]), SHAFT_Y, self.z - SPOOL_R]]
    }
    /// Screw points holding the servo (hand frame): SC09 ears (along x into the ear seat),
    /// STS3215 case holes (along z through the bay ribs).
    pub fn screws(&self) -> Vec<(V3, V3)> {
        match self.kind {
            Kind::Sc09 => SC09_EAR_HOLES_Y.iter().map(|y| ([self.row * SC09_EAR_X, *y, self.z], [self.row, 0.0, 0.0])).collect(),
            Kind::Sts => {
                let h = 0.5 * self.kind.thick();
                let mut v = Vec::new();
                for s in [-1.0, 1.0] {
                    for (x, y) in [(10.0, SHAFT_Y - 26.0), (10.0, SHAFT_Y + 4.0)] {
                        v.push(([self.row * x, y, self.z + s * h], [0.0, 0.0, s]));
                    }
                }
                v
            }
        }
    }
}

/// Last bay's elbow-side face over both rows.
pub fn rows_end() -> f64 {
    bays().iter().map(|b| b.z - 0.5 * b.kind.pitch()).fold(0.0, f64::min)
}

/// The wrist cross (hand frame at home): flexion bore along x, deviation bore along y 6 mm
/// up, and the W1 lever to a ball stud boss.
pub fn cross_solid() -> Shape {
    let body = rbox([0.0, 0.0, 3.0], [8.9, 6.3, 9.0], 3.0);
    let arm = rbox([0.0, 12.0, -3.6], [3.4, 8.0, 2.4], 1.2);
    let boss = cylinder([-3.4, W1_LEVER_BALL[1], W1_LEVER_BALL[2]], [3.4, W1_LEVER_BALL[1], W1_LEVER_BALL[2]], 3.8);
    body.smooth_union(&arm, 2.0).smooth_union(&boss, 1.5)
}

pub fn cross_part() -> PartDef {
    let cuts = union(vec![
        cylinder([-12.0, 0.0, 0.0], [12.0, 0.0, 0.0], 0.5 * slip_bore()),
        cylinder([0.0, -10.0, DEV_OFFSET], [0.0, 10.0, DEV_OFFSET], 0.5 * slip_bore()),
        cylinder([-5.0, W1_LEVER_BALL[1], W1_LEVER_BALL[2]], [5.0, W1_LEVER_BALL[1], W1_LEVER_BALL[2]], 0.5 * M3_CLEAR),
    ]);
    PartDef {
        name: "wrist_cross".into(),
        link: "wrist_cross".into(),
        look: Look::Mech,
        material: "PETG",
        shape: cross_solid().minus(&cuts),
        res: 0.2,
        print: Pose::from_axes([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0; 3]).inverse(),
        print_note: "flexion bore vertical (round, it carries the hand's weight), the deviation bore horizontal (ream to 3.2); the lever arm lies in the layers".into(),
        grow: None,
        pins: vec![("wrist_flex".into(), 30.0)],
        screws: vec!["M3 ball stud (W1 pushrod) + ISO 10511 M3 nyloc nut".into()],
        qty: 1,
    }
}

/// The forearm fork's tines round the flexion pin (for carving the palm and the cross).
pub fn tines() -> Shape {
    let mut v = Vec::new();
    for s in [-1.0, 1.0] {
        let (x0, x1) = (s * 9.6, s * 15.0);
        let cap = cylinder([x0, 0.0, 0.0], [x1, 0.0, 0.0], 6.5);
        let web = rbox([0.5 * (x0 + x1), 0.0, -9.0], [2.7, 6.5, 9.0], 1.0);
        v.push(cap.smooth_union(&web, 1.5));
    }
    union(v)
}


/// The forearm's outer skin (hand frame): wide over the servo rows, a palmar belly over the
/// carrier board, tapering into the wrist.
pub fn forearm_outer() -> Shape {
    let (z0, z1) = (SPINE_Z[0] - 6.0, -15.0);
    // A low blister over the W2 horn arm's sweep (palmar): the arm turns 2.5 mm proud of
    // the plain skin's inside.
    let sx = -0.5 * (ST_X[0] + ST_X[1]);
    let blister = cylinder([sx, -10.0, ST_SHAFT_Z], [sx, -(ST_Y + HORN_TOP + 4.0 + 1.5 + 2.2), ST_SHAFT_Z], W2_ARM + 8.0);
    Shape::new(Aabb::new([-62.0, -66.0, z0 - 1.0], [62.0, 47.0, z1 + 1.0]), move |p| {
        let d = smin(forearm_section(p), blister.d(p), 4.0);
        // The wrist end is nearly square (k 3), so the bellows cuff has a straight land; a
        // groove takes the cuff's bead.
        let e = (z0 - p[2]).max(p[2] - z1);
        let g = BELLOWS_GROOVE_R - ((d + 0.0).hypot(p[2] - BELLOWS_GROOVE_Z[0]));
        // Square at the wrist land (bellows cuff), a soft dome at the elbow end.
        let k = if p[2] > -60.0 { 3.0 } else if p[2] > -200.0 { 10.0 } else { 24.0 };
        (-smin(-d, -e, k)).max(g)
    })
}

/// The fit test coupon (R3, B1): print it first, on the first PETG plate, with the same
/// filament and profile. One row of vertical holes and one row of horizontal holes, modelled
/// 2.80 to 3.40 mm in 0.05 steps (13 each, the 3.00 hole marked by a notch), then the M2 and
/// M3 heat-set insert holes and the M2 and M3 clearance holes. Push a 3 mm dowel pin through
/// both rows: the smallest hole it presses into by hand with a vise is the press size, the
/// smallest it turns freely in is the slip size; write the offsets into handkit/cad/fits.json.
pub const COUPON_HOLES: [f64; 13] = [2.80, 2.85, 2.90, 2.95, 3.00, 3.05, 3.10, 3.15, 3.20, 3.25, 3.30, 3.35, 3.40];

pub fn fit_coupon() -> PartDef {
    let (lx, ly, lz) = (100.0, 22.0, 8.0);
    let body = rbox([0.5 * lx, 0.5 * ly, 0.5 * lz], [0.5 * lx, 0.5 * ly, 0.5 * lz], 1.0);
    let mut cuts = Vec::new();
    for (i, d) in COUPON_HOLES.iter().enumerate() {
        let x = 5.0 + 5.6 * i as f64;
        // Vertical (prints round): through the block at y 5.
        cuts.push(cylinder([x, 5.0, -1.0], [x, 5.0, lz + 1.0], 0.5 * d));
        // Horizontal (prints with a flat roof): from the front face, 12 deep, at mid height.
        cuts.push(cylinder([x, ly + 1.0, 0.5 * lz], [x, ly - 12.0, 0.5 * lz], 0.5 * d));
        if (d - 3.0).abs() < 1e-9 {
            cuts.push(rbox([x, 0.0, lz], [0.6, 1.2, 0.6], 0.0));
        }
    }
    // Insert and clearance holes, vertical, blind 1 mm deeper than the insert.
    for (k, (d, depth)) in [(M2_INSERT_D, M2_INSERT_L + 1.0), (M3_INSERT_D, M3_INSERT_L + 1.0), (M2_CLEAR, lz + 2.0), (M3_CLEAR, lz + 2.0)].iter().enumerate() {
        let x = 79.0 + 5.8 * k as f64;
        cuts.push(cylinder([x, 11.0, lz - depth], [x, 11.0, lz + 1.0], 0.5 * d));
    }
    PartDef {
        name: "fit_coupon".into(),
        link: "none".into(),
        look: Look::Mech,
        material: "PETG",
        shape: body.minus(&union(cuts)),
        res: 0.15,
        print: Pose::ID,
        print_note: "flat, print first: 13 vertical and 13 horizontal 2.80 to 3.40 mm holes (notch at 3.00), M2 and M3 insert holes, M2 and M3 clearance holes (B1, B2)".into(),
        grow: None,
        pins: vec![],
        screws: vec![],
        qty: 1,
    }
}

/// The bellows over the wrist (look critique 3): one TPU part from the forearm's end to the
/// palm's collar, with a bead snapped into a groove at each end. Hand frame, forearm link; the
/// exports bend it with the wrist (each point turns by its weight's share of the wrist angles).
pub const BELLOWS_Z: [f64; 2] = [-25.0, 12.0];
/// Groove centres (forearm, palm collar) and their radius; the bead is 0.15 smaller.
pub const BELLOWS_GROOVE_Z: [f64; 2] = [-21.0, 8.0];
pub const BELLOWS_GROOVE_R: f64 = 0.7;
pub const BELLOWS_WALL: f64 = 1.0;

/// Share of the wrist's motion a bellows point at height `z` follows (0 forearm, 1 palm).
pub fn bellows_weight(z: f64) -> f64 {
    smoothstep(-17.0, 4.0, z)
}

/// The palm collar the bellows grips (hand frame, part of the palm's outer skin).
pub fn collar_d(p: V3) -> f64 {
    let (x0, x1, y0, y1) = (-34.0, 26.5, -14.0, 13.5);
    let d = superellipse(p[0] - 0.5 * (x0 + x1), p[1] - 0.5 * (y0 + y1), 0.5 * (x1 - x0), 0.5 * (y1 - y0), 2.8);
    let e = (3.0 - p[2]).max(p[2] - 18.0);
    let d = d.max(e);
    let g = BELLOWS_GROOVE_R - d.hypot(p[2] - BELLOWS_GROOVE_Z[1]);
    d.max(g)
}

pub fn bellows_part() -> PartDef {
    let (za, zb) = (BELLOWS_Z[0], BELLOWS_Z[1]);
    // The palm end follows the palm's real skin (the collar's smooth blend into the palm
    // swells it up to 0.75 mm past `collar_d`), groove included.
    let palm = crate::palm::palm_outer_hand();
    let shape = Shape::new(Aabb::new([-44.0, -26.0, za - 1.0], [36.0, 32.0, zb + 1.0]), move |p| {
        let z = p[2];
        let _ = &palm;
        // Inner surface: the forearm's section at its end, a round middle that clears the
        // wrist mechanism (the W2 lever ball at x -36, the W1 lever and rod to y 25), the
        // collar at the palm end; 0.25 mm over both lands.
        let df = forearm_section([p[0], p[1], z.min(-18.0)]) - 0.25;
        let (x0, x1, y0, y1) = (-40.0, 30.5, -19.0, 26.5);
        let dm = superellipse(p[0] - 0.5 * (x0 + x1), p[1] - 0.5 * (y0 + y1), 0.5 * (x1 - x0), 0.5 * (y1 - y0), 2.6);
        let dc = palm.d([p[0], p[1], z.max(5.0).min(15.0)]).min(collar_d([p[0], p[1], z.max(5.0).min(15.0)])) - 0.25;
        let s1 = smoothstep(-18.0, -10.0, z);
        let s2 = smoothstep(-1.0, 5.0, z);
        // Convolutions: 6 mm pitch, 0.9 mm deep, so the flanks stay under 45 deg upright.
        let wave = smoothstep(-13.0, -10.0, z) * (1.0 - smoothstep(-2.0, 1.0, z));
        let dw = 0.9 * (0.5 - 0.5 * (std::f64::consts::TAU * (z + 10.0) / 6.0).cos()) * wave;
        let d_in = lerp(lerp(df, dm, s1), dc, s2) - dw;
        let shell = (d_in - BELLOWS_WALL).max(-d_in);
        // Beads: a ridge inside each cuff, into the groove.
        let mut bead = f64::MAX;
        for (zg, dd) in [(BELLOWS_GROOVE_Z[0], df), (BELLOWS_GROOVE_Z[1], dc)] {
            bead = bead.min((dd + 0.25).hypot(z - zg) - (BELLOWS_GROOVE_R - 0.15));
        }
        shell.min(bead).max(za - z).max(z - zb)
    });
    PartDef {
        name: "wrist_bellows".into(),
        link: "forearm".into(),
        look: Look::Pad,
        material: "TPU 95A",
        shape,
        res: 0.2,
        print: Pose::ID,
        print_note: "upright, forearm cuff down: the 6 mm convolutions keep every flank under 45 deg, no supports; 1.0 mm wall, 3 perimeters, slow (TPU)".into(),
        grow: None,
        pins: vec![],
        screws: vec![],
        qty: 1,
    }
}

/// The forearm's section field at `p` (no end caps): boxy and wide over the servo rows,
/// tapering into the wrist.
pub fn forearm_section(p: V3) -> f64 {
    {
        let z = p[2];
        // Half width, palmar and dorsal extents along the forearm.
        // Over the servo rows the section is boxy (exponent 5) and 110 mm across, so the
        // spools and the stop bars sit inside the covers.
        let a = if z < -100.0 { 55.0 } else { lerp(55.0, 35.5, smoothstep(-100.0, -18.0, z)) };
        // Look critique 5: the wrist narrows to 64 mm. Radial (+x) the W1 horn arm sweeps to
        // x 35 down to z -42, so that side closes in after it, to 29 (the fork tines and the
        // sheath clusters stay inside); ulnar the W2 pushrod reaches x -30 at the wrist, so
        // that side stops at 35.
        let a_of = |z: f64| lerp(55.0, 35.5, smoothstep(-100.0, -18.0, z));
        let ar = if z < -42.0 { a } else { lerp(a_of(-42.0), 29.0, smoothstep(-42.0, -18.0, z)) };
        let au = if z < -60.0 { a } else { lerp(a_of(-60.0), 35.0, smoothstep(-60.0, -18.0, z)) };
        let (xc, a) = (0.5 * (ar - au), 0.5 * (ar + au));
        // Lead review: an oval, not a bottle. Exponent 3.2 over the rows (was 5, a square),
        // easing to 2.2 (near an ellipse) at the wrist; the semi-axes grow 3 mm to keep the
        // rows' corners inside.
        let n = if z < -100.0 { 3.2 } else { lerp(3.2, 2.2, smoothstep(-100.0, -30.0, z)) };
        let grow = 3.0 * (1.0 - smoothstep(-60.0, -25.0, z));
        let a = a + grow;
        let yp = if z < PCB_Z[1] - 6.0 {
            -58.5
        } else if z < -100.0 {
            // Deep enough under the rows for the two fans.
            lerp(-58.5, -41.0, smoothstep(PCB_Z[1] - 6.0, PCB_Z[1] + 40.0, z))
        } else {
            lerp(-41.0, -17.0, smoothstep(-95.0, -15.0, z))
        };
        // Dorsal: 38 mm leaves room over the sheath plate and the tendons on the stop bars.
        let yd = if z < -46.0 { 40.0 } else { lerp(40.0, 19.0, smoothstep(-46.0, -15.0, z)) };
        let (yc, b) = (0.5 * (yd + yp), 0.5 * (yd - yp) + grow);
        superellipse(p[0] - xc, p[1] - yc, a, b, n)
    }
}

/// One half of the spine (the wrist half holds the fork and the first flexion bays).
pub fn spine_half(wrist: bool) -> Shape {
    let b = Aabb::new([-70.0, -70.0, SPINE_Z[0] - 10.0], [70.0, 50.0, 20.0]);
    if wrist { Shape::new(b, |p| SPLIT_Z - p[2]) } else { Shape::new(b, |p| p[2] - SPLIT_Z) }
}

pub struct ForearmBuild {
    pub parts: Vec<PartDef>,
    pub lattices: Vec<Arc<Lattice>>,
    /// Sheath seats in the stop bars (hand frame): (servo id, groove, seat point).
    pub seats: Vec<(u32, usize, V3)>,
    /// For growing the spine: design space, keep-in, cuts (cuts include every keep-out).
    pub spine_space: Shape,
    pub spine_keep: Shape,
    pub spine_cuts: Shape,
}

pub fn build_forearm(m: &Model, palm_outer: &Shape, palm_lever: &Shape) -> ForearmBuild {
    let mut parts = Vec::new();
    let mut lattices = Vec::new();
    // What moves past the forearm: the cross (flexion) and the palm (flexion and deviation).
    let gf = crate::palm::grid(&[("wrist_flex", crate::palm::linspace(WRIST_FLEX[0] - 2.0, WRIST_FLEX[1] + 2.0, 12))]);
    let carve_cross = crate::palm::sweep(&cross_solid(), &crate::palm::rel_poses(m, "forearm", "wrist_cross", &gf), 0.6);
    let gfd = crate::palm::grid(&[
        ("wrist_flex", crate::palm::linspace(WRIST_FLEX[0] - 3.0, WRIST_FLEX[1] + 3.0, 17)),
        ("wrist_dev", crate::palm::linspace(WRIST_DEV[0] - 3.0, WRIST_DEV[1] + 3.0, 8)),
    ]);
    let palm_rel = crate::palm::rel_poses(m, "forearm", "palm", &gfd);
    let carve_palm = crate::palm::sweep(&palm_outer.union(palm_lever), &palm_rel, 1.3);
    let carve = carve_cross.union(&carve_palm);

    // ---- Spine.
    let bays = bays();
    let end = rows_end();
    let mut solid: Vec<Shape> = Vec::new();
    // Web between the rows, from the base flange to the fork.
    let (wz0, wz1) = (SPINE_Z[0] + 2.0, -18.0);
    solid.push(rbox([0.0, -4.0, 0.5 * (wz0 + wz1)], [1.6, 23.0, 0.5 * (wz1 - wz0)], 1.0));
    // Bay ribs: a wall on each side of every bay, from the web out to the horn side, high
    // enough to carry the stop bar; and dorsal and palmar rails tying them.
    for b in &bays {
        let [_, x1] = b.kind.body_x();
        let [y0, _] = b.kind.body_y();
        let h = 0.5 * b.kind.thick() + 0.3;
        for s in [-1.0, 1.0] {
            let t = 0.5 * (b.kind.pitch() - b.kind.thick()) - 0.3;
            let zc = b.z + s * (h + 0.5 * t);
            let xr = if b.kind == Kind::Sts { x1 - 7.0 } else { x1 - 4.0 };
            solid.push(rbox([b.row * 0.5 * (1.0 + xr), 0.5 * (y0 - 2.0 + BAR_Y[0]), zc], [0.5 * (xr - 1.0), 0.5 * (BAR_Y[0] - y0 + 2.0), 0.5 * t.max(1.2)], 0.5));
        }
    }
    for row in [-1.0, 1.0] {
        let (za, zb) = (end, ROW_TOP);
        for (y, hy) in [(BAR_Y[0] - 1.2, 1.2), (Kind::Sts.body_y()[0] - 1.6, 1.3)] {
            solid.push(rbox([row * 11.0, y, 0.5 * (za + zb)], [9.0, hy, 0.5 * (zb - za)], 0.6));
        }
        // End walls closing each row.
        for z in [za - 1.2, zb + 1.2] {
            solid.push(rbox([row * 20.0, -4.0, z], [19.0, 23.0, 1.4], 0.8));
        }
    }
    // Carrier board: two rails under the rows with four standoffs.
    let rail_y = Kind::Sts.body_y()[0] - 1.6;
    let pcb_holes = pcb_holes();
    for h in &pcb_holes {
        solid.push(cylinder([h[0], PCB_BACK_Y, h[2]], [h[0], rail_y, h[2]], 3.5));
        solid.push(rbox([h[0], rail_y, 0.5 * (PCB_Z[0] + PCB_Z[1])], [3.5, 1.3, 0.5 * (PCB_Z[1] - PCB_Z[0]) + 3.0], 0.6));
    }
    // Base flange with the stand mount.
    solid.push(rbox([0.0, -10.0, SPINE_Z[0] + 3.0], [40.0, 28.0, 3.0], 3.0));
    // ST3215 cradle: two end walls, both wrist servos between.
    for z in [ST_Z[0] - 1.8, ST_Z[1] + 1.8] {
        solid.push(rbox([0.0, -2.0, z], [27.5, 18.5, 1.6], 1.0));
    }
    // Wrist fork base and tines.
    solid.push(rbox([0.0, 0.0, -33.5], [15.0, 9.0, 17.0], 3.0));
    solid.push(tines());
    // Cover tabs at the seam (y = 2), both sides, at three stations.
    for z in TAB_Z {
        for s in [-1.0, 1.0] {
            let x_out = tab_x(z);
            solid.push(rbox([s * 0.5 * (2.0 + x_out), 1.0, z], [0.5 * (x_out - 2.0), 1.5, 3.0], 1.0));
            solid.push(cylinder([s * (x_out - 1.5), -1.0, z], [s * (x_out - 1.5), 2.5, z], 3.2));
        }
    }
    // The bulkhead where the two halves bolt together.
    let bulkhead = rbox([0.0, -4.5, SPLIT_Z], [47.0, 25.5, 0.5 * SPLIT_GAP - 0.2], 1.5).and(&forearm_outer().offset(-2.6));
    solid.push(bulkhead.clone());
    // The tines sit inside the palm's skin (the palm chassis clears their sweep), so only the
    // cross's sweep is cut from them: the palm-envelope carve used to eat them whole.
    let spine0 = union(solid).minus(&carve).union(&tines().minus(&carve_cross));
    // Cuts: servo bodies (with clearance and the horn's sweep), screws, the wrist servos, PCB
    // pilots, pins, flange holes.
    let mut cuts: Vec<Shape> = Vec::new();
    for b in &bays {
        cuts.push(b.body(0.3));
        let f = b.kind.spool_face_x();
        let [_, x1] = b.kind.body_x();
        let r = if b.kind == Kind::Sts { STS_HORN_R + 1.0 } else { FLANGE_R + 0.8 };
        cuts.push(cylinder([b.row * (x1 - 1.0), SHAFT_Y, b.z], [b.row * (f + 12.0), SHAFT_Y, b.z], r));
        for (p, d) in b.screws() {
            let pilot = if b.kind == Kind::Sc09 { M2_INSERT_D } else { M2_CLEAR };
            cuts.push(cylinder(sub(p, scale(d, 1.0)), add(p, scale(d, 7.0)), 0.5 * pilot));
            if b.kind == Kind::Sts {
                cuts.push(cylinder(add(p, scale(d, 2.6)), add(p, scale(d, 9.0)), 0.5 * M2_HEAD));
            }
        }
    }
    // Stop bar screws into the bay ribs.
    let bar_screws = |row: f64| -> Vec<V3> {
        let mut v: Vec<f64> = bays.iter().filter(|b| b.row == row).map(|b| b.z + 0.5 * b.kind.pitch()).collect();
        v.push(end);
        v.iter().step_by(2).map(|z| [row * 9.0, BAR_Y[0], *z]).collect()
    };
    for row in [-1.0, 1.0] {
        for p in bar_screws(row) {
            cuts.push(cylinder(add(p, [0.0, -7.0, 0.0]), add(p, [0.0, 1.0, 0.0]), 0.5 * M2_INSERT_D));
        }
    }
    for (xs, ys) in [(1.0, 1.0), (-1.0, -1.0)] {
        let (x0, x1) = (xs * ST_X[0], xs * ST_X[1]);
        cuts.push(bx([x0.min(x1) - 0.3, -ST_Y - 0.3, ST_Z[0] - 0.3], [x0.max(x1) + 0.3, ST_Y + 0.3, ST_Z[1] + 0.3]));
        let sx = xs * 0.5 * (ST_X[0] + ST_X[1]);
        cuts.push(cylinder([sx, ys * ST_Y, ST_SHAFT_Z], [sx, ys * (ST_Y + 14.0), ST_SHAFT_Z], 13.0));
        for z in [ST_Z[0] - 4.0, ST_Z[1] + 4.0] {
            for y in [-8.0, 8.0] {
                cuts.push(cylinder([sx, y, z - 2.0], [sx, y, z + 2.0], 0.5 * M2_CLEAR).union(&cylinder([sx, y, if z < -70.0 { z - 4.0 } else { z }], [sx, y, if z < -70.0 { z } else { z + 4.0 }], 0.5 * M2_HEAD)));
            }
        }
    }
    for h in &pcb_holes {
        cuts.push(cylinder([h[0], PCB_BACK_Y - 1.0, h[2]], [h[0], PCB_BACK_Y + 8.0, h[2]], 0.5 * M3_INSERT_D));
    }
    cuts.push(cylinder([-16.0, 0.0, 0.0], [16.0, 0.0, 0.0], 0.5 * press_bore()));
    for (x, y) in [(-30.0, -30.0), (30.0, -30.0), (-30.0, 10.0), (30.0, 10.0)] {
        cuts.push(cylinder([x, y, SPINE_Z[0] - 1.0], [x, y, SPINE_Z[0] + 7.0], 0.5 * M3_INSERT_D));
    }
    // USB and power cable openings in the base flange.
    cuts.push(rbox([11.5, -40.0, SPINE_Z[0] + 3.0], [8.0, 6.0, 5.0], 1.0));
    cuts.push(rbox([-12.0, -10.0, SPINE_Z[0] + 3.0], [7.0, 7.0, 5.0], 2.0));
    for z in TAB_Z {
        for s in [-1.0, 1.0] {
            let x_out = tab_x(z);
            cuts.push(cylinder([s * (x_out - 1.5), -2.0, z], [s * (x_out - 1.5), 4.0, z], 0.5 * M2_CLEAR));
        }
    }
    // Bulkhead bolts: clearance and head in the wrist half, pilot in the elbow half; a cable
    // pass on each side.
    for [x, y] in SPLIT_BOLTS {
        // ISO 4762 M3x10 from the wrist half through both bulkheads into an ISO 4032 nut
        // trapped in the elbow half (a hex pocket, 5.5 AF + 0.2, 2.6 deep).
        cuts.push(cylinder([x, y, SPLIT_Z - 4.9], [x, y, SPLIT_Z + 6.0], 0.5 * M3_CLEAR));
        cuts.push(cylinder([x, y, SPLIT_Z + 2.4], [x, y, SPLIT_Z + 9.0], 0.5 * M3_HEAD));
        cuts.push(hex_prism([x, y, SPLIT_Z - 4.9], [x, y, SPLIT_Z - 2.3], 0.5 * (M3_NUT_AF + 0.2)));
    }
    for s in [-1.0, 1.0] {
        cuts.push(rbox([s * 28.0, -16.0, SPLIT_Z], [6.0, 4.0, 6.0], 1.5));
    }
    // The fans' space (and 1 mm round it).
    for [x, z] in FANS {
        cuts.push(bx([x - 0.5 * FAN_SIZE - 1.0, FAN_Y - 1.0, z - 0.5 * FAN_SIZE - 1.0], [x + 0.5 * FAN_SIZE + 1.0, FAN_Y + FAN_T + 1.0, z + 0.5 * FAN_SIZE + 1.0]));
    }
    // The kerf between the halves.
    cuts.push(bx([-60.0, -64.0, SPLIT_Z - 0.1], [60.0, 44.0, SPLIT_Z + 0.1]));
    let cuts_u = union(cuts);
    let spine = spine0.minus(&cuts_u);
    // Growing: the space inside the covers, clear of everything that sits or moves there.
    let mut ko: Vec<Shape> = vec![carve.clone()];
    for b in &bays {
        let [_, x1] = b.kind.body_x();
        let r = if b.kind == Kind::Sts { STS_HORN_R + 1.0 } else { FLANGE_R + 0.8 };
        ko.push(cylinder([b.row * (x1 - 0.5), SHAFT_Y, b.z], [b.row * 56.0, SHAFT_Y, b.z], r));
        // The tendons' path from the spool up through the stop bar.
        for e in b.spool_exits() {
            ko.push(capsule(e, [e[0], BAR_Y[0], e[2]], 1.5));
        }
    }
    for row in [-1.0f64, 1.0] {
        ko.push(bx([(row * BAR_X[0]).min(row * 56.0), BAR_Y[0] - 0.2, end - 4.0], [(row * BAR_X[0]).max(row * 56.0), 44.0, ROW_TOP + 6.0]));
        // Sheath bundles to the wrist.
        ko.push(capsule([row * 33.0, 30.0, -104.0], [row * 30.0, 28.0, -46.0], 7.0));
        ko.push(capsule([row * 30.0, 28.0, -46.0], [row * 19.5, 0.0, -12.0], 7.0));
    }
    let b = crate::board::board();
    ko.push(bx([PCB_X[0] - 1.0, PCB_BACK_Y - b.thickness - b.max_top - 1.0, PCB_Z[0] - 1.0], [PCB_X[1] + 1.0, PCB_BACK_Y + b.max_bottom + 0.5, PCB_Z[1] + 1.0]));
    for (xs, ys, arm) in [(1.0f64, 1.0f64, W1_ARM), (-1.0, -1.0, W2_ARM)] {
        let sx = xs * 0.5 * (ST_X[0] + ST_X[1]);
        ko.push(cylinder([sx, ys * (ST_Y + 0.3), ST_SHAFT_Z], [sx, ys * (ST_Y + HORN_TOP + 12.0), ST_SHAFT_Z], arm + 6.0));
    }
    ko.push(capsule([-5.85, 29.5, -62.2], W1_LEVER_BALL, 6.0));
    ko.push(capsule([-29.15, -29.5, -62.2], [-31.0, 0.0, 0.0], 6.0));
    let spine_cuts = cuts_u.union(&union(ko));
    let spine_space = forearm_outer().offset(-2.6).and(&Shape::new(Aabb::new([-60.0, -64.0, SPINE_Z[0]], [60.0, 44.0, 10.0]), |p| (SPINE_Z[0] - p[2]).max(p[2] - 10.0))).union(&tines()).minus(&carve);
    let mut kp: Vec<Shape> = vec![tines(), rbox([0.0, -10.0, SPINE_Z[0] + 3.0], [40.0, 28.0, 3.0], 3.0)];
    for b in &bays {
        for (p, d) in b.screws() {
            kp.push(capsule(sub(p, scale(d, 0.0)), add(p, scale(d, 5.0)), 3.0));
        }
    }
    for row in [-1.0, 1.0] {
        for p in bar_screws(row) {
            kp.push(rbox(add(p, [0.0, -3.0, 0.0]), [3.2, 3.0, 3.2], 0.8));
        }
    }
    for z in [ST_Z[0] - 1.8, ST_Z[1] + 1.8] {
        kp.push(rbox([0.0, -2.0, z], [27.5, 18.5, 1.6], 1.0));
    }
    for h in &pcb_holes {
        kp.push(cylinder([h[0], PCB_BACK_Y, h[2]], [h[0], rail_y + 1.0, h[2]], 3.5));
    }
    for z in TAB_Z {
        for s in [-1.0, 1.0] {
            let x_out = tab_x(z);
            kp.push(cylinder([s * (x_out - 1.5), -1.0, z], [s * (x_out - 1.5), 2.5, z], 3.2));
        }
    }
    kp.push(bulkhead.clone());
    let spine_keep = union(kp);
    // Both halves stay 0.6 mm inside the covers' inner skin (2.2 thick); the tines pass the
    // open wrist end.
    let wrist_clip = forearm_outer().offset(-2.8).union(&tines());
    for (name, wrist) in [("forearm_spine_wrist", true), ("forearm_spine_elbow", false)] {
        let half = spine_half(wrist);
        parts.push(PartDef {
            name: name.into(),
            link: "forearm".into(),
            look: Look::Core,
            material: "PETG",
            shape: spine.and(&half).and(&wrist_clip),
            res: 0.35,
            print: Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]).inverse(),
            print_note: "lying on its palmar side (the board rails and standoffs down), the web, ribs and tines standing up so tendon and wrist bending runs along the strands; the flexion pin bore is horizontal (ream to 3.1)".into(),
            grow: None,
            pins: if wrist { vec![("wrist_flex".into(), 30.0)] } else { vec![] },
            screws: if !wrist { vec![] } else { vec![
                format!("ISO 4762 M2x8 into M2 heat-set inserts: {} SC09 ears, {} stop bar", 2 * bays.iter().filter(|b| b.kind == Kind::Sc09).count(), bar_screws(1.0).len() + bar_screws(-1.0).len()),
                format!("ISO 4762 M2x6: {} STS3215 case (through the bay ribs)", 4 * bays.iter().filter(|b| b.kind == Kind::Sts).count()),
                "ISO 4762 M2x10: 8 wrist ST3215".into(),
                "ISO 4762 M3x8 into M3 heat-set inserts: 4 PCB".into(),
                "ISO 4762 M3x10 into M3 heat-set inserts: 4 stand mount".into(),
                    "ISO 4762 M3x10 + ISO 4032 M3 nut: 4 spine bulkhead".into(),
            ] },
            qty: 1,
        });
    }
    // ---- Cross.
    parts.push(cross_part());
    parts.push(bellows_part());
    parts.push(fit_coupon());
    // ---- Spools (one design per servo kind).
    let (hub, drum) = spool_sts_parts();
    parts.push(hub);
    parts.push(drum);
    parts.push(spool_part(Kind::Sc09));
    // ---- Stop bars, with the sheath seats.
    let mut seats = Vec::new();
    for row in [1.0, -1.0] {
        let name = if row > 0.0 { "stop_bar_radial" } else { "stop_bar_ulnar" };
        let (xa, xb) = (row * BAR_X[0], row * BAR_X[1]);
        let (za, zb) = (end - 2.0, ROW_TOP + 2.0);
        let bar = rbox([0.5 * (xa + xb), 0.5 * (BAR_Y[0] + BAR_Y[1]), 0.5 * (za + zb)], [0.5 * (xb - xa).abs(), 0.5 * (BAR_Y[1] - BAR_Y[0]), 0.5 * (zb - za)], 1.2);
        // Lightening windows between the seats keep it a frame, not a slab.
        let mut bc = Vec::new();
        for t in tendon_runs().into_iter().filter(|t| t.row == row) {
            let p = t.exit;
            bc.push(cylinder(add(p, [0.0, -1.0, 0.0]), add(p, [0.0, 2.2, 0.0]), 0.6));
            bc.push(cylinder(add(p, [0.0, 1.0, 0.0]), add(p, [0.0, 3.2, 0.0]), 0.5 * LINER_SEAT_D));
            bc.push(cylinder(add(p, [0.0, 3.0, 0.0]), add(p, [0.0, 7.0, 0.0]), 0.5 * SPRING_SEAT_D));
            seats.push((t.id, t.groove, t.seat));
        }
        for p in bar_screws(row) {
            bc.push(cylinder([p[0], BAR_Y[0] - 1.0, p[2]], [p[0], BAR_Y[1] + 1.0, p[2]], 0.5 * M2_CLEAR));
            bc.push(cylinder([p[0], BAR_Y[1] - 1.8, p[2]], [p[0], BAR_Y[1] + 1.0, p[2]], 0.5 * M2_HEAD));
        }
        parts.push(PartDef {
            name: name.into(),
            link: "forearm".into(),
            look: Look::Mech,
            material: "PETG",
            shape: bar.minus(&union(bc)),
            res: 0.25,
            print: Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]).inverse(),
            print_note: "flat, seats up: the sheath seats and tendon holes print vertical and round".into(),
            grow: None,
            pins: vec![],
            screws: vec![format!("ISO 4762 M2x8 x{}", bar_screws(row).len())],
            qty: 1,
        });
    }

    // ---- Horn arms for the two wrist servos.
    for (name, arm) in [("horn_arm_w1", W1_ARM), ("horn_arm_w2", W2_ARM)] {
        parts.push(horn_arm(name, arm));
    }
    // ---- Covers: dorsal and palmar, each in an elbow and a wrist piece.
    let outer = forearm_outer().minus(&carve);
    // The skin comes from the uncut outer, then the carve opens it: carving first would
    // wrap the skin round the palm's sweep, a cup the spine and the palm run into. The
    // wrist end stays open (no cap wall): the spine, cross and bellows pass there.
    let fo = forearm_outer();
    let open_end = Shape::new(fo.b.pad(4.0), |p| (forearm_section(p) + 2.2).max(-40.0 - p[2]));
    let skin = fo.minus(&fo.offset(-2.2)).minus(&carve).minus(&open_end);
    let seam_y = 2.0;
    let split_z = -100.0;
    let mut cover_keep_out: Vec<Shape> = Vec::new();
    for z in TAB_Z {
        for s in [-1.0, 1.0] {
            let x_out = tab_x(z);
            cover_keep_out.push(rbox([s * 0.5 * (2.0 + x_out), 1.0, z], [0.5 * (x_out - 2.0) + 0.3, 1.8, 3.3], 1.0));
        }
    }
    let cko = union(cover_keep_out);
    let tabs: Vec<V3> = TAB_Z.iter().flat_map(|z| [-1.0, 1.0].map(|s| [s * (tab_x(*z) - 1.5), 0.0, *z])).collect();
    let mut seed = 101;
    for (dorsal, zr, nm) in [(true, [-400.0, split_z], "forearm_cover_dorsal_elbow"), (true, [split_z, 0.0], "forearm_cover_dorsal_wrist"), (false, [-400.0, split_z], "forearm_cover_palmar_elbow"), (false, [split_z, 0.0], "forearm_cover_palmar_wrist")] {
        let side = if dorsal { Shape::new(outer.b.pad(2.0), move |p| seam_y - p[1]) } else { Shape::new(outer.b.pad(2.0), move |p| p[1] - seam_y) };
        let (z0, z1) = (zr[0] + 0.0, zr[1]);
        let zslab = Shape::new(outer.b.pad(2.0), move |p| (z0 + 0.15 - p[2]).max(p[2] - (z1 - 0.15)));
        let region = side.and(&zslab);
        let mut c = skin.and(&region);
        // Screw bosses round each tab (dorsal: pilot; palmar: counterbored clearance).
        let mut bosses = Vec::new();
        let mut holes = Vec::new();
        for t in &tabs {
            if t[2] < z0 - 1.0 || t[2] > z1 + 1.0 {
                continue;
            }
            if dorsal {
                bosses.push(cylinder([t[0], 2.6, t[2]], [t[0], 9.0, t[2]], 0.5 * M2_INSERT_D + 1.4));
                // A web out to the side wall, where the boss stands clear of it.
                bosses.push(rbox([t[0] + t[0].signum() * 5.0, 5.0, t[2]], [5.0, 2.4, 2.0], 0.8));
                // M2 x 3 heat-set insert (E2).
                holes.push(cylinder([t[0], 2.0, t[2]], [t[0], 2.6 + M2_INSERT_L + 1.0, t[2]], 0.5 * M2_INSERT_D));
            } else {
                bosses.push(cylinder([t[0], -9.0, t[2]], [t[0], -0.6, t[2]], 3.0));
                bosses.push(rbox([t[0] + t[0].signum() * 5.0, -4.0, t[2]], [5.0, 3.4, 2.0], 0.8));
                holes.push(cylinder([t[0], -40.0, t[2]], [t[0], 3.0, t[2]], 0.5 * M2_CLEAR));
                holes.push(cylinder([t[0], -40.0, t[2]], [t[0], -3.0, t[2]], 0.5 * M2_HEAD + 0.2));
            }
        }
        if !bosses.is_empty() {
            c = c.union(&union(bosses).and(&outer.offset(-0.5)).and(&region));
        }
        c = c.minus(&cko);
        if !holes.is_empty() {
            c = c.minus(&union(holes));
        }
        // Fans (palmar elbow piece): four standoffs with M3 pilots, a slotted grille.
        if !dorsal && z0 < -136.0 && z1 > -136.0 {
            let mut fb = Vec::new();
            let mut fh = Vec::new();
            for [x, z] in FANS {
                for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let (px, pz) = (x + dx * FAN_HOLE, z + dz * FAN_HOLE);
                    fb.push(cylinder([px, FAN_Y - 8.0, pz], [px, FAN_Y, pz], 3.8));
                    fh.push(cylinder([px, FAN_Y - 6.0, pz], [px, FAN_Y + 1.0, pz], 0.5 * M3_INSERT_D));
                }
                for k in -2..=2 {
                    let zz = z + 6.5 * k as f64;
                    let half = (17.0f64.powi(2) - (6.5 * k as f64).powi(2)).max(0.0).sqrt();
                    fh.push(rbox([x, FAN_Y - 6.0, zz], [half, 6.0, 1.6], 1.0));
                }
            }
            c = c.union(&union(fb).and(&outer.offset(-0.3))).minus(&union(fh));
            // 0.3 mm air under each fan body (the standoffs stop short, the screws pull).
            for [x, z] in FANS {
                c = c.minus(&bx([x - 0.5 * FAN_SIZE - 0.3, FAN_Y - 0.3, z - 0.5 * FAN_SIZE - 0.3], [x + 0.5 * FAN_SIZE + 0.3, FAN_Y + FAN_T + 0.3, z + 0.5 * FAN_SIZE + 0.3]));
            }
        }
        // Elbow end: an opening onto the base flange (stand mount, cables).
        c = c.minus(&rbox([0.0, -10.0, SPINE_Z[0] - 6.0], [30.0, 24.0, 6.0], 8.0));
        // Lattice, cells closed near the edges, the seam and the screws.
        let mask_t = tabs.clone();
        let o2 = outer.clone();
        let carve2 = carve.clone();
        let mask = Shape::new(outer.b, move |p| {
            let mut d = if dorsal { (seam_y + 6.0) - p[1] } else { p[1] - (seam_y - 6.0) };
            d = d.max((z0 + 6.0) - p[2]).max(p[2] - (z1 - 6.0));
            d = d.max(5.0 - carve2.d(p));
            d = d.max(SPINE_Z[0] + 12.0 - p[2]);
            // Solid bands round the screw bosses (lead review).
            for t in &mask_t {
                d = d.max(10.0 - norm(sub(p, *t)));
            }
            // No cells over the fan grilles: slots and cells together cut islands.
            if !dorsal {
                for [x, z] in FANS {
                    d = d.max(25.0 - ((p[0] - x).powi(2) + (p[2] - z).powi(2)).sqrt());
                }
            }
            let _ = &o2;
            d
        });
        let size = move |p: V3| {
            // Cells shrink toward the wrist (more curvature, the visible end).
            // Look critique 5: finer and graded hard over the last 80 mm.
            let t = clamp01((p[2] + 290.0) / 260.0);
            let w = smoothstep(-100.0, -20.0, p[2]);
            lerp(lerp(10.0, 7.4, t), 5.2, w)
        };
        let mut lat = Lattice::new(&outer, &region.and(&outer.offset(1.0)), &size, seed);
        seed += 1;
        let m2 = mask.clone();
        lat.close_where(&|p| m2.d(p) > -2.0);
        let lat = Arc::new(lat);
        let h = lat.holes(STRUT, mask.offset(-0.4));
        c = c.smooth_minus(&h.and(&outer.offset(1.0)), 0.5);
        lattices.push(lat);
        let print = if dorsal {
            Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]).inverse()
        } else {
            Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]).inverse()
        };
        parts.push(PartDef {
            name: nm.into(),
            link: "forearm".into(),
            look: Look::Shell,
            material: "PETG",
            shape: c,
            res: 0.3,
            print,
            print_note: "open side down, the outer face up and clean; tree supports only inside".into(),
            grow: None,
            pins: vec![],
            screws: vec![],
            qty: 1,
        });
    }
    ForearmBuild { parts, lattices, seats, spine_space, spine_keep, spine_cuts }
}

/// The PCB's mounting holes in the hand frame (board.json: 4 mm in from each corner).
pub fn pcb_holes() -> Vec<V3> {
    let b = crate::board::board();
    b.holes.iter().map(|h| b.to_hand(h[0], h[1])).collect()
}

/// A two-groove spool (spool frame: z along the shaft from the horn face). SC09: pressed on
/// the spline, horn screw through. STS3215: screwed onto the supplied aluminium horn disc
/// (recess for the disc, four M2 on a 14 mm circle and the centre screw).
pub fn spool_part(kind: Kind) -> PartDef {
    let l = kind.spool_len();
    let grooves = kind.grooves();
    let groove_half = 0.8;
    let mut body = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, l], FLANGE_R);
    if kind == Kind::Sts {
        body = body.smooth_union(&cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.8], STS_HORN_R + 1.2), 0.8);
    }
    let mut cuts = Vec::new();
    for g in grooves {
        cuts.push(tube([0.0, 0.0, g - groove_half], [0.0, 0.0, g + groove_half], SPOOL_R - 0.25, FLANGE_R + 1.0));
    }
    body = body.minus(&union(cuts));
    let mut h = Vec::new();
    match kind {
        Kind::Sc09 => {
            h.push(cylinder([0.0, 0.0, -1.0], [0.0, 0.0, 3.0], 2.45));
            h.push(cylinder([0.0, 0.0, -1.0], [0.0, 0.0, l + 1.0], 1.15));
            h.push(cylinder([0.0, 0.0, l - 2.0], [0.0, 0.0, l + 1.0], 2.2));
        }
        Kind::Sts => {
            h.push(cylinder([0.0, 0.0, -1.0], [0.0, 0.0, 0.8], STS_HORN_R + 0.2));
            h.push(cylinder([0.0, 0.0, -1.0], [0.0, 0.0, l + 1.0], 1.7));
            h.push(cylinder([0.0, 0.0, l - 2.5], [0.0, 0.0, l + 1.0], 3.0));
            for k in 0..4 {
                let a = (45.0 + 90.0 * k as f64).to_radians();
                let c = [7.0 * a.cos(), 7.0 * a.sin()];
                h.push(cylinder([c[0], c[1], -1.0], [c[0], c[1], l + 1.0], 1.15));
                h.push(cylinder([c[0], c[1], l - 2.0], [c[0], c[1], l + 1.0], 2.1));
            }
        }
    }
    // Tendon anchors: a radial hole from each groove to an axial knot hole out the far face.
    for (i, g) in grooves.iter().enumerate() {
        let a = if i == 0 { 0.0f64 } else { 180.0 };
        let (s, c) = a.to_radians().sin_cos();
        let r_in = 4.2;
        h.push(capsule([r_in * c, r_in * s, *g], [(SPOOL_R + 0.3) * c, (SPOOL_R + 0.3) * s, *g], 0.6));
        h.push(cylinder([r_in * c, r_in * s, *g], [r_in * c, r_in * s, l + 1.0], 0.85));
    }
    // Zero mark: a notch in the outer flange rim.
    h.push(rbox([0.0, FLANGE_R, l], [0.5, 1.0, 0.8], 0.0));
    let n = bays().iter().filter(|b| b.kind == kind).count();
    PartDef {
        name: kind.part().into(),
        link: "forearm".into(),
        look: Look::Mech,
        material: "PETG",
        shape: body.minus(&union(h)),
        res: 0.12,
        print: Pose::ID,
        print_note: format!("horn face down: the grooves and the seat print round; print {n}"),
        grow: None,
        pins: vec![],
        screws: vec![if kind == Kind::Sts { "M2x10 x4 into the STS3215 horn disc (check your disc's pattern) + the supplied centre screw".into() } else { "SC09 horn screw (M2, supplied)".into() }],
        qty: n,
    }
}

/// STS3215 spool (R3, C13): a hub screwed to the horn disc (4 x ISO 10642 M2 countersunk,
/// heads under the spline) and two identical drums (flexor, extensor) stacked on the hub's
/// boss. Every face between them carries a 24-tooth face spline; one ISO 4762 M3x12 with an
/// ISO 7089 washer through the boss into the servo output clamps the stack. Loosen it, turn a
/// drum one tooth (0.98 mm of tendon at 7.5 mm), tighten: tool-free re-tensioning.
pub const SPLINE_TEETH: f64 = 24.0;
pub const SPLINE_H: f64 = 0.8;
pub const HUB_TOP: f64 = 2.4;
pub const DRUM_H: f64 = 2.8;
pub const BOSS_R: f64 = 4.0;

/// A face spline surface at mean height `zm` (spool frame): 24 triangular teeth on the annulus.
fn spline_height(p: V3, zm: f64) -> f64 {
    let th = p[1].atan2(p[0]);
    let u = (th * SPLINE_TEETH / std::f64::consts::TAU).rem_euclid(1.0);
    let tri = 4.0 * (u - 0.5).abs() - 1.0;
    zm + 0.5 * SPLINE_H * tri
}

/// Material under (below = true) or over the spline surface, within radius `r1`.
fn spline_side(zm: f64, below: bool, r1: f64, z_far: f64) -> Shape {
    let (lo, hi) = if below { (z_far, zm + SPLINE_H) } else { (zm - SPLINE_H, z_far) };
    Shape::new(Aabb::new([-r1, -r1, lo.min(hi)], [r1, r1, lo.max(hi)]), move |p| {
        let zs = spline_height(p, zm);
        let k = 1.45;
        let d = if below { (p[2] - zs) / k } else { (zs - p[2]) / k };
        let far = if below { z_far - p[2] } else { p[2] - z_far };
        d.max(far).max(p[0].hypot(p[1]) - r1)
    })
}

pub fn spool_sts_parts() -> (PartDef, PartDef) {
    let n = bays().iter().filter(|b| b.kind == Kind::Sts).count();
    // Hub: base on the horn disc, splined top, the boss through the drums.
    let base = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.8], STS_HORN_R + 1.2).smooth_union(&spline_side(HUB_TOP, true, FLANGE_R, 0.0), 0.6);
    let boss = cylinder([0.0, 0.0, 0.5], [0.0, 0.0, HUB_TOP + 2.0 * DRUM_H - 0.4], BOSS_R);
    let mut h = vec![
        cylinder([0.0, 0.0, -1.0], [0.0, 0.0, 0.8], STS_HORN_R + 0.2),
        cylinder([0.0, 0.0, -1.0], [0.0, 0.0, 20.0], 0.5 * M3_CLEAR),
    ];
    for k in 0..4 {
        let a = (45.0 + 90.0 * k as f64).to_radians();
        let c = [7.0 * a.cos(), 7.0 * a.sin()];
        h.push(cylinder([c[0], c[1], -1.0], [c[0], c[1], 3.0], 0.5 * M2_CLEAR));
        // ISO 10642 countersink, 90 deg, head 4.0 mm: flush 0.2 under the spline valleys.
        h.push(round_cone([c[0], c[1], HUB_TOP - 0.5 * SPLINE_H - 0.2], [c[0], c[1], HUB_TOP - 0.5 * SPLINE_H - 2.35], 2.15, 0.01));
        h.push(cylinder([c[0], c[1], HUB_TOP - 0.5 * SPLINE_H - 0.2], [c[0], c[1], HUB_TOP + 1.0], 2.15));
    }
    let hub = base.union(&boss).minus(&union(h));
    // Drum: splined both faces, one groove, a tendon anchor.
    let body = spline_side(0.0, false, FLANGE_R, DRUM_H + SPLINE_H).and(&spline_side(DRUM_H, true, FLANGE_R, -SPLINE_H));
    let g = 0.5 * DRUM_H;
    let mut dh = vec![
        cylinder([0.0, 0.0, -2.0], [0.0, 0.0, DRUM_H + 2.0], BOSS_R + 0.15),
        tube([0.0, 0.0, g - 0.45], [0.0, 0.0, g + 0.45], SPOOL_R - 0.25, FLANGE_R + 1.0),
    ];
    // Anchor: a radial hole from the groove to an axial hole (the knot sits in the spline
    // valley side, under the next drum: three wraps on the drum first, C3).
    let r_in = 5.4;
    dh.push(capsule([r_in, 0.0, g], [SPOOL_R + 0.3, 0.0, g], 0.55));
    dh.push(cylinder([r_in, 0.0, g], [r_in, 0.0, DRUM_H + 2.0], 0.75));
    // Zero mark on the rim.
    dh.push(rbox([0.0, FLANGE_R, DRUM_H], [0.4, 0.8, 0.5], 0.0));
    let drum = body.minus(&union(dh));
    let hub_part = PartDef {
        name: "spool_sts3215_hub".into(),
        link: "forearm".into(),
        look: Look::Mech,
        material: "PETG",
        shape: hub,
        res: 0.1,
        print: Pose::ID,
        print_note: format!("horn face down, 100 % infill (B4); the teeth print as a gentle 45 deg zigzag; print {n}"),
        grow: None,
        pins: vec![],
        screws: vec!["ISO 10642 M2x6 x4 into the STS3215 horn disc (check your disc's pattern, D4) + ISO 4762 M3x12 and ISO 7089 M3 washer through the stack".into()],
        qty: n,
    };
    let drum_part = PartDef {
        name: "spool_sts3215_drum".into(),
        link: "forearm".into(),
        look: Look::Mech,
        material: "PETG",
        shape: drum,
        res: 0.1,
        print: Pose::ID,
        print_note: format!("flat, 100 % infill: both splined faces are 45 deg zigzags, the groove prints round; print {}", 2 * n),
        grow: None,
        pins: vec![],
        screws: vec![],
        qty: 2 * n,
    };
    (hub_part, drum_part)
}

/// A printed arm on an ST3215 horn, to a ball stud at `arm` mm (arm frame: z along the shaft,
/// x along the arm).
pub fn horn_arm(name: &str, arm: f64) -> PartDef {
    let hub = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 4.0], 11.0);
    let beam = rbox([0.5 * arm, 0.0, 2.0], [0.5 * arm, 4.0, 2.0], 1.5);
    let end = cylinder([arm, 0.0, 0.0], [arm, 0.0, 6.0], 4.2);
    // Ball stud through a clearance hole, nyloc nut under the arm (no thread in plastic).
    let mut h = vec![cylinder([0.0, 0.0, -1.0], [0.0, 0.0, 5.0], 1.6), cylinder([arm, 0.0, -1.0], [arm, 0.0, 7.0], 0.5 * M3_CLEAR)];
    // Same horn disc pattern and screws as the spool hubs (D4).
    for k in 0..4 {
        let a = (45.0 + 90.0 * k as f64).to_radians();
        let c = [7.0 * a.cos(), 7.0 * a.sin()];
        h.push(cylinder([c[0], c[1], -1.0], [c[0], c[1], 5.0], 0.5 * M2_CLEAR));
        h.push(round_cone([c[0], c[1], 4.2], [c[0], c[1], 2.05], 2.15, 0.01));
        h.push(cylinder([c[0], c[1], 4.2], [c[0], c[1], 6.0], 2.15));
    }
    PartDef {
        name: name.into(),
        link: "forearm".into(),
        look: Look::Mech,
        material: "PETG",
        // Flat on the horn: the blends would bulge 0.5 mm under the face, so cut at z 0.
        shape: hub.smooth_union(&beam, 2.0).smooth_union(&end, 1.5).and(&half_space([0.0; 3], [0.0, 0.0, -1.0])).minus(&union(h)),
        res: 0.15,
        print: Pose::ID,
        print_note: "flat, horn face down".into(),
        grow: None,
        pins: vec![],
        screws: vec!["ISO 10642 M2x6 x4 into the STS3215 horn disc (check your disc's pattern, D4)".into(), "M3 ball stud + ISO 10511 M3 nyloc nut".into()],
        qty: 1,
    }
}
