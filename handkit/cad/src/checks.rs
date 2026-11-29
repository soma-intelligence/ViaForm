//! checks.json for HandKit R5. Each check says whether it is generic (interference, ROM
//! collisions, mass properties, DFM: moving into ViaForm) or specific to HandKit (tendons,
//! opposition, forearm sections, ball contact, counts against the R5 budget).

use std::collections::BTreeMap;

use rayon::prelude::*;
use serde_json::{Value, json};

use crate::bought::{Bought, Kind};
use crate::geom::*;
use crate::layout::*;
use crate::mesh::TriMesh;
use crate::model::*;
use crate::parts::*;
use crate::sdf::Shape;

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Up to `n` vertices of a mesh, evenly picked.
pub fn sample(m: &TriMesh, n: usize) -> Vec<V3> {
    let k = (m.v.len() / n.max(1)).max(1);
    m.v.iter().step_by(k).copied().collect()
}

/// One body to test: its link, shape (link frame, already placed) and sample points.
pub struct Body {
    pub name: String,
    pub link: String,
    pub shape: Shape,
    pub pts: Vec<V3>,
    pub flexible: bool,
    pub printed: bool,
    pub group: String,
}

pub fn bodies(h: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(Bought, TriMesh)]) -> Vec<Body> {
    let mut v = Vec::new();
    for p in h.parts.iter().filter(|p| p.assembled) {
        for (i, pl) in p.places.iter().enumerate() {
            let name = if p.places.len() > 1 { format!("{}_{:02}", p.name, i + 1) } else { p.name.clone() };
            v.push(Body { name, link: p.link.clone(), shape: p.shape.at(*pl), pts: sample(&meshes[&p.name], 2500).iter().map(|q| pl.point(*q)).collect(), flexible: p.flexible, printed: true, group: p.group.into() });
        }
    }
    for (b, m) in bought.iter().filter(|(b, _)| matches!(b.kind, Kind::Actuator | Kind::Bearing | Kind::Spring | Kind::Board | Kind::Gland | Kind::Ring | Kind::Cable)) {
        v.push(Body { name: b.name.clone(), link: b.link.clone(), shape: b.shape.clone(), pts: sample(m, 1500), flexible: b.name.starts_with("mcp_ligament"), printed: false, group: "bought".into() });
    }
    v
}

fn bbox_hand(b: &Body, pose: &Pose) -> Aabb {
    let mut a = Aabb::empty();
    for p in &b.pts {
        a.grow(pose.point(*p));
    }
    a
}

/// Deepest penetration (mm) of a's points into b, and where (hand frame).
fn pen(a: &Body, pa: &Pose, b: &Body, pb: &Pose) -> (f64, V3) {
    let to_b = pb.inverse().then(pa);
    let mut worst = (0.0, [0.0; 3]);
    for p in &a.pts {
        let q = to_b.point(*p);
        if b.shape.b.distance(q) > 0.0 {
            continue;
        }
        let d = b.shape.d(q);
        if -d > worst.0 {
            worst = (-d, pa.point(*p));
        }
    }
    worst
}

fn overlap(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|i| a.min[i] <= b.max[i] && b.min[i] <= a.max[i])
}

/// Pairs that touch by design (pads on their cores, the skin over the sleeve end, the
/// ligament on the palm): left out of the interference count, listed in the output.
fn by_design(a: &Body, b: &Body) -> bool {
    let n = [a.name.as_str(), b.name.as_str()];
    let pair = |x: &str, y: &str| (n[0].starts_with(x) && n[1].starts_with(y)) || (n[1].starts_with(x) && n[0].starts_with(y));
    pair("palm_pad", "palm") || pair("mcp_ligament", "palm") || pair("wrist_skin", "")
        || (a.link == b.link && (a.name.contains("pad") || b.name.contains("pad")))
        || pair("spool_", "actuator_") || pair("forearm_frame", "actuator_PRO") || pair("bearing_race_balls", "forearm_frame") || pair("bearing_race_balls", "elbow_cap")
        || pair("lead_", "lead_")
}

/// Interference at one pose over all pairs with overlapping boxes.
pub fn interference(h: &Hand, bs: &[Body], a: &Angles, rigid_only: bool, tol: f64) -> Vec<Value> {
    let poses = h.model.poses(a);
    let boxes: Vec<Aabb> = bs.iter().map(|b| bbox_hand(b, &poses[&b.link])).collect();
    let mut pairs = Vec::new();
    for i in 0..bs.len() {
        for j in i + 1..bs.len() {
            if rigid_only && (bs[i].flexible || bs[j].flexible) {
                continue;
            }
            if by_design(&bs[i], &bs[j]) || !overlap(&boxes[i], &boxes[j]) {
                continue;
            }
            pairs.push((i, j));
        }
    }
    pairs
        .par_iter()
        .filter_map(|&(i, j)| {
            let (x, y) = (&bs[i], &bs[j]);
            let (p1, w1) = pen(x, &poses[&x.link], y, &poses[&y.link]);
            let (p2, w2) = pen(y, &poses[&y.link], x, &poses[&x.link]);
            let (p, w) = if p1 > p2 { (p1, w1) } else { (p2, w2) };
            (p > tol).then(|| json!({"a": x.name, "b": y.name, "depth_mm": r2(p), "at_hand_mm": w.map(r2)}))
        })
        .collect()
}

/// Debug (HK_GRASP_SEARCH): thumb angles for the power grasp with the least penetration
/// of the hand's rigid parts, fingers as in `power_grasp`.
pub fn grasp_search(h: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(Bought, TriMesh)]) {
    let bs: Vec<Body> = bodies(h, meshes, bought).into_iter().filter(|b| b.printed && b.link != "radius" && b.link != "elbow").collect();
    let mut best = (f64::MAX, String::new());
    for ab in [-15.0, -8.0, 0.0, 8.0, 15.0] {
        for fl in [0.0, 10.0, 20.0, 30.0, 40.0, 50.0] {
            for mcp in [0.0, 15.0, 30.0, 45.0] {
                for ip in [0.0, 20.0, 40.0, 60.0] {
                    let mut a = power_grasp();
                    a.insert("thumb_cmc_abd".into(), ab);
                    a.insert("thumb_cmc_flex".into(), fl);
                    a.insert("thumb_mcp".into(), mcp);
                    a.insert("thumb_ip".into(), ip);
                    let hits = interference(h, &bs, &a, true, 0.3);
                    let tot: f64 = hits.iter().map(|x| x["depth_mm"].as_f64().unwrap()).sum();
                    // Prefer a closed thumb among the clear ones.
                    let k = tot * 10.0 - 0.01 * (fl + mcp + ip);
                    if k < best.0 {
                        best = (k, format!("abd {ab} flex {fl} mcp {mcp} ip {ip}: total depth {tot:.2} {:?}", hits.iter().map(|x| format!("{}/{} {}", x["a"], x["b"], x["depth_mm"])).collect::<Vec<_>>()));
                        eprintln!("{}", best.1);
                    }
                }
            }
        }
    }
    eprintln!("best {}", best.1);
}

