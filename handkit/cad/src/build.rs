//! Every part of the hand, with where each copy sits in its link, and the bought parts drawn
//! for the previews (servos, board, pins).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::forearm::*;
use crate::geom::*;
use crate::model::*;
use crate::palm::*;
use crate::parts::*;
use crate::sdf::*;
use crate::voronoi::Lattice;

pub struct Hand {
    pub model: Model,
    pub parts: Vec<PartDef>,
    /// Copies of each part in its link frame (most have one, at the identity).
    pub places: BTreeMap<String, Vec<Pose>>,
    pub segs: Vec<Seg>,
    pub blocks: Vec<BlockSpec>,
    pub lattices: Vec<(String, Arc<Lattice>)>,
    pub palm_lines: Vec<(String, V3, V3)>,
    pub seats: Vec<(u32, usize, V3)>,
    pub dev_ball: V3,
}

/// Bought parts drawn in the previews: (name, link, shape, material index 3 = black plastic,
/// 4 = steel, 5 = board).
pub struct Bought {
    pub name: String,
    pub link: String,
    pub shape: Shape,
    pub mat: usize,
    pub res: f64,
    /// A ready mesh (the carrier board's published model) instead of surfacing `shape`.
    pub mesh: Option<crate::mesh::TriMesh>,
}

