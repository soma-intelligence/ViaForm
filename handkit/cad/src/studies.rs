//! The generative studies: one per grown part, least mass at a safety factor of 2 on
//! knocked-down PETG, printed along the part's build direction with 45 deg overhangs. The
//! design space, the keep-in features and the keep-outs come from the part's own shapes
//! (voxel boxes), the loads from SPEC section 4: a 25 N tendon pull with 5 N on the
//! antagonist, a 10 N grip, a 5 N side push, a 20 N power grasp on the palm, the wrist
//! carrying 1 kg at the palm and a 1 m drop taken as a 100 g body deceleration (the TPU pads,
//! the shells and the arm give at least 10 mm of stopping distance: 4.43 m/s over 10 mm).

use std::collections::BTreeMap;
use std::path::Path;

use rayon::prelude::*;
use viaform_generative::solid::{LoadCase, Load, Manufacturing, Objective, Region, Study, Support};

use crate::forearm::*;
use crate::geom::*;
use crate::grow::{self, GrowSpec};
use crate::model::*;
use crate::parts::*;
use crate::sdf::*;

pub const DROP_G: f64 = 100.0;
pub const G_MM: f64 = 9810.0;

/// A study over `space` (keep `keep`, never fill `cuts`), in the part's link frame.
pub fn study(name: &str, space: &Shape, keep: &Shape, cuts: &Shape, voxel: f64, build: V3, supports: Vec<Support>, cases: Vec<LoadCase>) -> Study {
    let b = space.b.pad(voxel);
    let mut s = Study {
        name: name.into(),
        objective: Objective::Mass,
        min: b.min,
        max: b.max,
        voxel,
        material: grow::petg(),
        supports,
        cases,
        safety_factor: grow::SAFETY_FACTOR,
        max_displacement: Some(0.35),
        min_member: (2.0 * voxel).max(1.6),
        manufacturing: Manufacturing::Additive { build: unit(build), overhang: 45.0 },
        iterations: 45,
        volume_fraction: 0.35,
        smoothing: 6,
        exact_keep_outs: false,
        max_bodies: 1,
        ..Study::default()
    };
    let sp = space.clone();
    let ct = cuts.clone();
    s.keep_out = grow::mask_boxes(&s, &|p| sp.d(p) > 0.0 || ct.d(p) < 0.15);
    let kp = keep.clone();
    let ct2 = cuts.clone();
    let sp2 = space.clone();
    s.keep_in = grow::mask_boxes(&s, &|p| kp.d(p) < 0.0 && ct2.d(p) > 0.15 && sp2.d(p) < 0.0);
    s
}

fn tube_x(frame: &Pose, half: f64, inner: f64, outer: f64) -> Region {
    Region::Tube { base: frame.point([-half, 0.0, 0.0]), axis: frame.vector([1.0, 0.0, 0.0]), inner, outer, length: 2.0 * half }
}

fn fixed(r: Region) -> Support {
    Support { region: r, fix: [true; 3] }
}

fn case(name: &str, loads: Vec<Load>, acc: Option<V3>) -> LoadCase {
    LoadCase { name: name.into(), loads, acceleration: acc, weight: 1.0 }
}

fn force(r: Region, f: V3) -> Load {
    Load::Force { region: r, force: f }
}

