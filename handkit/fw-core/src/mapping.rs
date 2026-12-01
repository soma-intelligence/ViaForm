//! Joint space <-> servo output (spool) angle <-> servo counts.
//!
//! Tendon drive (SPEC sections 4R and 4S, revision R3): every finger and thumb flexion servo
//! (STS3215, forearm) turns a 7.5 mm radius spool; the joint pulleys are MCP 7 mm, PIP 6 mm
//! (thumb: CMC flexion 7 mm, MCP 7 mm, IP 6 mm). A direct loop moves
//! `r_spool * spool = r_joint * q`, so `spool = q * r_joint / r_spool`.
//!
//! Abductions (R3): the 5 SC09 sit in the palm and drive the 4 finger abductions by a
//! ball-link pushrod to the MCP yoke and the thumb CMC abduction directly in the thenar. No
//! tendon: `servo angle = joint angle` ([`ABD_JOINT_PER_SERVO`] = 1), which assumes the servo
//! horn arm equals the yoke arm (a parallelogram linkage; an unequal pair would make the ratio
//! the arm ratio and add a small nonlinearity, to measure on the first build). The MCP pair
//! runs on 7 mm pulleys with equal 3.5 mm idlers on the abduction axis (rule C12), so
//! abduction changes neither the MCP nor the PIP tendon length: no abduction coupling.
//! The PIP loop also wraps the MCP pulley (same 7 mm radius as the MCP loop), so
//! `spool_pip = (r_pip * q_pip + c * r_mcp * q_mcp) / r_spool` with `c = Config::cross_coupling`;
//! the thumb IP loop wraps the thumb MCP the same way. Wrist servos (STS, ids 17 and 18) drive
//! their joint by a direct horn (`spool = q`). DIP = 0.75 * PIP (passive coupling over a 4.5 mm
//! pulley: 4.5 / 6 = 0.75).
//!
//! All angles in radians. Servo index = bus id - 1.

use crate::feetech::Series;
use crate::{Config, N_JOINTS, N_SERVOS, joint, servo};

/// Spool radius, mm (SPEC section 4R).
pub const SPOOL_RADIUS_MM: f32 = 7.5;
/// Joint pulley radii, mm (SPEC section 4R).
pub const PULLEY_MCP_MM: f32 = 7.0;
pub const PULLEY_PIP_MM: f32 = 6.0;
pub const PULLEY_DIP_MM: f32 = 4.5;
/// Equal idlers concentric with the abduction axis that the MCP and PIP tendons cross on
/// (rule C12): they make the tendon length independent of abduction.
pub const IDLER_ABD_MM: f32 = 3.5;
/// Abduction joint angle per servo angle (R3 direct pushrod linkage, horn arm = yoke arm).
pub const ABD_JOINT_PER_SERVO: f32 = 1.0;
/// Pulley radius of the joint each servo drives, mm (0 = no tendon: the wrist by a direct
/// horn, the abductions by a direct linkage, see [`joint_per_spool`]).
pub const JOINT_PULLEY_MM: [f32; N_SERVOS] = [
    0.0, PULLEY_MCP_MM, PULLEY_PIP_MM, // index
    0.0, PULLEY_MCP_MM, PULLEY_PIP_MM, // middle
    0.0, PULLEY_MCP_MM, PULLEY_PIP_MM, // ring
    0.0, PULLEY_MCP_MM, PULLEY_PIP_MM, // little
    PULLEY_MCP_MM, 0.0, PULLEY_MCP_MM, PULLEY_PIP_MM, // thumb cmc_flex, cmc_abd, mcp, ip
    0.0, 0.0, // wrist
];
/// True for the 5 abduction servos (SC09, palm).
pub const fn is_abduction(i: usize) -> bool {
    matches!(i, 0 | 3 | 6 | 9 | 13)
}
/// Joint angle per servo output angle of servo `i` on a direct loop: `r_spool / r_joint` on a
/// tendon, [`ABD_JOINT_PER_SERVO`] (1) on an abduction, 1 on the wrist.
pub fn joint_per_spool(i: usize) -> f32 {
    let r = JOINT_PULLEY_MM[i];
    if r > 0.0 {
        SPOOL_RADIUS_MM / r
    } else if is_abduction(i) {
        ABD_JOINT_PER_SERVO
    } else {
        1.0
    }
}
/// DIP = DIP_PER_PIP * PIP.
pub const DIP_PER_PIP: f32 = 0.75;
/// Margin kept inside the SPEC range by [`clamp_joints`], degrees.
pub const SOFT_MARGIN_DEG: f32 = 1.0;

const DEG: f32 = core::f32::consts::PI / 180.0;

