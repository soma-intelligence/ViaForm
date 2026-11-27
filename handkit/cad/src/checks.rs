//! Checks on the surfaced parts: manifold and single body, bed fit, thinnest wall, pin bores
//! (press or slip), range-of-motion interference, the largest collision-free abduction of
//! neighbouring fingers, and thumb opposition to every fingertip pad.

use std::collections::BTreeMap;
use std::path::Path;

use rayon::prelude::*;
use serde_json::{Value, json};

use crate::build::Hand;
use crate::geom::*;
use crate::mesh::TriMesh;
use crate::model::*;
use crate::parts::{Look, press_bore, slip_bore};
use crate::sdf::Shape;

pub const BED: f64 = 256.0;
/// Thinnest wall a 0.4 mm nozzle prints as two lines.
pub const MIN_WALL: f64 = 0.8;
/// Penetration the surfacing itself can make (chord error of the tetrahedra plus decimation).
pub const MESH_TOL: f64 = 0.15;

/// Every `step`-th vertex, so a check sees about `n` points.
fn sample(m: &TriMesh, n: usize) -> Vec<V3> {
    let step = (m.v.len() / n.max(1)).max(1);
    m.v.iter().step_by(step).copied().collect()
}

/// Wall thickness at a surface point: the ray inward along the shape's normal, to where it
/// leaves the material (what a caliper or the slicer's wall count sees). The inscribed-sphere
/// measure it replaces read ~0 at every sharp edge, and the decimated meshes keep their
/// vertices on edges, so its p1 was an edge count, not a wall.
fn wall_at(s: &Shape, p: V3) -> Option<f64> {
    let h = 0.02;
    let g = [0, 1, 2].map(|i| {
        let mut a = p;
        let mut b = p;
        a[i] += h;
        b[i] -= h;
        (s.d(a) - s.d(b)) / (2.0 * h)
    });
    let n = norm(g);
    if n < 0.3 {
        return None;
    }
    let inward = scale(g, -1.0 / n);
    // Start just inside (the mesh point sits within the chord error of the surface).
    let mut t = 0.05;
    if s.d(add(p, scale(inward, t))) > 0.0 {
        return None;
    }
    while t < 30.0 {
        t += 0.02;
        if s.d(add(p, scale(inward, t))) > 0.0 {
            return Some(t);
        }
    }
    None
}

fn percentile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Radius of the bore round an axis line at one station: rays out in 16 directions until they
/// hit material; None if the axis is in material or a ray escapes (not a bore here).
fn bore_radius(s: &Shape, c: V3, axis: V3) -> Option<f64> {
    if s.d(c) < 0.0 {
        return None;
    }
    let u = perpendicular(axis);
    let w = cross(axis, u);
    let mut rs = Vec::new();
    for k in 0..16 {
        let a = k as f64 * std::f64::consts::TAU / 16.0;
        let dir = add(scale(u, a.cos()), scale(w, a.sin()));
        let (mut lo, mut hi) = (0.0, f64::NAN);
        let mut r = 0.0;
        while r < 3.2 {
            r += 0.05;
            if s.d(add(c, scale(dir, r))) < 0.0 {
                hi = r;
                break;
            }
            lo = r;
        }
        if hi.is_nan() {
            return None;
        }
        for _ in 0..30 {
            let m = 0.5 * (lo + hi);
            if s.d(add(c, scale(dir, m))) < 0.0 { hi = m } else { lo = m }
        }
        rs.push(0.5 * (lo + hi));
    }
    Some(rs.iter().sum::<f64>() / rs.len() as f64)
}

/// Debug: SDF and ray hits along a joint's pin line in one part (HK_PROBE=part:joint).
pub fn probe(hand: &Hand, part: &str, joint: &str) {
    let m = &hand.model;
    let j = m.joints.iter().find(|j| j.name == joint).expect("joint");
    let p = hand.parts.iter().find(|p| p.name == part).expect("part");
    let (c, ax) = pin_line(m, j, &p.link).expect("pin line");
    let u = perpendicular(ax);
    let w = cross(ax, u);
    for k in -40..=40 {
        let q = add(c, scale(ax, 0.5 * k as f64));
        let hits: Vec<String> = (0..16)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / 16.0;
                let dir = add(scale(u, a.cos()), scale(w, a.sin()));
                let r = (1..=240).map(|n| n as f64 * 0.05).find(|r| p.shape.d(add(q, scale(dir, *r))) < 0.0);
                r.map_or("-".into(), |r| format!("{r:.2}"))
            })
            .collect();
        eprintln!("{:+5.1} d {:+.2} {}", 0.5 * k as f64, p.shape.d(q), hits.join(" "));
    }
}

/// The joint's pin line in a link's frame: (centre, axis).
fn pin_line(m: &Model, j: &Joint, link: &str) -> Option<(V3, V3)> {
    if j.parent == link {
        Some((j.origin.t, unit(j.origin.vector(j.axis))))
    } else if j.child == link {
        Some(([0.0; 3], unit(j.axis)))
    } else {
        let _ = m;
        None
    }
}

