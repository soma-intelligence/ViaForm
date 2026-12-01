//! Model validation on the CAD hand (design-rules H7 where a simulator can do it): CAD
//! geometry check (link frames against the CAD at both exported poses), ROM sweep, thumb
//! opposition, actuator sweep (tendon-to-joint mapping fit), staircase tracking, 10 to 90 %
//! rise time, fingertip force at the tendon caps (straight and curled), full close time, ball
//! rebound on the palm, thermal endurance over 2,000 cycles, and the contact and tendon
//! parameters next to the permissive reference models.

use serde::Serialize;
use serde_json::{Value, json};
use viaform_kin::hand::{Fingertip, solve_grasp};
use viaform_kin::ik::IkOptions;
use viaform_kin::math::{Iso3, UnitQuat, Vec3};
use viaform_kin::nalgebra::Translation3;
use viaform_phys::{Settings, World};

use crate::catch::{HandCtx, ServoHeat};
use crate::model::{BallSpec, BuildOpts, Built, CAPSTAN_MU, NJ, NS, build, capstan_eff, joint_names, servo_class, servo_joint};
use crate::spec::{DEG, HandSpec};

/// Hand servo targets (phys actuator values) for hand joint targets (rad, SPEC order).
pub fn spools_for(_b: &Built, q: &[f64; NJ]) -> [f64; NS] {
    crate::catch::joint_to_act(q)
}

fn hand_world(b: &Built, gravity: bool) -> World {
    let s = if gravity { Settings::default() } else { Settings { gravity: [0.0; 3], ..Default::default() } };
    let mut w = World::new(b.phys.clone(), s);
    w.set_q(&b.phys.kin.neutral()).unwrap();
    w
}

fn hand_q(b: &Built, w: &World) -> [f64; NJ] {
    std::array::from_fn(|j| w.q[b.layout.hand_q[j]])
}

fn set_q(b: &Built, w: &mut World, q0: &[f64; NJ]) {
    let mut q = b.phys.kin.neutral();
    for j in 0..NJ {
        q[b.layout.hand_q[j]] = q0[j];
    }
    w.set_q(&q).unwrap();
}

/// Servo goals through the hand link's write (torque limit at the firmware cap, capstan loss).
fn drive(b: &Built, w: &mut World, q: &[f64; NJ]) {
    let ctx = HandCtx::new(b, CAPSTAN_MU);
    ctx.write(w, &spools_for(b, q), &ctx.torque_cap);
}

fn jlim(b: &Built, j: usize) -> (f64, f64) {
    let l = b.kin.joints.iter().find(|x| x.name == joint_names()[j]).unwrap().limits;
    (l.lower, l.upper)
}

fn hand_only_opts() -> BuildOpts {
    BuildOpts { stand: false, hand_base: Iso3::identity(), ..Default::default() }
}

#[derive(Serialize)]
pub struct CadCheck {
    pub pose: String,
    pub links: usize,
    /// Largest link origin and rotation error of the simulator FK against the CAD, mm and deg.
    pub max_pos_err_mm: f64,
    pub max_rot_err_deg: f64,
    pub hulls: usize,
    pub pad_hulls: usize,
    pub collision_method: String,
    pub mass_hand_g: f64,
    pub mass_forearm_g: f64,
}

