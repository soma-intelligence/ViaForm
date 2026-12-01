//! Held-out evaluation (scripted, tuned, tuned + net), the software-in-the-loop and MuJoCo
//! comparisons, MJCF export and recorded episodes.
//!
//! Held-out episodes use seeds from 1_000_000 (training never goes there) with full domain
//! randomization; balls alternate, so `n` per ball means `2 n` episodes.

use std::path::Path;
use std::sync::Arc;

use rayon::prelude::*;
use serde::Serialize;
use serde_json::{Value, json};

use crate::catch::{EpisodeCfg, Kinematics, Outcome, Policy, Recorded, run_episode};
use crate::model::{BallKind, BallSpec, BuildOpts, build, hand_only};
use crate::net::Net;
use crate::spec::HandSpec;
use crate::train::{episodes, wilson};

pub const HELD_OUT_OFFSET: u64 = 1_000_000;

#[derive(Clone, Debug, Serialize)]
pub struct Rate {
    pub n: usize,
    pub held: usize,
    pub rate: f64,
    pub ci95: (f64, f64),
}

fn rate(o: &[&Outcome]) -> Rate {
    let k = o.iter().filter(|x| x.success).count();
    let n = o.len();
    Rate { n, held: k, rate: k as f64 / n.max(1) as f64, ci95: wilson(k, n) }
}

fn per_ball(eps: &[EpisodeCfg], o: &[Outcome]) -> Value {
    let mut m = serde_json::Map::new();
    for b in [BallKind::Tennis, BallKind::Foam] {
        let sel: Vec<&Outcome> = eps.iter().zip(o).filter(|(e, _)| e.dr.ball == b).map(|(_, x)| x).collect();
        m.insert(format!("{b:?}").to_lowercase(), serde_json::to_value(rate(&sel)).unwrap());
    }
    let all: Vec<&Outcome> = o.iter().collect();
    m.insert("all".into(), serde_json::to_value(rate(&all)).unwrap());
    Value::Object(m)
}

fn reasons(eps: &[EpisodeCfg], o: &[Outcome]) -> Value {
    let mut m = std::collections::BTreeMap::new();
    for (e, x) in eps.iter().zip(o) {
        let r = if x.success { "held".to_string() } else { x.reason.split(':').next().unwrap_or("").to_string() };
        *m.entry(format!("{:?} {r}", e.dr.ball).to_lowercase()).or_insert(0usize) += 1;
    }
    serde_json::to_value(m).unwrap()
}

pub fn tuned() -> Policy {
    Policy { x: crate::trained::POLICY.to_vec() }
}

/// Catch v3 has no correction net (kept for the v2 code paths).
pub fn tuned_net() -> Option<Arc<Net>> {
    None
}

/// The policy the comparisons run: the tuned parameters (catch v3 has no net).
pub fn final_policy(_repo: &Path) -> (Policy, Option<Arc<Net>>, &'static str) {
    (tuned(), None, "tuned")
}

fn contact_timing(o: &[Outcome]) -> Value {
    let dt: Vec<f64> = o.iter().filter_map(|x| Some((x.t_contact? - x.t_star?) * 1000.0)).collect();
    if dt.is_empty() {
        return Value::Null;
    }
    let mean = dt.iter().sum::<f64>() / dt.len() as f64;
    let sd = (dt.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / dt.len() as f64).sqrt();
    json!({"contact_minus_predicted_ms_mean": mean, "sd": sd, "n": dt.len()})
}