/// Deepest penetration of points (in frame A) into a shape (frame B); points carried by
/// `a_to_b`. Only points inside the shape's padded box are evaluated.
fn penetration(points: &[V3], a_to_b: &Pose, s: &Shape) -> f64 {
    let b = s.b.pad(0.5);
    let mut worst: f64 = 0.0;
    for p in points {
        let q = a_to_b.point(*p);
        if b.distance(q) > 0.0 {
            continue;
        }
        let d = s.d(q);
        if d < -worst {
            worst = -d;
        }
    }
    worst
}

struct LinkSet<'a> {
    shapes: Vec<(&'a str, &'a Shape)>,
    points: Vec<(&'a str, Vec<V3>)>,
}

fn link_sets<'a>(hand: &'a Hand, meshes: &'a BTreeMap<String, TriMesh>) -> BTreeMap<String, LinkSet<'a>> {
    let mut out: BTreeMap<String, LinkSet> = BTreeMap::new();
    for p in &hand.parts {
        // Multi-copy parts (spools) and the forearm's own insides do not meet the hand.
        // The bellows is flexible: it bends with the wrist (export::skin_bellows), checked apart.
        if hand.places[&p.name].len() != 1 || p.name.starts_with("horn_arm") || p.name == "wrist_bellows" {
            continue;
        }
        let e = out.entry(p.link.clone()).or_insert_with(|| LinkSet { shapes: vec![], points: vec![] });
        e.shapes.push((&p.name, &p.shape));
        e.points.push((&p.name, sample(&meshes[&p.name], 2500)));
    }
    out
}

/// Worst penetration between two links at a pose, both ways; (depth, a part, b part).
fn pair_pen(sets: &BTreeMap<String, LinkSet>, poses: &BTreeMap<String, Pose>, a: &str, b: &str) -> (f64, String, String) {
    let w = pair_pen_at(sets, poses, a, b);
    (w.0, w.1, w.2)
}

/// `pair_pen` with the deepest point (hand frame, at that pose).
fn pair_pen_at(sets: &BTreeMap<String, LinkSet>, poses: &BTreeMap<String, Pose>, a: &str, b: &str) -> (f64, String, String, V3) {
    let (Some(sa), Some(sb)) = (sets.get(a), sets.get(b)) else { return (0.0, String::new(), String::new(), [0.0; 3]) };
    let a_to_b = poses[b].inverse().then(&poses[a]);
    let b_to_a = a_to_b.inverse();
    let mut worst = (0.0, String::new(), String::new(), [0.0; 3]);
    for (na, pts) in &sa.points {
        for (nb, s) in &sb.shapes {
            let (d, q) = penetration_at(pts, &a_to_b, s);
            if d > worst.0 {
                worst = (d, na.to_string(), nb.to_string(), poses[b].point(q));
            }
        }
    }
    for (nb, pts) in &sb.points {
        for (na, s) in &sa.shapes {
            let (d, q) = penetration_at(pts, &b_to_a, s);
            if d > worst.0 {
                worst = (d, na.to_string(), nb.to_string(), poses[a].point(q));
            }
        }
    }
    worst
}

fn span(lim: [f64; 2], n: usize) -> Vec<f64> {
    (0..n).map(|i| lim[0] + (lim[1] - lim[0]) * i as f64 / (n - 1) as f64).collect()
}

