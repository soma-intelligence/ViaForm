//! The wrist pushrods: each ST3215 turns a printed horn arm, a rod with two ball links joins
//! the arm's ball stud to a ball stud on the cross (W1, flexion) or on the palm (W2,
//! deviation). The rod length is set so the arm is square to the rod at mid range; this
//! module solves the servo angle for any wrist pose, which the firmware can use as a table.

use serde_json::{Value, json};

use crate::forearm::*;
use crate::geom::*;
use crate::model::*;

pub const BALL_H: f64 = 6.0;

fn horn_frame(w: usize) -> Pose {
    if w == 0 {
        Pose::from_axes([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.5 * (ST_X[0] + ST_X[1]), ST_Y + HORN_TOP, ST_SHAFT_Z])
    } else {
        Pose::from_axes([0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [-0.5 * (ST_X[0] + ST_X[1]), -ST_Y - HORN_TOP, ST_SHAFT_Z])
    }
}

fn arm(w: usize) -> f64 {
    if w == 0 { W1_ARM } else { W2_ARM }
}

/// Horn ball centre at horn angle `a` (radians; 0 = arm along +z hand).
pub fn horn_ball(w: usize, a: f64) -> V3 {
    horn_frame(w).then(&Pose::rot([0.0, 0.0, 1.0], a)).point([arm(w), 0.0, BALL_H])
}

/// Lever ball centre in the hand frame for a wrist pose.
pub fn lever_ball(m: &Model, w: usize, flex: f64, dev: f64) -> V3 {
    let mut a = Angles::new();
    a.insert("wrist_flex".into(), flex);
    a.insert("wrist_dev".into(), dev);
    let p = m.poses(&a);
    if w == 0 {
        p["wrist_cross"].point(W1_LEVER_BALL)
    } else {
        let b = crate::palm::hand_to_palm().point(W2_LEVER_BALL);
        p["palm"].point(b)
    }
}

/// The arm angle at mid range: square to the rod, pointing away from the web.
fn mid_angle(w: usize) -> f64 {
    if w == 0 { -90f64.to_radians() } else { 90f64.to_radians() }
}

pub fn rod_length(m: &Model, w: usize) -> f64 {
    let (f, d) = if w == 0 { (0.5 * (WRIST_FLEX[0] + WRIST_FLEX[1]), 0.0) } else { (0.0, 0.5 * (WRIST_DEV[0] + WRIST_DEV[1])) };
    norm(sub(horn_ball(w, mid_angle(w)), lever_ball(m, w, f, d)))
}

/// Horn angle (radians) for the pose, the root nearest `near`; None if the rod cannot reach.
pub fn solve(m: &Model, w: usize, flex: f64, dev: f64, near: f64) -> Option<f64> {
    let l = rod_length(m, w);
    let p = lever_ball(m, w, flex, dev);
    let f = |a: f64| norm(sub(horn_ball(w, a), p)) - l;
    let n = 720;
    let mut best: Option<f64> = None;
    let span = std::f64::consts::PI;
    let mut prev = (near - span, f(near - span));
    for i in 1..=n {
        let a = near - span + 2.0 * span * i as f64 / n as f64;
        let v = f(a);
        if (prev.1 <= 0.0) != (v <= 0.0) {
            let (mut lo, mut hi) = (prev.0, a);
            for _ in 0..50 {
                let mid = 0.5 * (lo + hi);
                if (f(lo) <= 0.0) != (f(mid) <= 0.0) { hi = mid } else { lo = mid }
            }
            let r = 0.5 * (lo + hi);
            if best.is_none_or(|b| (r - near).abs() < (b - near).abs()) {
                best = Some(r);
            }
        }
        prev = (a, v);
    }
    best
}

pub fn home_horn_angles(m: &Model) -> (f64, f64) {
    (solve(m, 0, 0.0, 0.0, mid_angle(0)).unwrap_or(mid_angle(0)), solve(m, 1, 0.0, 0.0, mid_angle(1)).unwrap_or(mid_angle(1)))
}

/// Tables of servo angle against joint angle, and the worst transmission angle.
pub fn report(m: &Model) -> Value {
    let mut out = Vec::new();
    for w in 0..2 {
        let (name, lim) = if w == 0 { ("wrist_flex", WRIST_FLEX) } else { ("wrist_dev", WRIST_DEV) };
        let mut rows = Vec::new();
        let mut near;
        let mut worst: f64 = 90.0;
        let mut ok = true;
        let mid = 0.5 * (lim[0] + lim[1]);
        // Walk from mid range out both ways so the branch stays continuous.
        let mut table: Vec<(f64, f64)> = Vec::new();
        for dir in [1.0, -1.0] {
            near = mid_angle(w);
            let mut q = mid;
            loop {
                let (f, d) = if w == 0 { (q, 0.0) } else { (0.0, q) };
                match solve(m, w, f, d, near) {
                    Some(a) => {
                        near = a;
                        let hb = horn_ball(w, a);
                        let lb = lever_ball(m, w, f, d);
                        let rod = unit(sub(lb, hb));
                        let hf = horn_frame(w).then(&Pose::rot([0.0, 0.0, 1.0], a));
                        let tangent = hf.vector([0.0, 1.0, 0.0]);
                        let t_ang = dot(rod, tangent).abs().clamp(0.0, 1.0).acos().to_degrees();
                        worst = worst.min(90.0 - t_ang);
                        table.push((q, a.to_degrees()));
                    }
                    None => ok = false,
                }
                if (dir > 0.0 && q >= lim[1]) || (dir < 0.0 && q <= lim[0]) {
                    break;
                }
                q = (q + dir * 5.0).clamp(lim[0], lim[1]);
            }
        }
        table.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        table.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
        for (q, a) in &table {
            rows.push(json!({"joint_deg": q, "horn_deg": a}));
        }
        let home = table.iter().find(|(q, _)| q.abs() < 1e-9).map(|t| t.1);
        out.push(json!({
            "servo_id": 17 + w,
            "joint": name,
            "horn_arm_mm": arm(w),
            "rod_length_mm_between_ball_centres": rod_length(m, w),
            "horn_ball_at_mid_mm": horn_ball(w, mid_angle(w)),
            "lever_ball_home_mm": lever_ball(m, w, 0.0, 0.0),
            "horn_deg_at_home": home,
            "reachable_over_range": ok,
            "least_transmission_margin_deg": worst,
            "table": rows,
            "note": if w == 1 { "the deviation ball sits on the flexion axis at zero deviation; away from it, flexion moves the ball, so the firmware solves both servos from (flex, dev) with lever_ball and horn_ball (hand frame, mm)" } else { "the flexion lever is on the cross, so deviation does not move it" },
        }));
    }
    Value::Array(out)
}