/// Scripted vs tuned vs tuned + net on `n` held-out throws per ball.
pub fn held_out_table(spec: &HandSpec, n: usize) -> Value {
    let kin = Arc::new(Kinematics::new(spec));
    let eps = episodes(2 * n, HELD_OUT_OFFSET, &[BallKind::Tennis, BallKind::Foam], true);
    let t0 = std::time::Instant::now();
    let rows: Vec<(&str, Policy, Option<Arc<Net>>)> = vec![("scripted", Policy::scripted(), None), ("tuned", tuned(), None)];
    let mut out = serde_json::Map::new();
    let mut succ = vec![];
    for (name, pol, net) in &rows {
        let o: Vec<Outcome> = eps.par_iter().map(|e| run_episode(spec, &kin, pol, net.clone(), e, None)).collect();
        eprintln!("{name}: {:.3}", crate::train::success(&o));
        succ.push(crate::train::success(&o));
        out.insert(name.to_string(), json!({"success": per_ball(&eps, &o), "outcomes": reasons(&eps, &o), "timing": contact_timing(&o)}));
    }
    let fin = "tuned";
    let _ = &succ;
    json!({
        "spec_source": spec.source,
        "held_out_seeds": format!("{}..{}", HELD_OUT_OFFSET, HELD_OUT_OFFSET + 2 * n as u64),
        "per_ball": n,
        "scene": "hand on the 2020 stand, forearm upright, palm facing the thrower, wrist pin 1.13 m high; catch with wrist and fingers only",
        "throws": "gentle tosses from 2 to 4 m, release 0.9 to 1.5 m high, +-15 deg, apex 0.15 to 0.7 m above the higher end; aimed at the nominal cup, ball centre crossing the plane facing the thrower uniformly inside a 50 mm radius disc (catch window 100 mm across)",
        "domain_randomization": "ball mass 0.9-1.1, drag 0.85-1.15, pad friction x0.55-1.1 (0.6 to 1.2), latency 20-45 ms, SC09 backlash 0.5-2 deg (STS 0.4-0.75), camera noise 2-6 mm, dropout 0-25 %, sheath capstan mu 0.07-0.13, servo start temperature 25-50 C",
        "success_rule": "ball in contact with the hand 1.0 s after first contact (last contact within 50 ms of the end), never on the floor, table or stand, centre within 80 mm of the palm cup",
        "rows": out,
        "final": fin,
        "seconds": t0.elapsed().as_secs_f64(),
    })
}

/// Catch rate of the final policy against the capture window radius: the ball centre crosses
/// the plane facing the thrower uniformly inside a disc of radius r around the nominal cup.
/// Same held-out seeds at every radius (only the disc scale changes), phys, direct hand link.
pub fn window_sweep(spec: &HandSpec, n: usize, radii_mm: &[f64]) -> Value {
    let kin = Arc::new(Kinematics::new(spec));
    let repo = crate::repo_root();
    let (pol, net, name) = final_policy(&repo);
    let t0 = std::time::Instant::now();
    let mut rows = vec![];
    for &r in radii_mm {
        let mut eps = episodes(2 * n, HELD_OUT_OFFSET, &[BallKind::Tennis, BallKind::Foam], true);
        for e in eps.iter_mut() {
            e.dr.spread = r / (crate::throw::WINDOW_R * 1000.0);
        }
        let o: Vec<Outcome> = eps.par_iter().map(|e| run_episode(spec, &kin, &pol, net.clone(), e, None)).collect();
        eprintln!("window {r} mm: {:.3}", crate::train::success(&o));
        rows.push(json!({"radius_mm": r, "success": per_ball(&eps, &o), "outcomes": reasons(&eps, &o)}));
    }
    json!({
        "policy": name,
        "per_ball": n,
        "held_out_seeds": format!("{}..{}", HELD_OUT_OFFSET, HELD_OUT_OFFSET + 2 * n as u64),
        "note": "radius of the disc the ball centre is aimed into (uniform in area), around the nominal cup; everything else as eval.json",
        "rows": rows,
        "seconds": t0.elapsed().as_secs_f64(),
    })
}

fn paired(a: &[Outcome], b: &[Outcome]) -> Value {
    let mut c = [0usize; 4];
    for (x, y) in a.iter().zip(b) {
        c[(x.success as usize) * 2 + y.success as usize] += 1;
    }
    json!({"both": c[3], "first_only": c[2], "second_only": c[1], "neither": c[0], "agreement": (c[0] + c[3]) as f64 / a.len().max(1) as f64})
}