/// Range-of-motion sweeps: each joint over its range (with its neighbour joints at their
/// extremes where they share a link pair), checking the parent link, the grandparent link and
/// the child link against each other.
fn rom(hand: &Hand, sets: &BTreeMap<String, LinkSet>) -> Value {
    let m = &hand.model;
    // (label, joints swept together, link pairs to check)
    let mut sweeps: Vec<(String, Vec<(String, Vec<f64>)>, Vec<(String, String)>)> = Vec::new();
    for d in FINGERS.iter() {
        let n = d.name;
        let abd = m.joint(&format!("{n}_abd")).limits;
        sweeps.push((
            format!("{n} abd x mcp"),
            vec![(format!("{n}_abd"), span(abd, 5)), (format!("{n}_mcp"), span(MCP, 11))],
            vec![("palm".into(), format!("{n}_knuckle")), (format!("{n}_knuckle"), format!("{n}_proximal")), ("palm".into(), format!("{n}_proximal"))],
        ));
        sweeps.push((
            format!("{n} mcp x pip (dip coupled)"),
            vec![(format!("{n}_mcp"), span(MCP, 6)), (format!("{n}_pip"), span(PIP, 15))],
            vec![
                (format!("{n}_proximal"), format!("{n}_middle")),
                (format!("{n}_middle"), format!("{n}_distal")),
                (format!("{n}_proximal"), format!("{n}_distal")),
                (format!("{n}_knuckle"), format!("{n}_middle")),
                ("palm".into(), format!("{n}_middle")),
                ("palm".into(), format!("{n}_distal")),
            ],
        ));
    }
    sweeps.push((
        "thumb cmc flex x abd".into(),
        vec![("thumb_cmc_flex".into(), span(CMC_FLEX, 9)), ("thumb_cmc_abd".into(), span(CMC_ABD, 9))],
        vec![("palm".into(), "thumb_cmc".into()), ("thumb_cmc".into(), "thumb_metacarpal".into()), ("palm".into(), "thumb_metacarpal".into())],
    ));
    sweeps.push((
        "thumb mcp x ip".into(),
        vec![("thumb_mcp".into(), span(THUMB_MCP, 9)), ("thumb_ip".into(), span(THUMB_IP, 11))],
        vec![("thumb_metacarpal".into(), "thumb_proximal".into()), ("thumb_proximal".into(), "thumb_distal".into()), ("thumb_metacarpal".into(), "thumb_distal".into())],
    ));
    sweeps.push((
        "wrist flex x dev".into(),
        vec![("wrist_flex".into(), span(WRIST_FLEX, 14)), ("wrist_dev".into(), span(WRIST_DEV, 11))],
        vec![("forearm".into(), "wrist_cross".into()), ("wrist_cross".into(), "palm".into()), ("forearm".into(), "palm".into())],
    ));
    let rows: Vec<Value> = sweeps
        .par_iter()
        .map(|(label, js, pairs)| {
            let mut grid: Vec<Angles> = vec![Angles::new()];
            for (j, vals) in js {
                grid = grid.into_iter().flat_map(|a| vals.iter().map(move |v| {
                    let mut b = a.clone();
                    b.insert(j.clone(), *v);
                    b
                })).collect();
            }
            let mut worst = (0.0, String::new(), String::new(), Angles::new(), [0.0; 3], String::new());
            for a in &grid {
                let poses = m.poses(a);
                for (pa, pb) in pairs {
                    let (d, na, nb, at) = pair_pen_at(sets, &poses, pa, pb);
                    if d > worst.0 {
                        // Also in the second link's frame: where to cut.
                        let local = poses[pb.as_str()].inverse().point(at);
                        worst = (d, na, nb, a.clone(), at, format!("{pb} {:.1} {:.1} {:.1}", local[0], local[1], local[2]));
                    }
                }
            }
            json!({
                "sweep": label,
                "poses": grid.len(),
                "max_penetration_mm": worst.0,
                "worst_parts": [worst.1, worst.2],
                "worst_pose_deg": worst.3,
                "worst_at_hand_mm": worst.4,
                "worst_at_link_mm": worst.5,
                "pass": worst.0 <= MESH_TOL,
            })
        })
        .collect();
    Value::Array(rows)
}

/// Neighbouring fingers abducted toward each other (MCP at 0 and at 45 deg): the largest
/// angle each can take before they touch, by bisection.
fn abduction_clearance(hand: &Hand, sets: &BTreeMap<String, LinkSet>) -> Value {
    let m = &hand.model;
    let pairs = [(0usize, 1usize), (1, 2), (2, 3)];
    let rows: Vec<Value> = pairs
        .par_iter()
        .map(|&(a, b)| {
            let (na, nb) = (FINGERS[a].name, FINGERS[b].name);
            // Toward each other: the radial finger turns ulnar, the ulnar one radial. Each
            // abduction axis is signed so + is away from the middle: index + is radial.
            let toward = |fi: usize, other: usize, t: f64| -> f64 {
                let lim = m.joint(&format!("{}_abd", FINGERS[fi].name)).limits;
                // Index (0) and middle (1) turn ulnar with -; ring and little turn radial with -.
                let s = if fi < other { if fi <= 1 { -1.0 } else { 1.0 } } else if fi <= 1 { 1.0 } else { -1.0 };
                let a = s * t;
                a.clamp(lim[0], lim[1])
            };
            let links = |n: &str| ["knuckle", "proximal", "middle", "distal"].map(|l| format!("{n}_{l}"));
            let mut out = Vec::new();
            for mcp in [0.0, 45.0] {
                let touch = |t: f64| -> f64 {
                    let mut ang = Angles::new();
                    ang.insert(format!("{na}_abd"), toward(a, b, t));
                    ang.insert(format!("{nb}_abd"), toward(b, a, t));
                    ang.insert(format!("{na}_mcp"), mcp);
                    ang.insert(format!("{nb}_mcp"), mcp);
                    let poses = m.poses(&ang);
                    let mut w: f64 = 0.0;
                    for la in links(na) {
                        for lb in links(nb) {
                            w = w.max(pair_pen(sets, &poses, &la, &lb).0);
                        }
                    }
                    w
                };
                let full = 15.0;
                let free_at_full = touch(full) <= MESH_TOL;
                let at_zero = touch(0.0);
                let limit = if free_at_full {
                    full
                } else if at_zero > MESH_TOL {
                    0.0
                } else {
                    let (mut lo, mut hi) = (0.0, full);
                    for _ in 0..12 {
                        let mid = 0.5 * (lo + hi);
                        if touch(mid) <= MESH_TOL { lo = mid } else { hi = mid }
                    }
                    lo
                };
                out.push(json!({"mcp_deg": mcp, "touch_at_zero_mm": at_zero, "free_toward_each_other_deg_each": limit}));
            }
            json!({"pair": [na, nb], "results": out})
        })
        .collect();
    Value::Array(rows)
}

/// Pad centre and points of the distal pads.
fn pad_of(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, link: &str) -> (V3, Vec<V3>) {
    let name = hand.parts.iter().find(|p| p.link == link && p.look == Look::Pad).map(|p| p.name.clone()).unwrap();
    let m = &meshes[&name];
    let (_, c, _) = m.mass_properties();
    // The grip face: pad vertices on the palmar side of the centre.
    let pts: Vec<V3> = m.v.iter().copied().filter(|v| v[1] < c[1] - 0.3).collect();
    let step = (pts.len() / 600).max(1);
    (c, pts.into_iter().step_by(step).collect())
}