/// The simulator's link frames against the CAD export: home from assembly.json's link frames,
/// power_grasp from the CAD occurrences (the render tool's pose file).
pub fn cad_check(spec: &HandSpec) -> Vec<CadCheck> {
    let cad = crate::model::cad();
    let b = crate::model::hand_only(spec);
    let mut out = vec![];
    let hulls = cad.links.iter().map(|l| l.hulls.len()).sum();
    let pad_hulls = cad.links.iter().map(|l| l.hulls.iter().filter(|h| h.pad).count()).sum();
    let mass_hand_g = cad.links.iter().filter(|l| l.name != "forearm").map(|l| l.mass).sum::<f64>() * 1e3;
    let mass_forearm_g = cad.link("forearm").mass * 1e3;
    for pose in ["home", "power_grasp"] {
        let q0 = cad.pose(pose).unwrap_or([0.0; NJ]);
        let mut q = b.kin.neutral();
        for j in 0..NJ {
            q[b.layout.hand_q[j]] = q0[j];
        }
        let poses = b.kin.fk(&q).unwrap();
        let refs: Vec<(String, Iso3)> = if pose == "home" {
            cad.links.iter().map(|l| (l.name.clone(), l.home)).collect()
        } else {
            let p = crate::repo_root().join("docs/handkit/sim/cad_compare/test_power_grasp.json");
            match std::fs::read(&p).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()) {
                Some(v) => {
                    let names: Vec<String> = v["link_names"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
                    let f = &v["frames"][0]["links"];
                    names.iter().enumerate().map(|(i, n)| {
                        let a: Vec<f64> = f[i].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
                        (n.clone(), viaform_kin::math::pose_from7(&a.try_into().unwrap()))
                    }).collect()
                }
                None => vec![],
            }
        };
        let (mut ep, mut er) = (0.0f64, 0.0f64);
        for (n, r) in &refs {
            let k = b.layout.cad_links[cad.link_index(n)];
            let e = poses[k].inverse() * r;
            ep = ep.max(e.translation.vector.norm() * 1e3);
            er = er.max(e.rotation.angle() / DEG);
        }
        out.push(CadCheck { pose: pose.into(), links: refs.len(), max_pos_err_mm: ep, max_rot_err_deg: er, hulls, pad_hulls, collision_method: cad.collision_method.clone(), mass_hand_g, mass_forearm_g });
    }
    out
}

#[derive(Serialize)]
pub struct RomRow {
    pub joint: String,
    pub cad_deg: (f64, f64),
    pub reached_deg: (f64, f64),
}

/// Sweeps every driven joint to both CAD limits (one at a time, others at zero, gravity off)
/// and reports the angle reached after 0.6 s (DIPs follow their PIP).
pub fn rom_sweep(spec: &HandSpec) -> Vec<RomRow> {
    let b = build(spec, &hand_only_opts());
    let mut reached = vec![(f64::NAN, f64::NAN); NJ];
    for s in 0..NS {
        let (j, _) = servo_joint(s);
        let jl = jlim(&b, j);
        for (side, lim) in [(0, jl.0), (1, jl.1)] {
            let mut w = hand_world(&b, false);
            let mut q = [0.0; NJ];
            q[j] = lim;
            if matches!(j, 4 | 8 | 12 | 16) {
                q[j + 1] = 0.75 * lim;
            }
            for _ in 0..300 {
                drive(&b, &mut w, &q);
                w.run(2).unwrap();
            }
            let got = hand_q(&b, &w);
            if side == 0 { reached[j].0 = got[j] } else { reached[j].1 = got[j] }
            if matches!(j, 4 | 8 | 12 | 16) {
                if side == 0 { reached[j + 1].0 = got[j + 1] } else { reached[j + 1].1 = got[j + 1] }
            }
        }
    }
    (0..NJ).map(|j| {
        let jl = jlim(&b, j);
        RomRow { joint: joint_names()[j].into(), cad_deg: (jl.0 / DEG, jl.1 / DEG), reached_deg: (reached[j].0 / DEG, reached[j].1 / DEG) }
    }).collect()
}

#[derive(Serialize)]
pub struct OppositionRow {
    pub finger: String,
    pub gap_mm: f64,
    pub reached: bool,
    pub iterations: usize,
}