/// Direct hand link vs fw-core in the loop, same held-out episodes.
pub fn sil_compare(spec: &HandSpec, n: usize) -> Value {
    let kin = Arc::new(Kinematics::new(spec));
    let repo = crate::repo_root();
    let (pol, net, name) = final_policy(&repo);
    let eps = episodes(2 * n, HELD_OUT_OFFSET, &[BallKind::Tennis, BallKind::Foam], true);
    let t0 = std::time::Instant::now();
    let direct: Vec<Outcome> = eps.par_iter().map(|e| run_episode(spec, &kin, &pol, net.clone(), e, None)).collect();
    let t1 = t0.elapsed().as_secs_f64();
    let sil: Vec<(Outcome, crate::sil::SilStats)> = eps.par_iter().map(|e| crate::sil::run_episode_sil(spec, &kin, &pol, net.clone(), e)).collect();
    let t2 = t0.elapsed().as_secs_f64() - t1;
    let so: Vec<Outcome> = sil.iter().map(|x| x.0.clone()).collect();
    let bus_max: Vec<u64> = (0..3).map(|b| sil.iter().map(|x| x.1.bus_us_max[b]).max().unwrap_or(0)).collect();
    let i_max = sil.iter().map(|x| x.1.current_ma_max).max().unwrap_or(0);
    let i_mean = sil.iter().map(|x| x.1.current_ma_max as f64).sum::<f64>() / sil.len().max(1) as f64;
    let limited = sil.iter().filter(|x| x.1.current_limited_ticks > 0).count();
    let fired = sil.iter().filter(|x| x.1.fired).count();
    let tele = sil.iter().map(|x| x.1.telemetry_frames).sum::<usize>() as f64 / sil.len().max(1) as f64;
    json!({
        "policy": name,
        "per_ball": n,
        "direct": {"success": per_ball(&eps, &direct), "outcomes": reasons(&eps, &direct), "timing": contact_timing(&direct), "seconds": t1},
        "sil": {"success": per_ball(&eps, &so), "outcomes": reasons(&eps, &so), "timing": contact_timing(&so), "seconds": t2,
                "bus_us_max_per_tick_fingers_thumb_wrist": bus_max, "tick_budget_us": 2000,
                "supply_current_peak_ma_max": i_max, "supply_current_peak_ma_mean": i_mean, "episodes_current_limited": limited, "episodes_where_firmware_fired": fired, "telemetry_frames_per_episode": tele},
        "paired_direct_vs_sil": paired(&direct, &so),
    })
}

/// phys vs MuJoCo (direct hand link), same held-out episodes.
#[cfg(feature = "mujoco")]
pub fn mujoco_compare(spec: &HandSpec, n: usize) -> Value {
    let kin = Arc::new(Kinematics::new(spec));
    let repo = crate::repo_root();
    let (pol, net, name) = final_policy(&repo);
    let eps = episodes(2 * n, HELD_OUT_OFFSET, &[BallKind::Tennis, BallKind::Foam], true);
    let t0 = std::time::Instant::now();
    let phys: Vec<Outcome> = eps.par_iter().map(|e| run_episode(spec, &kin, &pol, net.clone(), e, None)).collect();
    let t1 = t0.elapsed().as_secs_f64();
    let mj: Vec<Result<Outcome, String>> = eps.par_iter().map(|e| crate::mj::run_episode_mj(spec, &kin, &pol, net.clone(), e)).collect();
    let t2 = t0.elapsed().as_secs_f64() - t1;
    let errors: Vec<String> = mj.iter().filter_map(|r| r.as_ref().err().cloned()).take(5).collect();
    let n_err = mj.iter().filter(|r| r.is_err()).count();
    let mo: Vec<Outcome> = mj.into_iter().map(|r| r.unwrap_or_else(|e| Outcome { reason: format!("mujoco error: {e}"), ..Default::default() })).collect();
    // Scripted too, as a second point of comparison.
    let scripted = Policy::scripted();
    let ps: Vec<Outcome> = eps.par_iter().map(|e| run_episode(spec, &kin, &scripted, None, e, None)).collect();
    let ms: Vec<Outcome> = eps.par_iter().map(|e| crate::mj::run_episode_mj(spec, &kin, &scripted, None, e).unwrap_or_default()).collect();
    json!({
        "policy": name,
        "per_ball": n,
        "mujoco_version": viaform_mujoco::sim::version(),
        "phys": {"success": per_ball(&eps, &phys), "outcomes": reasons(&eps, &phys), "timing": contact_timing(&phys), "seconds": t1},
        "mujoco": {"success": per_ball(&eps, &mo), "outcomes": reasons(&eps, &mo), "timing": contact_timing(&mo), "seconds": t2, "errors": n_err, "first_errors": errors},
        "paired_phys_vs_mujoco": paired(&phys, &mo),
        "scripted": {"phys": per_ball(&eps, &ps), "mujoco": per_ball(&eps, &ms), "paired": paired(&ps, &ms)},
    })
}

pub fn write_json(repo: &Path, name: &str, v: &Value) {
    let d = repo.join("docs/handkit/sim");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(name), serde_json::to_string_pretty(v).unwrap()).unwrap();
}