/// SPEC section 3 ranges in degrees, joint order.
pub const JOINT_RANGE_DEG: [(f32, f32); N_JOINTS] = [
    (-60.0, 70.0),  // wrist_flex
    (-20.0, 30.0),  // wrist_dev
    (-15.0, 15.0),  // index_abd
    (-10.0, 90.0),  // index_mcp
    (0.0, 105.0),   // index_pip
    (0.0, 80.0),    // index_dip
    (-10.0, 10.0),  // middle_abd
    (-10.0, 90.0),  // middle_mcp
    (0.0, 105.0),   // middle_pip
    (0.0, 80.0),    // middle_dip
    (-15.0, 15.0),  // ring_abd
    (-10.0, 90.0),  // ring_mcp
    (0.0, 105.0),   // ring_pip
    (0.0, 80.0),    // ring_dip
    (-15.0, 15.0),  // little_abd
    (-10.0, 90.0),  // little_mcp
    (0.0, 105.0),   // little_pip
    (0.0, 80.0),    // little_dip
    (-15.0, 50.0),  // thumb_cmc_flex
    (0.0, 70.0),    // thumb_cmc_abd
    (-10.0, 60.0),  // thumb_mcp
    (-10.0, 80.0),  // thumb_ip
];

/// Soft limits in radians (SPEC range minus [`SOFT_MARGIN_DEG`] on each side).
pub fn soft_limits(j: usize) -> (f32, f32) {
    let (lo, hi) = JOINT_RANGE_DEG[j];
    ((lo + SOFT_MARGIN_DEG) * DEG, (hi - SOFT_MARGIN_DEG) * DEG)
}

/// Clamps every joint to its soft limit. Returns true when any value changed.
pub fn clamp_joints(q: &mut [f32; N_JOINTS]) -> bool {
    let mut changed = false;
    for (j, v) in q.iter_mut().enumerate() {
        let (lo, hi) = soft_limits(j);
        let c = if v.is_nan() { 0.0f32.clamp(lo, hi) } else { v.clamp(lo, hi) };
        if c != *v {
            changed = true;
            *v = c;
        }
    }
    changed
}

/// Fills the 4 DIP joints from their PIP (DIP = 0.75 PIP).
pub fn derive_dips(q: &mut [f32; N_JOINTS]) {
    for f in 0..4 {
        q[joint::finger(f, 3)] = DIP_PER_PIP * q[joint::finger(f, 2)];
    }
}

/// Joint targets (rad) to servo output angles (rad), index = servo id - 1. DIPs are ignored.
pub fn joint_to_spool(cfg: &Config, q: &[f32; N_JOINTS]) -> [f32; N_SERVOS] {
    let c = cfg.cross_coupling;
    let rs = SPOOL_RADIUS_MM;
    let mut s = [0.0f32; N_SERVOS];
    for f in 0..4 {
        let abd = q[joint::finger(f, 0)];
        let mcp = q[joint::finger(f, 1)];
        let pip = q[joint::finger(f, 2)];
        s[servo::finger(f, 0)] = abd / ABD_JOINT_PER_SERVO;
        s[servo::finger(f, 1)] = mcp * PULLEY_MCP_MM / rs;
        s[servo::finger(f, 2)] = (PULLEY_PIP_MM * pip + c * PULLEY_MCP_MM * mcp) / rs;
    }
    s[servo::THUMB_CMC_FLEX] = q[joint::THUMB_CMC_FLEX] / joint_per_spool(servo::THUMB_CMC_FLEX);
    s[servo::THUMB_CMC_ABD] = q[joint::THUMB_CMC_ABD] / joint_per_spool(servo::THUMB_CMC_ABD);
    s[servo::THUMB_MCP] = q[joint::THUMB_MCP] * PULLEY_MCP_MM / rs;
    s[servo::THUMB_IP] = (PULLEY_PIP_MM * q[joint::THUMB_IP] + c * PULLEY_MCP_MM * q[joint::THUMB_MCP]) / rs;
    s[servo::WRIST_FLEX] = q[joint::WRIST_FLEX];
    s[servo::WRIST_DEV] = q[joint::WRIST_DEV];
    s
}