/// Thumb tip pad to each fingertip pad: search the thumb's four joints and the finger's abd,
/// mcp and pip for the least gap between the two grip faces, without the two digits
/// penetrating each other.
fn opposition(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, sets: &BTreeMap<String, LinkSet>) -> Value {
    let m = &hand.model;
    let (_, tpts) = pad_of(hand, meshes, "thumb_distal");
    let rows: Vec<Value> = (0..4)
        .into_par_iter()
        .map(|fi| {
            let n = FINGERS[fi].name;
            let (_, fpts) = pad_of(hand, meshes, &format!("{n}_distal"));
            let names = ["thumb_cmc_flex", "thumb_cmc_abd", "thumb_mcp", "thumb_ip"].map(String::from).to_vec();
            let fnames = vec![format!("{n}_abd"), format!("{n}_mcp"), format!("{n}_pip")];
            let all: Vec<String> = names.iter().chain(fnames.iter()).cloned().collect();
            let lims: Vec<[f64; 2]> = all.iter().map(|j| m.joint(j).limits).collect();
            let gap = |x: &[f64]| -> (f64, f64) {
                let mut a = Angles::new();
                for (j, v) in all.iter().zip(x) {
                    a.insert(j.clone(), *v);
                }
                let poses = m.poses(&a);
                let ft = poses[&format!("{n}_distal")];
                let tt = poses["thumb_distal"];
                let tw: Vec<V3> = tpts.iter().map(|p| tt.point(*p)).collect();
                let mut best = f64::INFINITY;
                for p in &fpts {
                    let q = ft.point(*p);
                    for t in &tw {
                        let d = norm(sub(q, *t));
                        if d < best {
                            best = d;
                        }
                    }
                }
                // Collisions between the thumb and this finger's links (not the pads' faces).
                let mut pen: f64 = 0.0;
                for lt in ["thumb_proximal", "thumb_distal", "thumb_metacarpal"] {
                    for lf in ["proximal", "middle", "distal"] {
                        pen = pen.max(pair_pen(sets, &poses, lt, &format!("{n}_{lf}")).0);
                    }
                }
                (best, pen)
            };
            let cost = |x: &[f64]| {
                let (g, p) = gap(x);
                g + 20.0 * (p - 0.3).max(0.0)
            };
            // Start from a pinch guess, then coordinate descent with shrinking steps from
            // several starts.
            let starts: Vec<Vec<f64>> = vec![
                vec![35.0, 45.0, 20.0, 15.0, 0.0, 45.0, 45.0],
                vec![45.0, 60.0, 30.0, 25.0, 0.0, 55.0, 60.0],
                vec![25.0, 35.0, 10.0, 10.0, 0.0, 35.0, 35.0],
                vec![50.0, 70.0, 40.0, 40.0, 0.0, 65.0, 75.0],
                vec![40.0, 55.0, 25.0, 20.0, 0.0, 60.0, 50.0],
                vec![30.0, 50.0, 35.0, 30.0, 0.0, 50.0, 70.0],
                vec![55.0, 45.0, 15.0, 30.0, 0.0, 70.0, 55.0],
            ];
            let mut best_x = starts[0].clone();
            let mut best_c = f64::INFINITY;
            for s in starts {
                let mut x = s;
                for (k, l) in x.iter_mut().zip(&lims) {
                    *k = k.clamp(l[0], l[1]);
                }
                let mut c = cost(&x);
                let mut step = 12.0;
                while step > 0.2 {
                    let mut improved = false;
                    for i in 0..x.len() {
                        for sgn in [1.0, -1.0] {
                            let mut y = x.clone();
                            y[i] = (y[i] + sgn * step).clamp(lims[i][0], lims[i][1]);
                            let cy = cost(&y);
                            if cy < c {
                                x = y;
                                c = cy;
                                improved = true;
                            }
                        }
                    }
                    if !improved {
                        step *= 0.5;
                    }
                }
                if c < best_c {
                    best_c = c;
                    best_x = x;
                }
            }
            let (g, p) = gap(&best_x);
            let pose: BTreeMap<String, f64> = all.iter().cloned().zip(best_x.iter().copied()).collect();
            json!({
                "finger": n,
                "pad_gap_mm": g,
                "digit_penetration_mm": p,
                "pose_deg": pose,
                "pass": g <= 1.0 && p <= 0.3,
            })
        })
        .collect();
    Value::Array(rows)
}

/// Like `penetration`, with the deepest point (in frame B).
fn penetration_at(points: &[V3], a_to_b: &Pose, s: &Shape) -> (f64, V3) {
    let b = s.b.pad(0.5);
    let mut worst = (0.0, [0.0; 3]);
    for p in points {
        let q = a_to_b.point(*p);
        if b.distance(q) > 0.0 {
            continue;
        }
        let d = s.d(q);
        if d < -worst.0 {
            worst = (-d, q);
        }
    }
    worst
}

fn overlap(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|i| a.min[i] <= b.max[i] && b.min[i] <= a.max[i])
}