/// The stand scene's boxes for the render tools (episode format v2 `static`).
pub fn static_boxes(b: &crate::model::Built) -> Vec<Value> {
    b.stand.iter().map(|s| json!({"name": s.name, "shape": "box", "size": s.size, "pose": viaform_kin::math::pose_to7(&s.pose), "material": s.material})).collect()
}

/// Simulator pose files for the CAD comparison renders: every CAD link frame from the
/// simulator's FK (hand frame = world) at the CAD's exported poses.
pub fn write_pose_files(spec: &HandSpec, repo: &Path) {
    let cad = crate::model::cad();
    let b = hand_only(spec);
    let d = repo.join("docs/handkit/sim/cad_compare");
    std::fs::create_dir_all(&d).unwrap();
    for pose in ["home", "power_grasp"] {
        let q0 = cad.pose(pose).unwrap_or([0.0; crate::model::NJ]);
        let mut q = b.kin.neutral();
        for j in 0..crate::model::NJ {
            q[b.layout.hand_q[j]] = q0[j];
        }
        let poses = b.kin.fk(&q).unwrap();
        let v = json!({
            "format": "handkit-sim episode v2",
            "label": format!("simulator FK at the CAD pose {pose}"),
            "link_names": cad.links.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
            "frames": [{"t": 0.0, "links": b.layout.cad_links.iter().map(|&k| viaform_kin::math::pose_to7(&poses[k])).collect::<Vec<_>>(), "ball": [0.0, 0.0, -10.0, 1.0, 0.0, 0.0, 0.0], "contact": false, "hand_q_deg": q0.iter().map(|x| x.to_degrees()).collect::<Vec<_>>()}],
            "ball": {"kind": "tennis", "radius": 0.0335},
            "static": [],
        });
        std::fs::write(d.join(format!("sim_{pose}.json")), serde_json::to_string(&v).unwrap()).unwrap();
    }
}

/// MJCF of the hand alone and of the stand + hand + tennis ball scene.
pub fn export_mjcf(spec: &HandSpec, repo: &Path) {
    let d = repo.join("docs/handkit/sim");
    std::fs::create_dir_all(&d).unwrap();
    let s = viaform_phys::world::Settings::default();
    let hand = hand_only(spec);
    let scene = build(spec, &BuildOpts { ball: Some(BallSpec::tennis()), ..Default::default() });
    let mut notes = serde_json::Map::new();
    for (name, b) in [("handkit_hand.xml", &hand), ("handkit_stand_scene.xml", &scene)] {
        match viaform_mujoco::mjcf::export(&b.phys, &s) {
            Ok(m) => {
                std::fs::write(d.join(name), &m.xml).unwrap();
                notes.insert(name.into(), json!(m.map.notes));
                eprintln!("wrote {name} ({} bytes, {} notes)", m.xml.len(), m.map.notes.len());
            }
            Err(e) => eprintln!("{name}: {e}"),
        }
    }
    std::fs::write(d.join("mjcf_notes.json"), serde_json::to_string_pretty(&Value::Object(notes)).unwrap()).unwrap();
}

/// One clean recorded success per ball (and one failure for the tennis ball), 100 Hz.
pub fn record_episodes(spec: &HandSpec, repo: &Path) {
    let kin = Arc::new(Kinematics::new(spec));
    let (pol, net, name) = final_policy(repo);
    let d = repo.join("docs/handkit/sim/episodes");
    std::fs::create_dir_all(&d).unwrap();
    for (ball, want_success, file) in [(BallKind::Tennis, true, "tennis_catch.json"), (BallKind::Foam, true, "foam_catch.json"), (BallKind::Tennis, false, "tennis_miss.json")] {
        let eps = episodes(400, HELD_OUT_OFFSET + 50_000, &[ball], true);
        // Clean = held with the ball close to the cup point; prefer the median-speed throws.
        let pick = eps.iter().find(|e| {
            let o = run_episode(spec, &kin, &pol, net.clone(), e, None);
            if want_success { o.success && o.final_dist < 0.05 } else { !o.success && o.t_contact.is_some() }
        });
        let Some(e) = pick else {
            eprintln!("{file}: no episode found");
            continue;
        };
        let mut cfg = e.clone();
        cfg.record_hz = Some(100.0);
        let mut rec = Recorded::default();
        let o = run_episode(spec, &kin, &pol, net.clone(), &cfg, Some(&mut rec));
        let (b, _, _, _) = crate::catch::setup(spec, &kin, &cfg);
        let v = json!({
            "format": "handkit-sim episode v2",
            "policy": name,
            "spec_source": spec.source,
            "units": "m, s, degrees for joint angles; poses [x, y, z, qw, qx, qy, qz]",
            "frames_note": "links = world pose of each CAD link frame (link_names order; the render tools draw docs/handkit/sim/cad_model/visual/<part>.stl per link); hand_q_deg in SPEC joint order",
            "throw_seed": cfg.throw_seed,
            "dr": cfg.dr,
            "outcome": o,
            "link_names": rec.link_names,
            "ball": {"kind": format!("{:?}", cfg.dr.ball).to_lowercase(), "radius": BallSpec::of(cfg.dr.ball).radius},
            "static": static_boxes(&b),
            "camera": {"eye": [0.75, -0.65, 1.40], "target": [0.0, 0.0, 1.17], "lens_mm": 35},
            "label": format!("{:?} ball, {:.1} m toss, {}", cfg.dr.ball, o.throw.map_or(0.0, |t| t.distance), if o.success { "held" } else { o.category() }),
            "frames": rec.frames,
        });
        std::fs::write(d.join(file), serde_json::to_string(&v).unwrap()).unwrap();
        eprintln!("{file}: seed {} success {} frames {}", cfg.throw_seed, o.success, v["frames"].as_array().map_or(0, |a| a.len()));
    }
}