/// Servo output angles (rad) to joint angles (rad); the DIPs are filled from the PIPs.
pub fn spool_to_joint(cfg: &Config, s: &[f32; N_SERVOS]) -> [f32; N_JOINTS] {
    let c = cfg.cross_coupling;
    let rs = SPOOL_RADIUS_MM;
    let mut q = [0.0f32; N_JOINTS];
    for f in 0..4 {
        let mcp = rs * s[servo::finger(f, 1)] / PULLEY_MCP_MM;
        q[joint::finger(f, 0)] = ABD_JOINT_PER_SERVO * s[servo::finger(f, 0)];
        q[joint::finger(f, 1)] = mcp;
        q[joint::finger(f, 2)] = (rs * s[servo::finger(f, 2)] - c * PULLEY_MCP_MM * mcp) / PULLEY_PIP_MM;
    }
    let tmcp = rs * s[servo::THUMB_MCP] / PULLEY_MCP_MM;
    q[joint::THUMB_CMC_FLEX] = joint_per_spool(servo::THUMB_CMC_FLEX) * s[servo::THUMB_CMC_FLEX];
    q[joint::THUMB_CMC_ABD] = joint_per_spool(servo::THUMB_CMC_ABD) * s[servo::THUMB_CMC_ABD];
    q[joint::THUMB_MCP] = tmcp;
    q[joint::THUMB_IP] = (rs * s[servo::THUMB_IP] - c * PULLEY_MCP_MM * tmcp) / PULLEY_PIP_MM;
    q[joint::WRIST_FLEX] = s[servo::WRIST_FLEX];
    q[joint::WRIST_DEV] = s[servo::WRIST_DEV];
    derive_dips(&mut q);
    q
}

/// Counts per servo output radian, centre count and maximum count of a series.
pub fn series_scale(series: Series) -> (f32, f32, u16) {
    match series {
        // 1024 counts over 300 deg, centre 512.
        Series::Scs => (1024.0 / (300.0 * DEG), 512.0, 1023),
        // 4096 counts over 360 deg, centre 2048.
        Series::Sts => (4096.0 / (360.0 * DEG), 2048.0, 4095),
    }
}

fn round(x: f32) -> f32 {
    // no_std: core has no f32::round on every toolchain; half away from zero.
    if x >= 0.0 { (x + 0.5) as i32 as f32 } else { (x - 0.5) as i32 as f32 }
}

/// `counts = centre + dir * rad * counts_per_rad + offset`, rounded and clamped to the range.
pub fn spool_to_counts(cfg: &Config, servo: usize, rad: f32) -> u16 {
    let (cpr, centre, max) = series_scale(cfg.series[servo]);
    let dir = if cfg.dir[servo] < 0 { -1.0 } else { 1.0 };
    let rad = if rad.is_nan() { 0.0 } else { rad };
    let c = round(centre + dir * rad * cpr + cfg.offset_counts[servo] as f32);
    c.clamp(0.0, max as f32) as u16
}

/// Inverse of [`spool_to_counts`] (without the clamp).
pub fn counts_to_spool(cfg: &Config, servo: usize, counts: u16) -> f32 {
    let (cpr, centre, _) = series_scale(cfg.series[servo]);
    let dir = if cfg.dir[servo] < 0 { -1.0 } else { 1.0 };
    (counts as f32 - centre - cfg.offset_counts[servo] as f32) / (cpr * dir)
}