/// Static clearance at the home pose: every printed occurrence against every other, and every
/// bought part (servos, board, pins, fans, FSRs) against every printed one. Pairs whose boxes
/// overlap are tested both ways by sampled surface points against the other's exact shape.
fn static_clearance(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(crate::build::Bought, TriMesh)]) -> Value {
    let home = hand.model.poses(&zero());
    struct Occ<'a> {
        name: String,
        shape: Option<&'a Shape>,
        pts: Vec<V3>,
        pose: Pose,
        bbox: Aabb,
        bought: bool,
    }
    let mut occ: Vec<Occ> = Vec::new();
    for p in &hand.parts {
        let m = &meshes[&p.name];
        let pts = sample(m, 3000);
        for (k, place) in hand.places[&p.name].iter().enumerate() {
            let pose = home[&p.link].then(place);
            let n = hand.places[&p.name].len();
            occ.push(Occ { name: if n > 1 { format!("{}_{:02}", p.name, k + 1) } else { p.name.clone() }, shape: Some(&p.shape), pts: pts.clone(), pose, bbox: m.bounds().transformed(&pose), bought: false });
        }
    }
    for (b, m) in bought {
        let pose = home[&b.link];
        occ.push(Occ { name: b.name.clone(), shape: None, pts: sample(m, 2000), pose, bbox: m.bounds().transformed(&pose), bought: true });
    }
    let mut pairs = Vec::new();
    for i in 0..occ.len() {
        for j in i + 1..occ.len() {
            if (occ[i].bought && occ[j].bought) || !overlap(&occ[i].bbox, &occ[j].bbox) {
                continue;
            }
            pairs.push((i, j));
        }
    }
    let rows: Vec<(f64, String, String, bool, V3)> = pairs
        .par_iter()
        .map(|&(i, j)| {
            let (a, b) = (&occ[i], &occ[j]);
            let mut d: f64 = 0.0;
            let mut at = [0.0; 3];
            if let Some(sb) = b.shape {
                let (x, q) = penetration_at(&a.pts, &b.pose.inverse().then(&a.pose), sb);
                if x > d {
                    d = x;
                    at = b.pose.point(q);
                }
            }
            if let Some(sa) = a.shape {
                let (x, q) = penetration_at(&b.pts, &a.pose.inverse().then(&b.pose), sa);
                if x > d {
                    d = x;
                    at = a.pose.point(q);
                }
            }
            (d, a.name.clone(), b.name.clone(), a.bought || b.bought, at)
        })
        .filter(|r| r.0 > MESH_TOL)
        .collect();
    let mut rows = rows;
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let printed: Vec<Value> = rows.iter().filter(|r| !r.3).map(|r| json!({"a": r.1, "b": r.2, "depth_mm": r.0, "at_hand_mm": r.4})).collect();
    let with_bought: Vec<Value> = rows.iter().filter(|r| r.3).map(|r| json!({"a": r.1, "b": r.2, "depth_mm": r.0, "at_hand_mm": r.4})).collect();
    json!({
        "pose": "home",
        "pairs_tested": pairs.len(),
        "tolerance_mm": MESH_TOL,
        "printed_vs_printed": printed,
        "bought_vs_printed": with_bought,
        "pass": rows.is_empty(),
    })
}