/// Thumb opposition: the thumb tip pad and each fingertip pad (CAD pad points) brought to a
/// common point with kin's hand IK, iterating the meeting point to the midpoint.
pub fn opposition(spec: &HandSpec) -> Vec<OppositionRow> {
    let b = crate::model::hand_only(spec);
    let kin = &b.kin;
    let opts = IkOptions { seeds: 8, max_iters: 200, tol_pos: 5e-4, ..Default::default() };
    let mut out = vec![];
    for fi in 0..4 {
        let (ft, tt) = (b.layout.tips[1 + fi], b.layout.tips[0]);
        let mut q = kin.neutral();
        let mut best = (f64::INFINITY, 0);
        let mut iters = 0;
        let mut p = {
            let poses = kin.fk(&q).unwrap();
            let a = kin.frame_pose(&poses, ft).translation.vector;
            let c = kin.frame_pose(&poses, tt).translation.vector;
            (a + c) / 2.0 + Vec3::new(0.0, -0.04, -0.02)
        };
        for round in 0..30 {
            let tips = [Fingertip { frame: tt, point: p, priority: 1 }, Fingertip { frame: ft, point: p, priority: 1 }];
            let r = solve_grasp(kin, &tips, q.clone(), 0.02, &opts).unwrap();
            iters += r.ik.iterations;
            q = r.ik.q.clone();
            let poses = kin.fk(&q).unwrap();
            let a = kin.frame_pose(&poses, ft).translation.vector;
            let c = kin.frame_pose(&poses, tt).translation.vector;
            let gap = (a - c).norm();
            if gap < best.0 {
                best = (gap, round);
            }
            if gap < 1e-3 {
                break;
            }
            p = (a + c) / 2.0;
        }
        out.push(OppositionRow { finger: spec.fingers[fi].name.into(), gap_mm: best.0 * 1e3, reached: best.0 < 2e-3, iterations: iters });
    }
    out
}

#[derive(Serialize)]
pub struct ForceRow {
    /// "straight" (MCP and PIP at 0) or "curled".
    pub grasp: &'static str,
    pub pose_deg: (f64, f64),
    /// Normal force of the distal pad on the plate (phys), N, at the 110 N peak cap.
    pub phys_n: f64,
    /// Every hand contact on the plate, net force norm (phys), N.
    pub phys_plate_total_n: f64,
    /// Statics at the peak cap (110 N) and the hold cap (55 N), after the sheath capstan loss.
    pub statics_peak_n: f64,
    pub statics_hold_n: f64,
    pub capstan_eff: f64,
}

/// Index fingertip force at the tendon cap pressing on a fixed plate touching the CAD pad, in
/// phys, and from statics (J^T F = tau, MCP torque T r_mcp, PIP torque T r_pip, DIP through
/// the coupling), the tendon tension after the capstan loss at the neutral wrist.
pub fn fingertip_force(spec: &HandSpec) -> Vec<ForceRow> {
    let mut rows = vec![];
    let eta = capstan_eff(CAPSTAN_MU, 0.0, 0.0);
    for (mcp, pip) in [(0.0, 0.0), (30.0, 30.0), (45.0, 45.0), (20.0, 70.0), (60.0, 60.0)] {
        let base = build(spec, &hand_only_opts());
        let mut q0 = [0.0; NJ];
        q0[3] = mcp * DEG;
        q0[4] = pip * DEG;
        q0[5] = 0.75 * pip * DEG;
        let mut qk = base.kin.neutral();
        for j in 0..NJ {
            qk[base.layout.hand_q[j]] = q0[j];
        }
        let poses = base.kin.fk(&qk).unwrap();
        let tipf = base.layout.tips[1];
        let tp = base.kin.frame_pose(&poses, tipf);
        let n = tp.rotation * -Vec3::y();
        let dl = base.layout.distal[1];
        let th = 0.01;
        let rot = UnitQuat::rotation_between(&Vec3::z(), &n).unwrap_or(UnitQuat::identity());
        let pose = Iso3::from_parts(Translation3::from(tp.translation.vector + n * (0.0005 + th / 2.0)), rot);
        let b = build(spec, &BuildOpts { fixture: Some((pose, [0.016, 0.016, th])), ..hand_only_opts() });
        let mut w = hand_world(&b, false);
        set_q(&b, &mut w, &q0);
        let mut qt = q0;
        qt[3] += 40.0 * DEG;
        qt[4] += 40.0 * DEG;
        qt[5] = 0.75 * qt[4];
        for _ in 0..400 {
            drive(&b, &mut w, &qt);
            w.run(2).unwrap();
        }
        let mut fv = Vec3::zeros();
        let mut f = 0.0;
        for c in &w.contacts {
            if c.contact.b1 == 0 || c.contact.b2 == 0 {
                fv += if c.contact.b2 == 0 { c.force } else { -c.force };
                let other = if c.contact.b1 == 0 { c.contact.b2 } else { c.contact.b1 };
                if other == dl {
                    f += c.force.dot(&n).abs();
                }
            }
        }
        let jac = b.kin.jacobian(&w.q[..b.kin.nq()], tipf).unwrap();
        let col = |j: usize| -> Vec3 { Vec3::new(jac[(0, b.layout.hand_v[j])], jac[(1, b.layout.hand_v[j])], jac[(2, b.layout.hand_v[j])]) };
        let jm = col(3);
        let jp = col(4) + col(5) * 0.75;
        let (a1, a2) = (jm.dot(&n), jp.dot(&n));
        let solve = |t: f64| ((a1 * t * spec.pulley_mcp + a2 * t * spec.pulley_pip) / (a1 * a1 + a2 * a2)).abs();
        let grasp = if mcp == 0.0 && pip == 0.0 { "straight" } else { "curled" };
        rows.push(ForceRow { grasp, pose_deg: (mcp, pip), phys_n: f, phys_plate_total_n: fv.norm(), statics_peak_n: solve(spec.tendon_cap * eta), statics_hold_n: solve(55.0 * eta), capstan_eff: eta });
    }
    rows
}