/// Failure-mode breakdown of a policy on `n` held-out episodes per ball (phys): categories
/// (`Outcome::category`), and for each category the first link touched, the median closest
/// approach and contact time.
pub fn failure_modes(spec: &HandSpec, pol: &Policy, net: Option<Arc<Net>>, n: usize, offset: u64) -> Value {
    let kin = Kinematics::new(spec);
    let eps = episodes(2 * n, offset, &[BallKind::Tennis, BallKind::Foam], true);
    let o = crate::train::run_all(spec, &kin, pol, net, &eps);
    failure_table(&eps, &o)
}

pub fn failure_table(eps: &[EpisodeCfg], o: &[Outcome]) -> Value {
    let med = |mut v: Vec<f64>| -> f64 {
        if v.is_empty() {
            return f64::NAN;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let mut out = serde_json::Map::new();
    for b in [BallKind::Tennis, BallKind::Foam] {
        let sel: Vec<&Outcome> = eps.iter().zip(o).filter(|(e, _)| e.dr.ball == b).map(|(_, x)| x).collect();
        let mut cats = serde_json::Map::new();
        for c in ["held", "no_plan", "out_of_window", "miss", "bounce", "drop", "diverged"] {
            let xs: Vec<&&Outcome> = sel.iter().filter(|x| x.category() == c).collect();
            if xs.is_empty() {
                continue;
            }
            let mut first = std::collections::BTreeMap::new();
            for x in &xs {
                *first.entry(x.diag.first_link.clone()).or_insert(0usize) += 1;
            }
            let loc: Vec<f64> = (0..3).map(|k| med(xs.iter().filter(|x| x.t_contact.is_some()).map(|x| x.diag.first_local[k] * 1e3).collect())).collect();
            cats.insert(c.into(), json!({
                "n": xs.len(),
                "first_link": first,
                "median_min_cup_dist_mm": med(xs.iter().map(|x| x.diag.min_cup_dist * 1e3).collect()),
                "median_contact_ms": med(xs.iter().map(|x| x.diag.contact_time * 1e3).collect()),
                "median_rel_speed": med(xs.iter().filter(|x| x.t_contact.is_some()).map(|x| x.diag.rel_speed).collect()),
                "median_first_local_mm": loc,
                "median_plan_miss_mm": med(xs.iter().filter(|x| x.diag.planned).map(|x| x.diag.plan_miss * 1e3).collect()),
                "fired_by_contact": xs.iter().filter(|x| x.diag.fired_by_contact).count(),
                "median_fire_minus_contact_ms": med(xs.iter().filter_map(|x| x.diag.fire_minus_contact.map(|d| d * 1e3)).collect()),
                "hold_clamped": xs.iter().filter(|x| x.diag.hold_clamped).count(),
                "median_contact_minus_tstar_ms": med(xs.iter().filter_map(|x| Some((x.t_contact? - x.t_star?) * 1e3)).collect()),
            }));
        }
        out.insert(format!("{b:?}").to_lowercase(), json!({"n": sel.len(), "rate": sel.iter().filter(|x| x.success).count() as f64 / sel.len().max(1) as f64, "categories": cats}));
    }
    Value::Object(out)
}