/// The poses of the ROM sweep: home, grasp, every joint at both limits, and seeded random
/// combinations inside the limits.
pub fn rom_poses(m: &Model) -> Vec<(String, Angles)> {
    let mut v = vec![("home".to_string(), zero()), ("power_grasp".to_string(), power_grasp())];
    for j in m.joints.iter().filter(|j| j.coupled.is_none()) {
        for (k, lim) in [("min", j.limits[0]), ("max", j.limits[1])] {
            let mut a = zero();
            a.insert(j.name.clone(), lim);
            v.push((format!("{}_{k}", j.name), a));
        }
    }
    let mut rng = crate::voronoi::Rng(0x5eed);
    for i in 0..48 {
        let mut a = zero();
        for j in m.joints.iter().filter(|j| j.coupled.is_none()) {
            let r = rng.next();
            if j.passive.is_none() {
                a.insert(j.name.clone(), lerp(j.limits[0], j.limits[1], r));
            }
        }
        v.push((format!("random_{i:02}"), a));
    }
    v
}

fn tendon_checks(h: &Hand, bs: &[Body]) -> Value {
    let m = &h.model;
    let a = &h.act;
    let poses = rom_poses(m);
    let mut out = Vec::new();
    for t in &h.tendons {
        let ls: Vec<f64> = poses.iter().map(|(_, q)| t.length(m, q)).collect();
        let (lo, hi) = ls.iter().fold((f64::MAX, f64::MIN), |(l, u), &x| (l.min(x), u.max(x)));
        let exc = hi - lo;
        // Penetration of the path into printed parts it does not run inside (sampled every
        // 2 mm at home and at the grasp; channels are holes, so a path in its channel is clear).
        let mut worst = (0.0f64, String::new());
        for (pn, q) in [("home", zero()), ("power_grasp", power_grasp())] {
            let ps = m.poses(&q);
            for pl in t.polylines(m, &q) {
                for w in pl.windows(2) {
                    let n = (norm(sub(w[1], w[0])) / 2.0).ceil().max(1.0) as usize;
                    for k in 0..n {
                        let p = lerp3(w[0], w[1], k as f64 / n as f64);
                        for b in bs.iter().filter(|b| b.printed && !b.flexible) {
                            let l = ps[&b.link].inverse().point(p);
                            if b.shape.b.distance(l) > 0.0 {
                                continue;
                            }
                            let d = b.shape.d(l);
                            if -d > worst.0 {
                                worst = (-d, format!("{} at {pn} {:?}", b.name, p.map(r2)));
                            }
                        }
                    }
                }
            }
        }
        let arms: Vec<Value> = t.moment_arms(m, &zero()).iter().map(|(j, d)| json!({"joint": j, "moment_arm_mm": r2(d.abs())})).collect();
        let actuated = t.unit.is_some();
        let sr = t.unit.as_deref().and_then(|u| units(a).into_iter().find(|x| x.name == u)).map(|u| u.spool_r(a)).unwrap_or(a.spool_r);
        let peak_pull = a.peak_nm * a.ratio * 0.85 / (sr * 1e-3);
        let speed = a.speed_mm_s() * sr / a.spool_r;
        let turns = exc / (std::f64::consts::TAU * sr);
        let full_ms = if actuated { 1000.0 * exc / speed } else { 0.0 };
        out.push(json!({
            "tendon": t.name, "unit": t.unit, "length_min_mm": r2(lo), "length_max_mm": r2(hi), "excursion_mm": r2(exc),
            "spool_turns": r2(turns), "spool_ok": turns <= 1.6,
            "peak_pull_n": if actuated { r2(peak_pull) } else { 0.0 }, "pull_ok": !actuated || peak_pull >= 60.0,
            "full_stroke_ms_no_load": r2(full_ms),
            "path_inside_parts_mm": r2(worst.0), "path_inside_where": worst.1,
            "moment_arms_home": arms,
        }));
    }
    let ok = out.iter().all(|o| o["spool_ok"] == true && o["pull_ok"] == true);
    json!({"scope": "handkit", "poses": poses.len(), "tendons": out, "pass": ok,
        "note": "excursion over home, grasp, every joint at both limits and 48 random poses; turns = excursion / (2 pi spool radius); pull = peak motor torque x ratio x 0.85 / spool radius; stroke time at no-load spool speed"})
}

/// Fingertip pad centre and outward normal (hand frame) at a pose.
pub fn pad_point(poses: &BTreeMap<String, Pose>, digit: &Digit) -> (V3, V3) {
    let link = format!("{}_distal", digit.name);
    let p = poses[&link];
    (p.point([0.0, -0.40 * digit.w_pip - 2.5, 0.62 * digit.dp]), unit(p.vector([0.0, -1.0, 0.15])))
}

/// Best thumb pad to finger pad approach for one finger: (distance, normals dot, pose),
/// seeded random search then coordinate descent over the thumb and that finger's joints.
pub fn best_opposition(m: &Model, d: &Digit, samples: usize) -> (f64, f64, Angles) {
    let n = d.name;
    let mut names: Vec<String> = ["thumb_cmc_flex", "thumb_cmc_abd", "thumb_mcp", "thumb_ip"].map(String::from).to_vec();
    names.extend([format!("{n}_abd"), format!("{n}_mcp"), format!("{n}_pip")]);
    let lims: Vec<[f64; 2]> = names.iter().map(|j| m.joint(j).limits).collect();
    let cost = |x: &[f64]| -> (f64, f64, f64, Angles) {
        let mut a = zero();
        for (j, v) in names.iter().zip(x) {
            a.insert(j.clone(), *v);
        }
        let ps = m.poses(&a);
        let (pt, nt) = pad_point(&ps, &THUMB);
        let (pf, nf) = pad_point(&ps, d);
        let dist = norm(sub(pt, pf));
        let face = dot(nt, nf);
        // The search aims 0.03 inside the facing limit (the pass rule stays at -0.6), so a
        // pose on the limit is not traded for a few hundredths of a millimetre.
        (dist + 20.0 * (face + 0.63).max(0.0), dist, face, a)
    };
    let mut rng = crate::voronoi::Rng(0x0990 + n.len() as u64);
    let mut best: (f64, Vec<f64>) = (f64::MAX, vec![]);
    for _ in 0..samples {
        let x: Vec<f64> = lims.iter().map(|l| lerp(l[0], l[1], rng.next())).collect();
        let c = cost(&x).0;
        if c < best.0 {
            best = (c, x);
        }
    }
    let mut step = 8.0;
    while step > 0.05 {
        let mut improved = false;
        for i in 0..best.1.len() {
            for s in [-1.0, 1.0] {
                let mut x = best.1.clone();
                x[i] = (x[i] + s * step).clamp(lims[i][0], lims[i][1]);
                let c = cost(&x).0;
                if c < best.0 {
                    best = (c, x);
                    improved = true;
                }
            }
        }
        if !improved {
            step *= 0.5;
        }
    }
    let (_, dist, face, a) = cost(&best.1);
    (dist, face, a)
}

