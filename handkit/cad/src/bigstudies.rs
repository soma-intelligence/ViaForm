//! The palm chassis and the forearm spine studies (they need the whole hand to know what
//! moves past them).

use viaform_generative::solid::{Load, LoadCase, Region, Study, Support};

use crate::forearm::*;
use crate::geom::*;
use crate::model::*;
use crate::palm::*;
use crate::parts::*;
use crate::sdf::*;
use crate::studies::{DROP_G, G_MM, study};

fn force(r: Region, f: V3) -> Load {
    Load::Force { region: r, force: f }
}

fn case(name: &str, loads: Vec<Load>, acc: Option<V3>) -> LoadCase {
    LoadCase { name: name.into(), loads, acceleration: acc, weight: 1.0 }
}

pub fn palm_inputs() -> (Model, PalmBuild, Vec<BlockSpec>, BlockSpec) {
    let m = model();
    let mut blocks = Vec::new();
    let mut prox = Vec::new();
    for fi in 0..4 {
        let (k, segs) = finger_segs(fi);
        blocks.push(k);
        prox.push(segs[0].clone());
    }
    let (yoke, ts) = thumb_parts();
    let pb = build_palm(&m, &blocks, &prox, &yoke, &ts[0], &cross_solid(), &tines());
    (m, pb, blocks, yoke)
}

pub fn palm_study() -> Option<(Study, Shape)> {
    let (m, pb, blocks, yoke) = palm_inputs();
    let sup = Support { region: Region::Tube { base: [0.0, -12.0, 0.0], axis: [0.0, 1.0, 0.0], inner: 0.5 * press_bore(), outer: 5.5, length: 24.0 }, fix: [true; 3] };
    let mut caps: Vec<(Region, V3)> = Vec::new();
    for k in &blocks {
        let f = m.joint(&k.joints[0]).origin;
        let h = 0.5 * k.parent.width;
        caps.push((Region::Tube { base: f.point([0.0, -h, 0.0]), axis: f.vector([0.0, 1.0, 0.0]), inner: 0.5 * press_bore(), outer: 4.5, length: 2.0 * h }, f.vector([0.0, 0.0, 1.0])));
    }
    {
        let f = m.joint("thumb_cmc_flex").origin.then(&yoke.parent.frame);
        let h = 0.5 * yoke.parent.width;
        caps.push((Region::Tube { base: f.point([-h, 0.0, 0.0]), axis: f.vector([1.0, 0.0, 0.0]), inner: 0.5 * press_bore(), outer: 4.5, length: 2.0 * h }, m.joint("thumb_cmc_flex").origin.vector([0.0, 0.0, 1.0])));
    }
    let pull = TENDON_PULL_N + TENDON_PRE_N;
    let mut tendon: Vec<Load> = caps.iter().map(|(r, z)| force(*r, scale(*z, -pull))).collect();
    let plate_z = 14.0 - DEV_OFFSET;
    for s in [-1.0, 1.0] {
        tendon.push(force(Region::Box { min: [s * 16.0 - 4.0, -8.0, plate_z], max: [s * 16.0 + 8.0, 8.0, plate_z + 6.0] }.sorted(), [0.0, 0.0, 0.5 * pull * caps.len() as f64]));
    }
    let palm_face = Region::Box { min: [-34.0, -16.0, 20.0 - DEV_OFFSET], max: [24.0, -9.0, 60.0 - DEV_OFFSET] };
    let carry: Vec<Load> = caps.iter().map(|(r, _)| force(*r, [0.0, -9.81 * 1.6 / caps.len() as f64, 0.0])).collect();
    let hang: Vec<Load> = caps.iter().map(|(r, _)| force(*r, [0.0, 0.0, -9.81 * 1.6 / caps.len() as f64])).collect();
    let side: Vec<Load> = caps.iter().map(|(r, _)| force(*r, [5.0, 0.0, 0.0])).collect();
    let drop: Vec<Load> = caps.iter().map(|(r, _)| force(*r, [0.0, -12.0, 0.0])).collect();
    let cases = vec![
        case("tendons_all_fingers_110N_plus_10N", tendon, None),
        case("power_grasp_20N", vec![force(palm_face, [0.0, 20.0, 0.0])], None),
        case("carry_1kg_palm_down", carry, None),
        case("carry_1kg_hanging", hang, None),
        case("side_push_5N_each", side, None),
        case("drop_1m_100g", drop, Some([0.0, -DROP_G * G_MM, 0.0])),
    ];
    let mut s = study("palm_chassis", &pb.space, &pb.keep, &pb.cuts, 1.4, [0.0, 1.0, 0.0], vec![sup], cases);
    s.iterations = 40;
    s.max_displacement = Some(0.5);
    Some((s, pb.keep))
}