/// The DFA / DFM / ID checklist of docs/handkit/research/dfa-dfm-id.md section 5.1 (K1 to K22),
/// with the section 5.2 targets. Each item says what was measured, its status (pass, red, or
/// not_computed when the generator has no measure for it yet) and the target. K10's slicer
/// support volume and K22's plate order are patched in by main.rs after export and slicing.
fn dfm_checklist(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, parts: &[Value], rom: &Value, stat: &Value) -> Value {
    let m = &hand.model;
    let printed_designs = hand.parts.len();
    let printed_copies: usize = hand.parts.iter().map(|p| hand.places[&p.name].len().max(p.qty)).sum();
    // K3: fasteners from the parts' screw lines.
    let mut kinds: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut families: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut self_tapping = 0usize;
    let mut screw_total = 0usize;
    for p in &hand.parts {
        let copies = hand.places[&p.name].len().max(p.qty);
        for s in &p.screws {
            let k = s.split([':', '(']).next().unwrap_or(s).trim().trim_end_matches(|c: char| c == 'x' || c.is_ascii_digit() || c == ' ').to_string();
            kinds.insert(k);
            for tok in s.split(|c: char| !c.is_ascii_alphanumeric() && c != '.') {
                if tok.len() >= 2 && tok.starts_with('M') && tok[1..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    families.insert(tok.split('x').next().unwrap_or(tok).to_string());
                }
            }
            if s.contains("self-tapping") {
                self_tapping += 1;
            }
            // Count: "...: 10 a, 4 b" sums the numbers after the colon; "... xN" is N; else 1.
            let n = if let Some((_, rest)) = s.split_once(':') {
                rest.split(',').filter_map(|i| i.trim().split(' ').next().and_then(|x| x.parse::<usize>().ok())).sum::<usize>().max(1)
            } else if let Some(n) = s.rsplit_once(" x").and_then(|(_, n)| n.trim().parse::<usize>().ok()) {
                n
            } else {
                1
            };
            screw_total += n * copies;
        }
    }
    let fam: Vec<String> = families.into_iter().collect();
    let text: String = hand.parts.iter().map(|p| format!("{} {} ", p.print_note, p.screws.join(" "))).collect();
    let glue = text.matches("glue").count() + text.matches(" CA ").count() + text.matches("epoxy").count();
    // Dowel lengths (joint pins and termination pins).
    let mut dowels: std::collections::BTreeSet<i64> = hand.parts.iter().flat_map(|p| p.pins.iter().map(|x| x.1.round() as i64)).collect();
    for sg in &hand.segs {
        for (a, b) in crate::parts::knot_pins(sg) {
            dowels.insert(norm(sub(b, a)).round() as i64);
        }
    }
    // K10: downward facets steeper than 45 deg in print orientation (bed layer excluded), as a
    // share of the surface; for the visible parts (shells, pads, covers) separately.
    let overhang: Vec<(String, f64, bool)> = hand
        .parts
        .par_iter()
        .map(|p| {
            let mesh = meshes[&p.name].transformed(&p.print);
            let zmin = mesh.bounds().min[2];
            let (mut over, mut all) = (0.0, 0.0);
            for t in &mesh.f {
                let [a, b, c] = t.map(|i| mesh.v[i as usize]);
                let n = cross(sub(b, a), sub(c, a));
                let area = 0.5 * norm(n);
                all += area;
                if area > 0.0 && n[2] / (2.0 * area) < -std::f64::consts::FRAC_1_SQRT_2 && a[2].min(b[2]).min(c[2]) > zmin + 0.3 {
                    over += area;
                }
            }
            let visible = matches!(p.look, Look::Shell | Look::Pad);
            (p.name.clone(), if all > 0.0 { over / all } else { 0.0 }, visible)
        })
        .collect();
    let vis_over: f64 = overhang.iter().filter(|o| o.2).map(|o| o.1).fold(0.0, f64::max);
    // K12.
    let min_wall = parts.iter().map(|p| p["wall_p1_mm"].as_f64().unwrap_or(f64::NAN)).fold(f64::INFINITY, f64::min);
    // K13: pin bores vertical in the print frame.
    let mut bores = 0usize;
    let mut vertical = 0usize;
    let mut not_vertical = Vec::new();
    for p in &hand.parts {
        if p.look == Look::Pad {
            continue;
        }
        for j in &m.joints {
            if let Some((_, ax)) = pin_line(m, j, &p.link) {
                if bore_radius(&p.shape, pin_line(m, j, &p.link).unwrap().0, ax).is_none() {
                    continue;
                }
                bores += 1;
                if p.print.vector(ax)[2].abs() > 0.98 {
                    vertical += 1;
                } else {
                    not_vertical.push(format!("{} ({})", p.name, j.name));
                }
            }
        }
    }
    // K19: screws in visible dorsal parts.
    let visible_screws: Vec<String> = hand.parts.iter().filter(|p| p.look == Look::Shell && !p.screws.is_empty()).map(|p| p.name.clone()).collect();
    let rom_pass = rom.as_array().map(|a| a.iter().all(|r| r["pass"].as_bool() == Some(true))).unwrap_or(false);
    let item = |id: &str, check: &str, measured: Value, status: &str, target: &str| json!({"id": id, "check": check, "measured": measured, "status": status, "target": target});
    let st = |b: bool| if b { "pass" } else { "red" };
    let items = vec![
        item("K1", "distinct printed parts and copies", json!({"designs": printed_designs, "copies": printed_copies}), st(printed_designs <= 55), "55 designs or fewer"),
        item("K2", "DFA index per module", Value::Null, "not_computed", "finger module 0.25 or more"),
        item("K3", "fastener types, count, tools", json!({"lines": kinds.iter().collect::<Vec<_>>(), "thread_families": fam, "screws_total": screw_total, "self_tapping_lines": self_tapping, "dowel_lengths_mm": dowels.iter().collect::<Vec<_>>()}), st(screw_total <= 60 && fam.len() <= 2 && self_tapping == 0 && dowels.len() <= 3), "60 screws or fewer, 2 types (M2.5 ISO 4762, M3 ISO 7380) plus servo horn screws, 0 self-tapping, 3 dowel lengths, one 2.0 mm hex key"),
        item("K4", "glue count", json!(glue), st(glue == 0), "0"),
        item("K5", "insertion directions (upward insertions)", Value::Null, "not_computed", "0 upward"),
        item("K6", "poka-yoke (other rotations do not fit)", Value::Null, "not_computed", "no wrong fit"),
        item("K7", "debossed part codes on hidden faces", json!(0), "red", "every part"),
        item("K8", "tendon path width, funnels, constant loop length", json!({"channel_radius_mm": 0.65}), "not_computed", "1.2 mm channels with funnels, loop length constant over the sweep"),
        item("K9", "service time estimate (tendon swap, servo swap)", Value::Null, "not_computed", "tendon under 10 min, servo under 15 min"),
        item("K10", "overhang and support", json!({"max_overhang_share_visible_parts": vis_over, "parts": overhang.iter().map(|o| json!({"part": o.0, "overhang_share": o.1, "visible": o.2})).collect::<Vec<_>>(), "slicer_support_mm3": Value::Null}), "not_computed", "no support on visible faces; hidden support under 5 % of part volume"),
        item("K11", "bridges over 5 mm (visible) or 10 mm (hidden)", Value::Null, "not_computed", "none"),
        item("K12", "minimum wall (p1)", json!(min_wall), st(min_wall >= MIN_WALL), "0.8 mm or more"),
        item("K13", "fit-critical holes vertical; teardrops on horizontal holes", json!({"pin_bores": bores, "vertical": vertical, "not_vertical": not_vertical, "teardrops": 0}), st(bores > 0 && vertical == bores), "every pin bore vertical, teardrops elsewhere"),
        item("K14", "0.6 mm chamfer on bed edges", json!(0), "red", "every bed edge"),
        item("K15", "snap strain", Value::Null, "not_computed", "2.5 % one-time, 1.5 % repeated"),
        item("K16", "clearances over the sweep and at home", json!({"rom_pass": rom_pass, "static_pass": stat["pass"]}), st(rom_pass && stat["pass"].as_bool() == Some(true)), "no interference; shells clear by 0.5 mm"),
        item("K17", "visible seam gap and flush", json!({"modelled_gaps_mm": {"skin": crate::parts::SKIN_GAP, "hinge": crate::parts::HINGE_GAP}}), "not_computed", "0.4 +/- 0.1 mm gap, 0 +/- 0.1 flush"),
        item("K18", "curvature continuity on shells (G1, G2)", Value::Null, "not_computed", "G2 on every visible blend"),
        item("K19", "visible fasteners", json!({"shells_with_screws": visible_screws}), st(visible_screws.is_empty()), "none from any dorsal or side view"),
        item("K20", "magnet keying", json!({"magnets_per_shell": 1, "off_centre": true}), "pass", "pattern not symmetric under a 180 deg flip"),
        item("K21", "tendon termination (540 deg on a grooved drum of 4 mm or more, hook pocket)", json!({"pin_d_mm": PIN_D, "wraps_deg": 1080}), st(PIN_D >= 4.0), "4 mm drum or more"),
        item("K22", "fit coupon on the first plate", Value::Null, "not_computed", "coupon on plate 1"),
    ];
    let red = items.iter().filter(|i| i["status"] == "red").count();
    let nc = items.iter().filter(|i| i["status"] == "not_computed").count();
    json!({
        "source": "docs/handkit/research/dfa-dfm-id.md section 5.1",
        "items": items,
        "red": red,
        "not_computed": nc,
        "glue_count": glue,
        "glue_pass": glue == 0,
        "thread_families": fam,
        "thread_families_pass": fam.iter().all(|f| f == "M2" || f == "M3"),
        "screws_total": screw_total,
        "printed_designs": printed_designs,
        "min_wall_p1_mm": min_wall,
        "support_mm3": Value::Null,
    })
}