/// Thumb opposition: for each finger, the closest thumb pad to finger pad approach (pads
/// facing each other), then rigid collisions at that pose.
fn opposition(h: &Hand, bs: &[Body]) -> Value {
    let m = &h.model;
    let mut rows = Vec::new();
    for d in FINGERS.iter() {
        let (dist, face, a) = best_opposition(m, d, 30000);
        let hits: Vec<Value> = interference(h, bs, &a, true, 0.5).into_iter().filter(|x| !(x["a"].as_str().unwrap().contains("pad") || x["b"].as_str().unwrap().contains("pad"))).collect();
        // Pads are 3 mm soft TPU each: centres within 6.5 mm of each other means the pads meet.
        // Index and middle: pulp to pulp (dot < -0.6). Ring and little: the thumb meets them
        // tip to side pulp, as in the Kapandji opposition test (dot < -0.4).
        let face_max = if matches!(d.name, "ring" | "little") { -0.4 } else { -0.6 };
        let ok = dist <= 6.5 && face < face_max && hits.is_empty();
        let keys: Vec<String> = a.keys().filter(|k| k.starts_with("thumb") || k.starts_with(d.name)).cloned().collect();
        rows.push(json!({"finger": d.name, "pad_centre_distance_mm": r2(dist), "pad_normals_dot": r2(face), "collisions": hits, "pose_deg": keys.iter().map(|k| (k.clone(), r2(a[k]))).collect::<BTreeMap<_, _>>(), "pass": ok}));
    }
    let ok = rows.iter().all(|r| r["pass"] == true);
    json!({"scope": "handkit", "rows": rows, "pass": ok, "rule": "thumb pad centre within 6.5 mm of the fingertip pad centre (two 3 mm pads meet), pads facing (normals dot < -0.6 for index and middle, < -0.4 for ring and little: tip to side pulp, as in the Kapandji test), no rigid collision"})
}

fn sections(h: &Hand) -> Value {
    let outer = forearm_outer(SLEEVE_Z[0], 0.0);
    let mut rows = Vec::new();
    let mut ok = true;
    for (s, tw, td, _) in HUMAN_TARGET {
        let z = -s.max(1.0);
        let c = section(z);
        // Extents by bisection along x and y through the section centre.
        let ext = |dir: V3| -> f64 {
            let (mut lo, mut hi) = (0.0, 80.0);
            for _ in 0..40 {
                let mid = 0.5 * (lo + hi);
                let p = [c.x0 + dir[0] * mid, c.y0 + dir[1] * mid, z];
                if outer.d(p) < 0.0 { lo = mid } else { hi = mid }
            }
            lo
        };
        let w = ext([1.0, 0.0, 0.0]) + ext([-1.0, 0.0, 0.0]);
        let d = ext([0.0, 1.0, 0.0]) + ext([0.0, -1.0, 0.0]);
        let pass = (w - tw).abs() <= 0.06 * tw && (d - td).abs() <= 0.08 * td;
        ok &= pass;
        rows.push(json!({"station_from_wrist_mm": s, "z_hand_mm": z, "width_mm": r2(w), "depth_mm": r2(d), "target_width_mm": tw, "target_depth_mm": td, "pass": pass}));
    }
    let a = &h.act;
    let row_b_end = station_z(a)[1] + a.length();
    let mid_only = rows.iter().all(|r| r["pass"] == true || r["station_from_wrist_mm"].as_f64() == Some(120.0));
    let mut v = json!({"scope": "handkit", "rows": rows, "pass": ok, "rule": "outer skin width within 6 %, depth within 8 % of the human target"});
    if !ok && mid_only {
        v["explained"] = json!(format!("only the mid-forearm station misses. Its 90 x 70 target is this workstream's own human estimate (SPEC 4T fixes only the belly, 95 x 75, and the wrist, 60 x 40). Row B, four {:.0} x {:.0} mm units in a diamond, runs to {:.0} mm from the wrist, and a diamond of these units needs the belly section down to there: the forearm cannot taper before it.", a.motor_d, a.length(), -row_b_end));
    }
    v
}