#[derive(Serialize)]
pub struct CloseRow {
    pub from: String,
    pub time_95_ms: f64,
    /// 10 to 90 % rise time of the index MCP, ms (H7.4).
    pub rise_10_90_ms: f64,
    pub mcp_travel_deg: f64,
}

/// Time for every driven finger joint to cover 95 % of a close command (no object, gravity
/// on, hand palm up on the bench frame), from open and from the catch pre-shape.
pub fn close_time(spec: &HandSpec) -> Vec<CloseRow> {
    let pol = crate::catch::Policy::scripted();
    let (pre, close) = crate::catch::hand_poses(&pol);
    let mut open = [0.0; NJ];
    open[19] = pre[19];
    let mut out = vec![];
    for (name, start) in [("open", open), ("catch pre-shape", pre)] {
        let b = build(spec, &BuildOpts { stand: false, hand_base: crate::model::bench_palm_up(), ..Default::default() });
        let mut w = hand_world(&b, true);
        set_q(&b, &mut w, &start);
        let mut t95 = f64::NAN;
        let (mut t10, mut t90) = (f64::NAN, f64::NAN);
        for step in 0..400 {
            drive(&b, &mut w, &close);
            w.run(2).unwrap();
            let got = hand_q(&b, &w);
            let fr = |j: usize| (got[j] - start[j]) / (close[j] - start[j]);
            let t = (step + 1) as f64 * 2.0;
            if t10.is_nan() && fr(3) >= 0.1 {
                t10 = t;
            }
            if t90.is_nan() && fr(3) >= 0.9 {
                t90 = t;
            }
            let done = (2..NJ).all(|j| (close[j] - start[j]).abs() < 1e-6 || fr(j) >= 0.95);
            if done && t95.is_nan() {
                t95 = t;
            }
        }
        out.push(CloseRow { from: name.into(), time_95_ms: t95, rise_10_90_ms: t90 - t10, mcp_travel_deg: (close[3] - start[3]) / DEG });
    }
    out
}

#[derive(Serialize)]
pub struct SweepRow {
    pub servo: String,
    pub slope: f64,
    pub expected_slope: f64,
    pub r2: f64,
}