/// One count expressed in servo output radians.
pub fn count_rad(series: Series) -> f32 {
    1.0 / series_scale(series).0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> [f32; N_JOINTS] {
        let mut q = [0.0f32; N_JOINTS];
        for (j, v) in q.iter_mut().enumerate() {
            let (lo, hi) = soft_limits(j);
            *v = lo + (hi - lo) * (0.2 + 0.03 * j as f32);
        }
        derive_dips(&mut q);
        q
    }

    #[test]
    fn spool_round_trip_exact() {
        let cfg = Config::default();
        let q = sample();
        let back = spool_to_joint(&cfg, &joint_to_spool(&cfg, &q));
        for j in 0..N_JOINTS {
            assert!((back[j] - q[j]).abs() < 1e-5, "joint {j}");
        }
    }

    #[test]
    fn counts_round_trip_within_quantisation() {
        let mut cfg = Config::default();
        cfg.dir[3] = -1;
        cfg.offset_counts[3] = 17;
        cfg.offset_counts[16] = -40;
        let q = sample();
        let s = joint_to_spool(&cfg, &q);
        let mut s2 = [0.0f32; N_SERVOS];
        for i in 0..N_SERVOS {
            let c = spool_to_counts(&cfg, i, s[i]);
            s2[i] = counts_to_spool(&cfg, i, c);
            assert!((s2[i] - s[i]).abs() <= 0.5 * count_rad(cfg.series[i]) + 1e-6, "servo {i}");
        }
        let back = spool_to_joint(&cfg, &s2);
        // Worst case on an SC09 abduction (ratio 1): half an SCS count; on a PIP (STS):
        // (7.5 / 6) * (half count + c * half count).
        let tol = (0.5 * count_rad(Series::Scs)).max(1.25 * count_rad(Series::Sts)) + 1e-5;
        for j in 0..N_JOINTS {
            assert!((back[j] - q[j]).abs() <= tol, "joint {j}: {} vs {}", back[j], q[j]);
        }
    }

    #[test]
    fn centre_and_direction() {
        let mut cfg = Config::default();
        assert_eq!(spool_to_counts(&cfg, 0, 0.0), 512);
        assert_eq!(spool_to_counts(&cfg, 16, 0.0), 2048);
        // R2: the flexors are STS3215.
        assert_eq!(spool_to_counts(&cfg, 1, 0.0), 2048);
        // +90 deg on an STS = +1024 counts.
        assert_eq!(spool_to_counts(&cfg, 17, 90.0 * DEG), 3072);
        cfg.dir[17] = -1;
        assert_eq!(spool_to_counts(&cfg, 17, 90.0 * DEG), 1024);
        // SCS: 150 deg = 512 counts, clamps at the ends.
        assert_eq!(spool_to_counts(&cfg, 0, 150.0 * DEG), 1023);
        assert_eq!(spool_to_counts(&cfg, 0, -10.0), 0);
        assert_eq!(spool_to_counts(&cfg, 0, f32::NAN), 512);
    }

    #[test]
    fn coupling_pulls_pip_spool() {
        let cfg = Config::default();
        let mut q = [0.0f32; N_JOINTS];
        q[joint::finger(0, 1)] = 0.75; // index MCP only
        let s = joint_to_spool(&cfg, &q);
        assert!((s[servo::finger(0, 1)] - 0.7).abs() < 1e-6);
        // PIP spool must turn with the MCP to keep the PIP straight (it wraps the 7 mm pulley).
        assert!((s[servo::finger(0, 2)] - 0.7).abs() < 1e-6);
        let mut no = cfg.clone();
        no.cross_coupling = 0.0;
        assert_eq!(joint_to_spool(&no, &q)[servo::finger(0, 2)], 0.0);
        // PIP alone: 6 / 7.5.
        let mut q = [0.0f32; N_JOINTS];
        q[joint::finger(0, 2)] = 1.0;
        assert!((joint_to_spool(&cfg, &q)[servo::finger(0, 2)] - 0.8).abs() < 1e-6);
        // Thumb IP over thumb MCP.
        let mut q = [0.0f32; N_JOINTS];
        q[joint::THUMB_MCP] = 0.3;
        q[joint::THUMB_IP] = 0.3;
        let s = joint_to_spool(&cfg, &q);
        assert!((s[servo::THUMB_IP] - 0.3 * 13.0 / 7.5).abs() < 1e-6);
        // Wrist is direct.
        let mut q = [0.0f32; N_JOINTS];
        q[joint::WRIST_FLEX] = 0.5;
        assert_eq!(joint_to_spool(&cfg, &q)[servo::WRIST_FLEX], 0.5);
    }

    #[test]
    fn abduction_is_direct_and_uncoupled() {
        let cfg = Config::default();
        let mut q = [0.0f32; N_JOINTS];
        q[joint::finger(2, 0)] = 0.2; // ring abduction
        q[joint::THUMB_CMC_ABD] = 0.9;
        let s = joint_to_spool(&cfg, &q);
        assert_eq!(s[servo::finger(2, 0)], 0.2);
        assert_eq!(s[servo::THUMB_CMC_ABD], 0.9);
        assert_eq!(joint_per_spool(servo::finger(2, 0)), 1.0);
        assert_eq!(joint_per_spool(servo::THUMB_CMC_ABD), 1.0);
        // Abduction moves no flexor spool (MCP and PIP cross on the abduction axis idlers).
        for i in 0..N_SERVOS {
            if i != servo::finger(2, 0) && i != servo::THUMB_CMC_ABD {
                assert_eq!(s[i], 0.0, "servo {i}");
            }
        }
        // 10 deg of abduction on an SC09 = 10 deg of servo = 34 counts (1024 per 300 deg).
        assert_eq!(spool_to_counts(&cfg, 0, 10.0 * DEG) - 512, 34);
        let back = spool_to_joint(&cfg, &s);
        assert!((back[joint::finger(2, 0)] - 0.2).abs() < 1e-6);
        assert!((back[joint::THUMB_CMC_ABD] - 0.9).abs() < 1e-6);
    }

    #[test]
    fn clamping() {
        let mut q = [10.0f32; N_JOINTS];
        assert!(clamp_joints(&mut q));
        for j in 0..N_JOINTS {
            let (_, hi) = soft_limits(j);
            assert_eq!(q[j], hi);
        }
        assert!((q[joint::WRIST_FLEX] - 69.0 * DEG).abs() < 1e-6);
        let mut q = [-10.0f32; N_JOINTS];
        clamp_joints(&mut q);
        assert!((q[joint::finger(0, 2)] - 1.0 * DEG).abs() < 1e-6);
        assert!((q[joint::finger(1, 0)] + 9.0 * DEG).abs() < 1e-6);
        let mut q = [0.1f32; N_JOINTS];
        q[3] = f32::NAN;
        clamp_joints(&mut q);
        assert_eq!(q[3], 0.0);
        let mut ok = [0.1f32; N_JOINTS];
        assert!(!clamp_joints(&mut ok));
    }
}