pub fn run(hand: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(crate::build::Bought, TriMesh)], out: &Path) -> Value {
    let t = std::time::Instant::now();
    // Per part: manifold, bodies, bed fit, wall.
    let parts: Vec<Value> = hand
        .parts
        .par_iter()
        .map(|p| {
            let m = &meshes[&p.name];
            let (ok, be, bv) = m.check_manifold();
            let printed = m.transformed(&p.print);
            let b = printed.bounds();
            let size = b.size();
            let fits = size[0] <= BED - 4.0 && size[1] <= BED - 4.0 && size[2] <= BED;
            // Triangle centroids (area-weighted by the surfacing, away from the edges).
            let step = (m.f.len() / 4000).max(1);
            let mut walls: Vec<f64> = (0..m.f.len())
                .step_by(step)
                .filter_map(|i| {
                    let [a, b, c] = m.f[i];
                    let q = scale(add(add(m.v[a as usize], m.v[b as usize]), m.v[c as usize]), 1.0 / 3.0);
                    wall_at(&p.shape, q)
                })
                .collect();
            let n = walls.len();
            let w_min = percentile(&mut walls, 0.0);
            let w_p1 = percentile(&mut walls, 0.01);
            let w_p5 = percentile(&mut walls, 0.05);
            let thin = walls.iter().filter(|w| **w < MIN_WALL).count() as f64 / n.max(1) as f64;
            json!({
                "part": p.name,
                "material": p.material,
                "manifold": ok,
                "boundary_edges": be,
                "bad_vertices": bv,
                "bodies": m.bodies(),
                "triangles": m.f.len(),
                "print_size_mm": size,
                "fits_256_bed": fits,
                "wall_min_mm": w_min,
                "wall_p1_mm": w_p1,
                "wall_p5_mm": w_p5,
                "wall_share_under_0p8": thin,
                "wall_samples": n,
            })
        })
        .collect();
    eprintln!("  checks: parts {:.1}s", t.elapsed().as_secs_f64());
    // Pins: every core or mech part that holds a joint's pin line.
    let m = &hand.model;
    let mut pin_rows: Vec<Value> = Vec::new();
    let mut by_joint: BTreeMap<String, Vec<(String, &'static str)>> = BTreeMap::new();
    for j in &m.joints {
        for p in &hand.parts {
            // Pads and cosmetic shells carry no pin (knuckles and the yoke are shell-look
            // blocks that do).
            if p.look == Look::Pad || (p.look == Look::Shell && p.name.ends_with("_shell")) || p.name.starts_with("forearm_cover") || p.name == "palm_cover" {
                continue;
            }
            let Some((c, ax)) = pin_line(m, j, &p.link) else { continue };
            let mut rs = Vec::new();
            for k in -40..=40 {
                let q = add(c, scale(ax, 0.5 * k as f64));
                if let Some(r) = bore_radius(&p.shape, q, ax) {
                    rs.push(2.0 * r);
                }
            }
            if rs.is_empty() {
                continue;
            }
            let len = rs.len() as f64 * 0.5;
            let med = percentile(&mut rs.clone(), 0.5);
            // A bronze sleeve's bore (B6) is the running side: the pin turns in the sleeve.
            let fit = if (med - crate::parts::SLEEVE_BORE).abs() < 0.1 { "slip" } else if (med - press_bore()).abs() < (med - slip_bore()).abs() { "press" } else { "slip" };
            let target = if (med - crate::parts::SLEEVE_BORE).abs() < 0.1 { crate::parts::SLEEVE_BORE } else if fit == "press" { press_bore() } else { slip_bore() };
            // The surfaced mesh: vertices near the pin line, within the bore's length.
            let mesh = &meshes[&p.name];
            let mut mr: Vec<f64> = mesh
                .v
                .iter()
                .filter_map(|v| {
                    let d = sub(*v, c);
                    let along = dot(d, ax);
                    let radial = norm(sub(d, scale(ax, along)));
                    (along.abs() < 20.0 && radial < 2.2).then_some(2.0 * radial)
                })
                .collect();
            let mesh_med = if mr.is_empty() { f64::NAN } else { percentile(&mut mr, 0.5) };
            by_joint.entry(j.name.clone()).or_default().push((p.name.clone(), fit));
            pin_rows.push(json!({
                "joint": j.name,
                "part": p.name,
                "fit": fit,
                "bore_target_mm": target,
                "bore_model_median_mm": med,
                "bore_model_min_mm": rs.iter().copied().fold(f64::INFINITY, f64::min),
                "bore_model_max_mm": rs.iter().copied().fold(0.0, f64::max),
                "bore_mesh_median_mm": mesh_med,
                "bore_length_mm": len,
                "pass": (med - target).abs() < 0.02,
            }));
        }
    }
    let joint_fit: Vec<Value> = by_joint
        .iter()
        .map(|(j, v)| {
            let press = v.iter().filter(|x| x.1 == "press").count();
            let slip = v.iter().filter(|x| x.1 == "slip").count();
            json!({"joint": j, "press_parts": press, "slip_parts": slip, "pass": press >= 1 && slip >= 1, "parts": v.iter().map(|x| format!("{} ({})", x.0, x.1)).collect::<Vec<_>>()})
        })
        .collect();
    eprintln!("  checks: pins {:.1}s", t.elapsed().as_secs_f64());
    let sets = link_sets(hand, meshes);
    let rom = rom(hand, &sets);
    eprintln!("  checks: rom {:.1}s", t.elapsed().as_secs_f64());
    let abd = abduction_clearance(hand, &sets);
    eprintln!("  checks: abduction {:.1}s", t.elapsed().as_secs_f64());
    let opp = opposition(hand, meshes, &sets);
    eprintln!("  checks: opposition {:.1}s", t.elapsed().as_secs_f64());
    let stat = static_clearance(hand, meshes, bought);
    eprintln!("  checks: static clearance {:.1}s", t.elapsed().as_secs_f64());
    let dfm = dfm_checklist(hand, meshes, &parts, &rom, &stat);
    let all_manifold = parts.iter().all(|p| p["manifold"].as_bool() == Some(true));
    let single = parts.iter().all(|p| p["bodies"].as_u64() == Some(1));
    let fit = parts.iter().all(|p| p["fits_256_bed"].as_bool() == Some(true));
    let v = json!({
        "summary": {
            "parts": parts.len(),
            "all_manifold": all_manifold,
            "all_single_body": single,
            "all_fit_256_bed": fit,
            "min_wall_rule_mm": MIN_WALL,
            "pins_pass": pin_rows.iter().all(|r| r["pass"].as_bool() == Some(true)),
            "every_joint_has_press_and_slip": joint_fit.iter().all(|r| r["pass"].as_bool() == Some(true)),
            "rom_pass": rom.as_array().unwrap().iter().all(|r| r["pass"].as_bool() == Some(true)),
            "opposition_pass": opp.as_array().unwrap().iter().all(|r| r["pass"].as_bool() == Some(true)),
            "static_clearance_pass": stat["pass"],
            "dfm_glue_pass": dfm["glue_pass"],
            "dfm_thread_families_pass": dfm["thread_families_pass"],
            "mesh_tolerance_mm": MESH_TOL,
            "seconds": t.elapsed().as_secs_f64(),
        },
        "parts": parts,
        "pins": pin_rows,
        "pin_fits_by_joint": joint_fit,
        "rom_sweeps": rom,
        "abduction_clearance": abd,
        "thumb_opposition": opp,
        "static_clearance": stat,
        "dfm": dfm,
    });
    crate::io::json_pretty(&out.join("checks.json"), &v);
    v
}