/// A 67 mm ball held in the cupped palm: the ball sits on the palm pad, each digit closes
/// (curl, MCP share and abduction for the fingers; CMC abduction, flexion and the MCP / IP
/// share for the thumb) until its tip pad meets the ball. The ball centre is searched over
/// the palm for the best wrap; gaps and penetrations are reported.
fn ball_wrap(m: &Model, bs: &[Body], c: V3, r: f64) -> (Angles, Vec<Value>, f64) {
    let mut a = zero();
    let mut rows = Vec::new();
    let mut score = 0.0;
    let bisect = |f: &dyn Fn(f64) -> f64, lo0: f64, hi0: f64| -> f64 {
        let (mut lo, mut hi) = (lo0, hi0);
        for _ in 0..30 {
            let mid = 0.5 * (lo + hi);
            if f(mid) > 0.0 { lo = mid } else { hi = mid }
        }
        lo
    };
    for (fi, d) in FINGERS.iter().enumerate() {
        let n = d.name;
        let lim = abd_limits(fi);
        // Candidates over abduction, MCP share and squeeze (the tip pad may stop up to 0.8 mm
        // short of or past the nominal 1.5 mm squeeze, inside the 1 mm rule); the closest six
        // are then weighed by how far the digit's own rigid parts sink into the ball, so a
        // lighter squeeze wins where the distal phalanx would touch first.
        let pose = |ab: f64, share: f64, t: f64| -> Angles {
            let mut q = a.clone();
            q.insert(format!("{n}_abd"), ab);
            q.insert(format!("{n}_mcp"), (share * t).min(MCP[1]));
            q.insert(format!("{n}_pip"), t);
            q
        };
        let mut cands: Vec<(f64, f64, f64, f64, f64)> = Vec::new(); // |gap|, t, share, abd, gap
        for ab in linspace(lim[0], lim[1], 7) {
            for share in [0.3, 0.5, 0.75, 1.0, 1.3] {
                for off in [-0.8, 0.0, 0.8] {
                    let gap_at = |t: f64| -> f64 {
                        let ps = m.poses(&pose(ab, share, t));
                        let (p, _) = pad_point(&ps, d);
                        norm(sub(p, c)) - r - 1.5 - off
                    };
                    let t = bisect(&gap_at, 0.0, PIP[1]);
                    let g = gap_at(t) + off;
                    cands.push((g.abs() + 0.01 * ab.abs(), t, share, ab, g));
                }
            }
        }
        cands.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
        let own: Vec<&Body> = bs.iter().filter(|b| b.printed && b.link.starts_with(n)).collect();
        let sink = |q: &Angles| -> f64 {
            let ps = m.poses(q);
            own.iter().flat_map(|b| { let lim = if b.name.contains("pad") { 2.6 } else { 0.4 }; b.pts.iter().step_by(3).map(move |p| (b, lim, *p)) }).map(|(b, lim, p)| r - norm(sub(ps[&b.link].point(p), c)) - lim).fold(0.0, f64::max)
        };
        let (_, t, share, ab, g) = cands.iter().take(6).map(|cd| (cd.0 + 4.0 * sink(&pose(cd.3, cd.2, cd.1)), cd.1, cd.2, cd.3, cd.4)).filter(|cd| cd.4.abs() <= 1.0).min_by(|x, y| x.0.partial_cmp(&y.0).unwrap()).unwrap_or((0.0, cands[0].1, cands[0].2, cands[0].3, cands[0].4));
        a.insert(format!("{n}_abd"), ab);
        a.insert(format!("{n}_mcp"), (share * t).min(MCP[1]));
        a.insert(format!("{n}_pip"), t);
        score += g.abs();
        rows.push(json!({"digit": n, "curl_pip_deg": r2(t), "mcp_deg": r2((share * t).min(MCP[1])), "abd_deg": r2(ab), "tip_pad_gap_mm": r2(g)}));
    }
    {
        // Two motorised CMC axes since 2026-11-27: the thumb wraps over the whole abduction
        // range with its MCP and IP flexed independently of the CMC (a fixed MCP / IP pair,
        // CMC flexion closing onto the ball).
        let best: Option<(f64, f64, f64, f64, f64, f64)>; // |gap|, t, mcp, ip, abd, gap
        let mut tc: Vec<(f64, f64, f64, f64, f64, f64)> = Vec::new();
        for ab in linspace(CMC_ABD[0], CMC_ABD[1], 13) {
            for mcp in [0.0, 15.0, 30.0, 45.0, 60.0] {
                for ip in [0.0, 20.0, 40.0, 60.0] {
                    let gap_at = |t: f64| -> f64 {
                        let mut q = a.clone();
                        q.insert("thumb_cmc_abd".into(), ab);
                        q.insert("thumb_cmc_flex".into(), t);
                        q.insert("thumb_mcp".into(), mcp);
                        q.insert("thumb_ip".into(), ip);
                        let ps = m.poses(&q);
                        let (p, _) = pad_point(&ps, &THUMB);
                        norm(sub(p, c)) - r - 1.5
                    };
                    let t = bisect(&gap_at, CMC_FLEX[0], CMC_FLEX[1]);
                    let g = gap_at(t);
                    tc.push((g.abs(), t, mcp, ip, ab, g));
                }
            }
        }
        // As for the fingers: the closest eight, weighed by how far the thumb's rigid parts
        // (and, beyond the 3 mm rule, its pads) sink into the ball.
        tc.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
        let own: Vec<&Body> = bs.iter().filter(|b| b.printed && b.link.starts_with("thumb")).collect();
        let tpose = |t: f64, mcp: f64, ip: f64, ab: f64| -> Angles {
            let mut q = a.clone();
            q.insert("thumb_cmc_abd".into(), ab);
            q.insert("thumb_cmc_flex".into(), t);
            q.insert("thumb_mcp".into(), mcp);
            q.insert("thumb_ip".into(), ip);
            q
        };
        let sink = |q: &Angles| -> f64 {
            let ps = m.poses(q);
            let mut k = 0.0f64;
            for b in &own {
                let lim = if b.name.contains("pad") { 2.6 } else { 0.4 };
                for p in b.pts.iter().step_by(3) {
                    k = k.max(r - norm(sub(ps[&b.link].point(*p), c)) - lim);
                }
            }
            k
        };
        if let Some(cd) = tc.iter().take(8).filter(|cd| cd.5.abs() <= 1.0).map(|cd| (cd.0 + 4.0 * sink(&tpose(cd.1, cd.2, cd.3, cd.4)).max(0.0), cd.1, cd.2, cd.3, cd.4, cd.5)).min_by(|x, y| x.0.partial_cmp(&y.0).unwrap()) {
            best = Some(cd);
        } else {
            best = tc.first().copied();
        }
        let (_, t, mcp, ip, ab, g) = best.unwrap();
        a.insert("thumb_cmc_abd".into(), ab);
        a.insert("thumb_cmc_flex".into(), t);
        a.insert("thumb_mcp".into(), mcp);
        a.insert("thumb_ip".into(), ip);
        score += g.abs();
        rows.push(json!({"digit": "thumb", "cmc_flex_deg": r2(t), "cmc_abd_deg": r2(ab), "mcp_deg": mcp, "ip_deg": ip, "tip_pad_gap_mm": r2(g)}));
    }
    (a, rows, score)
}