/// A phalanx or metacarpal core.
pub fn seg_study(seg: &Seg) -> (Study, Shape) {
    let space = seg_core_space(seg);
    let keep = seg_core_keep(seg);
    let cuts = seg_core_cuts(seg, &seg_extra_cuts(seg));
    let p = seg.prox.expect("every core turns on a proximal pin");
    let supports = vec![fixed(tube_x(&p.frame, p.tongue_half, 0.5 * slip_bore(), 3.4))];
    let len = seg.len;
    let mut tendon = Vec::new();
    for l in &seg.lines {
        if l.knot.is_some() {
            let e = *l.pts.last().unwrap();
            let dir = unit(sub(l.pts[0], e));
            let f = if e[1] < 0.0 { TENDON_PULL_N } else { TENDON_PRE_N };
            tendon.push(force(Region::Sphere { center: e, radius: 2.0 }, scale(dir, f)));
        }
    }
    if let Some(d) = &seg.dist {
        // The child's tendons pull it back onto this pin.
        let w = 0.5 * d.width - 1.0;
        tendon.push(force(tube_x(&d.frame, w, 0.5 * press_bore(), 3.4), [0.0, 0.0, -(TENDON_PULL_N + TENDON_PRE_N)]));
    }
    let hy = seg.hy(0.7 * len);
    let grip_box = Region::Box { min: [-0.5 * seg.w[1], -hy, 0.45 * len], max: [0.5 * seg.w[1], -hy + INSET + 2.0, 0.95 * len] };
    let side_box = Region::Box { min: [-0.5 * seg.w[0], -hy, 0.7 * len], max: [0.5 * seg.w[0], hy, len] };
    let cases = vec![
        case("tendon_25N_plus_5N_antagonist", tendon, None),
        case("grip_10N", vec![force(grip_box, [0.0, 10.0, 0.0])], None),
        case("side_push_5N", vec![force(side_box, [5.0, 0.0, 0.0])], None),
        case("drop_1m_100g", vec![force(side_box, [0.0, -8.0, 0.0])], Some([0.0, -DROP_G * G_MM, 0.0])),
    ];
    let s = study(&format!("{}_core", seg.name), &space, &keep, &cuts, 0.7, [-1.0, 0.0, 0.0], supports, cases);
    (s, keep)
}

/// A knuckle or the thumb's yoke.
pub fn block_study(b: &BlockSpec) -> (Study, Shape) {
    let space = block_solid(b);
    let keep = block_keep(b);
    let cuts = block_cuts(b);
    let supports = vec![fixed(tube_x(&b.parent.frame, b.parent.tongue_half, 0.5 * slip_bore(), 3.4))];
    let w = 0.5 * b.child.width - 1.0;
    let pin = tube_x(&b.child.frame, w, 0.5 * press_bore(), 3.4);
    let mut tendon = vec![force(pin, scale(b.child.frame.vector([0.0, 0.0, 1.0]), -(TENDON_PULL_N + TENDON_PRE_N)))];
    for l in &b.lines {
        if l.knot.is_some() {
            let e = *l.pts.last().unwrap();
            let dir = unit(sub(l.pts[0], e));
            tendon.push(force(Region::Sphere { center: e, radius: 2.0 }, scale(dir, 0.5 * (TENDON_PULL_N + TENDON_PRE_N))));
        }
    }
    let cases = vec![
        case("tendon_25N_plus_5N_antagonist", tendon, None),
        case("grip_10N_through_pin", vec![force(pin, scale(b.child.frame.vector([0.0, 1.0, 0.0]), 10.0))], None),
        case("side_push_5N", vec![force(pin, scale(b.child.frame.vector([1.0, 0.0, 0.0]), 5.0))], None),
        case("drop_1m_100g", vec![force(pin, scale(b.child.frame.vector([0.0, -1.0, 0.0]), 15.0))], Some([0.0, -DROP_G * G_MM, 0.0])),
    ];
    let build = b.print.inverse().vector([0.0, 0.0, 1.0]);
    let s = study(&b.name, &space, &keep, &cuts, 0.7, build, supports, cases);
    (s, keep)
}