/// Actuator sweep (H7.1): each flexor servo swept slowly across its range (others still), the
/// joint angle against the servo angle, linear fit; R2 target >= 0.999.
pub fn actuator_sweep(spec: &HandSpec) -> Vec<SweepRow> {
    let b = build(spec, &hand_only_opts());
    let mut rows = vec![];
    for s in [1usize, 2, 12, 14, 15] {
        let (j, g) = servo_joint(s);
        let (lo, hi) = jlim(&b, j);
        let (lo, hi) = (lo.max(0.0) + 5.0 * DEG, hi - 5.0 * DEG);
        let mut w = hand_world(&b, false);
        let mut xs = vec![];
        let mut ys = vec![];
        for k in 0..=40 {
            let qj = lo + (hi - lo) * k as f64 / 40.0;
            let mut q = [0.0; NJ];
            q[j] = qj;
            if matches!(j, 4 | 8 | 12 | 16) {
                q[j + 1] = 0.75 * qj;
            }
            for _ in 0..40 {
                drive(&b, &mut w, &q);
                w.run(2).unwrap();
            }
            xs.push(qj / g);
            ys.push(hand_q(&b, &w)[j]);
        }
        let n = xs.len() as f64;
        let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
        let sxy: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
        let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
        let syy: f64 = ys.iter().map(|y| (y - my).powi(2)).sum();
        let slope = sxy / sxx;
        rows.push(SweepRow { servo: handkit_fw_core::SERVO_NAMES[s].into(), slope, expected_slope: g, r2: sxy * sxy / (sxx * syy) });
    }
    rows
}

#[derive(Serialize)]
pub struct StairRow {
    pub joint: String,
    /// RMS tendon error over the staircase (spool angle error times the spool radius), mm.
    pub rms_tendon_mm: f64,
}

/// Staircase tracking (H7.3): index MCP and PIP stepped 15 deg every 0.3 s up and down.
pub fn staircase(spec: &HandSpec) -> Vec<StairRow> {
    let b = build(spec, &BuildOpts { stand: false, hand_base: crate::model::bench_palm_up(), ..Default::default() });
    let mut rows = vec![];
    for j in [3usize, 4] {
        let mut w = hand_world(&b, true);
        let s = (0..NS).find(|&s| servo_joint(s).0 == j).unwrap();
        let g = servo_joint(s).1;
        let steps = [10.0, 25.0, 40.0, 55.0, 70.0, 55.0, 40.0, 25.0, 10.0];
        let mut se = 0.0;
        let mut n = 0.0;
        for st in steps {
            let mut q = [0.0; NJ];
            q[j] = st * DEG;
            if j == 4 {
                q[5] = 0.75 * q[4];
            }
            for k in 0..150 {
                drive(&b, &mut w, &q);
                w.run(2).unwrap();
                if k >= 50 {
                    let e = (hand_q(&b, &w)[j] - q[j]) / g * spec.spool_radius * 1e3;
                    se += e * e;
                    n += 1.0;
                }
            }
        }
        rows.push(StairRow { joint: joint_names()[j].into(), rms_tendon_mm: (se / n).sqrt() });
    }
    rows
}

#[derive(Serialize)]
pub struct ReboundRow {
    pub ball: String,
    pub drop_m: f64,
    pub restitution: f64,
}