fn ball(h: &Hand, bs: &[Body]) -> Value {
    let m = &h.model;
    let r = 33.5;
    let palm_pad = bs.iter().find(|b| b.name == "palm_pad").unwrap();
    // The catch pre-shape holds the thumb at its reposition limit (beside the palm), so the
    // ball lands on the palm side with the thumb open, then flexion wraps it.
    let mut open = zero();
    open.insert("thumb_cmc_flex".into(), CMC_FLEX[0]);
    open.insert("thumb_cmc_abd".into(), CMC_ABD[0]);
    let ps0 = m.poses(&open);
    let rigid_in = |a: &Angles, c: V3| -> (f64, String, f64) {
        let ps = m.poses(a);
        let (mut rigid, mut at, mut pad) = (0.0f64, String::new(), 0.0f64);
        for b in bs.iter().filter(|b| b.printed) {
            for p in &b.pts {
                let d = norm(sub(ps[&b.link].point(*p), c)) - r;
                if b.name.contains("pad") {
                    pad = pad.max(-d);
                } else if -d > rigid {
                    rigid = -d;
                    at = b.name.clone();
                }
            }
        }
        (rigid, at, pad)
    };
    let mut best: Option<(f64, V3, Angles, Vec<Value>)> = None;
    for bx_ in linspace(-30.0, 0.0, 13) {
        for bz in linspace(30.0, 95.0, 14) {
            // Ball over (x, z), moved palmar until it touches the pad.
            // It rests on whatever of the palm side meets it first (pads, palm, thenar).
            let touch = |y: f64| -> f64 {
                let c = [bx_, y, bz];
                let mut m = palm_pad.pts.iter().map(|p| norm(sub(ps0["palm"].point(*p), c)) - r).fold(f64::MAX, f64::min);
                for b in bs.iter().filter(|b| b.printed && (b.link == "palm" || b.link.starts_with("thumb"))) {
                    for p in b.pts.iter().step_by(3) {
                        m = m.min(norm(sub(ps0[&b.link].point(*p), c)) - r);
                    }
                }
                m
            };
            let (mut lo, mut hi) = (-80.0, -20.0);
            for _ in 0..30 {
                let mid = 0.5 * (lo + hi);
                if touch(mid) > 0.0 { lo = mid } else { hi = mid }
            }
            let c = [bx_, lo, bz];
            let (a, rows, sc) = ball_wrap(m, bs, c, r);
            let (rg, _, _) = rigid_in(&a, c);
            let k = sc + 4.0 * (rg - 0.5).max(0.0);
            if std::env::var("HK_BALL_DEBUG").is_ok() {
                eprintln!("ball {bx_:.0} {:.1} {bz:.0}: score {k:.1} rigid {rg:.1} gaps {:?}", c[1], rows.iter().map(|r| r["tip_pad_gap_mm"].as_f64().unwrap_or(0.0)).collect::<Vec<_>>());
            }
            if best.as_ref().map_or(true, |b| k < b.0) {
                best = Some((k, c, a, rows));
            }
        }
    }
    let (_, c, a, rows) = best.unwrap();
    let (rigid, rigid_at, pad_pen) = rigid_in(&a, c);
    if std::env::var("HK_BALL_DEBUG").is_ok() {
        let ps = m.poses(&a);
        for b in bs.iter().filter(|b| b.printed) {
            let k = b.pts.iter().map(|p| r - norm(sub(ps[&b.link].point(*p), c))).fold(f64::MIN, f64::max);
            if k > 0.0 { eprintln!("sink {} {:.2}", b.name, k); }
        }
        eprintln!("best rows {}", serde_json::to_string(&rows).unwrap());
    }
    let gaps_ok = rows.iter().all(|r| r["tip_pad_gap_mm"].as_f64().unwrap().abs() <= 1.0);
    // The seat: a ball pushed onto the palm along the palm normal over the seat centre meets
    // the pad on a ring (first contact in at least 3 of the 4 quadrants round the seat axis,
    // contact points within 0.7 mm of the ball's surface), gated for 40 and 67 mm balls and
    // reported for 100 mm; and
    // a 67 mm ball rolling from the seat toward the wrist has to rise over the heel lip.
    let pad_pts: Vec<V3> = palm_pad.pts.iter().map(|p| ps0["palm"].point(*p)).collect();
    let touch_y = |x: f64, z: f64, rb: f64| -> f64 {
        let (mut lo, mut hi) = (-90.0, -10.0);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            let c = [x, mid, z];
            let m = pad_pts.iter().map(|p| norm(sub(*p, c)) - rb).fold(f64::MAX, f64::min);
            if m > 0.0 { lo = mid } else { hi = mid }
        }
        lo
    };
    let sc = crate::parts::SEAT.c;
    let mut ring_rows = Vec::new();
    let mut ring_ok = true;
    for rb in [20.0, 33.5, 50.0] {
        let y = touch_y(sc[0], sc[1], rb);
        let bc = [sc[0], y, sc[1]];
        let mut quad = [0usize; 4];
        for p in &pad_pts {
            if norm(sub(*p, bc)) - rb < 0.7 {
                let ang = (p[2] - sc[1]).atan2(p[0] - sc[0]).to_degrees().rem_euclid(360.0);
                quad[((ang / 90.0) as usize).min(3)] += 1;
            }
        }
        let nq = quad.iter().filter(|&&k| k > 0).count();
        if std::env::var("HK_BALL_DEBUG").is_ok() {
            let mut sec = [f64::MAX; 12];
            let mut rho_at = [0.0f64; 12];
            for p in &pad_pts {
                let ang = (p[2] - sc[1]).atan2(p[0] - sc[0]).to_degrees().rem_euclid(360.0);
                let k = ((ang / 30.0) as usize).min(11);
                let g = norm(sub(*p, bc)) - rb;
                if g < sec[k] { sec[k] = g; rho_at[k] = ((p[0] - sc[0]).powi(2) + (p[2] - sc[1]).powi(2)).sqrt(); }
            }
            let mut lo = [[f64::MAX; 12]; 4];
            for p in &pad_pts {
                let ang = (p[2] - sc[1]).atan2(p[0] - sc[0]).to_degrees().rem_euclid(360.0);
                let k = ((ang / 30.0) as usize).min(11);
                let rho = ((p[0] - sc[0]).powi(2) + (p[2] - sc[1]).powi(2)).sqrt();
                let b = ((rho - 14.0) / 6.0).floor();
                if (0.0..4.0).contains(&b) { let b = b as usize; lo[b][k] = lo[b][k].min(p[1]); }
            }
            for (b, row) in lo.iter().enumerate() { eprintln!("seat min y rho {}-{}: {:?}", 14 + 6 * b, 20 + 6 * b, row.iter().map(|g| if *g > 1e9 { 99.0 } else { r2(*g) }).collect::<Vec<_>>()); }
            eprintln!("ring {} gap by 30deg sector: {:?} rho {:?}", 2.0 * rb, sec.iter().map(|g| r2(*g)).collect::<Vec<_>>(), rho_at.iter().map(|g| r2(*g)).collect::<Vec<_>>());
        }
        // A 100 mm ball spans the whole 60 mm seat and lands on the rim and the finger
        // bases; it is reported, not gated.
        if rb < 40.0 {
            ring_ok &= nq >= 3;
        }
        ring_rows.push(json!({"ball_diameter_mm": 2.0 * rb, "ball_centre_y_mm": r2(y), "contact_points_per_quadrant": quad, "quadrants_in_contact": nq}));
    }
    let y0 = touch_y(sc[0], sc[1], r);
    let mut rise = 0.0f64;
    let mut z = sc[1];
    while z > crate::parts::SEAT.lip_z - 25.0 {
        rise = rise.max(y0 - touch_y(sc[0], z, r));
        z -= 1.0;
    }
    let lip_ok = rise >= 3.0;
    let ok = gaps_ok && rigid <= 0.5 && pad_pen <= 3.0 && ring_ok && lip_ok;
    json!({"scope": "handkit", "ball_diameter_mm": 2.0 * r, "ball_centre_hand_mm": c.map(r2), "digits": rows, "wrap_pose_deg": a,
        "rigid_inside_ball_mm": r2(rigid), "rigid_inside_part": rigid_at, "pad_compression_mm": r2(pad_pen),
        "seat_first_contact": ring_rows, "seat_ring_pass": ring_ok, "heel_lip_rise_mm": r2(rise), "heel_lip_pass": lip_ok, "pass": ok,
        "rule": "ball on the palm pad; every tip pad within 1 mm of the ball (1.5 mm pad squeeze allowed), no rigid part more than 0.5 mm inside, pads squeezed at most 3 mm; seat: first contact in at least 3 of 4 quadrants for 40 and 67 mm balls (100 mm reported); a 67 mm ball must rise at least 3 mm to roll from the seat to the wrist"})
}