/// The wrist cross: held by the flexion pin, loaded through the deviation pin and the W1 rod.
pub fn cross_study() -> (Study, Shape) {
    let space = cross_solid();
    let keep = union(vec![
        tube([-8.9, 0.0, 0.0], [8.9, 0.0, 0.0], 1.4, 3.6),
        tube([0.0, -6.3, DEV_OFFSET], [0.0, 6.3, DEV_OFFSET], 1.4, 3.6),
        cylinder([-3.4, W1_LEVER_BALL[1], W1_LEVER_BALL[2]], [3.4, W1_LEVER_BALL[1], W1_LEVER_BALL[2]], 3.6),
    ])
    .and(&space);
    let cuts = cross_part().shape;
    let cuts = space.minus(&cuts).offset(-0.01);
    let flex = Region::Tube { base: [-8.9, 0.0, 0.0], axis: [1.0, 0.0, 0.0], inner: 0.5 * slip_bore(), outer: 3.2, length: 17.8 };
    let dev = Region::Tube { base: [0.0, -6.3, DEV_OFFSET], axis: [0.0, 1.0, 0.0], inner: 0.5 * slip_bore(), outer: 3.2, length: 12.6 };
    let ball = Region::Cylinder { base: [-3.4, W1_LEVER_BALL[1], W1_LEVER_BALL[2]], axis: [1.0, 0.0, 0.0], radius: 3.4, length: 6.8 };
    // Hand (0.6 kg) plus 1 kg at the palm, 100 mm out: 15.7 N, and the rod holding the torque
    // (1.6 N m over the 20 mm lever: 80 N).
    let cases = vec![
        case("wrist_1kg_horizontal", vec![force(dev, [0.0, -15.7, 0.0]), force(ball, [0.0, 0.0, 80.0])], None),
        case("wrist_1kg_hanging", vec![force(dev, [0.0, 0.0, -15.7])], None),
        case("side_push", vec![force(dev, [10.0, 0.0, 0.0])], None),
        case("drop_1m_100g", vec![force(dev, [0.0, -60.0, 0.0])], Some([0.0, -DROP_G * G_MM, 0.0])),
    ];
    let s = study("wrist_cross", &space, &keep, &cuts, 0.5, [1.0, 0.0, 0.0], vec![fixed(flex)], cases);
    (s, keep)
}

/// Grows (or loads) every study; returns the grown parts by part name.
pub fn grow_all(out: &Path, allow: bool, only: Option<&[String]>) -> BTreeMap<String, GrowSpec> {
    let mut specs: Vec<(String, Study, Shape)> = Vec::new();
    for fi in 0..4 {
        let (k, segs) = finger_segs(fi);
        let (s, keep) = block_study(&k);
        specs.push((k.name.clone(), s, keep));
        for sg in &segs {
            let (s, keep) = seg_study(sg);
            specs.push((format!("{}_core", sg.name), s, keep));
        }
    }
    let (y, ts) = thumb_parts();
    let (s, keep) = block_study(&y);
    specs.push((y.name.clone(), s, keep));
    for sg in &ts {
        let (s, keep) = seg_study(sg);
        specs.push((format!("{}_core", sg.name), s, keep));
    }
    let (s, keep) = cross_study();
    specs.push(("wrist_cross".into(), s, keep));
    if let Some((s, keep)) = crate::bigstudies::palm_study() {
        specs.push(("palm_chassis".into(), s, keep));
    }
    if let Some((s, keep)) = crate::bigstudies::spine_study() {
        specs.push(("forearm_spine".into(), s, keep));
    }
    let picked: Vec<&(String, Study, Shape)> = specs.iter().filter(|(n, _, _)| only.is_none_or(|o| o.iter().any(|x| x == n))).collect();
    // Small studies in parallel; the engine threads inside too.
    let results: Vec<(String, Option<GrowSpec>)> = picked
        .par_iter()
        .with_max_len(1)
        .map(|(n, s, keep)| {
            let r = grow::run(s, out, allow);
            (n.clone(), r.map(|g| GrowSpec { study: s.clone(), keep: keep.clone(), result: Some(g) }))
        })
        .collect();
    let mut map = BTreeMap::new();
    for (n, g) in results {
        if let Some(g) = g {
            map.insert(n, g);
        }
    }
    eprintln!("grown parts from the cache: {}/{}", map.len(), specs.len());
    map
}