pub fn build(grow: &BTreeMap<String, crate::grow::GrowSpec>) -> Hand {
    let m = model();
    let mut parts = Vec::new();
    let mut places: BTreeMap<String, Vec<Pose>> = BTreeMap::new();
    let mut segs_all = Vec::new();
    let mut blocks = Vec::new();
    let mut lattices = Vec::new();
    let mut prox = Vec::new();
    for fi in 0..4 {
        let (k, segs) = finger_segs(fi);
        let mut block = build_block(&k, grow.get(&k.name).cloned());
        // ROM: the proximal core's tongue neck met the knuckle's palmar lip at full MCP
        // flexion; clear the knuckle of the tongue's sweep.
        if let Some(h) = &segs[0].prox {
            let n = FINGERS[fi].name;
            let g = grid(&[(&format!("{n}_mcp"), linspace(MCP[0] - 2.0, MCP[1] + 2.0, 12))]);
            let t = h.tongue(h.drum_r, h.r_cap + h.gap + 3.0);
            block.shape = block.shape.minus(&sweep(&t, &rel_poses(&m, &k.link, &segs[0].link, &g), 0.5));
        }
        parts.push(block);
        for (si, s) in segs.iter().enumerate() {
            let sp = build_seg(s, grow.get(&format!("{}_core", s.name)).cloned(), None, 7 + 13 * fi as u64 + si as u64);
            lattices.push((s.name.clone(), sp.lattice.clone()));
            parts.push(sp.core);
            parts.push(sp.shell);
            parts.push(sp.pad);
        }
        prox.push(segs[0].clone());
        blocks.push(k);
        segs_all.extend(segs);
    }
    let (yoke, ts) = thumb_parts();
    parts.push(build_block(&yoke, grow.get("thumb_cmc").cloned()));
    for (si, s) in ts.iter().enumerate() {
        let sp = build_seg(s, grow.get(&format!("{}_core", s.name)).cloned(), None, 91 + si as u64);
        lattices.push((s.name.clone(), sp.lattice.clone()));
        parts.push(sp.core);
        parts.push(sp.shell);
        parts.push(sp.pad);
    }
    let cross = cross_solid();
    let pb = build_palm(&m, &blocks, &prox, &yoke, &ts[0], &cross, &tines());
    lattices.push(("palm".into(), pb.lattice.clone()));
    let palm_outer = palm_outer_hand().at(hand_to_palm());
    let lever = wrist_keeps();
    let mut core = pb.core;
    if let Some(g) = grow.get("palm_chassis") {
        core.shape = g.apply(pb.space.clone(), &pb.cuts);
        core.grow = Some(g.clone());
    }
    let core_shape = core.shape.clone();
    parts.push(core);
    let mut cover = pb.cover;
    cover.shape = cover.shape.minus(&core_shape.offset(0.2));
    parts.push(cover);
    // The closed fist lands the fingertips on the palm pad: dimple the pad where the middle
    // and distal phalanges come to rest (MCP 60-92, PIP 80-107), 0.4 mm clear.
    let mut pad = pb.pad;
    let mut fist = Vec::new();
    for d in FINGERS.iter() {
        let n = d.name;
        let g = grid(&[(&format!("{n}_mcp"), linspace(60.0, MCP[1] + 2.0, 7)), (&format!("{n}_pip"), linspace(80.0, PIP[1] + 2.0, 7))]);
        for s in segs_all.iter().filter(|s| s.name == format!("{n}_distal") || s.name == format!("{n}_middle")) {
            fist.push(sweep(&s.envelope(), &rel_poses(&m, "palm", &s.link, &g), 0.4));
        }
    }
    // And never inside the chassis (field offsets of the smooth thenar blend are not
    // distances: the 0.4 mm skin gap closed to an overlap there). The pegs end line to line
    // in their holes.
    pad.shape = pad.shape.minus(&union(fist)).minus(&core_shape);
    parts.push(pad);
    let fb = build_forearm(&m, &palm_outer, &lever);
    for (i, l) in fb.lattices.iter().enumerate() {
        lattices.push((format!("forearm_cover_{i}"), l.clone()));
    }
    let mut fparts = fb.parts;
    if let Some(g) = grow.get("forearm_spine") {
        let whole = g.apply(fb.spine_space.clone(), &fb.spine_cuts);
        for p in fparts.iter_mut().filter(|p| p.name.starts_with("forearm_spine")) {
            p.shape = whole.and(&spine_half(p.name.ends_with("wrist")));
            p.grow = Some(g.clone());
        }
    }
    if let Some(g) = grow.get("wrist_cross") {
        let c = cross_part();
        let p = fparts.iter_mut().find(|p| p.name == "wrist_cross").unwrap();
        p.shape = g.apply(cross_solid(), &cross_solid().minus(&c.shape).offset(-0.01));
        p.grow = Some(g.clone());
    }
    parts.extend(fparts);
    for p in &parts {
        // The fit coupon is printed, never assembled.
        places.insert(p.name.clone(), if p.link == "none" { vec![] } else { vec![Pose::ID] });
    }
    // One spool per row servo, by kind.
    let sts: Vec<Bay> = bays().into_iter().filter(|b| b.kind == Kind::Sts).collect();
    places.insert("spool_sts3215_hub".into(), sts.iter().map(|b| b.spool_pose()).collect());
    places.insert(
        "spool_sts3215_drum".into(),
        sts.iter().flat_map(|b| [b.spool_pose().then(&Pose::trans([0.0, 0.0, HUB_TOP])), b.spool_pose().then(&Pose::trans([0.0, 0.0, HUB_TOP + DRUM_H])).then(&Pose::rot([0.0, 0.0, 1.0], std::f64::consts::PI))]).collect(),
    );
    places.insert(Kind::Sc09.part().into(), bays().iter().filter(|b| b.kind == Kind::Sc09).map(|b| b.spool_pose()).collect());
    // Horn arms on the wrist servos, pointing along +z at home (the linkage sets the angle).
    let w1 = Pose::from_axes([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.5 * (ST_X[0] + ST_X[1]), ST_Y + HORN_TOP, ST_SHAFT_Z]);
    let w2 = Pose::from_axes([0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [-0.5 * (ST_X[0] + ST_X[1]), -ST_Y - HORN_TOP, ST_SHAFT_Z]);
    let (a1, a2) = crate::linkage::home_horn_angles(&m);
    places.insert("horn_arm_w1".into(), vec![w1.then(&Pose::rot([0.0, 0.0, 1.0], a1))]);
    places.insert("horn_arm_w2".into(), vec![w2.then(&Pose::rot([0.0, 0.0, 1.0], a2))]);
    Hand { model: m, parts, places, segs: [segs_all, ts].concat(), blocks: [blocks, vec![yoke]].concat(), lattices, palm_lines: pb.lines, seats: fb.seats, dev_ball: pb.dev_ball }
}

pub fn bought(hand: &Hand) -> Vec<Bought> {
    let mut v = Vec::new();
    // Steel dowel pins, ISO 8734 3 mm m6, on their joint lines (parent link).
    for j in &hand.model.joints {
        let Some(len) = hand.parts.iter().flat_map(|p| p.pins.iter()).find(|(n, _)| n == &j.name).map(|x| x.1) else { continue };
        let c = j.origin.t;
        let ax = unit(j.origin.vector(j.axis));
        v.push(Bought { name: format!("pin_{}", j.name), link: j.parent.clone(), shape: cylinder(sub(c, scale(ax, 0.5 * len)), add(c, scale(ax, 0.5 * len)), 0.5 * PIN_D), mat: 4, res: 0.15, mesh: None });
    }
    // Termination pins (C3) and the fingertip FSRs.
    for s in &hand.segs {
        for (k, (a, b)) in crate::parts::knot_pins(s).into_iter().enumerate() {
            v.push(Bought { name: format!("knot_pin_{}_{k}", s.name), link: s.link.clone(), shape: cylinder(a, b, 0.5 * PIN_D), mat: 4, res: 0.15, mesh: None });
        }
        if let Some([sx, sz]) = s.screw {
            // Shell magnets: one in the boss's end, one in the core socket's floor.
            let bb = s.hy(sz) - INSET - 3.0;
            for (k, y0) in [bb + 0.05, bb - 0.25 - MAG_T - 0.05].iter().enumerate() {
                v.push(Bought { name: format!("magnet_{}_{k}", s.name), link: s.link.clone(), shape: cylinder([sx, *y0, sz], [sx, y0 + MAG_T, sz], 0.5 * MAG_D), mat: 4, res: 0.15, mesh: None });
            }
        }
        if let Some(f) = crate::parts::fsr_site(s) {
            let disc = cylinder(add(f, [0.0, 0.1, 0.0]), add(f, [0.0, 0.1 + crate::parts::FSR_T, 0.0]), crate::parts::FSR_R);
            v.push(Bought { name: format!("fsr400_{}", s.link), link: s.link.clone(), shape: disc, mat: 3, res: 0.1, mesh: None });
        }
    }
    // Two 40 x 40 x 10 mm fans in the servo bay (R3), blowing through the palmar cover.
    for (i, [x, z]) in FANS.iter().enumerate() {
        let frame = rbox([*x, FAN_Y + 0.5 * FAN_T, *z], [0.5 * FAN_SIZE, 0.5 * FAN_T, 0.5 * FAN_SIZE], 2.0);
        let bore = cylinder([*x, FAN_Y - 1.0, *z], [*x, FAN_Y + FAN_T + 1.0, *z], 0.5 * FAN_SIZE - 1.5);
        let hub = cylinder([*x, FAN_Y, *z], [*x, FAN_Y + FAN_T, *z], 9.0);
        v.push(Bought { name: format!("fan_40x10_{}", i + 1), link: "forearm".into(), shape: frame.minus(&bore).union(&hub), mat: 3, res: 0.3, mesh: None });
    }
    for b in bays() {
        let [x0, x1] = b.kind.body_x();
        let body = b.body(0.0);
        let shaft = cylinder([b.row * x1, SHAFT_Y, b.z], [b.row * b.kind.spool_face_x(), SHAFT_Y, b.z], if b.kind == Kind::Sts { STS_HORN_R } else { 2.4 });
        let mut s = body.union(&shaft);
        if b.kind == Kind::Sc09 {
            let [y0, y1] = b.kind.body_y();
            let (a, c) = (b.row * SC09_EAR_X, b.row * (SC09_EAR_X + 2.4));
            s = s.union(&bx([a.min(c), y0 - 4.6, b.z - 6.0], [a.max(c), y1 + 4.6, b.z + 6.0]));
        }
        let _ = x0;
        let name = if b.kind == Kind::Sts { format!("sts3215_{:02}", b.id) } else { format!("sc09_{:02}", b.id) };
        v.push(Bought { name, link: "forearm".into(), shape: s, mat: 3, res: 0.5, mesh: None });
    }
    for (i, xs) in [1.0, -1.0].iter().enumerate() {
        let (x0, x1) = (xs * ST_X[0], xs * ST_X[1]);
        let body = rbox([0.5 * (x0 + x1), 0.0, 0.5 * (ST_Z[0] + ST_Z[1])], [0.5 * (ST_X[1] - ST_X[0]), ST_Y, 0.5 * (ST_Z[1] - ST_Z[0])], 1.5);
        let sx = 0.5 * (x0 + x1);
        let horn = cylinder([sx, xs * ST_Y, ST_SHAFT_Z], [sx, xs * (ST_Y + HORN_TOP), ST_SHAFT_Z], 10.0);
        v.push(Bought { name: format!("st3215_{}", 17 + i), link: "forearm".into(), shape: body.union(&horn), mat: 3, res: 0.5, mesh: None });
    }
    let b = crate::board::board();
    let c0 = b.to_hand(0.0, 0.0);
    let c1 = b.to_hand(b.width, b.height);
    let board = bx([c0[0].min(c1[0]), PCB_BACK_Y - b.thickness, c0[2].min(c1[2])], [c0[0].max(c1[0]), PCB_BACK_Y, c0[2].max(c1[2])]);
    // The electronics workstream's model (board x along +z hand, its top side palmar).
    let stl = crate::root().join("docs/handkit/pcb/handkit-carrier.stl");
    let mesh = std::fs::read(&stl).ok().map(|bytes| {
        let m = crate::io::read_stl(&bytes);
        let pose = Pose::from_axes([0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [-0.5 * b.height, PCB_BACK_Y - b.thickness, PCB_Z[0]]);
        m.transformed(&pose)
    });
    v.push(Bought { name: "carrier_board".into(), link: "forearm".into(), shape: board, mat: 5, res: 0.5, mesh });
    v
}