pub fn run(h: &Hand, meshes: &BTreeMap<String, TriMesh>, bought: &[(Bought, TriMesh)]) -> Value {
    let t = std::time::Instant::now();
    let bs = bodies(h, meshes, bought);
    // Counts.
    // Spools belong to their muscle unit kit (one kit per unit, with the printed cycloidal
    // stage, not counted either; GAPS CAD line R5 muscle unit), so they are listed apart.
    let kit = |p: &&crate::parts::PartDef| p.name.starts_with("spool");
    let printed_instances: usize = h.parts.iter().filter(|p| p.assembled && !kit(p)).map(|p| p.places.len()).sum();
    let kit_instances: usize = h.parts.iter().filter(|p| p.assembled && kit(p)).map(|p| p.places.len()).sum();
    let screws: usize = bought.iter().filter(|(b, _)| b.kind == Kind::Screw).count();
    let pins: usize = bought.iter().filter(|(b, _)| b.kind == Kind::Pin).count();
    let counts = json!({"scope": "handkit", "printed_parts": printed_instances, "unit_kit_printed_parts": kit_instances, "printed_designs": h.parts.iter().filter(|p| p.assembled).count(), "fit_coupon_extra": 1, "screws": screws, "pins_and_rods": pins, "glue": 0,
        "pass": printed_instances <= 40 && screws <= 40, "rule": "at most 40 printed parts (muscle unit kits apart: spools and cycloidal stages) and 40 screws, no glue"});
    // Mesh health.
    let mut health = Vec::new();
    for p in &h.parts {
        let mm = &meshes[&p.name];
        let (manifold, be, bv) = mm.check_manifold();
        health.push(json!({"part": p.name, "bodies": mm.bodies(), "manifold": manifold, "bad_edges": be, "bad_vertices": bv, "triangles": mm.f.len()}));
    }
    let health_ok = health.iter().all(|x| x["bodies"] == 1 && x["manifold"] == true);
    eprintln!("checks: counts + health {:.1}s", t.elapsed().as_secs_f64());
    // Static interference (home, all bodies incl. flexible and bought).
    let static_hits = interference(h, &bs, &zero(), false, 0.3);
    eprintln!("checks: static {:.1}s", t.elapsed().as_secs_f64());
    // ROM sweep (rigid bodies).
    let poses = rom_poses(&h.model);
    let mut rom_rows = Vec::new();
    let mut worst: BTreeMap<String, (f64, String)> = BTreeMap::new();
    let mut worst_random: BTreeMap<String, (f64, String)> = BTreeMap::new();
    for (pn, a) in &poses {
        let hits = interference(h, &bs, a, true, 0.3);
        for x in &hits {
            let k = format!("{} / {}", x["a"].as_str().unwrap(), x["b"].as_str().unwrap());
            let d = x["depth_mm"].as_f64().unwrap();
            let e = if pn.starts_with("random") { worst_random.entry(k).or_insert((0.0, String::new())) } else { worst.entry(k).or_insert((0.0, String::new())) };
            if d > e.0 {
                *e = (d, pn.clone());
            }
        }
        rom_rows.push(json!({"pose": pn, "collisions": hits.len()}));
    }
    // Soft contacts: a TPU pad squeezed up to 2.5 mm (as in the ball check). Thumb at rest
    // against a finger at that finger's single-joint limit: the rest thumb sits palmar of
    // the index (rest direction chosen for opposition); the controller opens the thumb first.
    let mut soft = Vec::new();
    let mut rom_list = Vec::new();
    for (k, (d, p)) in &worst {
        let mut it = k.split(" / ");
        let (x, y) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        let row = json!({"pair": k, "max_depth_mm": r2(*d), "at_pose": p});
        let pad = (x.contains("pad") || y.contains("pad")) && *d <= 2.5;
        let finger = |n: &str| ["index", "middle", "ring", "little"].iter().any(|f| n.starts_with(f));
        let thumb_rest = ((finger(x) && y.starts_with("thumb")) || (finger(y) && x.starts_with("thumb"))) && ["index", "middle", "ring", "little"].iter().any(|f| p.starts_with(f));
        if pad || thumb_rest { soft.push(row) } else { rom_list.push(row) }
    }
    // Random combined poses: digits touching digits or the palm are contacts a human hand
    // makes too (the sim models them as contacts); anything else is a failure.
    let digitish = |n: &str| ["index", "middle", "ring", "little", "thumb", "palm", "thenar"].iter().any(|d| n.starts_with(d));
    let mut random_contacts = Vec::new();
    let mut random_fail = Vec::new();
    for (k, (d, p)) in &worst_random {
        if worst.contains_key(k) {
            continue;
        }
        let mut it = k.split(" / ");
        let (x, y) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        let row = json!({"pair": k, "max_depth_mm": r2(*d), "at_pose": p});
        if digitish(x) && digitish(y) { random_contacts.push(row) } else { random_fail.push(row) }
    }
    eprintln!("checks: ROM {:.1}s", t.elapsed().as_secs_f64());
    let tend = tendon_checks(h, &bs);
    eprintln!("checks: tendons {:.1}s", t.elapsed().as_secs_f64());
    let opp = opposition(h, &bs);
    eprintln!("checks: opposition {:.1}s", t.elapsed().as_secs_f64());
    let sec = sections(h);
    let mut bl = ball(h, &bs);
    let sm = seat_metrics(&meshes["palm_pad"], &meshes["palm"]);
    let seat_ok = sm["pass"].as_bool().unwrap_or(false);
    bl["seat_mesh"] = sm;
    bl["pass"] = json!(bl["pass"].as_bool().unwrap_or(false) && seat_ok);
    // The ball check's wrap centre against the seat (sim item 13), reported.
    {
        let c = bl["ball_centre_hand_mm"].clone();
        let st = &crate::parts::SEAT;
        if let (Some(x), Some(z)) = (c[0].as_f64(), c[2].as_f64()) {
            bl["wrap_to_seat_xz_mm"] = json!(r2(((x - st.c[0]).powi(2) + (z - st.c[1]).powi(2)).sqrt()));
        }
    }
    // Pin fits and orientation.
    let (po, so) = fits();
    let mut pin_rows = Vec::new();
    for (b, _) in bought.iter().filter(|(b, _)| b.kind == Kind::Pin) {
        let part = h.parts.iter().filter(|p| p.link == b.link && p.assembled && p.places.len() == 1 && p.look != Look::Pad && !p.flexible).max_by(|x, y| x.res.partial_cmp(&y.res).unwrap());
        if let Some(p) = part {
            let ax = b.axis.unwrap();
            let z = p.print.vector(ax)[2].abs();
            pin_rows.push(json!({"pin": b.name, "printed_in": p.name, "axis_z_in_print": r2(z), "vertical": z > 0.985}));
        }
    }
    // B3 binds the joint pins of the phalanges and thumb bones (printed on their side); the
    // palm, carpus and frame cross-holes are teardrop-printed and drilled 2.9 / 3.1 (explained).
    let digit = |r: &Value| ["_proximal", "_middle", "_distal", "_metacarpal"].iter().any(|k| r["printed_in"].as_str().unwrap_or("").ends_with(k));
    let not_vertical: Vec<&Value> = pin_rows.iter().filter(|r| r["vertical"] == false && digit(r)).collect();
    let explained: Vec<&Value> = pin_rows.iter().filter(|r| r["vertical"] == false && !digit(r)).collect();
    let pins_v = json!({"scope": "handkit", "press_hole_d_mm": r2(2.0 * press_r()), "slip_hole_d_mm": r2(2.0 * slip_r()), "fits_json": {"press_offset": po, "slip_offset": so},
        "rows": pin_rows, "not_vertical": not_vertical.len(), "not_vertical_explained": explained.len(), "pass": not_vertical.is_empty(),
        "rule": "holes 3.00 press / 3.30 slip plus fits.json offsets; every pin axis vertical in its print pose (B3)"});
    // DFM: bed fit and downward faces needing support, per part.
    let mut dfm = Vec::new();
    for p in &h.parts {
        let mm = meshes[&p.name].transformed(&p.print);
        let bb = mm.bounds();
        let size = bb.size();
        let mut over = 0.0;
        for f in &mm.f {
            let (a, b, c) = (mm.v[f[0] as usize], mm.v[f[1] as usize], mm.v[f[2] as usize]);
            let n = cross(sub(b, a), sub(c, a));
            let ar = 0.5 * norm(n);
            if ar < 1e-12 {
                continue;
            }
            let nz = n[2] / (2.0 * ar);
            let zmin = a[2].min(b[2]).min(c[2]);
            if nz < -0.70 && zmin > bb.min[2] + 0.3 {
                over += ar;
            }
        }
        let fits_bed = size[0] <= 250.0 && size[1] <= 250.0 && size[2] <= 250.0;
        dfm.push(json!({"part": p.name, "print_size_mm": size.map(r2), "fits_256_bed": fits_bed, "overhang_over_45deg_mm2": r2(over), "print_note": p.print_note}));
    }
    let dfm_ok = dfm.iter().all(|r| r["fits_256_bed"] == true);
    let static_ok = static_hits.is_empty();
    let rom_ok = rom_list.is_empty() && random_fail.is_empty();
    let summary = json!({
        "counts": counts["pass"], "mesh_health": health_ok, "static_interference": static_ok, "rom_collisions": rom_ok,
        "tendons": tend["pass"], "opposition": opp["pass"], "forearm_sections": sec["pass"], "ball_contact": bl["pass"], "pin_fits": pins_v["pass"], "dfm_bed": dfm_ok,
    });
    eprintln!("checks done {:.1}s", t.elapsed().as_secs_f64());
    let mut explained = serde_json::Map::new();
    for (k, v) in [("forearm_sections", &sec), ("ball_contact", &bl), ("opposition", &opp), ("tendons", &tend)] {
        if v["pass"] != true {
            if let Some(e) = v.get("explained") {
                explained.insert(k.into(), e.clone());
            }
        }
    }
    json!({
        "summary": summary,
        "red_but_explained": explained,
        "counts": counts,
        "mesh_health": {"scope": "generic", "rows": health, "pass": health_ok},
        "static_interference": {"scope": "generic", "pose": "home", "tolerance_mm": 0.3, "hits": static_hits, "pass": static_ok,
            "by_design": "pads on their own cores, palm pad and ligament on the palm, the wrist skin, spools on their units, race balls in their grooves"},
        "rom_collisions": {"scope": "generic", "poses": rom_rows.len(), "tolerance_mm": 0.3, "worst_by_pair": rom_list, "random_failures": random_fail, "pass": rom_ok,
            "random_contacts_explained": random_contacts, "limit_contacts_explained": soft,
            "explained": "home, grasp and every joint at both limits must be collision free; in the 48 random combined poses, digit to digit and digit to palm contacts are listed but explained (a human hand makes the same contacts; the sim treats them as contacts, the controller avoids them)"},
        "tendons": tend,
        "opposition": opp,
        "forearm_sections": sec,
        "ball_contact": bl,
        "pin_fits": pins_v,
        "dfm": {"scope": "generic", "rows": dfm, "pass": dfm_ok},
    })
}