/// Drops each ball 0.3 m onto the palm pad of the hand on the bench frame (palm up).
pub fn rebound(spec: &HandSpec) -> Vec<ReboundRow> {
    let mut out = vec![];
    for ball in [BallSpec::tennis(), BallSpec::foam()] {
        let b = build(spec, &BuildOpts { stand: false, ball: Some(ball), hand_base: crate::model::bench_palm_up(), ..Default::default() });
        let mut w = hand_world(&b, true);
        let palm_c = {
            let poses = w.poses().to_vec();
            b.kin.frame_pose(&poses, b.layout.palm_frame).translation.vector
        };
        let bl = b.layout.ball.unwrap();
        let start = Iso3::from_parts(Translation3::new(palm_c.x, palm_c.y, palm_c.z + ball.radius + 0.3), UnitQuat::identity());
        w.set_free_pose(bl, &start).unwrap();
        let vo = b.layout.ball_v;
        let mut vin = 0.0f64;
        let mut vout = 0.0f64;
        let mut touched = false;
        let q0 = [0.0; NJ];
        for _ in 0..300 {
            drive(&b, &mut w, &q0);
            let vz = world_ball_vel(&mut w, bl, vo).z;
            w.run(2).unwrap();
            let vz2 = world_ball_vel(&mut w, bl, vo).z;
            if !touched && vz2 > vz + 0.05 {
                touched = true;
                vin = -vz;
            }
            if touched {
                vout = vout.max(vz2);
            }
        }
        out.push(ReboundRow { ball: format!("{:?}", ball.kind), drop_m: 0.3, restitution: if vin > 0.0 { vout / vin } else { f64::NAN } });
    }
    out
}

/// World linear velocity of a free body (phys keeps it in the body frame).
pub fn world_ball_vel(w: &mut World, link: usize, vo: usize) -> Vec3 {
    let r = w.poses()[link].rotation;
    r * Vec3::new(w.v[vo], w.v[vo + 1], w.v[vo + 2])
}

#[derive(Serialize)]
pub struct ThermalRow {
    pub cycle: &'static str,
    pub cycles: usize,
    pub period_s: f64,
    pub hottest_c: f64,
    pub hottest_servo: String,
    /// Cycle at which a servo first reached the derating start (55 C), if any.
    pub derate_from_cycle: Option<usize>,
    pub reached_cutoff: bool,
}

/// Thermal endurance (H7.6): 2,000 cycles of the servo heating model from 25 C, on the load
/// profile of (a) a free open-close cycle measured in phys and (b) a squeeze cycle: 2 s grasp
/// at the 110 N peak cap then the 2 s budget's 55 N hold, 1 s open.
pub fn thermal_endurance(spec: &HandSpec) -> Vec<ThermalRow> {
    let b = build(spec, &BuildOpts { stand: false, hand_base: crate::model::bench_palm_up(), ..Default::default() });
    let ctx = HandCtx::new(&b, CAPSTAN_MU);
    let pol = crate::catch::Policy::scripted();
    let (pre, close) = crate::catch::hand_poses(&pol);
    // (a) Free cycle: 0.5 s close, 0.5 s open; loads from phys.
    let mut w = hand_world(&b, true);
    set_q(&b, &mut w, &pre);
    let mut prof_a = vec![];
    for k in 0..500 {
        let q = if k < 250 { close } else { pre };
        drive(&b, &mut w, &q);
        w.run(2).unwrap();
        let l = ctx.loads(&w);
        prof_a.push(std::array::from_fn::<f64, NS, _>(|s| l[s] as f64 / 1000.0));
    }
    // (b) Squeeze: flexor load at the peak cap for 2 s, the hold cap for 2 s more, open 1 s.
    let cfg = handkit_fw_core::Config::default();
    let mut prof_b = vec![];
    for k in 0..2500 {
        let t = k as f64 * 0.002;
        prof_b.push(std::array::from_fn::<f64, NS, _>(|s| {
            if servo_class(s) != 2 || t >= 4.0 {
                0.0
            } else if t < 2.0 {
                cfg.torque_cap[s] as f64 / 1000.0
            } else {
                cfg.hold_cap[s] as f64 / 1000.0
            }
        }));
    }
    let mut out = vec![];
    for (name, prof) in [("free open-close", prof_a), ("squeeze 2 s peak + 2 s hold", prof_b)] {
        let mut h = ServoHeat::new(25.0);
        let mut first = None;
        let mut cut = false;
        for c in 0..2000 {
            for l in &prof {
                h.step(0.002, l);
            }
            let m = h.temp.iter().copied().fold(0.0, f64::max);
            if first.is_none() && m >= cfg.derate_start_c as f64 {
                first = Some(c + 1);
            }
            cut |= m >= cfg.temp_cutoff_c as f64;
        }
        let (si, hot) = h.temp.iter().enumerate().fold((0, 0.0), |a, (i, &t)| if t > a.1 { (i, t) } else { a });
        out.push(ThermalRow { cycle: name, cycles: 2000, period_s: prof.len() as f64 * 0.002, hottest_c: hot, hottest_servo: handkit_fw_core::SERVO_NAMES[si].into(), derate_from_cycle: first, reached_cutoff: cut });
    }
    out
}