pub fn spine_study() -> Option<(Study, Shape)> {
    let m = model();
    let palm_outer = palm_outer_hand().at(hand_to_palm());
    let lever = wrist_keeps();
    let fb = build_forearm(&m, &palm_outer, &lever);
    let base = Support { region: Region::Box { min: [-40.0, -38.0, SPINE_Z[0] - 1.0], max: [40.0, 18.0, SPINE_Z[0] + 5.0] }, fix: [true; 3] };
    // Each row servo: the pull and the antagonist's pretension react between the servo's
    // mounting (pulled toward the stop bar, +y) and the stop bar's screws (pushed back, -y).
    let mut tendon = Vec::new();
    let per = TENDON_PULL_N + TENDON_PRE_N;
    let bays = bays();
    for b in &bays {
        let pts = b.screws();
        for (p, _) in &pts {
            tendon.push(force(Region::Box { min: sub(*p, [3.0, 2.0, 3.0]), max: add(*p, [3.0, 2.0, 3.0]) }.sorted(), [0.0, per / pts.len() as f64, 0.0]));
        }
    }
    for row in [-1.0, 1.0] {
        let zs: Vec<f64> = bays.iter().filter(|b| b.row == row).map(|b| b.z).collect();
        let n = bays.iter().filter(|b| b.row == row).count() as f64;
        let (z0, z1) = (zs.iter().copied().fold(f64::INFINITY, f64::min), zs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        let k = 4.0;
        for i in 0..4 {
            let z = z0 + (z1 - z0) * i as f64 / 3.0;
            let c = [row * 9.0, BAR_Y[0] - 3.0, z];
            tendon.push(force(Region::Box { min: sub(c, [3.0, 2.0, 3.0]), max: add(c, [3.0, 2.0, 3.0]) }.sorted(), [0.0, -per * n / k, 0.0]));
        }
    }
    let tine = Region::Box { min: [-15.0, -6.5, -6.5], max: [15.0, 6.5, 6.5] };
    let w1_wall = Region::Box { min: [1.0, -18.0, ST_Z[1] + 0.2], max: [27.5, 14.0, ST_Z[1] + 3.4] };
    let cases = vec![
        case("tendons_16_row_servos_110N_plus_10N", tendon, None),
        case("wrist_1kg_horizontal", vec![force(tine, [0.0, -15.7, 80.0]), force(w1_wall, [0.0, 0.0, -80.0])], None),
        case("wrist_side_push", vec![force(tine, [15.0, 0.0, 0.0])], None),
        case("drop_1m_100g", vec![force(tine, [0.0, -100.0, 0.0])], Some([0.0, -DROP_G * G_MM, 0.0])),
    ];
    let mut s = study("forearm_spine", &fb.spine_space, &fb.spine_keep, &fb.spine_cuts, 2.6, [0.0, 1.0, 0.0], vec![base], cases);
    s.iterations = 40;
    s.max_displacement = Some(1.0);
    Some((s, fb.spine_keep))
}

trait Sorted {
    fn sorted(self) -> Self;
}
impl Sorted for Region {
    fn sorted(self) -> Self {
        match self {
            Region::Box { min, max } => Region::Box { min: [0, 1, 2].map(|i| min[i].min(max[i])), max: [0, 1, 2].map(|i| min[i].max(max[i])) },
            r => r,
        }
    }
}