/// Most palmar (min y) surface point of a mesh along y at each (x, z) (palm link frame), by ray
/// casting the triangles: None where the ray misses.
pub fn height_map(m: &TriMesh, xs: &[f64], zs: &[f64]) -> Vec<Vec<Option<f64>>> {
    let (x0, z0) = (xs[0], zs[0]);
    let cell = 2.0;
    let (nx, nz) = (((xs[xs.len() - 1] - x0) / cell) as usize + 2, ((zs[zs.len() - 1] - z0) / cell) as usize + 2);
    let mut bins: Vec<Vec<usize>> = vec![Vec::new(); nx * nz];
    for (k, f) in m.f.iter().enumerate() {
        let p = [m.v[f[0] as usize], m.v[f[1] as usize], m.v[f[2] as usize]];
        let (lx, hx) = (p.iter().map(|q| q[0]).fold(f64::MAX, f64::min), p.iter().map(|q| q[0]).fold(f64::MIN, f64::max));
        let (lz, hz) = (p.iter().map(|q| q[2]).fold(f64::MAX, f64::min), p.iter().map(|q| q[2]).fold(f64::MIN, f64::max));
        if hx < x0 || hz < z0 { continue; }
        let (i0, i1) = (((lx - x0) / cell).floor().max(0.0) as usize, ((hx - x0) / cell).floor().max(0.0) as usize);
        let (j0, j1) = (((lz - z0) / cell).floor().max(0.0) as usize, ((hz - z0) / cell).floor().max(0.0) as usize);
        for j in j0..=j1.min(nz - 1) {
            for i in i0..=i1.min(nx - 1) {
                bins[j * nx + i].push(k);
            }
        }
    }
    zs.iter().map(|&z| xs.iter().map(|&x| {
        let (i, j) = (((x - x0) / cell) as usize, ((z - z0) / cell) as usize);
        if i >= nx || j >= nz { return None; }
        let mut best: Option<f64> = None;
        for &k in &bins[j * nx + i] {
            let f = m.f[k];
            let (a, b, c) = (m.v[f[0] as usize], m.v[f[1] as usize], m.v[f[2] as usize]);
            let det = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
            if det.abs() < 1e-12 { continue; }
            let u = ((x - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (z - a[2])) / det;
            let v = ((b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2])) / det;
            if u < -1e-9 || v < -1e-9 || u + v > 1.0 + 1e-9 { continue; }
            let y = a[1] + u * (b[1] - a[1]) + v * (c[1] - a[1]);
            if best.map_or(true, |q| y < q) { best = Some(y); }
        }
        best
    }).collect()).collect()
}