/// Contact and tendon parameters next to the permissive reference models (numbers from
/// docs/handkit/research/design-rules.md H1 to H5 and its sources; the Menagerie folders are
/// not downloaded in this pass).
pub fn reference_params(spec: &HandSpec) -> Value {
    let k_t = crate::model::TENDON_K;
    json!({
        "note": "Reference numbers quoted from docs/handkit/research/design-rules.md (H1, H3, H5) and sources.md; the Menagerie model folders themselves were not downloaded in this pass (needs the owner's go-ahead), so the comparison is parameter by parameter, not a side-by-side simulation.",
        "rows": [
            {"item": "tendon actuator gain", "handkit": format!("servo loop 1.62 N m / 5 deg in series with 2 x {k_t:.0} N/m strands at r = {:.1} mm", spec.spool_radius * 1e3), "reference": "Aero Hand Open: position actuator on tendon length, kp 1e4 N/m [S45]", "verdict": "same order: one strand 1e4 N/m"},
            {"item": "tendon force limit", "handkit": "110 N peak 2 s, 55 N hold (firmware), capstan exp(-0.1 theta)", "reference": "Aero: forcerange per actuator; design-rules C2", "verdict": "matches the rule"},
            {"item": "servo (STS3215 6 V)", "handkit": "stall 1.62 N m, 4.4 rad/s, 2 A, 345:1, backlash 0.5 deg, 4096 counts", "reference": "datasheet [S57]; SO-101 MJCF 12 V part: kp 998, kv 2.73, frictionloss 0.052, forcerange 2.94 [S54]", "verdict": "datasheet used; SO-101 is the 12 V part (sanity only)"},
            {"item": "pad contact", "handkit": "phys compliant point contact 13 kN/m (tennis) / 2.5 kN/m (foam) in series with the pad, mu 1.1 x DR 0.55 to 1.1", "reference": "DEX-EE pads condim 6, friction 1 0.005 0.0001, solref -2500 -100 [S43]; Aero tips mu 0.7 [S45]; LEAP 0.5 [S10]", "verdict": "stiffness in DEX-EE's range (2.5 kN/m); friction randomised over Aero/LEAP/DEX-EE values"},
            {"item": "hard links", "handkit": "PETG hulls mu 0.45", "reference": "DEX-EE hard class condim 4, solref -7000 -167 [S43]", "verdict": "MuJoCo twin uses this class"},
            {"item": "DIP coupling", "handkit": "kinematic 0.75 PIP (coupling, MuJoCo joint equality)", "reference": "H2: joint equality polycoef 0 0.75", "verdict": "matches"},
            {"item": "collision geometry", "handkit": "convex decomposition of every CAD part (cad_sync.py)", "reference": "H6: primitives first, CoACD where a mesh is needed, maxhullvert 32 to 64", "verdict": "meshes everywhere (owner rule), 48 vertices per hull"}
        ]
    })
}

/// Every validation, as JSON.
pub fn run_all(spec: &HandSpec) -> Value {
    json!({
        "source": spec.source,
        "cad": cad_check(spec),
        "rom": rom_sweep(spec),
        "opposition": opposition(spec),
        "fingertip_force": fingertip_force(spec),
        "close_time": close_time(spec),
        "actuator_sweep": actuator_sweep(spec),
        "staircase": staircase(spec),
        "rebound": rebound(spec),
        "thermal_endurance": thermal_endurance(spec),
        "reference_params": reference_params(spec),
    })
}