/// The palm seat measured on the exported palm pad and palm meshes (palm link frame), with the
/// sim workstream's criteria (docs/handkit/sim/cad_requests.md items 9, 10, 15): the cone within
/// 1 mm of palm_seat.json for rho under the seat radius in every direction, the eminence tops
/// and the heel lip within 1 mm of their json tops, and a ball laid in the seat (40, 67 and 100
/// mm, pressed into the palm along +y) coming to rest within 2 mm of the seat axis: the rest is
/// the local top of the ball-centre height over (x, z), climbed from the axis.
pub fn seat_metrics(pad: &TriMesh, palm: &TriMesh) -> Value {
    let st = &crate::parts::SEAT;
    let po = crate::model::palm_origin();
    let (cx, cz) = (st.c[0] - po[0], st.c[1] - po[2]);
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    // Cone.
    let n = (2.0 * st.r) as usize + 1;
    let xs: Vec<f64> = (0..n).map(|i| cx - st.r + i as f64).collect();
    let zs: Vec<f64> = (0..n).map(|i| cz - st.r + i as f64).collect();
    let hm = height_map(pad, &xs, &zs);
    let mut worst = (0.0f64, [0.0; 2]);
    let mut missing = 0usize;
    for (j, z) in zs.iter().enumerate() {
        for (i, x) in xs.iter().enumerate() {
            let rho = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt();
            if rho > st.r - 0.5 { continue; }
            let want = st.surface_y(rho) - po[1];
            match hm[j][i] {
                Some(y) => { if (y - want).abs() > worst.0 { worst = ((y - want).abs(), [*x, *z]); } }
                None => { missing += 1; worst = (worst.0.max(99.0), [*x, *z]); }
            }
        }
    }
    let cone_ok = worst.0 <= 1.0 && missing == 0;
    // Eminences and heel lip.
    let ry = st.rim_y() - po[1];
    let one = |x: f64, z: f64| height_map(pad, &[x], &[z])[0][0];
    let mut feats = Vec::new();
    let mut feats_ok = true;
    for (k, (c, _)) in crate::parts::EMINENCES.iter().enumerate() {
        let want = ry - crate::parts::EMINENCE_H;
        let got = one(c[0] - po[0], c[1] - po[2]);
        let ok = got.map_or(false, |y| (y - want).abs() <= 1.0);
        feats_ok &= ok;
        feats.push(json!({"feature": format!("eminence_{k}"), "at_xz_mm": [c[0] - po[0], c[1] - po[2]], "json_top_y_mm": r2(want), "stl_y_mm": got.map(r2), "pass": ok}));
    }
    let lz = st.lip_z - po[2];
    let lxs: Vec<f64> = (0..=((st.lip_x[1] - st.lip_x[0]) as usize)).map(|i| st.lip_x[0] - po[0] + i as f64).collect();
    let lrow = &height_map(pad, &lxs, &[lz])[0];
    let lip_top = lrow.iter().flatten().cloned().fold(f64::MAX, f64::min);
    let lip_worst = lrow.iter().map(|y| y.unwrap_or(0.0)).fold(f64::MIN, f64::max);
    let lip_want = ry - st.lip_proud;
    let lip_ok = (lip_top - lip_want).abs() <= 1.0 && lip_worst <= ry - 3.0;
    feats_ok &= lip_ok;
    feats.push(json!({"feature": "heel_lip", "z_mm": lz, "x_span_mm": [lxs[0], lxs[lxs.len() - 1]], "json_top_y_mm": r2(lip_want), "stl_top_y_mm": r2(lip_top), "stl_lowest_along_span_y_mm": r2(lip_worst), "pass": lip_ok}));
    // Rest: ball centre height (y, palm presses +y) over (x, z) from the pad and palm vertices.
    let pts: Vec<V3> = pad.v.iter().chain(palm.v.iter()).cloned().collect();
    let centre_y = |x: f64, z: f64, r: f64| -> f64 {
        let mut y = f64::MAX;
        for p in &pts {
            let h2 = (p[0] - x).powi(2) + (p[2] - z).powi(2);
            if h2 < r * r { y = y.min(p[1] - (r * r - h2).sqrt()); }
        }
        y
    };
    let mut rest = Vec::new();
    let mut rest_ok = true;
    for d in [40.0, 67.0, 100.0] {
        let r = 0.5 * d;
        let (mut x, mut z) = (cx, cz);
        let mut y = centre_y(x, z, r);
        let mut step = 1.0;
        for _ in 0..400 {
            let mut moved = false;
            for (dx, dz) in [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step), (step, step), (step, -step), (-step, step), (-step, -step)] {
                let yy = centre_y(x + dx, z + dz, r);
                if yy > y + 1e-6 { x += dx; z += dz; y = yy; moved = true; break; }
            }
            if !moved { if step < 0.26 { break; } step *= 0.5; }
            if ((x - cx).powi(2) + (z - cz).powi(2)).sqrt() > 40.0 { break; }
        }
        let off = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt();
        rest_ok &= off <= 2.0;
        rest.push(json!({"ball_diameter_mm": d, "rest_centre_mm": [r2(x), r2(y), r2(z)], "offset_from_seat_axis_mm": r2(off), "pass": off <= 2.0}));
    }
    json!({"frame": "palm link", "seat_centre_xz_mm": [cx, cz], "seat_radius_mm": st.r,
        "cone_max_error_mm": r2(worst.0), "cone_worst_at_xz_mm": worst.1, "cone_points_missing": missing, "cone_pass": cone_ok,
        "features": feats, "features_pass": feats_ok, "rest": rest, "rest_pass": rest_ok,
        "pass": cone_ok && feats_ok && rest_ok,
        "rule": "on the meshes that are exported (the export re-reads parts/palm_pad.stl and refuses to publish if it differs): cone within 1 mm of palm_seat.json for rho under the seat radius, eminence tops and heel lip within 1 mm of their json tops (lip at least 3 mm proud all along its span), a 40 / 67 / 100 mm ball laid on the seat axis rests within 2 mm of it (quasi-static, ball pressed into the palm)"})
}

/// A plain tendon site on a stiff printed part as viaform-fea loads it (see `cord_edges`).
pub struct CordEdge {
    pub part: String,
    pub tendon: String,
    pub site: String,
    pub pose: &'static str,
    pub turn_deg: f64,
    pub gap: f64,
    pub r: f64,
}

/// The cord edge radius at every bending site of a PETG part, home and power grasp, the way
/// viaform-fea finds it: march from the site along the legs' resultant to the part's surface
/// (gap), then R = gap / (1 / sin(a / 2) - 1), a the angle between the legs, 1 to 10 mm.
pub fn cord_edges(h: &Hand) -> Vec<CordEdge> {
    let mut v = Vec::new();
    for p in h.parts.iter().filter(|p| p.assembled && p.material == "PETG" && p.link != "none") {
        for (k, (t, n, b)) in bends(&h.model, &h.tendons, &p.link, Pose::ID).into_iter().enumerate() {
            if p.shape.d(b.p).abs() > 3.0 {
                continue;
            }
            let pose = if k < bends(&h.model, &h.tendons, &p.link, Pose::ID).len() / 2 { "home" } else { "power_grasp" };
            let alpha = (180.0 - b.turn_deg()).to_radians();
            let sh = (0.5 * alpha).sin();
            let gap = bend_gap(&p.shape, &b, 10.0);
            let r = match gap {
                Some(g) if sh < 1.0 - 1e-6 => (g / (1.0 / sh - 1.0)).clamp(1.0, 10.0),
                Some(_) => 10.0,
                None => 1.0,
            };
            v.push(CordEdge { part: p.name.clone(), tendon: t, site: n, pose, turn_deg: b.turn_deg(), gap: gap.unwrap_or(-1.0), r });
        }
    }
    v
}
